//! Integration tests for `InitializationService` on `MemFs` (SDS §4.16, §7.8).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use rosamta_core::apply::{ApplyReport, ApplyRequest, ApplyUseCase};
use rosamta_core::config::RawValue;
use rosamta_core::diag::{Checked, Diagnostic, Diagnostics, codes};
use rosamta_core::host::{HostContext, Platform};
use rosamta_core::init::{InitializationRequest, InitializationService};
use rosamta_core::layout::{BatchId, Layout};
use rosamta_core::name::{FieldRef, Tag};
use rosamta_core::path::HomePath;
use rosamta_core::plan::Choices;
use rosamta_core::ports::{
    ChangeKind, EntryKind, FileChange, GitClient, GitError, HeldDir, NoSync, OpKind, RepoUrl,
    SyncPoint, WriteLock,
};
use rosamta_testkit::{MemFs, SyncScript};

const DEFAULT_SOURCE: &str = ".local/share/rosamta";
const DEFAULT_MANIFEST: &str = ".local/share/rosamta/manifest.toml";
const DEFAULT_LOCAL: &str = ".config/rosamta/local.toml";
const DEFAULT_STATE: &str = ".local/state/rosamta";

fn p(text: &str) -> HomePath {
    HomePath::parse(text).unwrap()
}

fn tag(text: &str) -> Tag {
    text.parse().unwrap()
}

fn field(text: &str) -> FieldRef {
    text.parse().unwrap()
}

fn linux_host(env: &[(&str, &str)]) -> HostContext {
    HostContext::new(
        Platform::Linux,
        "workstation".into(),
        PathBuf::from("/home/u"),
        env.iter().map(|(k, v)| ((*k).into(), (*v).into())),
    )
}

fn lock(fs: &MemFs) -> WriteLock {
    WriteLock::acquire(fs, &p(DEFAULT_STATE), &mut Diagnostics::new()).unwrap()
}

fn read_text(fs: &MemFs, path: &str) -> String {
    String::from_utf8(fs.read(path).expect("file must exist")).unwrap()
}

fn empty_request() -> InitializationRequest {
    InitializationRequest {
        repo: None,
        source: None,
        tags: Vec::new(),
        values: Vec::new(),
        apply: None,
    }
}

fn dummy_apply_request() -> ApplyRequest {
    ApplyRequest {
        choices: Choices::default(),
        diff: false,
        started_at: UNIX_EPOCH,
    }
}

/// Fake `GitClient` that either writes files into `dest` inside `MemFs` or
/// returns a configured `GitError`.
struct FakeGit<'a> {
    fs: &'a MemFs,
    files: Vec<(&'static str, &'static [u8])>,
    error: Option<GitError>,
    calls: Cell<usize>,
    last_url: RefCell<Option<String>>,
}

impl<'a> FakeGit<'a> {
    fn ok_with(fs: &'a MemFs, files: Vec<(&'static str, &'static [u8])>) -> Self {
        Self {
            fs,
            files,
            error: None,
            calls: Cell::new(0),
            last_url: RefCell::new(None),
        }
    }

    fn failing(fs: &'a MemFs, error: GitError) -> Self {
        Self {
            fs,
            files: Vec::new(),
            error: Some(error),
            calls: Cell::new(0),
            last_url: RefCell::new(None),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.get()
    }
}

impl GitClient for FakeGit<'_> {
    fn clone_into(&self, url: &RepoUrl, dest: &dyn HeldDir) -> Result<(), GitError> {
        self.calls.set(self.calls.get() + 1);
        *self.last_url.borrow_mut() = Some(url.as_str().to_owned());
        for (rel, bytes) in &self.files {
            let full = format!("{}/{rel}", dest.at().as_str());
            self.fs.write_file(&full, bytes);
        }
        match &self.error {
            Some(err) => Err(err.clone()),
            None => Ok(()),
        }
    }
}

/// Fake `ApplyUseCase` that records calls and returns a canned result.
struct FakeApply {
    fail: bool,
    calls: RefCell<Vec<Layout>>,
}

impl FakeApply {
    fn ok() -> Self {
        Self {
            fail: false,
            calls: RefCell::new(Vec::new()),
        }
    }

    fn failing() -> Self {
        Self {
            fail: true,
            calls: RefCell::new(Vec::new()),
        }
    }

