//! End-to-end integration tests for `ApplyService` (SDS §4.15).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rosamta_core::apply::{ApplyOutcome, ApplyRequest, ApplyService, ApplyUseCase};
use rosamta_core::diag::{Diagnostics, Subject, codes};
use rosamta_core::exec::ItemStatus;
use rosamta_core::host::{HostContext, Platform};
use rosamta_core::layout::Layout;
use rosamta_core::plan::{Action, Choices, Disposition, DriftChoice, RetainReason, Selector};
use rosamta_core::ports::{EntryKind, NoSync, OpKind, SyncPoint, WriteLock};
use rosamta_testkit::{MemFs, RecordingFs, SyncScript};

const SOURCE_DIR: &str = ".local/share/rosamta";
const CONFIG_DIR: &str = ".config/rosamta";
const STATE_DIR: &str = ".local/state/rosamta";
const STATE_FILE: &str = ".local/state/rosamta/state.json";

fn host() -> HostContext {
    HostContext::new(
        Platform::Linux,
        "workstation".into(),
        PathBuf::from("/home/u"),
        std::iter::empty::<(std::ffi::OsString, std::ffi::OsString)>(),
    )
}

fn started() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_794_276_184)
}

fn default_req() -> ApplyRequest {
    ApplyRequest {
        choices: Choices::default(),
        diff: false,
        started_at: started(),
    }
}

fn acquire_lock(fs: &MemFs) -> WriteLock {
    let mut diags = Diagnostics::new();
    let state_dir = Layout::state_dir(&host(), &mut diags).unwrap();
    WriteLock::acquire(fs, &state_dir, &mut diags).unwrap()
}

/// Seeds a minimal source directory with a user template and a verbatim copy.
fn seed_basic_source(fs: &MemFs) {
    fs.write_file(
        &format!("{SOURCE_DIR}/manifest.toml"),
        br#"
[outputs.app]
template = "templates/app.conf.j2"
target.linux = "~/.config/app/config.conf"

[outputs.raw]
copy = "files/raw.txt"
target.linux = "~/.config/app/raw.txt"
"#,
    );
    fs.write_file(
        &format!("{SOURCE_DIR}/profile.toml"),
        br##"
[[rules]]
id = "base"
enable = ["app", "raw"]

[rules.values.theme]
background = "#112233"
"##,
    );
    fs.write_file(
        &format!("{SOURCE_DIR}/templates/app.conf.j2"),
        b"bg={{ theme.background }}\n",
    );
    fs.write_file(&format!("{SOURCE_DIR}/files/raw.txt"), b"hello verbatim\n");
}

#[test]
fn first_apply_creates_files_and_state_and_second_apply_is_unchanged() {
    let fs = MemFs::new();
    seed_basic_source(&fs);
    let host = host();
    let service = ApplyService::new(&fs, &host, &NoSync);

    // First apply creates both targets and state.json.
    let lock = acquire_lock(&fs);
    let mut diags = Diagnostics::new();
    let report = service.apply(&lock, &default_req(), &mut diags).unwrap();
    assert!(!diags.has_errors(), "{diags:?}");
    assert_eq!(report.outcome(), ApplyOutcome::Completed);
    assert_eq!(report.items.len(), 2);
    assert!(report.items.iter().all(|i| i.action == Action::Create));
    assert!(report.items.iter().all(|i| i.status == ItemStatus::Done));
    assert_eq!(
        fs.read(".config/app/config.conf").as_deref(),
        Some(b"bg=#112233\n".as_slice())
    );
    assert_eq!(
        fs.read(".config/app/raw.txt").as_deref(),
        Some(b"hello verbatim\n".as_slice())
    );
    assert!(fs.read(STATE_FILE).is_some());

    // Second apply sees everything as Unchanged.
    let mut diags2 = Diagnostics::new();
    let report2 = service.apply(&lock, &default_req(), &mut diags2).unwrap();
    assert!(!diags2.has_errors(), "{diags2:?}");
    assert_eq!(report2.outcome(), ApplyOutcome::Completed);
    assert_eq!(report2.items.len(), 2);
    assert!(report2.items.iter().all(|i| i.action == Action::Unchanged));
    assert!(report2.items.iter().all(|i| i.status == ItemStatus::Done));
}

