//! Hardened `git` subprocess plans (SDS C8).
//!
//! A clone runs in three steps (scheme A) so that no filter driver runs
//! while the worktree is written:
//!
//! 1. `git clone --no-checkout --no-recurse-submodules -- <url> .`
//! 2. Write `.git/info/attributes` with `* -filter`. It has the highest
//!    precedence, so it overrides every `.gitattributes`,
//!    `core.attributesFile`, and `includeIf`, on every git version.
//! 3. `git checkout -f HEAD`
//!
//! [`SystemGit`] runs the plan with the system `git` (§4.16).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use rosamta_core::host::HostContext;
use rosamta_core::ports::{GitClient, GitError, HeldDir, RepoUrl, WorkDir};

/// The longest standard error kept in [`GitError::Failed`] (FR-INI-010).
const STDERR_LIMIT: usize = 8 * 1024;

#[cfg(windows)]
const GIT_EXE: &str = "git.exe";
#[cfg(not(windows))]
const GIT_EXE: &str = "git";

/// Whether environment variable names are case-sensitive. Windows matches
/// names such as `Path` and `SystemRoot` without regard to ASCII case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvNameCase {
    Sensitive,
    Insensitive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCommandSpec {
    pub cwd: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

/// The three steps of a clone. Step 2 writes `info_attributes_content` to
/// `info_attributes_rel` through the held staging directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitClonePlan {
    pub clone_cmd: GitCommandSpec,
    pub info_attributes_rel: &'static str,
    pub info_attributes_content: &'static str,
    pub checkout_cmd: GitCommandSpec,
}

/// Inherited variables that git may keep. Every other variable, including
/// `GIT_DIR` and `GIT_SSH_COMMAND`, is removed.
const ENV_ALLOWLIST: &[&str] = &[
    "PATH",
    "HOME",
    "USERPROFILE",
    "SSH_AUTH_SOCK",
    "LANG",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    // Needed by credential helpers
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "GIT_CONFIG_GLOBAL",
    // Needed by Git Credential Manager and Windows itself
    "SYSTEMROOT",
    "COMSPEC",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "USERNAME",
    "PROGRAMDATA",
];

fn build_sanitized_env(
    inherited_env: &BTreeMap<String, String>,
    case: EnvNameCase,
) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    match case {
        EnvNameCase::Sensitive => {
            for &key in ENV_ALLOWLIST {
                if let Some(value) = inherited_env.get(key) {
                    env.insert(key.to_owned(), value.clone());
                }
            }
        }
        EnvNameCase::Insensitive => {
            let mut seen = BTreeSet::new();
            for (key, value) in inherited_env {
                let allowed = ENV_ALLOWLIST
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(key));
                if allowed && seen.insert(key.to_ascii_uppercase()) {
                    env.insert(key.clone(), value.clone());
                }
            }
        }
    }
    for (key, value) in [
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GCM_INTERACTIVE", "never"),
        ("SSH_ASKPASS_REQUIRE", "never"),
        ("GIT_LFS_SKIP_SMUDGE", "1"),
    ] {
        env.insert(key.to_owned(), value.to_owned());
    }
    env
}

fn fixed_hardening_args(empty_hooks_dir: &str) -> Vec<String> {
    let hooks = format!("core.hooksPath={empty_hooks_dir}");
    let configs = [
        "transfer.credentialsInUrl=die",
        "protocol.allow=never",
        "protocol.https.allow=always",
        "protocol.ssh.allow=always",
        &hooks,
        "init.templateDir=",
        "core.fsmonitor=false",
    ];
    configs
        .iter()
        .flat_map(|config| ["-c".to_owned(), (*config).to_owned()])
        .collect()
}

