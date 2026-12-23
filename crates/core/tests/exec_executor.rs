//! Integration tests for `Executor` (SDS §4.14, §6.5, §6.6, §8.2).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rosamta_core::diag::Diagnostics;
use rosamta_core::exec::{
    ApplyOutcome, ApplyReport, ApprovedPlan, ExecErrorKind, Executor, ItemStatus,
};
use rosamta_core::layout::Layout;
use rosamta_core::name::{OutputName, Permissions};
use rosamta_core::path::HomePath;
use rosamta_core::plan::{
    Action, ApplyPlan, Choice, DesiredContent, Disposition, PlanItem, RecordChange, RetainReason,
};
use rosamta_core::ports::{
    Content, EntryKind, FileId, FsError, FsErrorKind, FsObserve, NoSync, Observation, OpKind,
    Sha256, StaleWhat, SyncPoint, WriteLock,
};
use rosamta_core::recovery::{RecoveryFailureKind, StateRecovery};
use rosamta_core::state::{
    ComparisonMetadata, LoadedState, ManagedOutputRecord, StateFile, StateLoadResult, StateStore,
};
use rosamta_testkit::{MemFs, RecordingFs, SyncScript};

const BATCH: &str = "20261110T020304Z";
const TXN: &str = ".local/state/rosamta/txn";
const BACKUPS: &str = ".local/state/rosamta/backups";
const STATE: &str = ".local/state/rosamta/state.json";

fn p(text: &str) -> HomePath {
    HomePath::parse(text).unwrap()
}

fn name(text: &str) -> OutputName {
    text.parse().unwrap()
}

fn perm(bits: u16) -> Permissions {
    Permissions::new(bits).unwrap()
}

fn started() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_794_276_184)
}

fn layout() -> Layout {
    Layout::new(
        p(".local/share/rosamta"),
        p(".config/rosamta"),
        p(".local/state/rosamta"),
    )
    .unwrap()
}

fn lock(fs: &MemFs, layout: &Layout) -> WriteLock {
    WriteLock::acquire(fs, layout.state(), &mut Diagnostics::new()).unwrap()
}

fn obs(fs: &MemFs, at: &str) -> Observation {
    fs.inspect(&p(at), Content::Discard).unwrap().observation
}

fn load_state(fs: &MemFs, layout: &Layout) -> LoadedState {
    match StateStore::new(fs, layout, &NoSync).load() {
        StateLoadResult::Loaded(state) => state,
        other => panic!("expected loaded state, got {other:?}"),
    }
}

fn meta(bytes: &[u8], mode: Option<u16>) -> ComparisonMetadata {
    ComparisonMetadata {
        sha256: Sha256::digest(bytes),
        mode: mode.map(perm),
    }
}

fn record_for(
    fs: &MemFs,
    out: &str,
    target: &str,
    observed: ComparisonMetadata,
    desired: ComparisonMetadata,
    forget_pending: bool,
) -> ManagedOutputRecord {
    let o = obs(fs, target);
    let parent = o
        .parents
        .last()
        .map_or_else(|| fs.home_id(), FileId::persistent);
    ManagedOutputRecord {
        output: name(out),
        target: p(target),
        parent,
        observed,
        desired,
        forget_pending,
    }
}

fn seed_state(fs: &MemFs, layout: &Layout, records: impl IntoIterator<Item = ManagedOutputRecord>) {
    let file = StateFile::from_records(records);
    fs.write_file_mode(layout.state_file().as_str(), &file.to_bytes(), 0o600);
}

fn assert_no_txn_leftovers(fs: &MemFs) {
    if fs.kind(TXN).is_some() {
        let entries = fs.list_dir(&p(TXN)).unwrap();
        assert!(
            entries.is_empty(),
            "expected empty txn/ dir, found {entries:?}"
        );
    }
}

fn assert_no_temps_in(fs: &MemFs, dir: &str) {
    if fs.kind(dir).is_some() {
        let entries = fs.list_dir(&p(dir)).unwrap();
        for e in entries {
            assert!(
                !e.name.contains(".rosamta-tmp."),
                "leftover temp file in {dir}: {}",
                e.name
            );
        }
    }
}

#[test]
fn create_happy_path_creates_dirs_files_and_state() {
    let fs = MemFs::new();
    let l = layout();
    let lk = lock(&fs, &l);
    let state = load_state(&fs, &l);

    let desired_a = DesiredContent::for_tests(b"alpha\n", Some(perm(0o600)));
    let desired_b = DesiredContent::for_tests(b"beta\n", None);
    let desired_root = DesiredContent::for_tests(b"root\n", Some(perm(0o644)));

    // Two items share missing parent `.config/app`, plus one directly in home.
    let items = vec![
        PlanItem::builder(name("a"), obs(&fs, ".config/app/a.conf"))
            .action(Action::Create)
            .disposition(Disposition::Proceed)
            .desired(desired_a.clone())
            .record(RecordChange::Put {
                observed: *desired_a.metadata(),
                desired: *desired_a.metadata(),
            })
            .build(),
        PlanItem::builder(name("b"), obs(&fs, ".config/app/b.conf"))
            .action(Action::Create)
            .disposition(Disposition::Proceed)
            .desired(desired_b.clone())
            .record(RecordChange::Put {
                observed: *desired_b.metadata(),
                desired: *desired_b.metadata(),
            })
            .build(),
        PlanItem::builder(name("root"), obs(&fs, ".bashrc"))
            .action(Action::Create)
            .disposition(Disposition::Proceed)
            .desired(desired_root.clone())
            .record(RecordChange::Put {
                observed: *desired_root.metadata(),
                desired: *desired_root.metadata(),
            })
            .build(),
    ];

    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(&fs, &l, &NoSync);
    let exec = Executor::new(&fs, &l, &NoSync, &store);
    let mut diags = Diagnostics::new();

    let report = exec.execute(&lk, plan, started(), &mut diags);

    assert_eq!(report.outcome(), ApplyOutcome::Completed);
    assert_eq!(report.outcome().exit_code(), 0);
    assert_eq!(report.batch.as_ref().map(|b| b.as_str()), Some(BATCH));
    assert!(report.failure.is_none());
    assert!(report.recovery.is_none());
    assert!(diags.is_empty());
    assert!(report.items.iter().all(|i| i.status == ItemStatus::Done));

    assert_eq!(
        fs.read(".config/app/a.conf").as_deref(),
        Some(b"alpha\n".as_slice())
    );
    assert_eq!(fs.mode(".config/app/a.conf"), Some(0o600));
    assert_eq!(
        fs.read(".config/app/b.conf").as_deref(),
        Some(b"beta\n".as_slice())
    );
    assert_eq!(fs.mode(".config/app/b.conf"), Some(0o644));
    assert_eq!(fs.read(".bashrc").as_deref(), Some(b"root\n".as_slice()));
    assert_eq!(fs.mode(".bashrc"), Some(0o644));

    let committed = load_state(&fs, &l).file;
    assert_eq!(committed.records().count(), 3);
    let rec_a = committed.get(&p(".config/app/a.conf")).unwrap();
    assert_eq!(
        rec_a.parent,
        fs.file_id(".config/app").unwrap().persistent()
    );
    let rec_root = committed.get(&p(".bashrc")).unwrap();
    assert_eq!(rec_root.parent, fs.home_id());

    assert_no_txn_leftovers(&fs);
    assert_no_temps_in(&fs, ".config/app");
}