/// Writes a source directory whose only output copies `content` to `target`,
/// replacing the manifest and profile already there.
fn seed_single_copy(fs: &MemFs, output: &str, target: &str, content: &[u8]) {
    fs.write_file(
        &format!("{SOURCE_DIR}/manifest.toml"),
        format!("[outputs.{output}]\ncopy = \"files/{output}.txt\"\ntarget.linux = \"{target}\"\n")
            .as_bytes(),
    );
    fs.write_file(
        &format!("{SOURCE_DIR}/profile.toml"),
        format!("[[rules]]\nid = \"base\"\nenable = [\"{output}\"]\n").as_bytes(),
    );
    fs.write_file(&format!("{SOURCE_DIR}/files/{output}.txt"), content);
}

/// A file output is replaced by an output below the same path: the old file is
/// deleted, then its path becomes a directory (§4.12). `remove_by_hand` removes
/// the old file before the second apply.
fn file_replaced_by_directory_child(remove_by_hand: bool) {
    let fs = MemFs::new();
    seed_single_copy(&fs, "foo", "~/.config/foo", b"old\n");
    let host = host();
    let service = ApplyService::new(&fs, &host, &NoSync);
    let lock = acquire_lock(&fs);
    let mut diags = Diagnostics::new();
    let report = service.apply(&lock, &default_req(), &mut diags).unwrap();
    assert_eq!(report.outcome(), ApplyOutcome::Completed, "{diags:?}");
    assert_eq!(fs.read(".config/foo").as_deref(), Some(b"old\n".as_slice()));

    if remove_by_hand {
        fs.remove(".config/foo");
    }
    seed_single_copy(&fs, "foobar", "~/.config/foo/bar.conf", b"new\n");

    let mut diags = Diagnostics::new();
    let report = service.apply(&lock, &default_req(), &mut diags).unwrap();
    assert!(!diags.has_errors(), "{diags:?}");
    assert_eq!(report.outcome(), ApplyOutcome::Completed);
    assert!(report.items.iter().all(|i| i.status == ItemStatus::Done));
    assert_eq!(fs.kind(".config/foo"), Some(EntryKind::Directory));
    assert_eq!(
        fs.read(".config/foo/bar.conf").as_deref(),
        Some(b"new\n".as_slice())
    );

    let mut diags = Diagnostics::new();
    let report = service.apply(&lock, &default_req(), &mut diags).unwrap();
    assert_eq!(report.outcome(), ApplyOutcome::Completed);
    assert!(report.items.iter().all(|i| i.action == Action::Unchanged));
}

#[test]
fn file_output_replaced_by_output_inside_same_path_completes() {
    file_replaced_by_directory_child(false);
}

#[test]
fn file_output_removed_by_hand_then_replaced_by_child_output_completes() {
    file_replaced_by_directory_child(true);
}

