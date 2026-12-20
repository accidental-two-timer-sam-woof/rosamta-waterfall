//! `RecoveryManager` on `MemFs`: batch IDs, snapshots, and rollback in
//! reverse order following the SDS §6.6 table, with the representative
//! failures of 04 §5 (A16, A21, A22, A25).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rosamta_core::diag::Diagnostics;
use rosamta_core::layout::Layout;
use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    BoundFs, Content, EntryKind, EntryState, FsErrorKind, FsObserve, FsOp, NewMode, NoSync,
    Observation, OpKind, OpOutcome, Source, StaleWhat, SyncHook, SyncPoint, WriteLock,
};
use rosamta_core::recovery::{
    Done, RecoveryFailureKind, RecoveryManager, SnapshotId, StateRecovery,
};
use rosamta_core::state::{LoadedState, StateFile, StateLoadResult, StateStore};
use rosamta_testkit::{MemFs, SyncScript};

const BATCH: &str = "20261110T020304Z";
const TXN: &str = ".local/state/rosamta/txn";
const BACKUPS: &str = ".local/state/rosamta/backups";
const STATE: &str = ".local/state/rosamta/state.json";

fn p(text: &str) -> HomePath {
    HomePath::parse(text).unwrap()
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

fn run(bound: &BoundFs<'_>, op: FsOp<'_>) -> OpOutcome {
    bound
        .prepare(op)
        .unwrap()
        .execute()
        .unwrap()
        .confirm()
        .unwrap()
}

fn load(fs: &MemFs, layout: &Layout) -> LoadedState {
    match StateStore::new(fs, layout, &NoSync).load() {
        StateLoadResult::Loaded(state) => state,
        other => panic!("{other:?}"),
    }
}

/// What a batch did, as the executor would drive it.
struct Ops<'m, 'a> {
    bound: &'a BoundFs<'a>,
    rm: &'m mut RecoveryManager<'a>,
}

impl Ops<'_, '_> {
    fn create(&mut self, fs: &MemFs, at: &str, content: &[u8]) {
        let expect = obs(fs, at);
        let temp = self.rm.temp_name(&p(at)).unwrap();
        let out = run(
            self.bound,
            FsOp::CreateFile {
                expect: &expect,
                content: Source::Bytes(content),
                mode: NewMode::Default,
                temp: &temp,
            },
        );
        self.rm.record(Done::Created { result: out.result });
    }

    fn replace(&mut self, fs: &MemFs, at: &str, content: &[u8]) -> SnapshotId {
        let expect = obs(fs, at);
        let snapshot = self.rm.capture(&expect, true).unwrap();
        let temp = self.rm.temp_name(&p(at)).unwrap();
        let out = run(
            self.bound,
            FsOp::ReplaceFile {
                expect: &expect,
                content: Source::Bytes(content),
                mode: NewMode::KeepExisting,
                temp: &temp,
            },
        );
        self.rm.record(Done::Replaced {
            result: out.result,
            snapshot,
            backup: None,
        });
        snapshot
    }

    fn take_over(&mut self, fs: &MemFs, at: &str, content: &[u8]) -> Observation {
        let expect = obs(fs, at);
        let snapshot = self.rm.capture(&expect, true).unwrap();
        let backup_dir = format!("{BACKUPS}/{}", self.rm.batch().as_str());
        let into = p(&format!("{backup_dir}/{at}"));
        self.bound
            .ensure_private_dir(&into.parent().unwrap())
            .unwrap();
        let backup = run(
            self.bound,
            FsOp::Backup {
                expect: &expect,
                into: &into,
                copy: false,
            },
        )
        .captured
        .unwrap()
        .copy;
        let temp = self.rm.temp_name(&p(at)).unwrap();
        let out = run(
            self.bound,
            FsOp::ReplaceFile {
                expect: &expect,
                content: Source::Bytes(content),
                mode: NewMode::Declared(0o600),
                temp: &temp,
            },
        );
        self.rm.record(Done::Replaced {
            result: out.result,
            snapshot,
            backup: Some(backup.clone()),
        });
        backup
    }

    fn delete(&mut self, fs: &MemFs, at: &str) {
        let expect = obs(fs, at);
        let snapshot = self.rm.capture(&expect, true).unwrap();
        let temp = self.rm.temp_name(&p(at)).unwrap();
        let out = run(
            self.bound,
            FsOp::DeleteFile {
                expect: &expect,
                temp: &temp,
            },
        );
        self.rm.record(Done::Deleted {
            parent: out.result,
            snapshot,
        });
    }

    fn chmod(&mut self, fs: &MemFs, at: &str, mode: u32) {
        let expect = obs(fs, at);
        let snapshot = self.rm.capture(&expect, false).unwrap();
        let out = run(
            self.bound,
            FsOp::SetMode {
                expect: &expect,
                mode,
            },
        );
        self.rm.record(Done::ModeChanged {
            result: out.result,
            snapshot,
        });
    }

    fn mkdir(&mut self, fs: &MemFs, at: &str) {
        let expect = obs(fs, at);
        let out = run(
            self.bound,
            FsOp::CreateDir {
                expect: &expect,
                private: false,
            },
        );
        self.rm.record(Done::DirCreated { result: out.result });
    }

    fn commit(&mut self, store: &StateStore<'_>, base: &LoadedState, new: &StateFile) {
        let temp = self.rm.temp_name(&p(STATE)).unwrap();
        let after = store.commit(self.bound, base, new, temp).unwrap();
        self.rm.record(Done::StateCommitted {
            result: after.observation,
        });
    }
}

/// A home with the files the batches below change, and a state file.
fn home() -> MemFs {
    let fs = MemFs::new();
    fs.write_file_mode(".a", b"old a", 0o640);
    fs.write_file(".b", b"old b");
    fs.write_file_mode(".c", b"c", 0o600);
    fs.mkdir(".config");
    fs.write_file(".config/app", b"old app");
    fs.write_file(STATE, &StateFile::default().to_bytes());
    fs
}

#[test]
fn begin_picks_a_free_batch_id_and_finish_removes_the_batch() {
    let fs = MemFs::new();
    let layout = layout();
    let lock = lock(&fs, &layout);
    let bound = lock.bind(&fs).unwrap();
    // Taken by kept backups of an earlier batch started the same second.
    fs.mkdir(&format!("{BACKUPS}/{BATCH}"));
    fs.mkdir(&format!("{TXN}/{BATCH}-2"));
    let state = load(&fs, &layout);
    let rm = RecoveryManager::begin(&bound, &layout, &NoSync, started(), &state).unwrap();
    assert_eq!(rm.batch().as_str(), format!("{BATCH}-3"));
    assert_eq!(
        fs.kind(&format!("{TXN}/{BATCH}-3")),
        Some(EntryKind::Directory)
    );
    let mut diags = Diagnostics::new();
    rm.finish(&mut diags);
    assert!(diags.is_empty());
    assert_eq!(fs.kind(&format!("{TXN}/{BATCH}-3")), None);
    assert_eq!(
        fs.kind(&format!("{BACKUPS}/{BATCH}")),
        Some(EntryKind::Directory)
    );
}

#[test]
fn begin_snapshots_the_state_file() {
    let fs = home();
    let layout = layout();
    let lock = lock(&fs, &layout);
    let bound = lock.bind(&fs).unwrap();
    let state = load(&fs, &layout);
    let script = SyncScript::new();
    let rm = RecoveryManager::begin(&bound, &layout, &script, started(), &state).unwrap();
    assert_eq!(
        fs.read(&format!("{TXN}/{BATCH}/1")),
        Some(StateFile::default().to_bytes())
    );
    assert_eq!(fs.mode(&format!("{TXN}/{BATCH}/1")), Some(0o600));
    for point in [SyncPoint::BeforeCapture, SyncPoint::AfterCapture] {
        assert!(script.was_reached(point, OpKind::StateCapture), "{point:?}");
    }
    rm.finish(&mut Diagnostics::new());
}

/// A25: the state changed after the last path check, before the read.
#[test]
fn begin_fails_when_the_state_snapshot_does_not_match() {
    let fs = home();
    let layout = layout();
    let lock = lock(&fs, &layout);
    let bound = lock.bind(&fs).unwrap();
    let state = load(&fs, &layout);
    let script = SyncScript::new();
    script.on(
        SyncPoint::BeforeCapture,
        OpKind::StateCapture,
        Some(STATE),
        || fs.write_file(STATE, b"changed"),
    );
    let err = match RecoveryManager::begin(&bound, &layout, &script, started(), &state) {
        Err(err) => err,
        Ok(_) => panic!("the snapshot must not be used"),
    };
    assert!(matches!(err.kind, FsErrorKind::Stale(_)), "{err:?}");
    assert_eq!(fs.kind(&format!("{TXN}/{BATCH}")), None);
}

/// A16: a target changed before the read is not captured.
#[test]
fn a_target_changed_before_the_capture_is_not_captured() {
    let fs = home();
    let layout = layout();
    let lock = lock(&fs, &layout);
    let bound = lock.bind(&fs).unwrap();
    let state = load(&fs, &layout);
    let script = SyncScript::new();
    let expect = obs(&fs, ".a");
    script.on(
        SyncPoint::BeforeCapture,
        OpKind::Capture,
        Some(".a"),
        || fs.write_file_mode(".a", b"edited", 0o640),
    );
    let mut rm = RecoveryManager::begin(&bound, &layout, &script, started(), &state).unwrap();
    let err = rm.capture(&expect, true).unwrap_err();
    assert!(matches!(err.kind, FsErrorKind::Stale(_)), "{err:?}");
    assert_eq!(txn_names(&fs), vec!["1"]);
    rm.finish(&mut Diagnostics::new());
}

/// A copy whose SHA-256 is not the observed version is deleted. `MemFs`
/// rechecks the version itself, so an observation without one stands in
/// for content that changed while it was read.
#[test]
fn a_copy_that_differs_from_the_observation_is_discarded() {
    let fs = home();
    let layout = layout();
    let lock = lock(&fs, &layout);
    let bound = lock.bind(&fs).unwrap();
    let state = load(&fs, &layout);
    let mut expect = obs(&fs, ".a");
    if let EntryState::Present { version, .. } = &mut expect.entry {
        *version = None;
    }
    let mut rm = RecoveryManager::begin(&bound, &layout, &NoSync, started(), &state).unwrap();
    let err = rm.capture(&expect, true).unwrap_err();
    assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::Version), "{err:?}");
    // Only the state snapshot and the journal remain.
    assert_eq!(txn_names(&fs), vec!["1", "journal"]);
    rm.finish(&mut Diagnostics::new());
}