    fn layouts(&self) -> Vec<Layout> {
        self.calls.borrow().clone()
    }
}

impl ApplyUseCase for FakeApply {
    fn apply_with_layout(
        &self,
        _lock: &WriteLock,
        layout: &Layout,
        _req: &ApplyRequest,
        diags: &mut Diagnostics,
    ) -> Checked<ApplyReport> {
        self.calls.borrow_mut().push(layout.clone());
        if self.fail {
            return Err(diags.error(Diagnostic::new(
                codes::CONFIG_MISSING_MANIFEST,
                "simulated apply failure",
            )));
        }
        Ok(ApplyReport {
            batch: Some(BatchId::from_start(UNIX_EPOCH, 1)),
            items: Vec::new(),
            failure: None,
            recovery: None,
        })
    }
}

#[test]
fn init_without_repo_creates_default_source_and_empty_manifest() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(&fs, vec![]);
    let apply = FakeApply::ok();
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &NoSync, &git, &apply);

    let mut diags = Diagnostics::new();
    let res = svc
        .initialize(&write_lock, &empty_request(), &mut diags)
        .unwrap();

    assert!(!diags.has_errors());
    assert_eq!(res.source, p(DEFAULT_SOURCE));
    assert!(res.source_created);
    assert_eq!(
        res.changes,
        vec![FileChange {
            at: p(DEFAULT_MANIFEST),
            kind: ChangeKind::Created,
        }]
    );
    assert!(res.apply.is_none());
    assert_eq!(fs.kind(DEFAULT_SOURCE), Some(EntryKind::Directory));
    assert_eq!(read_text(&fs, DEFAULT_MANIFEST), "");
    // No local settings were specified, so local.toml is not written.
    assert_eq!(fs.kind(DEFAULT_LOCAL), None);
    assert_eq!(git.call_count(), 0);
}

#[test]
fn init_without_repo_writes_source_tags_and_values_to_local_toml() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(&fs, vec![]);
    let apply = FakeApply::ok();
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &NoSync, &git, &apply);

    let req = InitializationRequest {
        repo: None,
        source: Some(PathBuf::from("/home/u/dotfiles")),
        tags: vec![tag("work"), tag("laptop"), tag("work")],
        values: vec![
            (
                field("theme.foreground"),
                RawValue::String("#ffffff".into()),
            ),
            (field("font.size"), RawValue::Integer(14)),
        ],
        apply: None,
    };

    let mut diags = Diagnostics::new();
    let res = svc.initialize(&write_lock, &req, &mut diags).unwrap();

    assert!(!diags.has_errors());
    assert_eq!(res.source, p("dotfiles"));
    assert!(res.source_created);
    assert_eq!(
        res.changes,
        vec![
            FileChange {
                at: p("dotfiles/manifest.toml"),
                kind: ChangeKind::Created,
            },
            FileChange {
                at: p(DEFAULT_LOCAL),
                kind: ChangeKind::Created,
            },
        ]
    );
    let local_text = read_text(&fs, DEFAULT_LOCAL);
    assert!(
        local_text.contains("source = \"~/dotfiles\""),
        "{local_text}"
    );
    assert!(
        local_text.contains("tags = [\"work\", \"laptop\"]"),
        "{local_text}"
    );
    assert!(local_text.contains("[values.theme]"), "{local_text}");
    assert!(
        local_text.contains("foreground = \"#ffffff\""),
        "{local_text}"
    );
    assert!(local_text.contains("[values.font]"), "{local_text}");
    assert!(local_text.contains("size = 14"), "{local_text}");
}