#[test]
fn replace_setmode_and_delete_happy_paths() {
    let fs = MemFs::new();
    let l = layout();
    fs.write_file_mode(".config/replace.conf", b"old", 0o640);
    fs.write_file_mode(".config/mode.conf", b"same", 0o644);
    fs.write_file_mode(".config/del.conf", b"bye", 0o644);

    let rec_replace = record_for(
        &fs,
        "rep",
        ".config/replace.conf",
        meta(b"old", None),
        meta(b"old", None),
        false,
    );
    let rec_mode = record_for(
        &fs,
        "mode",
        ".config/mode.conf",
        meta(b"same", Some(0o644)),
        meta(b"same", Some(0o644)),
        false,
    );
    let rec_del = record_for(
        &fs,
        "del",
        ".config/del.conf",
        meta(b"bye", None),
        meta(b"bye", None),
        false,
    );
    let rec_gone = record_for(
        &fs,
        "gone",
        ".config/already_gone.conf",
        meta(b"x", None),
        meta(b"x", None),
        false,
    );
    seed_state(
        &fs,
        &l,
        [
            rec_replace.clone(),
            rec_mode.clone(),
            rec_del.clone(),
            rec_gone.clone(),
        ],
    );

    let lk = lock(&fs, &l);
    let state = load_state(&fs, &l);
    let mode_id_before = fs.file_id(".config/mode.conf").unwrap();

    // Replace keeps existing mode when desired mode is None.
    let desired_rep = DesiredContent::for_tests(b"new", None);
    // SetMode keeps same inode and updates mode only.
    let desired_mode = DesiredContent::for_tests(b"same", Some(perm(0o600)));

    let items = vec![
        PlanItem::builder(name("rep"), obs(&fs, ".config/replace.conf"))
            .action(Action::Update)
            .disposition(Disposition::Resolve(Choice::Overwrite))
            .desired(desired_rep.clone())
            .record_before(rec_replace)
            .record(RecordChange::Put {
                observed: *desired_rep.metadata(),
                desired: *desired_rep.metadata(),
            })
            .build(),
        PlanItem::builder(name("mode"), obs(&fs, ".config/mode.conf"))
            .action(Action::Update)
            .disposition(Disposition::Proceed)
            .desired(desired_mode.clone())
            .record_before(rec_mode)
            .record(RecordChange::Put {
                observed: *desired_mode.metadata(),
                desired: *desired_mode.metadata(),
            })
            .build(),
        PlanItem::builder(name("del"), obs(&fs, ".config/del.conf"))
            .action(Action::Delete)
            .disposition(Disposition::Resolve(Choice::Delete))
            .record_before(rec_del)
            .record(RecordChange::Remove)
            .build(),
        PlanItem::builder(name("gone"), obs(&fs, ".config/already_gone.conf"))
            .action(Action::Delete)
            .disposition(Disposition::Proceed)
            .record_before(rec_gone)
            .record(RecordChange::Remove)
            .build(),
    ];

    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(&fs, &l, &NoSync);
    let exec = Executor::new(&fs, &l, &NoSync, &store);
    let mut diags = Diagnostics::new();

    let report = exec.execute(&lk, plan, started(), &mut diags);

    assert_eq!(report.outcome(), ApplyOutcome::Completed);
    assert!(report.items.iter().all(|i| i.status == ItemStatus::Done));
    assert_eq!(
        fs.read(".config/replace.conf").as_deref(),
        Some(b"new".as_slice())
    );
    assert_eq!(fs.mode(".config/replace.conf"), Some(0o640));
    assert_eq!(
        fs.read(".config/mode.conf").as_deref(),
        Some(b"same".as_slice())
    );
    assert_eq!(fs.mode(".config/mode.conf"), Some(0o600));
    assert_eq!(fs.file_id(".config/mode.conf"), Some(mode_id_before));
    assert_eq!(fs.kind(".config/del.conf"), None);

    let committed = load_state(&fs, &l).file;
    assert_eq!(committed.records().count(), 2);
    assert!(committed.get(&p(".config/replace.conf")).is_some());
    assert!(committed.get(&p(".config/mode.conf")).is_some());
    assert!(committed.get(&p(".config/del.conf")).is_none());
    assert!(committed.get(&p(".config/already_gone.conf")).is_none());
    assert_no_txn_leftovers(&fs);
}