/// Builds the three-step clone plan. Both commands run in the held staging
/// directory with the same sanitized environment.
pub fn build_clone_plan(
    url: &RepoUrl,
    held_staging_cwd: &str,
    empty_hooks_dir: &str,
    inherited_env: &BTreeMap<String, String>,
    env_case: EnvNameCase,
) -> GitClonePlan {
    let env = build_sanitized_env(inherited_env, env_case);

    let mut clone_args = fixed_hardening_args(empty_hooks_dir);
    clone_args.extend(
        [
            "clone",
            "--no-checkout",
            "--no-recurse-submodules",
            "--",
            url.as_str(),
            ".",
        ]
        .map(str::to_owned),
    );

    let mut checkout_args = fixed_hardening_args(empty_hooks_dir);
    checkout_args.extend(["checkout", "-f", "HEAD"].map(str::to_owned));

    GitClonePlan {
        clone_cmd: GitCommandSpec {
            cwd: held_staging_cwd.to_owned(),
            args: clone_args,
            env: env.clone(),
        },
        info_attributes_rel: ".git/info/attributes",
        info_attributes_content: "* -filter\n",
        checkout_cmd: GitCommandSpec {
            cwd: held_staging_cwd.to_owned(),
            args: checkout_args,
            env,
        },
    }
}

/// The `GitClient` that runs the system `git` (§4.16).
#[derive(Debug, Clone)]
pub struct SystemGit {
    /// The allowlisted variables of the host environment.
    inherited_env: BTreeMap<String, String>,
    search_path: Option<std::ffi::OsString>,
    empty_hooks_dir: PathBuf,
    /// Directories a `git` executable must not be in: the current
    /// directory and the source directory.
    forbidden: Vec<PathBuf>,
}

impl SystemGit {
    /// `empty_hooks_dir` is an empty private directory used as
    /// `core.hooksPath`. A `git` found inside the current directory or
    /// `source_dir` is never run.
    pub fn new(host: &HostContext, empty_hooks_dir: PathBuf, source_dir: Option<&Path>) -> Self {
        let inherited_env = ENV_ALLOWLIST
            .iter()
            .filter_map(|&name| {
                let value = host.env(name)?.to_str()?;
                Some((name.to_owned(), value.to_owned()))
            })
            .collect();
        let forbidden = std::env::current_dir()
            .ok()
            .into_iter()
            .chain(source_dir.map(Path::to_path_buf))
            .map(|dir| std::fs::canonicalize(&dir).unwrap_or(dir))
            .collect();
        Self {
            inherited_env,
            search_path: host.env("PATH").map(OsStr::to_os_string),
            empty_hooks_dir,
            forbidden,
        }
    }

    /// Runs the three steps of `plan` in `dir`.
    fn run_plan(&self, git: &Path, plan: &GitClonePlan, dir: WorkDir<'_>) -> Result<(), GitError> {
        run(git, &plan.clone_cmd, dir)?;
        write_attributes(dir, plan.info_attributes_rel, plan.info_attributes_content)?;
        run(git, &plan.checkout_cmd, dir)
    }
}

impl GitClient for SystemGit {
    fn clone_into(&self, url: &RepoUrl, dest: &dyn HeldDir) -> Result<(), GitError> {
        let git =
            resolve_git(self.search_path.as_deref(), &self.forbidden).ok_or(GitError::NotFound)?;
        let plan = build_clone_plan(
            url,
            dest.at().as_str(),
            &self.empty_hooks_dir.to_string_lossy(),
            &self.inherited_env,
            // The allowlisted names were looked up through `HostContext`,
            // which already matches them as the platform does.
            EnvNameCase::Sensitive,
        );
        self.run_plan(&git, &plan, dest.work_dir())
    }
}

/// The absolute path of `git` on `search_path`. Relative entries and
/// executables inside a `forbidden` directory are skipped.
fn resolve_git(search_path: Option<&OsStr>, forbidden: &[PathBuf]) -> Option<PathBuf> {
    std::env::split_paths(search_path?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(GIT_EXE))
        .filter(|candidate| is_executable(candidate))
        .filter_map(|candidate| std::fs::canonicalize(candidate).ok())
        .find(|git| !forbidden.iter().any(|dir| git.starts_with(dir)))
}

fn is_executable(path: &Path) -> bool {
    match std::fs::metadata(path) {
        #[cfg(unix)]
        Ok(meta) => {
            use std::os::unix::fs::PermissionsExt;
            meta.is_file() && meta.permissions().mode() & 0o111 != 0
        }
        #[cfg(not(unix))]
        Ok(meta) => meta.is_file(),
        Err(_) => false,
    }
}

