//! Checks that the filesystem ports limit what each kind of caller can do
//! (SDS DD-1, DD-2, C9).
//!
//! These tests use `rosamta-testkit`, so they live here instead of in a
//! `#[cfg(test)]` module: a unit test would link a second copy of the core
//! types that the testkit types do not match.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use rosamta_core::diag::{Diagnostics, codes};
use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    Content, EntryKind, FsError, FsErrorKind, FsLockProbe, FsMutate, FsObserve, LockProbe,
    WriteLock,
};
use rosamta_testkit::{FaultFs, RecordingFs};

// Test doubles for services that do not exist yet. Each one holds only the
// capability the SDS gives the real service. Replace them with the real
// `QueryService`, `ApplyService::preview`, and `RecoveryManager::report_stale`
// once those are implemented.

/// Stands in for `QueryService` (C7), which receives only `&dyn FsObserve`.
struct QueryService<'a> {
    fs: &'a dyn FsObserve,
}

impl<'a> QueryService<'a> {
    fn new(fs: &'a dyn FsObserve) -> Self {
        Self { fs }
    }

    fn read_manifest_preview(&self, manifest: &HomePath) -> Result<String, FsError> {
        let (bytes, _observation) = self.fs.read_file(manifest, 4 * 1024 * 1024)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// Stands in for `ApplyService` (C6). It holds `&dyn FsMutate`, but `preview`
/// has no `&WriteLock`, so it cannot get a `BindProof` and can only observe.
struct ApplyService<'a> {
    fs: &'a dyn FsMutate,
}

impl<'a> ApplyService<'a> {
    fn new(fs: &'a dyn FsMutate) -> Self {
        Self { fs }
    }