#[test]
fn takeover_happy_paths_for_regular_mode_only_and_symlink() {
    let fs = MemFs::new();
    let l = layout();
    fs.write_file_mode(".config/reg.conf", b"user-reg", 0o644);
    fs.write_file_mode(".config/modeonly.conf", b"same-bytes", 0o644);
    fs.symlink(".config/link.conf", "/somewhere/else");

    let lk = lock(&fs, &l);
    let state = load_state(&fs, &l);

    let d_reg = DesiredContent::for_tests(b"managed-reg", Some(perm(0o600)));
    let d_mode = DesiredContent::for_tests(b"same-bytes", Some(perm(0o600)));
    let d_link = DesiredContent::for_tests(b"managed-link", None);

    let items = vec![
        PlanItem::builder(name("reg"), obs(&fs, ".config/reg.conf"))
            .action(Action::Update)
            .disposition(Disposition::Takeover)
            .desired(d_reg.clone())
            .record(RecordChange::Put {
                observed: *d_reg.metadata(),
                desired: *d_reg.metadata(),
            })
            .build(),
        PlanItem::builder(name("modeonly"), obs(&fs, ".config/modeonly.conf"))
            .action(Action::Update)
            .disposition(Disposition::Takeover)
            .desired(d_mode.clone())
            .record(RecordChange::Put {
                observed: *d_mode.metadata(),
                desired: *d_mode.metadata(),
            })
            .build(),
        PlanItem::builder(name("link"), obs(&fs, ".config/link.conf"))
            .action(Action::Update)
            .disposition(Disposition::Takeover)
            .desired(d_link.clone())
            .record(RecordChange::Put {
                observed: *d_link.metadata(),
                desired: *d_link.metadata(),
            })
            .build(),
    ];

    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(&fs, &l, &NoSync);
    let exec = Executor::new(&fs, &l, &NoSync, &store);
    let mut diags = Diagnostics::new();

    let report = exec.execute(&lk, plan, started(), &mut diags);

    assert_eq!(report.outcome(), ApplyOutcome::Completed);
    assert!(diags.is_empty());

    // Regular takeover: target replaced, backup has original content.
    let reg_backup = p(&format!("{BACKUPS}/{BATCH}/.config/reg.conf"));
    assert_eq!(report.items[0].backup.as_ref(), Some(&reg_backup));
    assert_eq!(
        fs.read(".config/reg.conf").as_deref(),
        Some(b"managed-reg".as_slice())
    );
    assert_eq!(fs.mode(".config/reg.conf"), Some(0o600));
    assert_eq!(
        fs.read(reg_backup.as_str()).as_deref(),
        Some(b"user-reg".as_slice())
    );

    // Mode-only takeover: backup is a separate copy keeping original mode 0644,
    // while target has new mode 0600 (§6.5).
    let mode_backup = p(&format!("{BACKUPS}/{BATCH}/.config/modeonly.conf"));
    assert_eq!(report.items[1].backup.as_ref(), Some(&mode_backup));
    assert_eq!(fs.mode(".config/modeonly.conf"), Some(0o600));
    assert_eq!(fs.mode(mode_backup.as_str()), Some(0o644));
    assert_ne!(
        fs.file_id(".config/modeonly.conf"),
        fs.file_id(mode_backup.as_str())
    );

    // Symlink takeover: target is now regular file, backup is original symlink.
    let link_backup = p(&format!("{BACKUPS}/{BATCH}/.config/link.conf"));
    assert_eq!(report.items[2].backup.as_ref(), Some(&link_backup));
    assert_eq!(fs.kind(".config/link.conf"), Some(EntryKind::Regular));
    assert_eq!(
        fs.read(".config/link.conf").as_deref(),
        Some(b"managed-link".as_slice())
    );
    assert_eq!(fs.kind(link_backup.as_str()), Some(EntryKind::Symlink));
    assert_eq!(
        fs.read_link(link_backup.as_str()).as_deref(),
        Some("/somewhere/else")
    );

    assert_no_txn_leftovers(&fs);
}

#[test]
fn mid_batch_failure_rolls_back_everything_and_cleans_txn() {
    let fs = MemFs::new();
    let l = layout();
    fs.write_file_mode(".config/rep.conf", b"orig-rep", 0o640);
    fs.write_file_mode(".config/del.conf", b"orig-del", 0o600);
    fs.write_file_mode(".config/take.conf", b"orig-take", 0o644);
    fs.symlink(".config/sym.conf", "/orig/target");
    fs.write_file_mode(".config/fail.conf", b"orig-fail", 0o644);

    let rec_rep = record_for(
        &fs,
        "rep",
        ".config/rep.conf",
        meta(b"orig-rep", None),
        meta(b"orig-rep", None),
        false,
    );
    let rec_del = record_for(
        &fs,
        "del",
        ".config/del.conf",
        meta(b"orig-del", None),
        meta(b"orig-del", None),
        false,
    );
    let rec_fail = record_for(
        &fs,
        "fail",
        ".config/fail.conf",
        meta(b"orig-fail", None),
        meta(b"orig-fail", None),
        false,
    );
    seed_state(
        &fs,
        &l,
        [rec_rep.clone(), rec_del.clone(), rec_fail.clone()],
    );
    let state_bytes_before = fs.read(STATE).unwrap();

    let lk = lock(&fs, &l);
    let state = load_state(&fs, &l);

    let d_create = DesiredContent::for_tests(b"created", Some(perm(0o644)));
    let d_rep = DesiredContent::for_tests(b"new-rep", None);
    let d_take = DesiredContent::for_tests(b"new-take", None);
    let d_sym = DesiredContent::for_tests(b"new-sym", None);
    let d_fail = DesiredContent::for_tests(b"new-fail", None);
    let d_after = DesiredContent::for_tests(b"after", None);

    let items = vec![
        PlanItem::builder(name("create"), obs(&fs, ".config/newdir/a.conf"))
            .action(Action::Create)
            .disposition(Disposition::Proceed)
            .desired(d_create.clone())
            .record(RecordChange::Put {
                observed: *d_create.metadata(),
                desired: *d_create.metadata(),
            })
            .build(),
        PlanItem::builder(name("rep"), obs(&fs, ".config/rep.conf"))
            .action(Action::Update)
            .disposition(Disposition::Proceed)
            .desired(d_rep.clone())
            .record_before(rec_rep)
            .record(RecordChange::Put {
                observed: *d_rep.metadata(),
                desired: *d_rep.metadata(),
            })
            .build(),
        PlanItem::builder(name("del"), obs(&fs, ".config/del.conf"))
            .action(Action::Delete)
            .disposition(Disposition::Proceed)
            .record_before(rec_del)
            .record(RecordChange::Remove)
            .build(),
        PlanItem::builder(name("take"), obs(&fs, ".config/take.conf"))
            .action(Action::Update)
            .disposition(Disposition::Takeover)
            .desired(d_take.clone())
            .record(RecordChange::Put {
                observed: *d_take.metadata(),
                desired: *d_take.metadata(),
            })
            .build(),
        PlanItem::builder(name("sym"), obs(&fs, ".config/sym.conf"))
            .action(Action::Update)
            .disposition(Disposition::Takeover)
            .desired(d_sym.clone())
            .record(RecordChange::Put {
                observed: *d_sym.metadata(),
                desired: *d_sym.metadata(),
            })
            .build(),
        PlanItem::builder(name("fail"), obs(&fs, ".config/fail.conf"))
            .action(Action::Update)
            .disposition(Disposition::Proceed)
            .desired(d_fail.clone())
            .record_before(rec_fail)
            .record(RecordChange::Put {
                observed: *d_fail.metadata(),
                desired: *d_fail.metadata(),
            })
            .build(),
        PlanItem::builder(name("after"), obs(&fs, ".config/after.conf"))
            .action(Action::Create)
            .disposition(Disposition::Proceed)
            .desired(d_after.clone())
            .record(RecordChange::Put {
                observed: *d_after.metadata(),
                desired: *d_after.metadata(),
            })
            .build(),
    ];

    // External modification to fail.conf before its capture triggers Stale mid-batch.
    let script = SyncScript::new();
    script.on(
        SyncPoint::BeforeCapture,
        OpKind::Capture,
        Some(".config/fail.conf"),
        || {
            fs.write_file(".config/fail.conf", b"external-change");
        },
    );

    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(&fs, &l, &script);
    let exec = Executor::new(&fs, &l, &script, &store);
    let mut diags = Diagnostics::new();

    let report = exec.execute(&lk, plan, started(), &mut diags);

    assert_eq!(report.outcome(), ApplyOutcome::RolledBack);
    assert_eq!(report.outcome().exit_code(), 1);
    let failure = report.failure.as_ref().unwrap();
    assert_eq!(failure.item, Some(5));
    assert_eq!(failure.at, p(".config/fail.conf"));
    assert!(matches!(failure.kind, ExecErrorKind::Stale(_)));

    let rec = report.recovery.as_ref().unwrap();
    assert!(rec.failures.is_empty());
    assert_eq!(rec.state, StateRecovery::Untouched);

    for (i, item) in report.items.iter().enumerate().take(5) {
        assert_eq!(item.status, ItemStatus::Reverted, "item {i}");
        assert!(item.backup.is_none());
    }
    assert_eq!(report.items[5].status, ItemStatus::Failed);
    assert_eq!(report.items[6].status, ItemStatus::NotRun);

    // Home is identical to before (except the external change to fail.conf).
    assert_eq!(fs.kind(".config/newdir"), None);
    assert_eq!(
        fs.read(".config/rep.conf").as_deref(),
        Some(b"orig-rep".as_slice())
    );
    assert_eq!(fs.mode(".config/rep.conf"), Some(0o640));
    assert_eq!(
        fs.read(".config/del.conf").as_deref(),
        Some(b"orig-del".as_slice())
    );
    assert_eq!(fs.mode(".config/del.conf"), Some(0o600));
    assert_eq!(
        fs.read(".config/take.conf").as_deref(),
        Some(b"orig-take".as_slice())
    );
    assert_eq!(fs.kind(".config/sym.conf"), Some(EntryKind::Symlink));
    assert_eq!(
        fs.read_link(".config/sym.conf").as_deref(),
        Some("/orig/target")
    );
    assert_eq!(fs.kind(".config/after.conf"), None);
    assert_eq!(
        fs.read(STATE).as_deref(),
        Some(state_bytes_before.as_slice())
    );

    // Backups and txn dir cleaned up.
    assert_eq!(fs.kind(&format!("{BACKUPS}/{BATCH}")), None);
    assert_no_txn_leftovers(&fs);
    assert_no_temps_in(&fs, ".config");
}