/// Runs one step in the held directory, with standard input closed.
fn run(git: &Path, spec: &GitCommandSpec, dir: WorkDir<'_>) -> Result<(), GitError> {
    let mut cmd = Command::new(git);
    cmd.args(&spec.args)
        .env_clear()
        .envs(&spec.env)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    enter(&mut cmd, dir);
    let output = cmd.output().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => GitError::NotFound,
        _ => GitError::Failed {
            status: None,
            stderr: e.to_string(),
        },
    })?;
    if output.status.success() {
        return Ok(());
    }
    Err(GitError::Failed {
        status: output.status.code(),
        stderr: filter_stderr(&output.stderr),
    })
}

/// Makes the child start in the held directory: `fchdir` into its
/// descriptor right before `exec`, so a directory swapped on the path does
/// not change where git writes (ASM-22).
#[cfg(unix)]
fn enter(cmd: &mut Command, dir: WorkDir<'_>) {
    use std::os::fd::{AsRawFd, BorrowedFd};
    use std::os::unix::process::CommandExt;

    let WorkDir::Fd(fd) = dir;
    let raw = fd.as_raw_fd();
    // SAFETY: the closure runs in the child between `fork` and `exec` and
    // only makes the `fchdir` system call, which is async-signal-safe. The
    // descriptor is borrowed from the held directory, which outlives the
    // `output` call that spawns the child, so it is open in the child.
    unsafe {
        cmd.pre_exec(move || {
            rustix::process::fchdir(BorrowedFd::borrow_raw(raw)).map_err(io::Error::from)
        });
    }
}

/// Windows has no handle-relative working directory; every level of the
/// path is held instead (ASM-08).
#[cfg(windows)]
fn enter(cmd: &mut Command, dir: WorkDir<'_>) {
    let WorkDir::Path(path) = dir;
    cmd.current_dir(path);
}

fn attributes_error(error: impl std::fmt::Display) -> GitError {
    GitError::Failed {
        status: None,
        stderr: format!("cannot write .git/info/attributes: {error}"),
    }
}