fn txn_names(fs: &MemFs) -> Vec<String> {
    fs.list_dir(&p(&format!("{TXN}/{BATCH}")))
        .unwrap()
        .into_iter()
        .map(|e| e.name)
        .filter(|n| !n.contains(".rosamta-tmp."))
        .collect()
}

#[test]
fn rollback_restores_every_operation_and_the_state() {
    let fs = home();
    let layout = layout();
    let lock = lock(&fs, &layout);
    let bound = lock.bind(&fs).unwrap();
    let state = load(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let script = SyncScript::new();
    let mut rm = RecoveryManager::begin(&bound, &layout, &script, started(), &state).unwrap();
    let ids = (obs(&fs, ".a").id(), obs(&fs, ".config").id());
    {
        let mut ops = Ops {
            bound: &bound,
            rm: &mut rm,
        };
        ops.mkdir(&fs, ".new");
        ops.create(&fs, ".new/file", b"new");
        ops.replace(&fs, ".a", b"new a");
        ops.delete(&fs, ".b");
        ops.chmod(&fs, ".c", 0o644);
        ops.take_over(&fs, ".config/app", b"new app");
        ops.commit(&store, &state, &StateFile::default());
    }
    assert_eq!(fs.read(".a").as_deref(), Some(&b"new a"[..]));
    let mut diags = Diagnostics::new();
    let report = rm.rollback(&mut diags);
    assert_eq!(report.failures, vec![]);
    assert_eq!(report.state, StateRecovery::Restored);
    assert!(diags.is_empty(), "{diags:?}");

    assert_eq!(fs.kind(".new"), None);
    assert_eq!(fs.read(".a").as_deref(), Some(&b"old a"[..]));
    assert_eq!(fs.mode(".a"), Some(0o640));
    assert_ne!(obs(&fs, ".a").id(), ids.0, "replaced by a restored copy");
    assert_eq!(fs.read(".b").as_deref(), Some(&b"old b"[..]));
    assert_eq!(fs.mode(".c"), Some(0o600));
    assert_eq!(fs.read(".config/app").as_deref(), Some(&b"old app"[..]));
    assert_eq!(obs(&fs, ".config").id(), ids.1);
    assert_eq!(fs.read(STATE), Some(StateFile::default().to_bytes()));
    // The backup went with the restore, then its emptied batch directory.
    assert_eq!(fs.kind(BACKUPS), Some(EntryKind::Directory));
    assert_eq!(fs.kind(&format!("{BACKUPS}/{BATCH}")), None);
    assert_eq!(fs.kind(&format!("{TXN}/{BATCH}")), None);
    // No temporary file is left anywhere.
    for dir in [".config", ".local/state/rosamta", BACKUPS] {
        let names: Vec<String> = fs
            .list_dir(&p(dir))
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert!(
            names.iter().all(|n| !n.contains(".rosamta-tmp.")),
            "{dir}: {names:?}"
        );
    }

    let reached: Vec<(SyncPoint, OpKind)> = script
        .reached()
        .into_iter()
        .map(|r| (r.point, r.op))
        .filter(|(point, _)| {
            matches!(
                point,
                SyncPoint::BeforeRollback | SyncPoint::BeforeOperation
            )
        })
        .collect();
    assert_eq!(
        reached,
        vec![
            (SyncPoint::BeforeRollback, OpKind::RevertReplace),
            (SyncPoint::BeforeOperation, OpKind::RevertReplace),
            (SyncPoint::BeforeOperation, OpKind::RevertSetMode),
            (SyncPoint::BeforeOperation, OpKind::RevertDelete),
            (SyncPoint::BeforeOperation, OpKind::RevertReplace),
            (SyncPoint::BeforeOperation, OpKind::RevertCreate),
            (SyncPoint::BeforeOperation, OpKind::RevertRemoveDir),
            (SyncPoint::BeforeOperation, OpKind::StateRollback),
        ]
    );
}

#[test]
fn a_state_file_that_did_not_exist_is_deleted() {
    let fs = MemFs::new();
    let layout = layout();
    let lock = lock(&fs, &layout);
    let bound = lock.bind(&fs).unwrap();
    let state = load(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let mut rm = RecoveryManager::begin(&bound, &layout, &NoSync, started(), &state).unwrap();
    Ops {
        bound: &bound,
        rm: &mut rm,
    }
    .commit(&store, &state, &StateFile::default());
    assert!(fs.read(STATE).is_some());
    let report = rm.rollback(&mut Diagnostics::new());
    assert_eq!(report.state, StateRecovery::Restored);
    assert_eq!(fs.kind(STATE), None);
}

#[test]
fn nothing_done_leaves_the_state_untouched() {
    let fs = home();
    let layout = layout();
    let lock = lock(&fs, &layout);
    let bound = lock.bind(&fs).unwrap();
    let state = load(&fs, &layout);
    let rm = RecoveryManager::begin(&bound, &layout, &NoSync, started(), &state).unwrap();
    let report = rm.rollback(&mut Diagnostics::new());
    assert_eq!(report.state, StateRecovery::Untouched);
    assert!(report.failures.is_empty());
    assert_eq!(fs.kind(&format!("{TXN}/{BATCH}")), None);
}

/// Runs one batch with `batch`, injecting with `script`, then rolls back.
fn roll_back_with(
    fs: &MemFs,
    script: &dyn SyncHook,
    batch: impl FnOnce(&mut Ops<'_, '_>),
) -> rosamta_core::recovery::RecoveryReport {
    let layout = layout();
    let lock = lock(fs, &layout);
    let bound = lock.bind(fs).unwrap();
    let state = load(fs, &layout);
    let mut rm = RecoveryManager::begin(&bound, &layout, script, started(), &state).unwrap();
    batch(&mut Ops {
        bound: &bound,
        rm: &mut rm,
    });
    rm.rollback(&mut Diagnostics::new())
}

/// A16: a snapshot damaged before rollback is not used; other items are
/// still restored.
#[test]
fn a_damaged_snapshot_is_not_used() {
    let fs = home();
    let script = SyncScript::new();
    // Snapshot 1 is the state file, 2 is `.a`.
    script.on(
        SyncPoint::BeforeRollback,
        OpKind::RevertDelete,
        None,
        || fs.write_file_mode(&format!("{TXN}/{BATCH}/2"), b"damaged", 0o600),
    );
    let report = roll_back_with(&fs, &script, |ops| {
        ops.replace(&fs, ".a", b"new a");
        ops.delete(&fs, ".b");
    });
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].at, p(".a"));
    assert_eq!(
        report.failures[0].reason,
        RecoveryFailureKind::SnapshotMismatch
    );
    assert_eq!(fs.read(".a").as_deref(), Some(&b"new a"[..]));
    assert_eq!(fs.read(".b").as_deref(), Some(&b"old b"[..]));
}