#[test]
fn state_is_committed_only_after_all_items_succeed() {
    let fs = MemFs::new();
    let l = layout();
    let lk = lock(&fs, &l);
    let state = load_state(&fs, &l);

    let d1 = DesiredContent::for_tests(b"one", None);
    let d2 = DesiredContent::for_tests(b"two", None);
    let items = vec![
        PlanItem::builder(name("one"), obs(&fs, ".one"))
            .action(Action::Create)
            .disposition(Disposition::Proceed)
            .desired(d1.clone())
            .record(RecordChange::Put {
                observed: *d1.metadata(),
                desired: *d1.metadata(),
            })
            .build(),
        PlanItem::builder(name("two"), obs(&fs, ".two"))
            .action(Action::Create)
            .disposition(Disposition::Proceed)
            .desired(d2.clone())
            .record(RecordChange::Put {
                observed: *d2.metadata(),
                desired: *d2.metadata(),
            })
            .build(),
    ];

    let script = SyncScript::new();
    // At BeforeRecheck, both files must exist, and state.json must NOT exist yet.
    script.on(SyncPoint::BeforeRecheck, OpKind::StateCommit, None, || {
        assert_eq!(fs.read(".one").as_deref(), Some(b"one".as_slice()));
        assert_eq!(fs.read(".two").as_deref(), Some(b"two".as_slice()));
        assert_eq!(fs.kind(STATE), None);
    });
    // At BeforeCompletion, state.json must now exist.
    script.on(
        SyncPoint::BeforeCompletion,
        OpKind::StateCommit,
        None,
        || {
            assert_eq!(fs.kind(STATE), Some(EntryKind::Regular));
        },
    );

    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(&fs, &l, &script);
    let exec = Executor::new(&fs, &l, &script, &store);
    let mut diags = Diagnostics::new();

    let report = exec.execute(&lk, plan, started(), &mut diags);
    assert_eq!(report.outcome(), ApplyOutcome::Completed);
    assert_eq!(load_state(&fs, &l).file.records().count(), 2);
}