#[test]
fn init_without_repo_preserves_existing_files_and_merges_local_settings() {
    let fs = MemFs::new();
    fs.write_file(DEFAULT_MANIFEST, b"# existing manifest\n");
    fs.write_file(
        DEFAULT_LOCAL,
        b"# host settings\ntags = [\"base\"]\n\n[values.theme]\nbackground = \"#000000\"\n",
    );
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(&fs, vec![]);
    let apply = FakeApply::ok();
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &NoSync, &git, &apply);

    let req = InitializationRequest {
        repo: None,
        source: None,
        tags: vec![tag("base"), tag("work")],
        values: vec![(
            field("theme.foreground"),
            RawValue::String("#ffffff".into()),
        )],
        apply: None,
    };

    let mut diags = Diagnostics::new();
    let res = svc.initialize(&write_lock, &req, &mut diags).unwrap();

    assert!(!diags.has_errors());
    assert!(!res.source_created);
    assert_eq!(
        res.changes,
        vec![FileChange {
            at: p(DEFAULT_LOCAL),
            kind: ChangeKind::Modified,
        }]
    );
    assert_eq!(read_text(&fs, DEFAULT_MANIFEST), "# existing manifest\n");
    let local_text = read_text(&fs, DEFAULT_LOCAL);
    assert!(local_text.contains("# host settings"), "{local_text}");
    assert!(
        local_text.contains("tags = [\"base\", \"work\"]"),
        "{local_text}"
    );
    assert!(
        local_text.contains("background = \"#000000\""),
        "{local_text}"
    );
    assert!(
        local_text.contains("foreground = \"#ffffff\""),
        "{local_text}"
    );
}

#[test]
fn init_without_repo_skips_local_write_when_unchanged_and_skips_apply() {
    let fs = MemFs::new();
    fs.write_file(DEFAULT_MANIFEST, b"");
    fs.write_file(DEFAULT_LOCAL, b"tags = [\"work\"]\n");
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(&fs, vec![]);
    let apply = FakeApply::ok();
    let sync = SyncScript::new();
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &sync, &git, &apply);

    let req = InitializationRequest {
        repo: None,
        source: None,
        tags: vec![tag("work")],
        values: Vec::new(),
        apply: Some(dummy_apply_request()),
    };

    let mut diags = Diagnostics::new();
    let res = svc.initialize(&write_lock, &req, &mut diags).unwrap();

    assert!(!diags.has_errors());
    assert!(res.changes.is_empty());
    assert!(res.apply.is_none());
    assert!(apply.layouts().is_empty());
    assert!(!sync.was_reached(SyncPoint::BeforeOperation, OpKind::LocalWrite));
}

#[test]
fn init_with_repo_clones_moves_in_writes_local_and_runs_first_apply() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(
        &fs,
        vec![
            ("manifest.toml", b"# remote manifest\n"),
            ("profile.toml", b"[[rules]]\nenable = []\n"),
        ],
    );
    let apply = FakeApply::ok();
    let sync = SyncScript::new();
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &sync, &git, &apply);

    let req = InitializationRequest {
        repo: Some("https://github.com/example/dotfiles.git".into()),
        source: None,
        tags: vec![tag("work")],
        values: Vec::new(),
        apply: Some(dummy_apply_request()),
    };

    let mut diags = Diagnostics::new();
    let res = svc.initialize(&write_lock, &req, &mut diags).unwrap();

    assert!(!diags.has_errors());
    assert_eq!(res.source, p(DEFAULT_SOURCE));
    assert!(res.source_created);
    assert_eq!(
        res.changes,
        vec![FileChange {
            at: p(DEFAULT_LOCAL),
            kind: ChangeKind::Created,
        }]
    );
    assert!(res.apply.is_some());
    assert_eq!(git.call_count(), 1);
    assert_eq!(read_text(&fs, DEFAULT_MANIFEST), "# remote manifest\n");
    assert_eq!(
        read_text(&fs, ".local/share/rosamta/profile.toml"),
        "[[rules]]\nenable = []\n"
    );
    assert_eq!(fs.kind(".local/share/.rosamta.rosamta-tmp.1"), None);
    assert_eq!(apply.layouts().len(), 1);
    assert_eq!(apply.layouts()[0].source(), &p(DEFAULT_SOURCE));
    assert!(sync.was_reached(SyncPoint::BeforeOperation, OpKind::SourceClone));
    assert!(sync.was_reached(SyncPoint::BeforeOperation, OpKind::SourceMoveIn));
}

