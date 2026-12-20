//! Snapshots and rollback order (SDS §4.13, §6.6).
//!
//! Snapshots are copies named by sequence number in `txn/<batch>/`; which
//! target each one belongs to is kept in memory only, since a batch is only
//! rolled back by the process that ran it (§6.5).

use std::collections::BTreeMap;
use std::time::SystemTime;

use super::{
    Done, RecoveryFailure, RecoveryFailureKind, RecoveryReport, SnapshotId, StateRecovery,
};
use crate::diag::{Diagnostic, Diagnostics, Subject, codes};
use crate::journal::TempJournal;
use crate::layout::{BatchId, Layout};
use crate::path::HomePath;
use crate::ports::{
    BoundFs, Content, EntryKind, FsError, FsErrorKind, FsOp, NewMode, Observation, OpKind,
    OpOutcome, SecurityInfo, Sha256, Source, StagedTemp, StaleWhat, SyncHook, SyncPoint,
};
use crate::state::LoadedState;

/// How many `-n` suffixes `begin` tries before giving up.
const MAX_ATTEMPTS: u32 = 1000;

pub(super) struct Batch<'a> {
    bound: &'a BoundFs<'a>,
    layout: &'a Layout,
    sync: &'a dyn SyncHook,
    batch: BatchId,
    journal: TempJournal<'a>,
    done: Vec<Done>,
    snapshots: BTreeMap<SnapshotId, Snapshot>,
    next_seq: u32,
    /// The snapshot of the state file as first loaded; `None` when there
    /// was no state file.
    state_snapshot: Option<SnapshotId>,
}

struct Snapshot {
    /// The target the snapshot was taken of.
    origin: HomePath,
    /// `None` for a snapshot of permissions only.
    copy: Option<Copy>,
    /// The original permissions, or DACL on Windows.
    security: Option<SecurityInfo>,
}

struct Copy {
    at: Observation,
    sha256: Sha256,
}

pub(super) fn begin<'a>(
    bound: &'a BoundFs<'a>,
    layout: &'a Layout,
    sync: &'a dyn SyncHook,
    started_at: SystemTime,
    state: &LoadedState,
) -> Result<Batch<'a>, FsError> {
    let fs = bound.observe();
    let exists = |at: &HomePath| -> Result<bool, FsError> {
        Ok(fs
            .inspect(at, Content::Discard)?
            .observation
            .kind()
            .is_some())
    };
    for attempt in 1..=MAX_ATTEMPTS {
        // One ID names both directories, so neither may exist (§4.13).
        let id = BatchId::from_start(started_at, attempt);
        if exists(&layout.txn_dir(&id))? || exists(&layout.backup_dir(&id))? {
            continue;
        }
        let journal = TempJournal::open(bound, layout.state(), id.as_str())?;
        if *journal.dir() != layout.txn_dir(&id) {
            // The name was taken between the check and the create.
            journal.finish(&mut Diagnostics::new());
            continue;
        }
        let mut batch = Batch {
            bound,
            layout,
            sync,
            batch: id,
            journal,
            done: Vec::new(),
            snapshots: BTreeMap::new(),
            next_seq: 1,
            state_snapshot: None,
        };
        if state.observation.kind().is_some() {
            match batch.capture_copy(&state.observation, OpKind::StateCapture) {
                Ok(snapshot) => batch.state_snapshot = Some(snapshot),
                Err(err) => {
                    // Nothing changed yet: only the batch directory to drop.
                    batch.journal.finish(&mut Diagnostics::new());
                    return Err(err);
                }
            }
        }
        return Ok(batch);
    }
    Err(FsError::new(
        FsErrorKind::AlreadyExists,
        Layout::txn_root(layout.state()),
    ))
}

pub(super) fn batch<'b>(batch: &'b Batch<'_>) -> &'b BatchId {
    &batch.batch
}

pub(super) fn temp_name(batch: &mut Batch<'_>, at: &HomePath) -> Result<StagedTemp, FsError> {
    batch.journal.stage(at)
}

pub(super) fn capture(
    batch: &mut Batch<'_>,
    expect: &Observation,
    content: bool,
) -> Result<SnapshotId, FsError> {
    if content {
        return batch.capture_copy(expect, OpKind::Capture);
    }
    let version = expect.version().ok_or_else(|| {
        let kind = expect
            .kind()
            .map_or(FsErrorKind::NotFound, FsErrorKind::NotRegular);
        FsError::new(kind, expect.at.clone())
    })?;
    Ok(batch.store(Snapshot {
        origin: expect.at.clone(),
        copy: None,
        security: version.mode.map(SecurityInfo::unix_mode),
    }))
}