#[test]
fn target_changed_before_recheck_and_before_completion_rolls_back_including_state() {
    // 1. Target modified after Step 2, before Step 3 (BeforeRecheck).
    {
        let fs = MemFs::new();
        let l = layout();
        let lk = lock(&fs, &l);
        let state = load_state(&fs, &l);
        let d = DesiredContent::for_tests(b"desired", None);
        let items = vec![
            PlanItem::builder(name("a"), obs(&fs, ".a"))
                .action(Action::Create)
                .disposition(Disposition::Proceed)
                .desired(d.clone())
                .record(RecordChange::Put {
                    observed: *d.metadata(),
                    desired: *d.metadata(),
                })
                .build(),
            PlanItem::builder(name("b"), obs(&fs, ".b"))
                .action(Action::Create)
                .disposition(Disposition::Proceed)
                .desired(d.clone())
                .record(RecordChange::Put {
                    observed: *d.metadata(),
                    desired: *d.metadata(),
                })
                .build(),
        ];
        let script = SyncScript::new();
        script.on(SyncPoint::BeforeRecheck, OpKind::StateCommit, None, || {
            fs.write_file(".a", b"tampered");
        });
        let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
        let store = StateStore::new(&fs, &l, &script);
        let exec = Executor::new(&fs, &l, &script, &store);
        let report = exec.execute(&lk, plan, started(), &mut Diagnostics::new());

        // .a was tampered externally so rollback cannot delete it -> RollbackFailed,
        // while .b is reverted and state was never committed.
        assert_eq!(report.outcome(), ApplyOutcome::RollbackFailed);
        assert_eq!(report.failure.as_ref().unwrap().item, Some(0));
        assert!(matches!(
            report.failure.as_ref().unwrap().kind,
            ExecErrorKind::Stale(StaleWhat::Version)
        ));
        assert_eq!(report.items[0].status, ItemStatus::Failed);
        assert_eq!(report.items[1].status, ItemStatus::Reverted);
        assert_eq!(fs.kind(".b"), None);
        assert_eq!(fs.kind(STATE), None);
        assert_no_txn_leftovers(&fs);
    }

    // 2. Unchanged item modified between Step 4 (state committed) and Step 5 (BeforeCompletion).
    {
        let fs = MemFs::new();
        let l = layout();
        fs.write_file(".unchanged", b"keep");
        let rec_u = record_for(
            &fs,
            "u",
            ".unchanged",
            meta(b"keep", None),
            meta(b"keep", None),
            false,
        );
        seed_state(&fs, &l, [rec_u.clone()]);
        let state_before = fs.read(STATE).unwrap();

        let lk = lock(&fs, &l);
        let state = load_state(&fs, &l);
        let d_new = DesiredContent::for_tests(b"newfile", None);
        let items = vec![
            PlanItem::builder(name("u"), obs(&fs, ".unchanged"))
                .action(Action::Unchanged)
                .disposition(Disposition::Proceed)
                .record_before(rec_u)
                .record(RecordChange::Keep)
                .build(),
            PlanItem::builder(name("newf"), obs(&fs, ".newfile"))
                .action(Action::Create)
                .disposition(Disposition::Proceed)
                .desired(d_new.clone())
                .record(RecordChange::Put {
                    observed: *d_new.metadata(),
                    desired: *d_new.metadata(),
                })
                .build(),
        ];

        let script = SyncScript::new();
        script.on(
            SyncPoint::BeforeCompletion,
            OpKind::StateCommit,
            None,
            || {
                fs.write_file(".unchanged", b"externally-edited");
            },
        );
        let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
        let store = StateStore::new(&fs, &l, &script);
        let exec = Executor::new(&fs, &l, &script, &store);
        let report = exec.execute(&lk, plan, started(), &mut Diagnostics::new());

        assert_eq!(report.outcome(), ApplyOutcome::RolledBack);
        assert_eq!(report.failure.as_ref().unwrap().item, Some(0));
        assert!(matches!(
            report.failure.as_ref().unwrap().kind,
            ExecErrorKind::Stale(StaleWhat::Version)
        ));
        assert_eq!(report.items[0].status, ItemStatus::Failed);
        assert_eq!(report.items[1].status, ItemStatus::Reverted);
        assert_eq!(
            report.recovery.as_ref().unwrap().state,
            StateRecovery::Restored
        );
        assert_eq!(fs.kind(".newfile"), None);
        assert_eq!(fs.read(STATE).as_deref(), Some(state_before.as_slice()));
        assert_no_txn_leftovers(&fs);
    }
}

#[test]
fn delete_item_whose_path_gets_a_foreign_directory_fails_as_occupied() {
    let fs = MemFs::new();
    let l = layout();
    fs.write_file(".old", b"old");
    let rec = record_for(
        &fs,
        "old",
        ".old",
        meta(b"old", None),
        meta(b"old", None),
        false,
    );
    seed_state(&fs, &l, [rec.clone()]);
    let lk = lock(&fs, &l);
    let state = load_state(&fs, &l);
    let items = vec![
        PlanItem::builder(name("old"), obs(&fs, ".old"))
            .action(Action::Delete)
            .disposition(Disposition::Proceed)
            .record_before(rec)
            .record(RecordChange::Remove)
            .build(),
    ];
    // Someone else, not this batch, puts a directory where the file was.
    let script = SyncScript::new();
    script.on(SyncPoint::BeforeRecheck, OpKind::StateCommit, None, || {
        fs.mkdir(".old");
    });
    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(&fs, &l, &script);
    let exec = Executor::new(&fs, &l, &script, &store);
    let report = exec.execute(&lk, plan, started(), &mut Diagnostics::new());

    assert!(matches!(
        report.failure.as_ref().unwrap().kind,
        ExecErrorKind::Stale(StaleWhat::Occupied)
    ));
    assert_eq!(fs.kind(".old"), Some(EntryKind::Directory));
}

#[test]
fn forget_pending_retained_items_leave_target_and_record_untouched() {
    let fs = MemFs::new();
    let l = layout();
    fs.write_file(".forgotten", b"keep-me");
    let rec_fg = record_for(
        &fs,
        "fg",
        ".forgotten",
        meta(b"keep-me", None),
        meta(b"keep-me", None),
        true,
    );
    seed_state(&fs, &l, [rec_fg.clone()]);

    let lk = lock(&fs, &l);
    let state = load_state(&fs, &l);

    // 1. All items retained (forget_pending): AllRetained (exit code 1), no batch started.
    let only_fg = vec![
        PlanItem::builder(name("fg"), obs(&fs, ".forgotten"))
            .action(Action::Delete)
            .disposition(Disposition::Retain(RetainReason::ForgetPending))
            .record_before(rec_fg.clone())
            .record(RecordChange::Keep)
            .build(),
    ];
    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(only_fg, state.clone(), false));
    let store = StateStore::new(&fs, &l, &NoSync);
    let exec = Executor::new(&fs, &l, &NoSync, &store);
    let report = exec.execute(&lk, plan, started(), &mut Diagnostics::new());

    assert_eq!(report.outcome(), ApplyOutcome::AllRetained);
    assert_eq!(report.outcome().exit_code(), 1);
    assert!(report.batch.is_none());
    assert_eq!(
        report.items[0].status,
        ItemStatus::Retained(RetainReason::ForgetPending)
    );
    assert_eq!(
        fs.read(".forgotten").as_deref(),
        Some(b"keep-me".as_slice())
    );
    assert!(
        load_state(&fs, &l)
            .file
            .get(&p(".forgotten"))
            .unwrap()
            .forget_pending
    );

    // 2. Mixed with a Done item: Partial (exit code 2), forget_pending record preserved.
    let d_ok = DesiredContent::for_tests(b"ok", None);
    let mixed = vec![
        PlanItem::builder(name("fg"), obs(&fs, ".forgotten"))
            .action(Action::Delete)
            .disposition(Disposition::Retain(RetainReason::ForgetPending))
            .record_before(rec_fg)
            .record(RecordChange::Keep)
            .build(),
        PlanItem::builder(name("ok"), obs(&fs, ".ok"))
            .action(Action::Create)
            .disposition(Disposition::Proceed)
            .desired(d_ok.clone())
            .record(RecordChange::Put {
                observed: *d_ok.metadata(),
                desired: *d_ok.metadata(),
            })
            .build(),
    ];
    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(mixed, state, false));
    let report = exec.execute(&lk, plan, started(), &mut Diagnostics::new());

    assert_eq!(report.outcome(), ApplyOutcome::Partial);
    assert_eq!(report.outcome().exit_code(), 2);
    assert_eq!(
        report.items[0].status,
        ItemStatus::Retained(RetainReason::ForgetPending)
    );
    assert_eq!(report.items[1].status, ItemStatus::Done);
    assert_eq!(fs.read(".ok").as_deref(), Some(b"ok".as_slice()));
    let final_state = load_state(&fs, &l).file;
    assert!(final_state.get(&p(".forgotten")).unwrap().forget_pending);
    assert!(final_state.get(&p(".ok")).is_some());
    assert_no_txn_leftovers(&fs);
}