#[test]
fn init_with_repo_apply_failure_does_not_rollback_init() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(&fs, vec![("manifest.toml", b"")]);
    let apply = FakeApply::failing();
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &NoSync, &git, &apply);

    let req = InitializationRequest {
        repo: Some("https://github.com/example/dotfiles.git".into()),
        source: None,
        tags: vec![tag("work")],
        values: Vec::new(),
        apply: Some(dummy_apply_request()),
    };

    let mut diags = Diagnostics::new();
    let res = svc
        .initialize(&write_lock, &req, &mut diags)
        .expect("init result survives a failed first apply");
    assert!(res.apply.is_none());
    assert!(res.source_created);
    assert_eq!(res.source, p(DEFAULT_SOURCE));
    assert_eq!(
        res.changes,
        vec![FileChange {
            at: p(DEFAULT_LOCAL),
            kind: ChangeKind::Created,
        }]
    );
    assert!(diags.contains(codes::CONFIG_MISSING_MANIFEST));
    // Initialization itself is preserved.
    assert_eq!(fs.kind(DEFAULT_MANIFEST), Some(EntryKind::Regular));
    assert_eq!(fs.kind(DEFAULT_LOCAL), Some(EntryKind::Regular));
}

#[test]
fn init_with_repo_rejects_credentials_and_invalid_urls_without_writing() {
    let cases = [
        (
            "https://ghp_secret@github.com/u/r.git",
            codes::INIT_URL_CREDENTIALS,
        ),
        (
            "ssh://u:pass@github.com/u/r.git",
            codes::INIT_URL_CREDENTIALS,
        ),
        ("file:///tmp/local-repo", codes::INIT_URL_INVALID),
        ("ext::sh -c id", codes::INIT_URL_INVALID),
        ("/local/path", codes::INIT_URL_INVALID),
    ];

    for (raw_url, expected_code) in cases {
        let fs = MemFs::new();
        let host = linux_host(&[]);
        let git = FakeGit::ok_with(&fs, vec![]);
        let apply = FakeApply::ok();
        let write_lock = lock(&fs);
        let svc = InitializationService::new(&fs, &host, &NoSync, &git, &apply);

        let req = InitializationRequest {
            repo: Some(raw_url.into()),
            ..empty_request()
        };
        let mut diags = Diagnostics::new();
        assert!(
            svc.initialize(&write_lock, &req, &mut diags).is_err(),
            "{raw_url}"
        );
        assert!(diags.contains(expected_code), "{raw_url}: {diags:?}");
        assert_eq!(git.call_count(), 0);
        assert_eq!(fs.kind(DEFAULT_SOURCE), None);
        assert_eq!(fs.kind(DEFAULT_LOCAL), None);
    }
}

#[test]
fn init_with_repo_refuses_existing_nonempty_and_empty_source_dir() {
    // Non-empty existing source directory.
    let fs = MemFs::new();
    fs.write_file(DEFAULT_MANIFEST, b"# existing\n");
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(&fs, vec![]);
    let apply = FakeApply::ok();
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &NoSync, &git, &apply);

    let req = InitializationRequest {
        repo: Some("https://github.com/example/dotfiles.git".into()),
        tags: vec![tag("work")],
        ..empty_request()
    };
    let mut diags = Diagnostics::new();
    assert!(svc.initialize(&write_lock, &req, &mut diags).is_err());
    assert!(diags.contains(codes::INIT_SOURCE_EXISTS));
    assert_eq!(git.call_count(), 0);
    assert_eq!(read_text(&fs, DEFAULT_MANIFEST), "# existing\n");
    assert_eq!(fs.kind(DEFAULT_LOCAL), None);

    // Empty existing source directory is also refused with a remove-empty-dir hint.
    let fs2 = MemFs::new();
    fs2.mkdir(DEFAULT_SOURCE);
    let git2 = FakeGit::ok_with(&fs2, vec![]);
    let write_lock2 = lock(&fs2);
    let svc2 = InitializationService::new(&fs2, &host, &NoSync, &git2, &apply);
    let mut diags2 = Diagnostics::new();
    assert!(svc2.initialize(&write_lock2, &req, &mut diags2).is_err());
    assert!(diags2.contains(codes::INIT_SOURCE_EXISTS));
    let hint = diags2.iter().next().unwrap().hint.as_deref().unwrap_or("");
    assert!(
        hint.contains("empty"),
        "expected empty-dir hint, got: {hint}"
    );
    assert_eq!(git2.call_count(), 0);
    assert_eq!(fs2.kind(DEFAULT_SOURCE), Some(EntryKind::Directory));
}