    fn preview(&self, manifest: &HomePath) -> Result<usize, FsError> {
        let (bytes, _observation) = self.fs.read_file(manifest, 4 * 1024 * 1024)?;
        Ok(bytes.len())
    }
}

#[derive(Debug, PartialEq, Eq)]
enum StaleReport {
    None,
    ApplyInProgress,
    StaleBatchFound,
}

/// Stands in for `RecoveryManager::report_stale` (C6), which receives only
/// `&dyn FsObserve` and `&dyn FsLockProbe`.
fn report_stale(
    fs_obs: &dyn FsObserve,
    fs_probe: &dyn FsLockProbe,
    state_dir: &HomePath,
    txn_dir: &HomePath,
) -> Result<StaleReport, FsError> {
    let found = |dir: &HomePath| {
        let is_dir = fs_obs
            .inspect(dir, Content::Discard)
            .is_ok_and(|i| i.observation.kind() == Some(EntryKind::Directory));
        if is_dir {
            StaleReport::StaleBatchFound
        } else {
            StaleReport::None
        }
    };
    match fs_probe.probe(state_dir)? {
        LockProbe::HeldByWriter => Ok(StaleReport::ApplyInProgress),
        LockProbe::Absent => Ok(found(txn_dir)),
        // Keep the shared guard until the scan is done.
        LockProbe::Free(_shared_guard) => Ok(found(txn_dir)),
    }
}

#[test]
fn query_service_issues_zero_mutating_fs_calls() {
    let fs = RecordingFs::new();
    fs.seed_file(".local/share/rosamta/manifest.toml", b"[outputs]\n");
    let query = QueryService::new(&fs);
    let manifest = HomePath::parse(".local/share/rosamta/manifest.toml").unwrap();
    let text = query.read_manifest_preview(&manifest).unwrap();
    assert_eq!(text, "[outputs]\n");
    assert!(fs.mutating_calls().is_empty());
}

#[test]
fn apply_service_preview_issues_zero_mutating_calls() {
    let fs = RecordingFs::new();
    fs.seed_file(".local/share/rosamta/manifest.toml", b"[outputs]\n");
    let svc = ApplyService::new(&fs);
    let manifest = HomePath::parse(".local/share/rosamta/manifest.toml").unwrap();
    assert_eq!(svc.preview(&manifest).unwrap(), 10);
    assert!(fs.mutating_calls().is_empty());
}

#[test]
fn read_file_enforces_max_bytes_limit() {
    let fs = RecordingFs::new();
    fs.seed_file("big.conf", &[b'x'; 2048]);
    let path = HomePath::parse("big.conf").unwrap();
    let err = fs.read_file(&path, 1024).unwrap_err();
    assert_eq!(
        err.kind,
        FsErrorKind::TooLarge {
            limit: 1024,
            size: 2048
        }
    );
}

#[test]
fn report_stale_does_not_flag_batch_held_by_live_exclusive_lock() {
    let fs = RecordingFs::new();
    let state_dir = HomePath::parse(".local/state/rosamta").unwrap();
    let txn_dir = HomePath::parse(".local/state/rosamta/txn/20261201").unwrap();
    fs.seed_dir(txn_dir.as_str());
    fs.set_external_write_lock(true);

    let report = report_stale(&fs, &fs, &state_dir, &txn_dir).unwrap();
    assert_eq!(report, StaleReport::ApplyInProgress);
    assert!(fs.mutating_calls().is_empty());
}

#[test]
fn report_stale_flags_txn_when_no_exclusive_lock_held() {
    let fs = RecordingFs::new();
    let state_dir = HomePath::parse(".local/state/rosamta").unwrap();
    let txn_dir = HomePath::parse(".local/state/rosamta/txn/20261201").unwrap();
    fs.seed_dir(txn_dir.as_str());

    let report = report_stale(&fs, &fs, &state_dir, &txn_dir).unwrap();
    assert_eq!(report, StaleReport::StaleBatchFound);
    assert!(fs.mutating_calls().is_empty());
}

#[test]
fn fault_fs_decorated_lock_binds_to_inner_adapter() {
    let inner = RecordingFs::new();
    let decorated = FaultFs::new(&inner);
    let state_dir = HomePath::parse(".local/state/rosamta").unwrap();
    let target = HomePath::parse(".config/app.conf").unwrap();

    let lock = WriteLock::acquire(&decorated, &state_dir, &mut Diagnostics::new()).unwrap();
    let bound = lock.bind(&inner).unwrap();
    bound.append_line(&target, "ok").unwrap();
    assert_eq!(
        inner.mutating_calls(),
        vec![
            "lock_exclusive(.local/state/rosamta)",
            "append_line(.config/app.conf)"
        ]
    );
}

#[test]
fn bind_rejects_lock_from_other_fs_instance() {
    let fs_a = RecordingFs::new();
    let fs_b = RecordingFs::new();
    let state_dir = HomePath::parse(".local/state/rosamta").unwrap();

    let lock_from_a = WriteLock::acquire(&fs_a, &state_dir, &mut Diagnostics::new()).unwrap();
    let err = match lock_from_a.bind(&fs_b) {
        Ok(_) => panic!("expected ForeignLock"),
        Err(e) => e,
    };
    assert_eq!(err.kind, FsErrorKind::ForeignLock);
    assert!(fs_b.mutating_calls().is_empty());
}

#[test]
fn bind_rejects_new_instance_reusing_same_address() {
    let state_dir = HomePath::parse(".local/state/rosamta").unwrap();
    let mut slot = Some(RecordingFs::new());
    let lock =
        WriteLock::acquire(slot.as_ref().unwrap(), &state_dir, &mut Diagnostics::new()).unwrap();
    // Overwrite in place so the new RecordingFs occupies the same address (ABA).
    slot = Some(RecordingFs::new());
    let err = match lock.bind(slot.as_ref().unwrap()) {
        Ok(_) => panic!("expected ForeignLock on ABA address reuse"),
        Err(e) => e,
    };
    assert_eq!(err.kind, FsErrorKind::ForeignLock);
}

#[test]
fn bind_succeeds_after_fs_moved() {
    let state_dir = HomePath::parse(".local/state/rosamta").unwrap();
    let fs = RecordingFs::new();
    let lock = WriteLock::acquire(&fs, &state_dir, &mut Diagnostics::new()).unwrap();
    // Move `fs` to a new heap address after taking the lock.
    let moved = Box::new(fs);
    assert!(lock.bind(&*moved).is_ok());
}

#[test]
fn write_lock_can_be_reacquired_after_release() {
    let fs = RecordingFs::new();
    let state_dir = HomePath::parse(".local/state/rosamta").unwrap();
    let target = HomePath::parse(".config/app.conf").unwrap();

    let first = WriteLock::acquire(&fs, &state_dir, &mut Diagnostics::new()).unwrap();
    drop(first);

    let second = WriteLock::acquire(&fs, &state_dir, &mut Diagnostics::new()).unwrap();
    second
        .bind(&fs)
        .unwrap()
        .append_line(&target, "ok")
        .unwrap();
    assert_eq!(
        fs.mutating_calls(),
        vec![
            "lock_exclusive(.local/state/rosamta)",
            "lock_exclusive(.local/state/rosamta)",
            "append_line(.config/app.conf)"
        ]
    );
}

#[test]
fn write_lock_waits_for_shared_guard_from_probe() {
    let fs = RecordingFs::new();
    let state_dir = HomePath::parse(".local/state/rosamta").unwrap();
    fs.set_external_write_lock(false);

    let shared_guard = match fs.probe(&state_dir).unwrap() {
        LockProbe::Free(guard) => guard,
        _ => panic!("expected LockProbe::Free"),
    };
    let mut diags = Diagnostics::new();
    assert!(WriteLock::acquire(&fs, &state_dir, &mut diags).is_err());
    assert!(diags.contains(codes::LOCK_BUSY));
    assert!(fs.mutating_calls().is_empty());

    drop(shared_guard);
    assert!(WriteLock::acquire(&fs, &state_dir, &mut Diagnostics::new()).is_ok());
}