pub(super) fn record(batch: &mut Batch<'_>, done: Done) {
    batch.done.push(done);
}

pub(super) fn rollback(mut batch: Batch<'_>, diags: &mut Diagnostics) -> RecoveryReport {
    let done = std::mem::take(&mut batch.done);
    let state_result = done.iter().rev().find_map(|d| match d {
        Done::StateCommitted { result } => Some(result),
        _ => None,
    });
    let targets: Vec<&Done> = done
        .iter()
        .rev()
        .filter(|d| !matches!(d, Done::StateCommitted { .. }))
        .collect();

    let (op, at) = match targets.first() {
        Some(first) => batch.describe(first),
        None => (OpKind::StateRollback, batch.layout.state_file()),
    };
    batch.sync.reach(SyncPoint::BeforeRollback, op, Some(&at));

    let mut failures = Vec::new();
    for item in targets {
        if let Err(failure) = batch.revert(item, diags) {
            failures.push(failure);
        }
    }
    let state = match state_result {
        None => StateRecovery::Untouched,
        Some(result) => match batch.revert_state(result) {
            Ok(()) => StateRecovery::Restored,
            Err(kind) => StateRecovery::NotRestored(kind),
        },
    };
    batch.remove_empty_backups(diags);
    batch.journal.finish(diags);
    RecoveryReport { failures, state }
}

pub(super) fn finish(batch: Batch<'_>, diags: &mut Diagnostics) {
    batch.journal.finish(diags);
}