#[test]
fn init_with_repo_refuses_existing_staging_entry_without_deleting_it() {
    let fs = MemFs::new();
    fs.mkdir(".local/share/.rosamta.rosamta-tmp.99");
    fs.write_file(".local/share/.rosamta.rosamta-tmp.99/note.txt", b"keep");
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(&fs, vec![]);
    let apply = FakeApply::ok();
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &NoSync, &git, &apply);

    let req = InitializationRequest {
        repo: Some("https://github.com/example/dotfiles.git".into()),
        ..empty_request()
    };
    let mut diags = Diagnostics::new();
    assert!(svc.initialize(&write_lock, &req, &mut diags).is_err());
    assert!(diags.contains(codes::INIT_STAGING_EXISTS));
    assert_eq!(git.call_count(), 0);
    assert_eq!(
        read_text(&fs, ".local/share/.rosamta.rosamta-tmp.99/note.txt"),
        "keep"
    );
}

#[test]
fn init_with_repo_clone_failure_cleans_up_staging_and_created_parents() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let git = FakeGit::failing(
        &fs,
        GitError::Failed {
            status: Some(128),
            stderr: "repository not found".into(),
        },
    );
    let apply = FakeApply::ok();
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &NoSync, &git, &apply);

    let req = InitializationRequest {
        repo: Some("https://github.com/example/missing.git".into()),
        source: Some(PathBuf::from("/home/u/deep/nested/dotfiles")),
        tags: vec![tag("work")],
        ..empty_request()
    };
    let mut diags = Diagnostics::new();
    assert!(svc.initialize(&write_lock, &req, &mut diags).is_err());
    assert!(diags.contains(codes::INIT_CLONE_FAILED));
    let msg = &diags.iter().next().unwrap().message;
    assert!(
        msg.contains("https://github.com/example/missing.git"),
        "{msg}"
    );
    assert!(msg.contains("128"), "{msg}");
    assert!(msg.contains("repository not found"), "{msg}");
    // Nothing left behind: staging dir, created parent dirs, and local.toml are absent.
    assert_eq!(fs.kind("deep/nested/.dotfiles.rosamta-tmp.1"), None);
    assert_eq!(fs.kind("deep/nested"), None);
    assert_eq!(fs.kind("deep"), None);
    assert_eq!(fs.kind(DEFAULT_LOCAL), None);
}

#[test]
fn init_with_repo_git_missing_reports_init_git_missing_and_cleans_up() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let git = FakeGit::failing(&fs, GitError::NotFound);
    let apply = FakeApply::ok();
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &NoSync, &git, &apply);

    let req = InitializationRequest {
        repo: Some("https://github.com/example/dotfiles.git".into()),
        ..empty_request()
    };
    let mut diags = Diagnostics::new();
    assert!(svc.initialize(&write_lock, &req, &mut diags).is_err());
    assert!(diags.contains(codes::INIT_GIT_MISSING));
    assert_eq!(fs.kind(".local/share/.rosamta.rosamta-tmp.1"), None);
    assert_eq!(fs.kind(".local/share"), None);
}

#[test]
fn init_with_repo_recheck_failure_reports_init_stale_and_leaves_staging() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(&fs, vec![("manifest.toml", b"cloned")]);
    let apply = FakeApply::ok();
    let sync = SyncScript::new();
    sync.on(
        SyncPoint::BeforeRecheck,
        OpKind::SourceClone,
        Some(".local/share/.rosamta.rosamta-tmp.1"),
        || {
            // Simulate another program moving the staging dir aside and
            // replacing it with a different directory.
            fs.rename(
                ".local/share/.rosamta.rosamta-tmp.1",
                ".local/share/moved-out",
            );
            fs.mkdir(".local/share/.rosamta.rosamta-tmp.1");
        },
    );
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &sync, &git, &apply);

    let req = InitializationRequest {
        repo: Some("https://github.com/example/dotfiles.git".into()),
        ..empty_request()
    };
    let mut diags = Diagnostics::new();
    assert!(svc.initialize(&write_lock, &req, &mut diags).is_err());
    assert!(diags.contains(codes::INIT_STALE));
    // Must NOT delete the replaced staging directory or moved directory.
    assert_eq!(
        fs.kind(".local/share/.rosamta.rosamta-tmp.1"),
        Some(EntryKind::Directory)
    );
    assert_eq!(
        read_text(&fs, ".local/share/moved-out/manifest.toml"),
        "cloned"
    );
    assert_eq!(fs.kind(DEFAULT_SOURCE), None);
}