#[test]
fn noop_plan_makes_zero_mutating_calls_on_recording_fs() {
    let fs = RecordingFs::new();
    let l = layout();
    fs.seed_dir(".local/state/rosamta");
    fs.seed_file(".keep", b"hello");

    let lk = WriteLock::acquire(&fs, l.state(), &mut Diagnostics::new()).unwrap();
    let state = match StateStore::new(&fs, &l, &NoSync).load() {
        StateLoadResult::Loaded(s) => s,
        other => panic!("{other:?}"),
    };
    let obs_keep = fs
        .inspect(&p(".keep"), Content::Discard)
        .unwrap()
        .observation;
    let items = vec![
        PlanItem::builder(name("keep"), obs_keep)
            .action(Action::Unchanged)
            .disposition(Disposition::Proceed)
            .record(RecordChange::Keep)
            .build(),
    ];

    let calls_before = fs.mutating_calls().len();
    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(&fs, &l, &NoSync);
    let exec = Executor::new(&fs, &l, &NoSync, &store);
    let report = exec.execute(&lk, plan, started(), &mut Diagnostics::new());

    assert_eq!(report.outcome(), ApplyOutcome::Completed);
    assert!(report.batch.is_none());
    assert_eq!(fs.mutating_calls().len(), calls_before);
}

#[test]
fn rename_and_accept_update_state_without_touching_target() {
    let fs = MemFs::new();
    let l = layout();
    fs.write_file(".renamed", b"same");
    fs.write_file(".accepted", b"drifted");

    let rec_rename = record_for(
        &fs,
        "old-name",
        ".renamed",
        meta(b"same", None),
        meta(b"same", None),
        false,
    );
    let rec_accept = record_for(
        &fs,
        "acc",
        ".accepted",
        meta(b"orig", None),
        meta(b"orig", None),
        false,
    );
    seed_state(&fs, &l, [rec_rename.clone(), rec_accept.clone()]);

    let lk = lock(&fs, &l);
    let state = load_state(&fs, &l);
    let id_renamed = fs.file_id(".renamed");
    let id_accepted = fs.file_id(".accepted");

    let items = vec![
        PlanItem::builder(name("new-name"), obs(&fs, ".renamed"))
            .action(Action::Unchanged)
            .disposition(Disposition::Proceed)
            .record_before(rec_rename)
            .record(RecordChange::Rename)
            .build(),
        PlanItem::builder(name("acc"), obs(&fs, ".accepted"))
            .action(Action::Unchanged)
            .disposition(Disposition::Resolve(Choice::Accept))
            .record_before(rec_accept)
            .record(RecordChange::Put {
                observed: meta(b"drifted", None),
                desired: meta(b"orig", None),
            })
            .build(),
    ];

    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(&fs, &l, &NoSync);
    let exec = Executor::new(&fs, &l, &NoSync, &store);
    let report = exec.execute(&lk, plan, started(), &mut Diagnostics::new());

    assert_eq!(report.outcome(), ApplyOutcome::Completed);
    assert!(report.batch.is_some());
    assert_eq!(fs.file_id(".renamed"), id_renamed);
    assert_eq!(fs.file_id(".accepted"), id_accepted);

    let committed = load_state(&fs, &l).file;
    assert_eq!(
        committed.get(&p(".renamed")).unwrap().output,
        name("new-name")
    );
    assert_eq!(
        committed.get(&p(".accepted")).unwrap().observed.sha256,
        Sha256::digest(b"drifted")
    );
    assert_no_txn_leftovers(&fs);
}

#[test]
fn foreign_lock_fails_without_modifying_anything() {
    let fs_a = MemFs::new();
    let fs_b = MemFs::new();
    let l = layout();
    let lk_a = lock(&fs_a, &l);
    let state_b = load_state(&fs_b, &l);

    let d = DesiredContent::for_tests(b"nope", None);
    let items = vec![
        PlanItem::builder(name("a"), obs(&fs_b, ".a"))
            .action(Action::Create)
            .disposition(Disposition::Proceed)
            .desired(d.clone())
            .record(RecordChange::Put {
                observed: *d.metadata(),
                desired: *d.metadata(),
            })
            .build(),
    ];

    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state_b, false));
    let store = StateStore::new(&fs_b, &l, &NoSync);
    let exec = Executor::new(&fs_b, &l, &NoSync, &store);
    let report = exec.execute(&lk_a, plan, started(), &mut Diagnostics::new());

    assert_eq!(report.outcome(), ApplyOutcome::RolledBack);
    assert!(report.batch.is_none());
    assert!(report.recovery.is_none());
    assert_eq!(report.items[0].status, ItemStatus::NotRun);
    assert!(matches!(
        report.failure.as_ref().unwrap().kind,
        ExecErrorKind::Fs(FsError {
            kind: FsErrorKind::ForeignLock,
            ..
        })
    ));
    assert_eq!(fs_b.kind(".a"), None);
}

#[test]
fn state_changed_before_commit_rolls_back_targets() {
    let fs = MemFs::new();
    let l = layout();
    let lk = lock(&fs, &l);
    let state = load_state(&fs, &l);

    let d = DesiredContent::for_tests(b"content", None);
    let items = vec![
        PlanItem::builder(name("a"), obs(&fs, ".a"))
            .action(Action::Create)
            .disposition(Disposition::Proceed)
            .desired(d.clone())
            .record(RecordChange::Put {
                observed: *d.metadata(),
                desired: *d.metadata(),
            })
            .build(),
    ];

    let script = SyncScript::new();
    script.on(SyncPoint::BeforeCommit, OpKind::StateCommit, None, || {
        fs.write_file_mode(STATE, b"{\"format\": 1, \"outputs\": []}\n", 0o600);
    });

    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(&fs, &l, &script);
    let exec = Executor::new(&fs, &l, &script, &store);
    let report = exec.execute(&lk, plan, started(), &mut Diagnostics::new());

    assert_eq!(report.outcome(), ApplyOutcome::RolledBack);
    assert_eq!(report.outcome().exit_code(), 1);
    let failure = report.failure.as_ref().unwrap();
    assert_eq!(failure.item, None);
    assert_eq!(failure.at, l.state_file());
    assert_eq!(failure.kind, ExecErrorKind::StateChanged);
    assert_eq!(report.items[0].status, ItemStatus::Reverted);
    assert_eq!(fs.kind(".a"), None);
    assert_eq!(
        report.recovery.as_ref().unwrap().state,
        StateRecovery::Untouched
    );
    assert_no_txn_leftovers(&fs);
}