#[test]
fn preview_matches_apply_without_writing_anything() {
    // 1. Verify preview on RecordingFs makes zero mutating calls and takes no lock.
    let rec = RecordingFs::new();
    rec.seed_file(
        &format!("{SOURCE_DIR}/manifest.toml"),
        br#"
[outputs.app]
template = "templates/app.conf.j2"
target.linux = "~/.config/app/config.conf"
"#,
    );
    rec.seed_file(
        &format!("{SOURCE_DIR}/profile.toml"),
        br##"
[[rules]]
enable = ["app"]

[rules.values.theme]
background = "#abcdef"
"##,
    );
    rec.seed_file(
        &format!("{SOURCE_DIR}/templates/app.conf.j2"),
        b"bg={{ theme.background }}\n",
    );

    let host = host();
    let sync = SyncScript::new();
    let service = ApplyService::new(&rec, &host, &sync);
    let mut diags = Diagnostics::new();
    let req = ApplyRequest {
        diff: true,
        ..default_req()
    };
    let plan = service.preview(&req, &mut diags).unwrap();
    assert!(!diags.has_errors(), "{diags:?}");
    assert_eq!(plan.items().len(), 1);
    assert_eq!(plan.items()[0].action, Action::Create);
    assert!(
        rec.mutating_calls().is_empty(),
        "preview must not call FsMutate: {:?}",
        rec.mutating_calls()
    );
    assert!(!sync.was_reached(SyncPoint::AfterPreflight, OpKind::StateCommit));

    // 2. Verify preview on MemFs produces the same items/actions as apply without writing.
    let fs = MemFs::new();
    seed_basic_source(&fs);
    let service = ApplyService::new(&fs, &host, &NoSync);
    let mut preview_diags = Diagnostics::new();
    let plan = service.preview(&req, &mut preview_diags).unwrap();
    assert!(!preview_diags.has_errors());
    assert!(fs.read(".config/app/config.conf").is_none());
    assert!(fs.read(".config/app/raw.txt").is_none());
    assert!(fs.kind(STATE_DIR).is_none());

    let lock = acquire_lock(&fs);
    let mut apply_diags = Diagnostics::new();
    let report = service
        .apply(&lock, &default_req(), &mut apply_diags)
        .unwrap();
    assert_eq!(report.outcome(), ApplyOutcome::Completed);

    let planned: Vec<_> = plan
        .items()
        .iter()
        .map(|i| (&i.output, &i.target, i.action))
        .collect();
    let applied: Vec<_> = report
        .items
        .iter()
        .map(|i| (&i.output, &i.target, i.action))
        .collect();
    assert_eq!(planned, applied);
}

#[test]
fn bad_field_value_and_target_collision_reported_together_and_nothing_written() {
    let fs = MemFs::new();
    fs.write_file(
        &format!("{SOURCE_DIR}/manifest.toml"),
        br#"
[outputs.one]
copy = "files/one.txt"
target.linux = "~/.config/shared.conf"

[outputs.two]
copy = "files/two.txt"
target.linux = "~/.config/shared.conf"
"#,
    );
    fs.write_file(
        &format!("{SOURCE_DIR}/profile.toml"),
        br#"
[[rules]]
enable = ["one", "two"]

[rules.values.theme]
background = "not-a-color"
"#,
    );
    fs.write_file(&format!("{SOURCE_DIR}/files/one.txt"), b"one\n");
    fs.write_file(&format!("{SOURCE_DIR}/files/two.txt"), b"two\n");

    let host = host();
    let sync = SyncScript::new();
    let service = ApplyService::new(&fs, &host, &sync);
    let lock = acquire_lock(&fs);
    let mut diags = Diagnostics::new();

    let err = service.apply(&lock, &default_req(), &mut diags);
    assert!(err.is_err());
    assert_eq!(
        ApplyOutcome::rejected(&diags),
        ApplyOutcome::PreflightFailed
    );
    assert!(
        diags.contains(codes::PREFLIGHT_INVALID_VALUE),
        "expected PREFLIGHT_INVALID_VALUE in {diags:?}"
    );
    assert!(
        diags.contains(codes::PREFLIGHT_COLLISION),
        "expected PREFLIGHT_COLLISION in {diags:?}"
    );
    assert!(!sync.was_reached(SyncPoint::AfterPreflight, OpKind::StateCommit));
    assert!(fs.read(".config/shared.conf").is_none());
    assert!(fs.read(STATE_FILE).is_none());
}

