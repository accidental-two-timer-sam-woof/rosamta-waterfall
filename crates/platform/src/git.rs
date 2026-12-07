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

use std::collections::{BTreeMap, BTreeSet};

use rosamta_core::ports::RepoUrl;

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
}