/// A22: a file put where a deleted file is restored is never overwritten.
#[test]
fn an_occupied_location_is_kept_on_revert() {
    let fs = home();
    let script = SyncScript::new();
    script.on(
        SyncPoint::BeforeOperation,
        OpKind::RevertDelete,
        Some(".b"),
        || fs.write_file(".b", b"someone else"),
    );
    let report = roll_back_with(&fs, &script, |ops| ops.delete(&fs, ".b"));
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].reason, RecoveryFailureKind::Occupied);
    assert_eq!(fs.read(".b").as_deref(), Some(&b"someone else"[..]));
}

/// A21: a target changed before rollback is kept and reported.
#[test]
fn a_target_changed_before_rollback_is_kept() {
    let fs = home();
    let script = SyncScript::new();
    script.on(
        SyncPoint::BeforeRollback,
        OpKind::RevertCreate,
        None,
        || fs.write_file(".a", b"edited by the user"),
    );
    let report = roll_back_with(&fs, &script, |ops| {
        ops.replace(&fs, ".a", b"new a");
        ops.create(&fs, ".n", b"n");
    });
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].at, p(".a"));
    assert_eq!(report.failures[0].reason, RecoveryFailureKind::Changed);
    assert_eq!(fs.read(".a").as_deref(), Some(&b"edited by the user"[..]));
    assert_eq!(fs.kind(".n"), None);
}