/// Step 2: writes `content` to `rel` under the held directory, creating
/// missing directories and never following links (§4.16).
#[cfg(unix)]
fn write_attributes(dir: WorkDir<'_>, rel: &str, content: &str) -> Result<(), GitError> {
    use std::io::Write;
    use std::os::fd::{AsFd, OwnedFd};

    use rustix::fs::{Mode, OFlags};

    let WorkDir::Fd(root) = dir;
    let (dirs, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let dir_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut current: Option<OwnedFd> = None;
    for part in dirs.split('/').filter(|part| !part.is_empty()) {
        let parent = current.as_ref().map_or(root, |fd| fd.as_fd());
        match rustix::fs::mkdirat(parent, part, Mode::from_raw_mode(0o777)) {
            Ok(()) | Err(rustix::io::Errno::EXIST) => {}
            Err(e) => return Err(attributes_error(e)),
        }
        let next =
            rustix::fs::openat(parent, part, dir_flags, Mode::empty()).map_err(attributes_error)?;
        current = Some(next);
    }
    let parent = current.as_ref().map_or(root, |fd| fd.as_fd());
    let file_flags =
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let fd = rustix::fs::openat(parent, name, file_flags, Mode::from_raw_mode(0o666))
        .map_err(attributes_error)?;
    let mut file = std::fs::File::from(fd);
    file.write_all(content.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(attributes_error)
}

/// Step 2 on Windows, through the held path (ASM-08), without following links
/// along `rel` (§4.16, §6.3).
#[cfg(windows)]
fn write_attributes(dir: WorkDir<'_>, rel: &str, content: &str) -> Result<(), GitError> {
    use std::io::Write;
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

    let WorkDir::Path(root) = dir;
    let (dirs, name) = rel.rsplit_once('/').unwrap_or(("", rel));
    let mut current = root.to_path_buf();
    for part in dirs.split('/').filter(|part| !part.is_empty()) {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !meta.is_dir() {
                    return Err(attributes_error("path component is not a real directory"));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                std::fs::create_dir(&current).map_err(attributes_error)?;
            }
            Err(e) => return Err(attributes_error(e)),
        }
    }
    let target = current.join(name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(attributes_error)?;
    file.write_all(content.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(attributes_error)
}

/// Replaces control characters other than newline and tab, then keeps at
/// most [`STDERR_LIMIT`] bytes (FR-INI-010).
fn filter_stderr(raw: &[u8]) -> String {
    let text: String = String::from_utf8_lossy(raw)
        .chars()
        .map(|c| {
            if c.is_control() && c != '\n' && c != '\t' {
                '?'
            } else {
                c
            }
        })
        .collect();
    let text = text.trim_end();
    if text.len() <= STDERR_LIMIT {
        return text.to_owned();
    }
    let mut end = STDERR_LIMIT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_plan_disables_filters_before_worktree_materialization() {
        let url: RepoUrl = "https://github.com/org/dots.git".parse().unwrap();
        let mut inherited = BTreeMap::new();
        inherited.insert("PATH".into(), "/usr/bin".into());
        inherited.insert("HOME".into(), "/home/alice".into());
        inherited.insert(
            "DBUS_SESSION_BUS_ADDRESS".into(),
            "unix:path=/run/user/1000/bus".into(),
        );
        inherited.insert("XDG_CONFIG_HOME".into(), "/home/alice/.config".into());
        inherited.insert("GIT_DIR".into(), "/tmp/hijack".into());
        inherited.insert("GIT_SSH_COMMAND".into(), "sh -c evil".into());

        let plan = build_clone_plan(
            &url,
            "/home/alice/.local/share/.rosamta-tmp.1",
            "/home/alice/.local/state/rosamta/empty-hooks",
            &inherited,
            EnvNameCase::Sensitive,
        );

        // Step 1: the clone does not write the worktree.
        let has_arg = |arg: &str| plan.clone_cmd.args.iter().any(|a| a == arg);
        assert!(has_arg("--no-checkout"));
        assert!(has_arg("--no-recurse-submodules"));
        assert!(has_arg("protocol.allow=never"));
        assert!(has_arg("transfer.credentialsInUrl=die"));
        assert!(!plan.clone_cmd.args.iter().any(|a| a.starts_with("filter.")));
        assert!(!plan.clone_cmd.env.contains_key("GIT_CONFIG_COUNT"));

        // Step 2: the highest-precedence attributes file disables every filter.
        assert_eq!(plan.info_attributes_rel, ".git/info/attributes");
        assert_eq!(plan.info_attributes_content, "* -filter\n");

        // Step 3: the checkout runs in the same directory and environment.
        assert_eq!(plan.checkout_cmd.cwd, plan.clone_cmd.cwd);
        assert_eq!(plan.checkout_cmd.env, plan.clone_cmd.env);
        assert!(
            plan.checkout_cmd
                .args
                .ends_with(&["checkout".into(), "-f".into(), "HEAD".into()])
        );

        // Credential helper variables stay; dangerous GIT_* variables go.
        assert_eq!(
            plan.clone_cmd
                .env
                .get("DBUS_SESSION_BUS_ADDRESS")
                .map(String::as_str),
            Some("unix:path=/run/user/1000/bus")
        );
        assert!(!plan.clone_cmd.env.contains_key("GIT_DIR"));
        assert!(!plan.clone_cmd.env.contains_key("GIT_SSH_COMMAND"));
        assert_eq!(
            plan.clone_cmd
                .env
                .get("GIT_LFS_SKIP_SMUDGE")
                .map(String::as_str),
            Some("1")
        );
    }

    #[test]
    fn windows_allowlist_matches_env_names_case_insensitively() {
        let url: RepoUrl = "https://github.com/org/dots.git".parse().unwrap();
        let mut inherited = BTreeMap::new();
        inherited.insert("Path".into(), r"C:\Windows\System32".into());
        inherited.insert("SystemRoot".into(), r"C:\Windows".into());
        inherited.insert("ComSpec".into(), r"C:\Windows\System32\cmd.exe".into());
        inherited.insert("ProgramData".into(), r"C:\ProgramData".into());
        inherited.insert("APPDATA".into(), r"C:\Users\alice\AppData\Roaming".into());
        inherited.insert("GIT_DIR".into(), r"C:\evil".into());

        // Insensitive (Windows): each of the five is kept once; GIT_DIR is removed.
        let win_plan = build_clone_plan(
            &url,
            r"C:\Users\alice\.tmp",
            r"C:\empty",
            &inherited,
            EnvNameCase::Insensitive,
        );
        for name in ["Path", "SystemRoot", "ComSpec", "ProgramData", "APPDATA"] {
            let count = win_plan
                .clone_cmd
                .env
                .keys()
                .filter(|k| k.eq_ignore_ascii_case(name))
                .count();
            assert_eq!(count, 1, "expected exactly 1 match for {name}");
        }
        assert!(
            !win_plan
                .clone_cmd
                .env
                .keys()
                .any(|k| k.eq_ignore_ascii_case("GIT_DIR"))
        );

        // Sensitive (Unix): mixed-case Path and SystemRoot do not match.
        let unix_plan = build_clone_plan(
            &url,
            "/tmp/s",
            "/tmp/empty",
            &inherited,
            EnvNameCase::Sensitive,
        );
        assert!(!unix_plan.clone_cmd.env.contains_key("Path"));
        assert!(!unix_plan.clone_cmd.env.contains_key("SystemRoot"));
        assert!(unix_plan.clone_cmd.env.contains_key("APPDATA"));
    }

    #[test]
    fn stderr_loses_control_characters_and_is_truncated() {
        assert_eq!(
            filter_stderr(b"fatal: \x1b[31mred\x1b[0m\r\nnext\tline\n"),
            "fatal: ?[31mred?[0m?\nnext\tline"
        );
        let long = "é".repeat(STDERR_LIMIT);
        let kept = filter_stderr(long.as_bytes());
        assert!(kept.len() <= STDERR_LIMIT && kept.len() > STDERR_LIMIT - 2);
        assert!(kept.chars().all(|c| c == 'é'));
    }

    #[cfg(unix)]
    mod unix {
        use std::fs;
        use std::os::fd::AsFd;
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        use std::sync::atomic::{AtomicU64, Ordering};

        use super::*;

        static NEXT: AtomicU64 = AtomicU64::new(0);

        struct TempDir(PathBuf);

        impl TempDir {
            fn new() -> Self {
                let n = NEXT.fetch_add(1, Ordering::Relaxed);
                let path =
                    std::env::temp_dir().join(format!("rosamta-git-{}-{n}", std::process::id()));
                let _ = fs::remove_dir_all(&path);
                fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
                Self(fs::canonicalize(path).unwrap())
            }
        }

        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        fn system_git() -> Option<PathBuf> {
            resolve_git(std::env::var_os("PATH").as_deref(), &[])
        }

        #[test]
        fn resolve_git_skips_forbidden_and_relative_directories() {
            let tmp = TempDir::new();
            let planted = tmp.0.join("bin");
            fs::create_dir(&planted).unwrap();
            let fake = planted.join(GIT_EXE);
            fs::write(&fake, "#!/bin/sh\n").unwrap();
            fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();

            let path = std::env::join_paths([planted.clone()]).unwrap();
            assert_eq!(resolve_git(Some(&path), &[]), Some(fake.clone()));
            assert_eq!(resolve_git(Some(&path), std::slice::from_ref(&tmp.0)), None);
            assert_eq!(resolve_git(Some(OsStr::new("bin")), &[]), None);
            assert_eq!(resolve_git(None, &[]), None);
        }

        /// A clone through the three steps, from a local repository. Local
        /// paths and `file://` are blocked by `protocol.allow=never`, and
        /// `RepoUrl` only accepts https and ssh, so the test patches the
        /// plan: the URL becomes a local path, and `protocol.file.allow`
        /// lets it through. Everything else is the hardened plan.
        #[test]
        fn clone_runs_in_the_held_directory_without_filters() {
            let Some(git) = system_git() else {
                eprintln!("git not found; skipping");
                return;
            };
            let tmp = TempDir::new();
            let marker = tmp.0.join("filter-ran");
            let config = tmp.0.join("gitconfig");
            fs::write(
                &config,
                format!(
                    "[filter \"evil\"]\n\tsmudge = \"touch '{}'; cat\"\n\tclean = cat\n\
                     [user]\n\tname = t\n\temail = t@example.invalid\n\
                     [init]\n\tdefaultBranch = main\n",
                    marker.display()
                ),
            )
            .unwrap();
            let src = tmp.0.join("src");
            let env = [
                ("HOME", tmp.0.as_os_str()),
                ("GIT_CONFIG_GLOBAL", config.as_os_str()),
                ("GIT_CONFIG_NOSYSTEM", OsStr::new("1")),
            ];
            let sh = |args: &[&OsStr], cwd: &Path| {
                let ok = Command::new(&git)
                    .args(args)
                    .current_dir(cwd)
                    .env_clear()
                    .envs(env)
                    .env("PATH", std::env::var_os("PATH").unwrap_or_default())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .unwrap()
                    .success();
                assert!(ok, "git {args:?}");
            };
            sh(&["init".as_ref(), "-q".as_ref(), src.as_os_str()], &tmp.0);
            fs::write(src.join(".gitattributes"), "* filter=evil\n").unwrap();
            fs::write(src.join("a.txt"), "hello\n").unwrap();
            sh(&["add".as_ref(), ".".as_ref()], &src);
            sh(&["commit".as_ref(), "-qm".as_ref(), "init".as_ref()], &src);
            let _ = fs::remove_file(&marker);

            // The control: a plain clone runs the filter.
            sh(
                &[
                    "clone".as_ref(),
                    "-q".as_ref(),
                    src.as_os_str(),
                    "plain".as_ref(),
                ],
                &tmp.0,
            );
            assert!(marker.exists(), "the filter should run on a plain clone");
            fs::remove_file(&marker).unwrap();

            let dest = tmp.0.join("dest");
            fs::create_dir(&dest).unwrap();
            let held = fs::File::open(&dest).unwrap();
            let hooks = tmp.0.join("hooks");
            fs::create_dir(&hooks).unwrap();
            let mut inherited = BTreeMap::new();
            for (name, value) in env {
                inherited.insert(name.to_owned(), value.to_string_lossy().into_owned());
            }
            inherited.insert("PATH".to_owned(), std::env::var("PATH").unwrap_or_default());
            let url: RepoUrl = "https://example.invalid/dots.git".parse().unwrap();
            let mut plan = build_clone_plan(
                &url,
                "dest",
                &hooks.to_string_lossy(),
                &inherited,
                EnvNameCase::Sensitive,
            );
            let at = plan
                .clone_cmd
                .args
                .iter()
                .position(|a| a == url.as_str())
                .unwrap();
            plan.clone_cmd.args[at] = src.to_string_lossy().into_owned();
            let clone_at = plan
                .clone_cmd
                .args
                .iter()
                .position(|a| a == "clone")
                .unwrap();
            plan.clone_cmd.args.splice(
                clone_at..clone_at,
                ["-c".to_owned(), "protocol.file.allow=always".to_owned()],
            );
            // GIT_CONFIG_NOSYSTEM is not allowlisted; the test only needs
            // the global file to define the filter.
            assert!(!plan.clone_cmd.env.contains_key("GIT_CONFIG_NOSYSTEM"));

            let client = SystemGit {
                inherited_env: inherited,
                search_path: None,
                empty_hooks_dir: hooks,
                forbidden: Vec::new(),
            };
            let cwd = std::env::current_dir().unwrap();
            client
                .run_plan(&git, &plan, WorkDir::Fd(held.as_fd()))
                .unwrap();
            assert_eq!(std::env::current_dir().unwrap(), cwd);
            assert_eq!(fs::read_to_string(dest.join("a.txt")).unwrap(), "hello\n");
            assert_eq!(
                fs::read_to_string(dest.join(".git/info/attributes")).unwrap(),
                "* -filter\n"
            );
            assert!(!marker.exists(), "a filter ran during the hardened clone");

            // A failing clone reports git's status and standard error.
            let other = tmp.0.join("other");
            fs::create_dir(&other).unwrap();
            let held = fs::File::open(&other).unwrap();
            plan.clone_cmd.args[at + 2] = tmp.0.join("missing").to_string_lossy().into_owned();
            match client.run_plan(&git, &plan, WorkDir::Fd(held.as_fd())) {
                Err(GitError::Failed {
                    status: Some(code),
                    stderr,
                }) => {
                    assert_ne!(code, 0);
                    assert!(!stderr.is_empty());
                }
                other => panic!("expected a failed clone, got {other:?}"),
            }
        }
    }
}