#[test]
fn strict_mode_blocks_drift_conflict_and_preview_still_returns_plan() {
    let fs = MemFs::new();
    seed_basic_source(&fs);
    let host = host();
    let lock = acquire_lock(&fs);

    // First apply succeeds.
    {
        let service = ApplyService::new(&fs, &host, &NoSync);
        let mut diags = Diagnostics::new();
        let report = service.apply(&lock, &default_req(), &mut diags).unwrap();
        assert_eq!(report.outcome(), ApplyOutcome::Completed);
    }

    // Externally edit the managed file (drift) and change the desired value so it conflicts.
    fs.write_file(".config/app/config.conf", b"user-edited\n");
    fs.write_file(
        &format!("{SOURCE_DIR}/profile.toml"),
        br##"
[[rules]]
id = "base"
enable = ["app", "raw"]

[rules.values.theme]
background = "#445566"
"##,
    );

    let strict_req = ApplyRequest {
        choices: Choices {
            strict: true,
            ..Choices::default()
        },
        diff: true,
        started_at: started(),
    };

    // Preview still succeeds and marks strict_blocked().
    {
        let service = ApplyService::new(&fs, &host, &NoSync);
        let mut diags = Diagnostics::new();
        let plan = service.preview(&strict_req, &mut diags).unwrap();
        assert!(!diags.has_errors(), "{diags:?}");
        assert!(plan.strict_blocked());
        let conflict = plan.drift_conflicts().next().unwrap();
        assert_eq!(conflict.output.as_str(), "app");
        assert_eq!(
            conflict.disposition,
            Disposition::Retain(RetainReason::DriftConflict)
        );
        assert_eq!(
            conflict.current.as_deref(),
            Some(b"user-edited\n".as_slice())
        );
    }

    // Apply in strict mode is blocked with apply.strict-conflict and writes nothing.
    {
        let sync = SyncScript::new();
        let service = ApplyService::new(&fs, &host, &sync);
        let mut diags = Diagnostics::new();
        let res = service.apply(&lock, &strict_req, &mut diags);
        assert!(res.is_err());
        assert_eq!(ApplyOutcome::rejected(&diags), ApplyOutcome::StrictBlocked);
        assert!(diags.contains(codes::APPLY_STRICT_CONFLICT));
        let conflict_diag = diags
            .iter()
            .find(|d| d.code == codes::APPLY_STRICT_CONFLICT)
            .unwrap();
        assert!(
            conflict_diag
                .subjects
                .iter()
                .any(|s| matches!(s, Subject::Output(o) if o.as_str() == "app"))
        );
        assert!(
            conflict_diag
                .subjects
                .iter()
                .any(|s| matches!(s, Subject::Path(p) if p.as_str() == ".config/app/config.conf"))
        );
        assert!(!sync.was_reached(SyncPoint::AfterPreflight, OpKind::StateCommit));
        assert_eq!(
            fs.read(".config/app/config.conf").as_deref(),
            Some(b"user-edited\n".as_slice())
        );
    }
}

#[test]
fn drifted_file_with_overwrite_choice_is_replaced() {
    let fs = MemFs::new();
    seed_basic_source(&fs);
    let host = host();
    let lock = acquire_lock(&fs);
    let service = ApplyService::new(&fs, &host, &NoSync);

    let mut diags = Diagnostics::new();
    let report = service.apply(&lock, &default_req(), &mut diags).unwrap();
    assert_eq!(report.outcome(), ApplyOutcome::Completed);

    // Drift + new desired value.
    fs.write_file(".config/app/config.conf", b"user-edited\n");
    fs.write_file(
        &format!("{SOURCE_DIR}/profile.toml"),
        br##"
[[rules]]
id = "base"
enable = ["app", "raw"]

[rules.values.theme]
background = "#778899"
"##,
    );

    let overwrite_req = ApplyRequest {
        choices: Choices {
            strict: false,
            drift: vec![(Selector::All, DriftChoice::Overwrite)],
            delete_modified: vec![],
        },
        diff: false,
        started_at: started(),
    };
    let mut diags2 = Diagnostics::new();
    let report2 = service.apply(&lock, &overwrite_req, &mut diags2).unwrap();
    assert!(!diags2.has_errors(), "{diags2:?}");
    assert_eq!(report2.outcome(), ApplyOutcome::Completed);
    assert_eq!(
        fs.read(".config/app/config.conf").as_deref(),
        Some(b"bg=#778899\n".as_slice())
    );
}