/// A takeover that cannot be restored keeps its backup and reports where.
#[test]
fn an_unrestored_takeover_keeps_its_backup() {
    let fs = home();
    let script = SyncScript::new();
    script.on(
        SyncPoint::BeforeRollback,
        OpKind::RevertReplace,
        None,
        || fs.write_file(".config/app", b"edited"),
    );
    let mut backup = None;
    let report = roll_back_with(&fs, &script, |ops| {
        backup = Some(ops.take_over(&fs, ".config/app", b"new app"));
    });
    let backup = backup.unwrap();
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].backup.as_ref(), Some(&backup.at));
    assert_eq!(
        fs.read(backup.at.as_str()).as_deref(),
        Some(&b"old app"[..])
    );
}

#[test]
fn a_created_directory_with_foreign_entries_is_kept() {
    let fs = home();
    let script = SyncScript::new();
    script.on(
        SyncPoint::BeforeRollback,
        OpKind::RevertRemoveDir,
        None,
        || fs.write_file(".new/theirs", b"t"),
    );
    let report = roll_back_with(&fs, &script, |ops| ops.mkdir(&fs, ".new"));
    assert_eq!(report.failures.len(), 1);
    assert_eq!(report.failures[0].reason, RecoveryFailureKind::DirNotEmpty);
    assert!(fs.read(".new/theirs").is_some());
}

/// A23: the state file changed after the commit is not rolled back.
#[test]
fn a_state_changed_after_the_commit_is_not_restored() {
    let fs = home();
    let script = SyncScript::new();
    script.on(
        SyncPoint::BeforeOperation,
        OpKind::StateRollback,
        Some(STATE),
        || fs.write_file(STATE, b"edited"),
    );
    let layout = layout();
    let store = StateStore::new(&fs, &layout, &NoSync);
    let base = load(&fs, &layout);
    let report = roll_back_with(&fs, &script, |ops| {
        ops.commit(&store, &base, &StateFile::default());
    });
    assert_eq!(
        report.state,
        StateRecovery::NotRestored(RecoveryFailureKind::Changed)
    );
    assert_eq!(fs.read(STATE).as_deref(), Some(&b"edited"[..]));
}