#[test]
fn state_file_that_appears_during_a_run_without_state_changes_is_an_error() {
    let fs = MemFs::new();
    let l = layout();
    fs.write_file(".foreign", b"theirs");
    let lk = lock(&fs, &l);
    let state = load_state(&fs, &l);
    assert_eq!(fs.kind(STATE), None);

    // Nothing is recorded, so no commit follows to notice the new file.
    let items = vec![
        PlanItem::builder(name("f"), obs(&fs, ".foreign"))
            .action(Action::Update)
            .disposition(Disposition::Retain(RetainReason::Unmanaged(
                EntryKind::Regular,
            )))
            .record(RecordChange::Keep)
            .build(),
    ];
    let script = SyncScript::new();
    script.on(SyncPoint::BeforeRecheck, OpKind::StateCommit, None, || {
        fs.write_file_mode(STATE, b"{\"format\": 1, \"outputs\": []}\n", 0o600);
    });
    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(&fs, &l, &script);
    let exec = Executor::new(&fs, &l, &script, &store);
    let report = exec.execute(&lk, plan, started(), &mut Diagnostics::new());

    let failure = report.failure.as_ref().unwrap();
    assert_eq!(failure.item, None);
    assert_eq!(failure.at, l.state_file());
    assert_eq!(failure.kind, ExecErrorKind::StateChanged);
    assert!(!script.was_reached(SyncPoint::BeforeCommit, OpKind::StateCommit));
}

#[test]
fn state_changed_before_completion_rolls_back_targets_and_reports_state_not_restored() {
    let fs = MemFs::new();
    let l = layout();
    let lk = lock(&fs, &l);
    let state = load_state(&fs, &l);

    let d = DesiredContent::for_tests(b"content", None);
    let items = vec![
        PlanItem::builder(name("a"), obs(&fs, ".a"))
            .action(Action::Create)
            .disposition(Disposition::Proceed)
            .desired(d.clone())
            .record(RecordChange::Put {
                observed: *d.metadata(),
                desired: *d.metadata(),
            })
            .build(),
    ];

    let script = SyncScript::new();
    script.on(
        SyncPoint::BeforeCompletion,
        OpKind::StateCommit,
        None,
        || {
            fs.write_file_mode(STATE, b"tampered-state", 0o600);
        },
    );

    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(&fs, &l, &script);
    let exec = Executor::new(&fs, &l, &script, &store);
    let report = exec.execute(&lk, plan, started(), &mut Diagnostics::new());

    assert_eq!(report.outcome(), ApplyOutcome::RollbackFailed);
    assert_eq!(report.outcome().exit_code(), 1);
    let failure = report.failure.as_ref().unwrap();
    assert_eq!(failure.item, None);
    assert_eq!(failure.at, l.state_file());
    assert_eq!(failure.kind, ExecErrorKind::StateChanged);

    // Target file operation was rolled back, but tampered state file could not be restored.
    assert_eq!(report.items[0].status, ItemStatus::Reverted);
    assert_eq!(fs.kind(".a"), None);
    let rec = report.recovery.as_ref().unwrap();
    assert!(rec.failures.is_empty());
    assert_eq!(
        rec.state,
        StateRecovery::NotRestored(RecoveryFailureKind::Changed)
    );
    assert_no_txn_leftovers(&fs);
}

// An operation that took effect and was then changed by someone else cannot be
// undone: the target must be listed in the recovery report (FR-APL-004).

/// Runs `items` with `race` firing between the execute and confirm steps of
/// the `kind` operation on `at`.
fn run_applied_race<'a>(
    fs: &'a MemFs,
    items: Vec<PlanItem>,
    kind: OpKind,
    at: &str,
    race: impl Fn() + 'a,
) -> ApplyReport {
    let l = layout();
    let lk = lock(fs, &l);
    let state = load_state(fs, &l);
    let script = SyncScript::new();
    script.on(SyncPoint::AfterOperation, kind, Some(at), race);
    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(fs, &l, &script);
    let exec = Executor::new(fs, &l, &script, &store);
    exec.execute(&lk, plan, started(), &mut Diagnostics::new())
}

fn create_item(fs: &MemFs, out: &str, at: &str, d: &DesiredContent) -> PlanItem {
    PlanItem::builder(name(out), obs(fs, at))
        .action(Action::Create)
        .disposition(Disposition::Proceed)
        .desired(d.clone())
        .record(RecordChange::Put {
            observed: *d.metadata(),
            desired: *d.metadata(),
        })
        .build()
}

fn update_item(
    fs: &MemFs,
    out: &str,
    at: &str,
    disposition: Disposition,
    d: &DesiredContent,
) -> PlanItem {
    PlanItem::builder(name(out), obs(fs, at))
        .action(Action::Update)
        .disposition(disposition)
        .desired(d.clone())
        .record(RecordChange::Put {
            observed: *d.metadata(),
            desired: *d.metadata(),
        })
        .build()
}

fn assert_single_failure(report: &ApplyReport, at: &str) -> Option<HomePath> {
    assert_eq!(report.outcome(), ApplyOutcome::RollbackFailed);
    let rec = report.recovery.as_ref().unwrap();
    assert_eq!(rec.failures.len(), 1, "{:?}", rec.failures);
    assert_eq!(rec.failures[0].at, p(at));
    rec.failures[0].backup.clone()
}

#[test]
fn applied_update_changed_afterwards_is_listed_as_not_restored() {
    let fs = MemFs::new();
    let l = layout();
    fs.write_file(".b", b"old");
    let rec = record_for(
        &fs,
        "b",
        ".b",
        meta(b"old", None),
        meta(b"old", None),
        false,
    );
    seed_state(&fs, &l, [rec]);
    let d = DesiredContent::for_tests(b"desired", None);
    let items = vec![
        create_item(&fs, "a", ".a", &d),
        update_item(&fs, "b", ".b", Disposition::Proceed, &d),
    ];
    let report = run_applied_race(&fs, items, OpKind::Replace, ".b", || {
        fs.remove(".b");
        fs.write_file(".b", b"theirs");
    });

    assert_eq!(assert_single_failure(&report, ".b"), None);
    assert_eq!(
        report.recovery.as_ref().unwrap().failures[0].reason,
        RecoveryFailureKind::Changed
    );
    assert_eq!(report.items[0].status, ItemStatus::Reverted);
    assert_eq!(report.items[1].status, ItemStatus::Failed);
    assert_eq!(fs.kind(".a"), None);
    assert_eq!(fs.read(".b").as_deref(), Some(b"theirs".as_slice()));
    assert_no_txn_leftovers(&fs);
}