#[test]
fn mid_batch_failure_rolls_back_and_leaves_home_unchanged() {
    let fs = MemFs::new();
    seed_basic_source(&fs);
    // Pre-create `.config/app` so rollback only needs to revert `config.conf`,
    // not remove the directory containing the external file at `raw.txt`.
    fs.mkdir(".config/app");
    let host = host();
    let lock = acquire_lock(&fs);

    // `app` (.config/app/config.conf) sorts before `raw` (.config/app/raw.txt).
    // Right before creating `raw`, place an external file there so the create fails mid-batch.
    let sync = SyncScript::new();
    sync.on(
        SyncPoint::BeforeOperation,
        OpKind::Create,
        Some(".config/app/raw.txt"),
        || {
            fs.write_file(".config/app/raw.txt", b"external intruder\n");
        },
    );

    let service = ApplyService::new(&fs, &host, &sync);
    let mut diags = Diagnostics::new();
    let report = service.apply(&lock, &default_req(), &mut diags).unwrap();

    assert_eq!(report.outcome(), ApplyOutcome::RolledBack);
    assert!(report.failure.is_some());
    assert!(report.recovery.is_some());
    assert_eq!(report.items[0].output.as_str(), "app");
    assert_eq!(report.items[0].status, ItemStatus::Reverted);
    assert_eq!(report.items[1].output.as_str(), "raw");
    assert_eq!(report.items[1].status, ItemStatus::Failed);

    // First target was rolled back; external file at second target is preserved; no state written.
    assert!(fs.read(".config/app/config.conf").is_none());
    assert_eq!(
        fs.read(".config/app/raw.txt").as_deref(),
        Some(b"external intruder\n".as_slice())
    );
    assert!(fs.read(STATE_FILE).is_none());
}

#[test]
fn after_preflight_sync_point_detects_concurrent_modification() {
    let fs = MemFs::new();
    seed_basic_source(&fs);
    let host = host();
    let lock = acquire_lock(&fs);

    // Initial apply.
    {
        let service = ApplyService::new(&fs, &host, &NoSync);
        let mut diags = Diagnostics::new();
        let report = service.apply(&lock, &default_req(), &mut diags).unwrap();
        assert_eq!(report.outcome(), ApplyOutcome::Completed);
    }

    // Update desired value so `app` will be updated.
    fs.write_file(
        &format!("{SOURCE_DIR}/profile.toml"),
        br##"
[[rules]]
id = "base"
enable = ["app", "raw"]

[rules.values.theme]
background = "#00ff00"
"##,
    );

    // Mutate `.config/app/config.conf` right at AfterPreflight (SDS §8.5 A19).
    let sync = SyncScript::new();
    sync.on(SyncPoint::AfterPreflight, OpKind::StateCommit, None, || {
        fs.write_file(".config/app/config.conf", b"race-edit\n");
    });

    let service = ApplyService::new(&fs, &host, &sync);
    let mut diags = Diagnostics::new();
    let report = service.apply(&lock, &default_req(), &mut diags).unwrap();
    assert!(sync.was_reached(SyncPoint::AfterPreflight, OpKind::StateCommit));
    assert_eq!(report.outcome(), ApplyOutcome::RolledBack);
    assert_eq!(
        fs.read(".config/app/config.conf").as_deref(),
        Some(b"race-edit\n".as_slice())
    );
}

#[test]
fn apply_with_layout_keeps_given_layout_and_uses_local_tags_and_values() {
    let fs = MemFs::new();
    // local.toml as initialization leaves it: a tag, a layer-4 value, and a
    // `source` that must not replace the layout passed in.
    fs.write_file(
        &format!("{CONFIG_DIR}/local.toml"),
        br##"
source = "~/other-source"
tags = ["work"]

[values.theme]
background = "#ff0000"
"##,
    );

    let custom_source = "custom-dots";
    fs.write_file(
        &format!("{custom_source}/manifest.toml"),
        br#"
[outputs.app]
template = "templates/app.conf.j2"
target.linux = "~/.config/app/config.conf"

[outputs.work-only]
copy = "files/work.txt"
target.linux = "~/.config/app/work.txt"
"#,
    );
    fs.write_file(
        &format!("{custom_source}/profile.toml"),
        br##"
[[rules]]
enable = ["app"]

[rules.values.theme]
background = "#123456"

[[rules]]
tags = ["work"]
enable = ["work-only"]
"##,
    );
    fs.write_file(
        &format!("{custom_source}/templates/app.conf.j2"),
        b"bg={{ theme.background }}\n",
    );
    fs.write_file(&format!("{custom_source}/files/work.txt"), b"work\n");

    let host = host();
    let mut diags = Diagnostics::new();
    let layout = Layout::with_source(
        &host,
        rosamta_core::path::HomePath::parse(custom_source).unwrap(),
        &mut diags,
    )
    .unwrap();
    let lock = WriteLock::acquire(&fs, layout.state(), &mut diags).unwrap();
    let service = ApplyService::new(&fs, &host, &NoSync);

    let report = service
        .apply_with_layout(&lock, &layout, &default_req(), &mut diags)
        .unwrap();
    assert!(!diags.has_errors(), "{diags:?}");
    assert_eq!(report.outcome(), ApplyOutcome::Completed);
    // Layer 4 from local.toml beats the profile value.
    assert_eq!(
        fs.read(".config/app/config.conf").as_deref(),
        Some(b"bg=#ff0000\n".as_slice())
    );
    // The tag from local.toml enables the work-only output.
    assert_eq!(
        fs.read(".config/app/work.txt").as_deref(),
        Some(b"work\n".as_slice())
    );
}