#[test]
fn init_with_repo_move_in_occupied_reports_init_stale_and_cleans_staging() {
    let fs = MemFs::new();
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(&fs, vec![("manifest.toml", b"cloned")]);
    let apply = FakeApply::ok();
    let sync = SyncScript::new();
    sync.on(
        SyncPoint::BeforeOperation,
        OpKind::SourceMoveIn,
        Some(DEFAULT_SOURCE),
        || {
            fs.mkdir(DEFAULT_SOURCE);
            fs.write_file(".local/share/rosamta/existing.txt", b"keep");
        },
    );
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &sync, &git, &apply);

    let req = InitializationRequest {
        repo: Some("https://github.com/example/dotfiles.git".into()),
        ..empty_request()
    };
    let mut diags = Diagnostics::new();
    assert!(svc.initialize(&write_lock, &req, &mut diags).is_err());
    assert!(diags.contains(codes::INIT_STALE));
    // Staging directory was cleaned up; existing occupant was not touched.
    assert_eq!(fs.kind(".local/share/.rosamta.rosamta-tmp.1"), None);
    assert_eq!(read_text(&fs, ".local/share/rosamta/existing.txt"), "keep");
}

#[test]
fn init_with_repo_withdraws_cleanly_on_local_concurrent_edit() {
    let fs = MemFs::new();
    fs.write_file(DEFAULT_LOCAL, b"tags = [\"base\"]\n");
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(&fs, vec![("manifest.toml", b"# cloned\n")]);
    let apply = FakeApply::ok();
    let sync = SyncScript::new();
    sync.on(
        SyncPoint::BeforeOperation,
        OpKind::LocalWrite,
        Some(DEFAULT_LOCAL),
        || {
            fs.write_file(DEFAULT_LOCAL, b"tags = [\"changed-externally\"]\n");
        },
    );
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &sync, &git, &apply);

    let req = InitializationRequest {
        repo: Some("https://github.com/example/dotfiles.git".into()),
        source: Some(PathBuf::from("/home/u/fresh/dots")),
        tags: vec![tag("work")],
        ..empty_request()
    };
    let mut diags = Diagnostics::new();
    assert!(svc.initialize(&write_lock, &req, &mut diags).is_err());
    assert!(diags.contains(codes::INIT_CONCURRENT_EDIT));
    assert!(!diags.contains(codes::INIT_ROLLBACK_KEPT));
    // Cloned source and newly created parent are completely withdrawn.
    assert_eq!(fs.kind("fresh/dots"), None);
    assert_eq!(fs.kind("fresh/.dots.rosamta-tmp.1"), None);
    assert_eq!(fs.kind("fresh"), None);
    assert_eq!(
        read_text(&fs, DEFAULT_LOCAL),
        "tags = [\"changed-externally\"]\n"
    );
    assert!(sync.was_reached(SyncPoint::BeforeOperation, OpKind::SourceWithdraw));
    assert!(sync.was_reached(SyncPoint::BeforeOperation, OpKind::SourceRemove));
}

#[test]
fn init_with_repo_withdraws_cleanly_on_mixed_line_endings_in_local_toml() {
    let fs = MemFs::new();
    fs.write_file(
        DEFAULT_LOCAL,
        b"tags = [\"a\"]\r\n[values.theme]\ncolor = \"red\"\n",
    );
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(&fs, vec![("manifest.toml", b"# cloned\n")]);
    let apply = FakeApply::ok();
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &NoSync, &git, &apply);

    let req = InitializationRequest {
        repo: Some("https://github.com/example/dotfiles.git".into()),
        tags: vec![tag("work")],
        ..empty_request()
    };
    let mut diags = Diagnostics::new();
    assert!(svc.initialize(&write_lock, &req, &mut diags).is_err());
    assert!(diags.contains(codes::CONFIG_MIXED_LINE_ENDINGS));
    assert!(!diags.contains(codes::INIT_ROLLBACK_KEPT));
    assert_eq!(fs.kind(DEFAULT_SOURCE), None);
    assert_eq!(fs.kind(".local/share/.rosamta.rosamta-tmp.1"), None);
}