impl Batch<'_> {
    fn store(&mut self, snapshot: Snapshot) -> SnapshotId {
        let id = SnapshotId::new(self.next_seq);
        self.next_seq += 1;
        self.snapshots.insert(id, snapshot);
        id
    }

    /// §6.5 steps 1–3: copy through the bound read, compare what was
    /// actually read with the observed version, and confirm the path.
    fn capture_copy(&mut self, expect: &Observation, kind: OpKind) -> Result<SnapshotId, FsError> {
        let into = self
            .layout
            .txn_dir(&self.batch)
            .join_known(&self.next_seq.to_string());
        // A failed attempt may leave its name taken; never reuse it.
        self.next_seq += 1;
        let prepared = self.bound.prepare(FsOp::Capture {
            expect,
            into: &into,
        })?;
        self.sync
            .reach(SyncPoint::BeforeCapture, kind, Some(&expect.at));
        let executed = prepared.execute()?;
        self.sync
            .reach(SyncPoint::AfterCapture, kind, Some(&expect.at));
        let outcome = executed.confirm()?;
        let info = outcome
            .captured
            .ok_or_else(|| FsError::new(FsErrorKind::Io, into.clone()))?;
        let want = expect.version();
        let mode_changed = match (want.and_then(|v| v.mode), info.security.mode()) {
            (Some(observed), Some(read)) => observed != read,
            _ => false,
        };
        if want.map(|v| v.sha256) != Some(info.sha256) || mode_changed {
            self.discard(&info.copy);
            return Err(FsError::new(
                FsErrorKind::Stale(StaleWhat::Version),
                expect.at.clone(),
            ));
        }
        let id = SnapshotId::new(self.next_seq - 1);
        self.snapshots.insert(
            id,
            Snapshot {
                origin: expect.at.clone(),
                copy: Some(Copy {
                    at: info.copy,
                    sha256: info.sha256,
                }),
                security: Some(info.security),
            },
        );
        Ok(id)
    }

    /// Deletes a copy that will not be used (A16). On failure it stays
    /// until the batch directory is removed.
    fn discard(&mut self, copy: &Observation) {
        let Ok(temp) = self.journal.stage(&copy.at) else {
            return;
        };
        let _ = run_plain(
            self.bound,
            FsOp::DeleteFile {
                expect: copy,
                temp: &temp,
            },
        );
    }

    /// The prepare–execute–confirm of a rollback step with its
    /// synchronization points.
    fn run(&self, op: FsOp<'_>, kind: OpKind, at: &HomePath) -> Result<OpOutcome, FsError> {
        let prepared = self.bound.prepare(op)?;
        self.sync.reach(SyncPoint::BeforeOperation, kind, Some(at));
        let executed = prepared.execute()?;
        self.sync.reach(SyncPoint::AfterOperation, kind, Some(at));
        executed.confirm()
    }

    /// The operation kind and path of a rollback step.
    fn describe(&self, done: &Done) -> (OpKind, HomePath) {
        match done {
            Done::Created { result } => (OpKind::RevertCreate, result.at.clone()),
            Done::Replaced { result, .. } | Done::LinkTakenOver { result, .. } => {
                (OpKind::RevertReplace, result.at.clone())
            }
            Done::Deleted { parent, snapshot } => (
                OpKind::RevertDelete,
                self.snapshots
                    .get(snapshot)
                    .map_or_else(|| parent.at.clone(), |s| s.origin.clone()),
            ),
            Done::ModeChanged { result, .. } => (OpKind::RevertSetMode, result.at.clone()),
            Done::DirCreated { result } => (OpKind::RevertRemoveDir, result.at.clone()),
            Done::StateCommitted { result } => (OpKind::StateRollback, result.at.clone()),
        }
    }

    /// Undoes one operation per the §6.6 table. Each step is bound to the
    /// observation of what this batch left there.
    #[allow(
        clippy::result_large_err,
        reason = "called once per item; the failure moves straight into the report"
    )]
    fn revert(&mut self, done: &Done, diags: &mut Diagnostics) -> Result<(), RecoveryFailure> {
        let (kind, at) = self.describe(done);
        let fail = |reason: RecoveryFailureKind, backup: Option<&Observation>| RecoveryFailure {
            at: at.clone(),
            reason,
            backup: backup.map(|b| b.at.clone()),
        };
        match done {
            Done::Created { result } => {
                let temp = self.stage(&at).map_err(|r| fail(r, None))?;
                self.run(
                    FsOp::DeleteFile {
                        expect: result,
                        temp: &temp,
                    },
                    kind,
                    &at,
                )
                .map_err(|e| fail(classify(e, None), None))?;
            }
            Done::Replaced {
                result,
                snapshot,
                backup,
            } => {
                let backup = backup.as_ref();
                let (copy, mode) = self
                    .usable_copy(*snapshot, &at)
                    .map_err(|r| fail(r, backup))?;
                let temp = self.stage(&at).map_err(|r| fail(r, backup))?;
                self.run(
                    FsOp::ReplaceFile {
                        expect: result,
                        content: Source::Snapshot { copy: &copy },
                        mode,
                        temp: &temp,
                    },
                    kind,
                    &at,
                )
                .map_err(|e| fail(classify(e, Some(&copy.at)), backup))?;
                if let Some(backup) = backup {
                    self.remove_backup(backup, diags);
                }
            }
            Done::LinkTakenOver { result, backup } => {
                self.run(
                    FsOp::RestoreLink {
                        backup,
                        expect: result,
                    },
                    kind,
                    &at,
                )
                .map_err(|e| fail(classify(e, None), Some(backup)))?;
            }
            Done::Deleted { parent, snapshot } => {
                let expect = deleted_location(parent, &at)
                    .ok_or_else(|| fail(RecoveryFailureKind::Changed, None))?;
                let (copy, mode) = self
                    .usable_copy(*snapshot, &at)
                    .map_err(|r| fail(r, None))?;
                let temp = self.stage(&at).map_err(|r| fail(r, None))?;
                self.run(
                    FsOp::CreateFile {
                        expect: &expect,
                        content: Source::Snapshot { copy: &copy },
                        mode,
                        temp: &temp,
                    },
                    kind,
                    &at,
                )
                .map_err(|e| fail(classify(e, Some(&copy.at)), None))?;
            }
            Done::ModeChanged { result, snapshot } => {
                let mode = self
                    .snapshots
                    .get(snapshot)
                    .and_then(|s| s.security.as_ref())
                    .and_then(SecurityInfo::mode)
                    .ok_or_else(|| {
                        let err = FsError::new(FsErrorKind::Unsupported, at.clone());
                        fail(RecoveryFailureKind::Fs(err), None)
                    })?;
                self.run(
                    FsOp::SetMode {
                        expect: result,
                        mode,
                    },
                    kind,
                    &at,
                )
                .map_err(|e| fail(classify(e, None), None))?;
            }
            Done::DirCreated { result } => {
                self.check_dir(result).map_err(|r| fail(r, None))?;
                self.run(FsOp::RemoveDir { expect: result }, kind, &at)
                    .map_err(|e| fail(classify(e, None), None))?;
            }
            // Handled last, by `revert_state`.
            Done::StateCommitted { .. } => {}
        }
        Ok(())
    }

    /// The state file goes back to the snapshot taken by `begin`, or is
    /// deleted when there was none (§6.6, A25).
    fn revert_state(&mut self, result: &Observation) -> Result<(), RecoveryFailureKind> {
        let at = &result.at;
        let kind = OpKind::StateRollback;
        match self.state_snapshot {
            Some(snapshot) => {
                let (copy, mode) = self.usable_copy(snapshot, at)?;
                let temp = self.stage(at)?;
                self.run(
                    FsOp::ReplaceFile {
                        expect: result,
                        content: Source::Snapshot { copy: &copy },
                        mode,
                        temp: &temp,
                    },
                    kind,
                    at,
                )
                .map_err(|e| classify(e, Some(&copy.at)))?;
            }
            None => {
                let temp = self.stage(at)?;
                self.run(
                    FsOp::DeleteFile {
                        expect: result,
                        temp: &temp,
                    },
                    kind,
                    at,
                )
                .map_err(|e| classify(e, None))?;
            }
        }
        Ok(())
    }

    fn stage(&mut self, at: &HomePath) -> Result<StagedTemp, RecoveryFailureKind> {
        self.journal.stage(at).map_err(|e| classify(e, None))
    }

    /// The copy of `snapshot` and the permissions to restore, after
    /// checking that the copy still has the SHA-256 it was captured with
    /// (A16). The platform checks it again while reading.
    fn usable_copy(
        &self,
        snapshot: SnapshotId,
        at: &HomePath,
    ) -> Result<(Observation, NewMode), RecoveryFailureKind> {
        let missing = || RecoveryFailureKind::Fs(FsError::new(FsErrorKind::Io, at.clone()));
        let snapshot = self.snapshots.get(&snapshot).ok_or_else(missing)?;
        let copy = snapshot.copy.as_ref().ok_or_else(missing)?;
        let now = match self.bound.observe().inspect(&copy.at.at, Content::Discard) {
            Ok(inspection) => inspection.observation,
            Err(err) => return Err(classify(err, Some(&copy.at.at))),
        };
        if now.id() != copy.at.id() || now.version().map(|v| v.sha256) != Some(copy.sha256) {
            return Err(RecoveryFailureKind::SnapshotMismatch);
        }
        let mode = match &snapshot.security {
            Some(security) => NewMode::Restore(security.clone()),
            None => NewMode::Default,
        };
        Ok((copy.at.clone(), mode))
    }

    /// A directory this batch created is removed only while it is the same
    /// directory and empty.
    fn check_dir(&self, result: &Observation) -> Result<(), RecoveryFailureKind> {
        let fs = self.bound.observe();
        let now = fs
            .inspect(&result.at, Content::Discard)
            .map_err(|e| classify(e, None))?
            .observation;
        if now.id() != result.id() || now.parents != result.parents {
            return Err(RecoveryFailureKind::Changed);
        }
        let entries = fs.list_dir(&result.at).map_err(|e| classify(e, None))?;
        if !entries.is_empty() {
            return Err(RecoveryFailureKind::DirNotEmpty);
        }
        Ok(())
    }

    /// The original is back in place, so its takeover backup goes (§5.12).
    fn remove_backup(&mut self, backup: &Observation, diags: &mut Diagnostics) {
        let removed = self.journal.stage(&backup.at).and_then(|temp| {
            run_plain(
                self.bound,
                FsOp::DeleteFile {
                    expect: backup,
                    temp: &temp,
                },
            )
        });
        if let Err(err) = removed {
            cleanup_warning(
                diags,
                &backup.at,
                format!("cannot remove the backup {}: {err}", backup.at),
            );
        }
    }

    /// Removes `backups/<batch>/` when only empty directories are left in
    /// it; any file in it is a backup the user may need.
    fn remove_empty_backups(&self, diags: &mut Diagnostics) {
        let fs = self.bound.observe();
        let root = self.layout.backup_dir(&self.batch);
        match fs.inspect(&root, Content::Discard) {
            Ok(inspection) if inspection.observation.kind() == Some(EntryKind::Directory) => {}
            _ => return,
        }
        let listing = match fs.list_tree(&root) {
            Ok(listing) => listing,
            Err(err) => {
                cleanup_warning(diags, &root, format!("cannot list {root}: {err}"));
                return;
            }
        };
        if listing
            .entries
            .values()
            .any(|entry| entry.kind != EntryKind::Directory)
        {
            return;
        }
        let mut dirs: Vec<HomePath> = listing
            .entries
            .keys()
            .filter_map(|rel| HomePath::parse(&format!("{}/{rel}", root.as_str())).ok())
            .collect();
        dirs.sort_by_key(|dir| std::cmp::Reverse(dir.depth()));
        dirs.push(root);
        for dir in dirs {
            let removed = fs.inspect(&dir, Content::Discard).and_then(|inspection| {
                run_plain(
                    self.bound,
                    FsOp::RemoveDir {
                        expect: &inspection.observation,
                    },
                )
            });
            if let Err(err) = removed {
                cleanup_warning(diags, &dir, format!("cannot remove {dir}: {err}"));
                return;
            }
        }
    }
}