#[test]
fn applied_takeover_changed_afterwards_reports_the_backup() {
    let fs = MemFs::new();
    fs.write_file(".b", b"original");
    let d = DesiredContent::for_tests(b"desired", None);
    let items = vec![update_item(&fs, "b", ".b", Disposition::Takeover, &d)];
    let report = run_applied_race(&fs, items, OpKind::Replace, ".b", || {
        fs.remove(".b");
        fs.write_file(".b", b"theirs");
    });

    let backup = assert_single_failure(&report, ".b");
    let expected = p(&format!("{BACKUPS}/{BATCH}/.b"));
    assert_eq!(backup.as_ref(), Some(&expected));
    assert_eq!(
        report.recovery.as_ref().unwrap().failures[0].reason,
        RecoveryFailureKind::Changed
    );
    assert_eq!(report.items[0].status, ItemStatus::Failed);
    assert_eq!(
        fs.read(expected.as_str()).as_deref(),
        Some(b"original".as_slice())
    );
    assert_eq!(fs.read(".b").as_deref(), Some(b"theirs".as_slice()));
    assert_no_txn_leftovers(&fs);
}

#[test]
fn finished_item_that_rollback_cannot_restore_is_not_reverted() {
    let fs = MemFs::new();
    let l = layout();
    fs.write_file(".b", b"original");
    let lk = lock(&fs, &l);
    let state = load_state(&fs, &l);
    let d = DesiredContent::for_tests(b"desired", None);
    let items = vec![
        create_item(&fs, "a", ".a", &d),
        update_item(&fs, "b", ".b", Disposition::Takeover, &d),
        create_item(&fs, "c", ".c", &d),
    ];
    // All three are done; the recheck fails on `.a`, and `.b` changed too.
    let script = SyncScript::new();
    script.on(SyncPoint::BeforeRecheck, OpKind::StateCommit, None, || {
        fs.write_file(".a", b"theirs");
        fs.write_file(".b", b"theirs");
    });
    let plan = ApprovedPlan::for_tests(ApplyPlan::for_tests(items, state, false));
    let store = StateStore::new(&fs, &l, &script);
    let exec = Executor::new(&fs, &l, &script, &store);
    let report = exec.execute(&lk, plan, started(), &mut Diagnostics::new());

    assert_eq!(report.outcome(), ApplyOutcome::RollbackFailed);
    assert_eq!(report.items[0].status, ItemStatus::Failed);
    assert_eq!(report.items[1].status, ItemStatus::NotReverted);
    assert_eq!(
        report.items[1].backup,
        Some(p(&format!("{BACKUPS}/{BATCH}/.b")))
    );
    assert_eq!(report.items[2].status, ItemStatus::Reverted);
    assert_eq!(report.items[2].backup, None);
    assert_eq!(fs.read(".b").as_deref(), Some(b"theirs".as_slice()));
    assert_eq!(fs.kind(".c"), None);
}

#[test]
fn applied_create_delete_set_mode_and_create_dir_changed_afterwards_are_listed() {
    let d = DesiredContent::for_tests(b"desired", None);

    // Create.
    let fs = MemFs::new();
    let items = vec![create_item(&fs, "a", ".a", &d)];
    let report = run_applied_race(&fs, items, OpKind::Create, ".a", || {
        fs.remove(".a");
        fs.write_file(".a", b"theirs");
    });
    assert_eq!(assert_single_failure(&report, ".a"), None);
    assert_eq!(fs.read(".a").as_deref(), Some(b"theirs".as_slice()));

    // Delete: someone writes a new file at the path after the delete.
    let fs = MemFs::new();
    let l = layout();
    fs.write_file(".old", b"old");
    let rec = record_for(
        &fs,
        "old",
        ".old",
        meta(b"old", None),
        meta(b"old", None),
        false,
    );
    seed_state(&fs, &l, [rec.clone()]);
    let items = vec![
        PlanItem::builder(name("old"), obs(&fs, ".old"))
            .action(Action::Delete)
            .disposition(Disposition::Proceed)
            .record_before(rec)
            .record(RecordChange::Remove)
            .build(),
    ];
    let report = run_applied_race(&fs, items, OpKind::Delete, ".old", || {
        fs.write_file(".old", b"new");
    });
    assert_eq!(assert_single_failure(&report, ".old"), None);
    assert_eq!(fs.read(".old").as_deref(), Some(b"new".as_slice()));

    // Set mode: same content, different mode; someone changes the file after.
    let fs = MemFs::new();
    let l = layout();
    fs.write_file_mode(".m", b"same", 0o644);
    let rec = record_for(
        &fs,
        "m",
        ".m",
        meta(b"same", Some(0o644)),
        meta(b"same", Some(0o644)),
        false,
    );
    seed_state(&fs, &l, [rec]);
    let dm = DesiredContent::for_tests(b"same", Some(perm(0o600)));
    let items = vec![update_item(&fs, "m", ".m", Disposition::Proceed, &dm)];
    let report = run_applied_race(&fs, items, OpKind::SetMode, ".m", || {
        fs.remove(".m");
        fs.write_file(".m", b"theirs");
    });
    assert_eq!(assert_single_failure(&report, ".m"), None);
    assert_eq!(fs.read(".m").as_deref(), Some(b"theirs".as_slice()));

    // Create dir: someone swaps the new directory for another one.
    let fs = MemFs::new();
    let items = vec![create_item(&fs, "x", ".d/x", &d)];
    let report = run_applied_race(&fs, items, OpKind::CreateDir, ".d", || {
        fs.remove(".d");
        fs.mkdir(".d");
    });
    assert_single_failure(&report, ".d");
    assert_eq!(fs.kind(".d"), Some(EntryKind::Directory));
}

#[test]
fn undone_operation_still_counts_as_rolled_back() {
    let fs = MemFs::new();
    fs.mkdir(".config");
    let d = DesiredContent::for_tests(b"desired", None);
    let items = vec![create_item(&fs, "x", ".config/x.conf", &d)];
    let report = run_applied_race(&fs, items, OpKind::Create, ".config/x.conf", || {
        fs.rename(".config", ".config-moved");
        fs.mkdir(".config");
    });

    assert_eq!(report.outcome(), ApplyOutcome::RolledBack);
    assert!(report.recovery.as_ref().unwrap().failures.is_empty());
    assert_eq!(fs.kind(".config-moved/x.conf"), None);
}