#[test]
fn init_with_repo_withdrawal_keeps_modified_source_and_reports_rollback_kept() {
    let fs = MemFs::new();
    fs.write_file(DEFAULT_LOCAL, b"tags = [\"base\"]\n");
    let host = linux_host(&[]);
    let git = FakeGit::ok_with(&fs, vec![("manifest.toml", b"# cloned\n")]);
    let apply = FakeApply::ok();
    let sync = SyncScript::new();
    sync.on(
        SyncPoint::BeforeOperation,
        OpKind::LocalWrite,
        Some(DEFAULT_LOCAL),
        || {
            // Trigger step 4 failure AND add a file into the moved-in source dir.
            fs.write_file(DEFAULT_LOCAL, b"tags = [\"concurrent\"]\n");
            fs.write_file(".local/share/rosamta/user-added.txt", b"precious");
        },
    );
    let write_lock = lock(&fs);
    let svc = InitializationService::new(&fs, &host, &sync, &git, &apply);

    let req = InitializationRequest {
        repo: Some("https://github.com/example/dotfiles.git".into()),
        tags: vec![tag("work")],
        ..empty_request()
    };
    let mut diags = Diagnostics::new();
    assert!(svc.initialize(&write_lock, &req, &mut diags).is_err());
    assert!(diags.contains(codes::INIT_CONCURRENT_EDIT));
    assert!(diags.contains(codes::INIT_ROLLBACK_KEPT));
    let rollback_diag = diags
        .iter()
        .find(|d| d.code == codes::INIT_ROLLBACK_KEPT)
        .unwrap();
    assert!(
        rollback_diag.message.contains("user-added.txt"),
        "{}",
        rollback_diag.message
    );
    // Source directory was moved back intact with the user's file preserved.
    assert_eq!(read_text(&fs, DEFAULT_MANIFEST), "# cloned\n");
    assert_eq!(
        read_text(&fs, ".local/share/rosamta/user-added.txt"),
        "precious"
    );
    assert_eq!(fs.kind(".local/share/.rosamta.rosamta-tmp.1"), None);
}

#[test]
fn init_rejects_home_overlapping_and_linked_layout_directories() {
    let apply = FakeApply::ok();
    let host = linux_host(&[]);

    // 1. Source equals home.
    let fs = MemFs::new();
    let git = FakeGit::ok_with(&fs, vec![]);
    let svc = InitializationService::new(&fs, &host, &NoSync, &git, &apply);
    let mut diags = Diagnostics::new();
    let req = InitializationRequest {
        source: Some(PathBuf::from("/home/u")),
        ..empty_request()
    };
    assert!(svc.initialize(&lock(&fs), &req, &mut diags).is_err());
    assert!(diags.contains(codes::INIT_LAYOUT));

    // 2. Source inside config dir.
    let mut diags = Diagnostics::new();
    let req = InitializationRequest {
        source: Some(PathBuf::from("/home/u/.config/rosamta/src")),
        ..empty_request()
    };
    assert!(svc.initialize(&lock(&fs), &req, &mut diags).is_err());
    assert!(diags.contains(codes::INIT_LAYOUT));

    // 3. Symlink in source directory's path.
    let fs_link = MemFs::new();
    fs_link.symlink(".local/share", "/tmp/elsewhere");
    let git_link = FakeGit::ok_with(&fs_link, vec![]);
    let svc_link = InitializationService::new(&fs_link, &host, &NoSync, &git_link, &apply);
    let mut diags = Diagnostics::new();
    assert!(
        svc_link
            .initialize(&lock(&fs_link), &empty_request(), &mut diags)
            .is_err()
    );
    assert!(diags.contains(codes::INIT_LAYOUT));

    // 4. Source directory itself is a symlink.
    let fs_self_link = MemFs::new();
    fs_self_link.mkdir(".local/share");
    fs_self_link.symlink(DEFAULT_SOURCE, "/tmp/elsewhere");
    let git_self = FakeGit::ok_with(&fs_self_link, vec![]);
    let svc_self = InitializationService::new(&fs_self_link, &host, &NoSync, &git_self, &apply);
    let mut diags = Diagnostics::new();
    assert!(
        svc_self
            .initialize(&lock(&fs_self_link), &empty_request(), &mut diags)
            .is_err()
    );
    assert!(diags.contains(codes::INIT_LAYOUT));
}