/// A bound operation with no synchronization point: cleanup of rosamta's
/// own files in the private state directory.
fn run_plain(bound: &BoundFs<'_>, op: FsOp<'_>) -> Result<OpOutcome, FsError> {
    bound.prepare(op)?.execute()?.confirm()
}

/// Where a deleted target was. `parent` is the observation the delete left
/// at the target (missing, with its parent chain), or that of the parent
/// directory itself; both name the same location.
fn deleted_location(parent: &Observation, at: &HomePath) -> Option<Observation> {
    if parent.at == *at {
        return Some(parent.clone());
    }
    Observation::under(parent, at.file_name()).filter(|expect| expect.at == *at)
}

/// The §4.13 reason for a failed rollback step. An error about the
/// snapshot copy is a snapshot mismatch (A16); a location that is taken is
/// occupied (A22); any other observation that no longer holds is a change.
fn classify(err: FsError, copy: Option<&HomePath>) -> RecoveryFailureKind {
    let about_copy = copy == Some(&err.at);
    match err.kind {
        FsErrorKind::Stale(_) | FsErrorKind::NotFound | FsErrorKind::NotRegular(_)
            if about_copy =>
        {
            RecoveryFailureKind::SnapshotMismatch
        }
        FsErrorKind::AlreadyExists | FsErrorKind::Stale(StaleWhat::Occupied) => {
            RecoveryFailureKind::Occupied
        }
        FsErrorKind::Stale(_) | FsErrorKind::NotFound => RecoveryFailureKind::Changed,
        _ => RecoveryFailureKind::Fs(err),
    }
}