#[test]
fn template_error_continues_loading_and_reports_with_step_6_errors() {
    let fs = MemFs::new();
    fs.write_file(
        &format!("{SOURCE_DIR}/manifest.toml"),
        br#"
[outputs.a_bad_tpl]
template = "templates/bad.j2"
target.linux = "~/.config/a.conf"

[outputs.b_ok_tpl]
template = "templates/ok.j2"
target.linux = "~/.config/b.conf"
"#,
    );
    fs.write_file(
        &format!("{SOURCE_DIR}/profile.toml"),
        br#"
[[rules]]
enable = ["a_bad_tpl", "b_ok_tpl"]

[rules.values.theme]
background = "not-a-color"
"#,
    );
    fs.write_file(&format!("{SOURCE_DIR}/templates/bad.j2"), b"{{ unclosed");
    fs.write_file(
        &format!("{SOURCE_DIR}/templates/ok.j2"),
        b"bg={{ theme.background }}\n",
    );

    let host = host();
    let service = ApplyService::new(&fs, &host, &NoSync);
    let mut diags = Diagnostics::new();
    let res = service.preview(&default_req(), &mut diags);
    assert!(res.is_err());
    assert!(
        diags.contains(codes::TEMPLATE_SYNTAX),
        "expected TEMPLATE_SYNTAX in {diags:?}"
    );
    assert!(
        diags.contains(codes::PREFLIGHT_INVALID_VALUE),
        "expected PREFLIGHT_INVALID_VALUE in {diags:?}"
    );
}

#[test]
fn incomplete_config_still_runs_step_6_checks() {
    let fs = MemFs::new();
    // Broken module file makes config.is_complete() == false, while manifest and profile
    // still have a bad field value and a target collision.
    fs.write_file(
        &format!("{SOURCE_DIR}/modules/broken.toml"),
        b"this is = [not valid toml",
    );
    fs.write_file(
        &format!("{SOURCE_DIR}/manifest.toml"),
        br#"
[outputs.one]
copy = "files/one.txt"
target.linux = "~/.config/shared.conf"

[outputs.two]
copy = "files/two.txt"
target.linux = "~/.config/shared.conf"
"#,
    );
    fs.write_file(
        &format!("{SOURCE_DIR}/profile.toml"),
        br#"
[[rules]]
enable = ["one", "two"]

[rules.values.theme]
background = "not-a-color"
"#,
    );
    fs.write_file(&format!("{SOURCE_DIR}/files/one.txt"), b"one\n");
    fs.write_file(&format!("{SOURCE_DIR}/files/two.txt"), b"two\n");

    let host = host();
    let service = ApplyService::new(&fs, &host, &NoSync);
    let mut diags = Diagnostics::new();
    let res = service.preview(&default_req(), &mut diags);
    assert!(res.is_err());
    assert!(
        diags.contains(codes::CONFIG_SYNTAX),
        "expected CONFIG_SYNTAX in {diags:?}"
    );
    assert!(
        diags.contains(codes::PREFLIGHT_INVALID_VALUE),
        "expected PREFLIGHT_INVALID_VALUE in {diags:?}"
    );
    assert!(
        diags.contains(codes::PREFLIGHT_COLLISION),
        "expected PREFLIGHT_COLLISION in {diags:?}"
    );
}