fn cleanup_warning(diags: &mut Diagnostics, at: &HomePath, message: String) {
    diags.warning(
        Diagnostic::new(codes::APPLY_CLEANUP, message).with_subject(Subject::Path(at.clone())),
    );
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::ports::FileId;

    fn p(text: &str) -> HomePath {
        HomePath::parse(text).unwrap()
    }

    #[test]
    fn errors_map_to_fixed_reasons() {
        let stale = |what, at: &str| FsError::new(FsErrorKind::Stale(what), p(at));
        let copy = p(".local/state/rosamta/txn/b/1");
        assert_eq!(
            classify(stale(StaleWhat::Version, copy.as_str()), Some(&copy)),
            RecoveryFailureKind::SnapshotMismatch
        );
        assert_eq!(
            classify(stale(StaleWhat::Version, ".x"), Some(&copy)),
            RecoveryFailureKind::Changed
        );
        assert_eq!(
            classify(stale(StaleWhat::Occupied, ".x"), None),
            RecoveryFailureKind::Occupied
        );
        assert_eq!(
            classify(FsError::new(FsErrorKind::AlreadyExists, p(".x")), None),
            RecoveryFailureKind::Occupied
        );
        let denied = FsError::new(FsErrorKind::PermissionDenied, p(".x"));
        assert_eq!(
            classify(denied.clone(), None),
            RecoveryFailureKind::Fs(denied)
        );
    }

    #[test]
    fn deleted_locations_accept_the_result_or_the_parent() {
        let dir = Observation::present_for_tests(
            p(".config"),
            vec![],
            FileId::unix(1, 5),
            EntryKind::Directory,
        );
        let target = p(".config/app");
        let under = deleted_location(&dir, &target).unwrap();
        assert_eq!(under.at, target);
        assert_eq!(under.parents, vec![FileId::unix(1, 5)]);
        let missing = Observation::missing_for_tests(target.clone(), vec![FileId::unix(1, 5)]);
        assert_eq!(deleted_location(&missing, &target), Some(missing));
        assert_eq!(deleted_location(&dir, &p(".other/app")), None);
    }
}
