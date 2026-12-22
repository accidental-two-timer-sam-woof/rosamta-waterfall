//! The per-item operations and the six steps of §6.6 (SDS §4.14).

use std::collections::BTreeMap;
use std::time::SystemTime;

use super::{
    ApplyOutcome, ApplyReport, ApprovedPlan, ExecError, ExecErrorKind, Executor, ItemResult,
    ItemStatus,
};
use crate::diag::Diagnostics;
use crate::path::HomePath;
use crate::plan::{Action, Disposition, PlanItem, RecordChange, RetainReason};
use crate::ports::{
    Applied, BoundFs, Content, EntryKind, EntryState, FsError, FsErrorKind, FsObserve, FsOp,
    NewMode, Observation, OpKind, OpOutcome, PersistentId, Source, StaleWhat, SyncHook, SyncPoint,
    Version, WriteLock,
};
use crate::recovery::{
    Done, RecoveryFailure, RecoveryFailureKind, RecoveryManager, RecoveryReport, StateRecovery,
};
use crate::state::{ManagedOutputRecord, StateFile};

type ExecResult<T> = Result<T, Box<ExecError>>;

/// An operation that took effect but failed before it could be recorded
/// (`Applied::Yes`), so rollback cannot undo it.
enum Unrecovered {
    State(RecoveryFailureKind),
    Target(RecoveryFailure),
}

/// Why rollback cannot undo `err`; `None` unless the operation took effect.
fn unrecovered_reason(err: &FsError) -> Option<RecoveryFailureKind> {
    (err.applied == Applied::Yes).then(|| match &err.kind {
        FsErrorKind::Stale(_) => RecoveryFailureKind::Changed,
        _ => RecoveryFailureKind::Fs(err.clone()),
    })
}

/// Turns a failed operation on `at` into an item error, remembering it in
/// `unrecovered` when the operation took effect and cannot be undone.
fn op_error(
    idx: usize,
    unrecovered: &mut Option<RecoveryFailure>,
    at: &HomePath,
    backup: Option<&HomePath>,
    err: FsError,
) -> Box<ExecError> {
    if let Some(reason) = unrecovered_reason(&err) {
        *unrecovered = Some(RecoveryFailure {
            at: at.clone(),
            reason,
            backup: backup.cloned(),
        });
    }
    item_fs_error(idx, err)
}

/// What Step 2 did for one plan item, needed for Steps 3–5 and rollback
/// status mapping.
enum ExecutedItem {
    Retained(RetainReason),
    Written {
        result: Observation,
        written: Option<Version>,
        backup: Option<HomePath>,
        created_dirs: Vec<HomePath>,
    },
    Deleted {
        result: Observation,
    },
    Unchanged,
}

impl ExecutedItem {
    fn backup(&self) -> Option<&HomePath> {
        match self {
            Self::Written { backup, .. } => backup.as_ref(),
            _ => None,
        }
    }

    fn observation<'a>(&'a self, planned: &'a Observation) -> &'a Observation {
        match self {
            Self::Written { result, .. } | Self::Deleted { result } => result,
            Self::Unchanged | Self::Retained(_) => planned,
        }
    }

    fn has_failure_in(&self, target: &HomePath, recovery: &RecoveryReport) -> bool {
        let matches = |path: &HomePath| recovery.failures.iter().any(|f| f.at == *path);
        if matches(target) {
            return true;
        }
        if let Self::Written { created_dirs, .. } = self {
            return created_dirs.iter().any(matches);
        }
        false
    }
}

pub(super) fn execute(
    executor: &Executor<'_>,
    lock: &WriteLock,
    plan: ApprovedPlan,
    started_at: SystemTime,
    diags: &mut Diagnostics,
) -> ApplyReport {
    let items = plan.plan().items();
    let state_base = plan.state_base();
    let state_path = executor.state.path();

    // Bind the lock before touching any file (§4.14).
    let bound = match lock.bind(executor.fs) {
        Ok(bound) => bound,
        Err(err) => {
            let error = ExecError {
                item: None,
                at: err.at.clone(),
                kind: fs_error_kind(err),
            };
            return build_failed_report(items, &[], None, error, None);
        }
    };

    // Determine whether we need a RecoveryManager batch (§4.14):
    // only when at least one target is mutated or the state file will change.
    let needs_mutation = items.iter().any(mutates_fs);
    let needs_batch = if needs_mutation {
        true
    } else {
        match build_readonly_state(bound.observe(), &state_base.file, items) {
            Ok(new_state) => new_state.to_bytes() != state_base.file.to_bytes(),
            Err(error) => return build_failed_report(items, &[], None, *error, None),
        }
    };

    // Step 1: Begin batch (snapshot state file if present).
    let mut rm = if needs_batch {
        match RecoveryManager::begin(
            &bound,
            executor.layout,
            executor.sync,
            started_at,
            state_base,
        ) {
            Ok(rm) => Some(rm),
            Err(err) => {
                let error = state_fs_error(err, &state_path);
                return build_failed_report(items, &[], None, *error, None);
            }
        }
    } else {
        None
    };

    // Step 2: Process items in plan order.
    let mut executed: Vec<ExecutedItem> = Vec::with_capacity(items.len());
    let mut created_dirs: BTreeMap<HomePath, Observation> = BTreeMap::new();

    for (idx, item) in items.iter().enumerate() {
        let mut unrecovered = None;
        let outcome = run_item(
            executor,
            &bound,
            rm.as_mut(),
            item,
            idx,
            &mut created_dirs,
            &mut unrecovered,
        );
        match outcome {
            Ok(done_item) => executed.push(done_item),
            Err(error) => {
                let unrecovered = unrecovered.map(Unrecovered::Target);
                return rollback_and_report(items, &executed, rm, *error, unrecovered, diags);
            }
        }
    }

    // Step 3: Pre-commit recheck.
    executor.sync.reach(
        SyncPoint::BeforeRecheck,
        OpKind::StateCommit,
        Some(&state_path),
    );
    if let Err(error) = recheck_all(
        bound.observe(),
        items,
        &executed,
        &state_path,
        &state_base.observation,
        &created_dirs,
    ) {
        return rollback_and_report(items, &executed, rm, *error, None, diags);
    }

    // Step 4: Commit state if changed.
    let new_state = match build_new_state(bound.observe(), &state_base.file, items, &executed) {
        Ok(state) => state,
        Err(error) => {
            return rollback_and_report(items, &executed, rm, *error, None, diags);
        }
    };

    let mut committed_state_obs: Option<Observation> = None;
    if new_state.to_bytes() != state_base.file.to_bytes() {
        let Some(rm_ref) = rm.as_mut() else {
            let error = ExecError {
                item: None,
                at: state_path,
                kind: ExecErrorKind::Fs(FsError::new(FsErrorKind::Io, executor.state.path())),
            };
            return rollback_and_report(items, &executed, rm, error, None, diags);
        };
        executor.sync.reach(
            SyncPoint::BeforeCommit,
            OpKind::StateCommit,
            Some(&state_path),
        );
        let temp = match rm_ref.temp_name(&state_path) {
            Ok(temp) => temp,
            Err(err) => {
                let error = ExecError {
                    item: None,
                    at: err.at.clone(),
                    kind: fs_error_kind(err),
                };
                return rollback_and_report(items, &executed, rm, error, None, diags);
            }
        };
        match executor.state.commit(&bound, state_base, &new_state, temp) {
            Ok(committed) => {
                rm_ref.record(Done::StateCommitted {
                    result: committed.observation.clone(),
                });
                committed_state_obs = Some(committed.observation);
            }
            Err(err) => {
                let unrecovered = unrecovered_reason(&err).map(Unrecovered::State);
                let error = state_commit_error(err, &state_path);
                return rollback_and_report(items, &executed, rm, error, unrecovered, diags);
            }
        }
    }

    // Step 5: Completion recheck.
    executor.sync.reach(
        SyncPoint::BeforeCompletion,
        OpKind::StateCommit,
        Some(&state_path),
    );
    let expected_state = committed_state_obs
        .as_ref()
        .unwrap_or(&state_base.observation);
    if let Err(error) = recheck_all(
        bound.observe(),
        items,
        &executed,
        &state_path,
        expected_state,
        &created_dirs,
    ) {
        return rollback_and_report(items, &executed, rm, *error, None, diags);
    }

    // Step 6: Finish (clean up journal/txn dir) and build report.
    let batch = rm.as_ref().map(|r| r.batch().clone());
    if let Some(rm) = rm {
        rm.finish(diags);
    }
    let results = items
        .iter()
        .zip(&executed)
        .map(|(item, exec)| {
            let status = match exec {
                ExecutedItem::Retained(reason) => ItemStatus::Retained(*reason),
                _ => ItemStatus::Done,
            };
            ItemResult {
                output: item.output.clone(),
                target: item.target.clone(),
                action: item.action,
                status,
                backup: exec.backup().cloned(),
            }
        })
        .collect();

    ApplyReport {
        batch,
        items: results,
        failure: None,
        recovery: None,
    }
}

pub(super) fn outcome(report: &ApplyReport) -> ApplyOutcome {
    if report.failure.is_some() {
        let clean = report.recovery.as_ref().is_none_or(|r| {
            r.failures.is_empty() && !matches!(r.state, StateRecovery::NotRestored(_))
        });
        return if clean {
            ApplyOutcome::RolledBack
        } else {
            ApplyOutcome::RollbackFailed
        };
    }
    let mut done = 0;
    let mut retained = 0;
    for item in &report.items {
        match item.status {
            ItemStatus::Done => done += 1,
            ItemStatus::Retained(_) => retained += 1,
            _ => {}
        }
    }
    ApplyOutcome::from_counts(done, retained)
}

/// Whether `item` will perform a filesystem mutation on its target.
fn mutates_fs(item: &PlanItem) -> bool {
    if matches!(item.disposition, Disposition::Retain(_)) {
        return false;
    }
    match item.action {
        Action::Create | Action::Update => true,
        Action::Delete => item.observation.kind().is_some(),
        Action::Unchanged => false,
    }
}

/// Runs the §4.14 operation sequence for one plan item.
fn run_item(
    executor: &Executor<'_>,
    bound: &BoundFs<'_>,
    rm: Option<&mut RecoveryManager<'_>>,
    item: &PlanItem,
    idx: usize,
    created_dirs: &mut BTreeMap<HomePath, Observation>,
    unrecovered: &mut Option<RecoveryFailure>,
) -> ExecResult<ExecutedItem> {
    if let Disposition::Retain(reason) = item.disposition {
        return Ok(ExecutedItem::Retained(reason));
    }

    match item.action {
        Action::Unchanged => {
            if item.observation.kind().is_none() {
                Ok(ExecutedItem::Deleted {
                    result: item.observation.clone(),
                })
            } else {
                Ok(ExecutedItem::Unchanged)
            }
        }
        Action::Delete if item.observation.kind().is_none() => Ok(ExecutedItem::Deleted {
            result: item.observation.clone(),
        }),
        Action::Create => {
            let rm = require_rm(rm, idx, &item.target)?;
            run_create(
                bound,
                executor.sync,
                rm,
                item,
                idx,
                created_dirs,
                unrecovered,
            )
        }
        Action::Update => {
            let rm = require_rm(rm, idx, &item.target)?;
            if item.disposition == Disposition::Takeover {
                run_takeover(executor, bound, rm, item, idx, unrecovered)
            } else {
                run_update(bound, executor.sync, rm, item, idx, unrecovered)
            }
        }
        Action::Delete => {
            let rm = require_rm(rm, idx, &item.target)?;
            run_delete(bound, executor.sync, rm, item, idx, unrecovered)
        }
    }
}

fn run_create(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    rm: &mut RecoveryManager<'_>,
    item: &PlanItem,
    idx: usize,
    created_dirs: &mut BTreeMap<HomePath, Observation>,
    unrecovered: &mut Option<RecoveryFailure>,
) -> ExecResult<ExecutedItem> {
    let desired = item
        .desired
        .as_ref()
        .ok_or_else(|| io_exec_error(Some(idx), &item.target))?;

    // Create missing parent directories from shallowest to deepest.
    let ancestors = item.target.ancestors_and_self();
    let parent_count = ancestors.len().saturating_sub(1);
    let mut current_parents = item.observation.parents.clone();
    let mut item_dirs = Vec::new();

    for dir_path in &ancestors[current_parents.len()..parent_count] {
        if let Some(existing) = created_dirs.get(dir_path)
            && let Some(id) = existing.id()
        {
            current_parents.push(id);
            continue;
        }
        let dir_expect = Observation {
            at: dir_path.clone(),
            parents: current_parents.clone(),
            entry: EntryState::Missing { blocker: None },
        };
        let outcome = run_op(
            bound,
            sync,
            FsOp::CreateDir {
                expect: &dir_expect,
                private: false,
            },
            OpKind::CreateDir,
            dir_path,
        )
        .map_err(|e| op_error(idx, unrecovered, dir_path, None, e))?;
        let dir_obs = outcome.result;
        let dir_id = dir_obs
            .id()
            .ok_or_else(|| io_exec_error(Some(idx), dir_path))?;
        rm.record(Done::DirCreated {
            result: dir_obs.clone(),
        });
        created_dirs.insert(dir_path.clone(), dir_obs);
        item_dirs.push(dir_path.clone());
        current_parents.push(dir_id);
    }

    let file_expect = Observation {
        at: item.target.clone(),
        parents: current_parents,
        entry: EntryState::Missing { blocker: None },
    };
    let temp = rm
        .temp_name(&item.target)
        .map_err(|e| item_fs_error(idx, e))?;
    let mode = match desired.metadata().mode {
        Some(perm) => NewMode::Declared(u32::from(perm.bits())),
        None => NewMode::Default,
    };
    let outcome = run_op(
        bound,
        sync,
        FsOp::CreateFile {
            expect: &file_expect,
            content: Source::Bytes(desired.bytes()),
            mode,
            temp: &temp,
        },
        OpKind::Create,
        &item.target,
    )
    .map_err(|e| op_error(idx, unrecovered, &item.target, None, e))?;

    rm.record(Done::Created {
        result: outcome.result.clone(),
    });
    check_written_sha256(
        idx,
        &item.target,
        outcome.written,
        desired.metadata().sha256,
    )?;

    Ok(ExecutedItem::Written {
        result: outcome.result,
        written: outcome.written,
        backup: None,
        created_dirs: item_dirs,
    })
}

fn run_update(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    rm: &mut RecoveryManager<'_>,
    item: &PlanItem,
    idx: usize,
    unrecovered: &mut Option<RecoveryFailure>,
) -> ExecResult<ExecutedItem> {
    let desired = item
        .desired
        .as_ref()
        .ok_or_else(|| io_exec_error(Some(idx), &item.target))?;
    let mode_only = item.observation.version().map(|v| v.sha256) == Some(desired.metadata().sha256);

    if mode_only {
        let perm = desired
            .metadata()
            .mode
            .ok_or_else(|| io_exec_error(Some(idx), &item.target))?;
        let snapshot = rm
            .capture(&item.observation, false)
            .map_err(|e| item_fs_error(idx, e))?;
        let outcome = run_op(
            bound,
            sync,
            FsOp::SetMode {
                expect: &item.observation,
                mode: u32::from(perm.bits()),
            },
            OpKind::SetMode,
            &item.target,
        )
        .map_err(|e| op_error(idx, unrecovered, &item.target, None, e))?;
        rm.record(Done::ModeChanged {
            result: outcome.result.clone(),
            snapshot,
        });
        return Ok(ExecutedItem::Written {
            written: outcome.result.version(),
            result: outcome.result,
            backup: None,
            created_dirs: Vec::new(),
        });
    }

    let snapshot = rm
        .capture(&item.observation, true)
        .map_err(|e| item_fs_error(idx, e))?;
    let temp = rm
        .temp_name(&item.target)
        .map_err(|e| item_fs_error(idx, e))?;
    let mode = match desired.metadata().mode {
        Some(perm) => NewMode::Declared(u32::from(perm.bits())),
        None => NewMode::KeepExisting,
    };
    let outcome = run_op(
        bound,
        sync,
        FsOp::ReplaceFile {
            expect: &item.observation,
            content: Source::Bytes(desired.bytes()),
            mode,
            temp: &temp,
        },
        OpKind::Replace,
        &item.target,
    )
    .map_err(|e| op_error(idx, unrecovered, &item.target, None, e))?;

    rm.record(Done::Replaced {
        result: outcome.result.clone(),
        snapshot,
        backup: None,
    });
    check_written_sha256(
        idx,
        &item.target,
        outcome.written,
        desired.metadata().sha256,
    )?;

    Ok(ExecutedItem::Written {
        result: outcome.result,
        written: outcome.written,
        backup: None,
        created_dirs: Vec::new(),
    })
}

fn run_takeover(
    executor: &Executor<'_>,
    bound: &BoundFs<'_>,
    rm: &mut RecoveryManager<'_>,
    item: &PlanItem,
    idx: usize,
    unrecovered: &mut Option<RecoveryFailure>,
) -> ExecResult<ExecutedItem> {
    let desired = item
        .desired
        .as_ref()
        .ok_or_else(|| io_exec_error(Some(idx), &item.target))?;
    let backup_path = join_relative(&executor.layout.backup_dir(rm.batch()), &item.target)
        .map_err(|e| item_fs_error(idx, e))?;

    if item.observation.kind() == Some(EntryKind::Symlink) {
        ensure_backup_parent(bound, executor.sync, &backup_path)
            .map_err(|e| item_fs_error(idx, e))?;
        let backup_outcome = run_capture_op(
            bound,
            executor.sync,
            FsOp::Backup {
                expect: &item.observation,
                into: &backup_path,
                copy: false,
            },
            OpKind::Backup,
            &item.target,
        )
        .map_err(|e| item_fs_error(idx, e))?;
        let backup_obs = backup_outcome
            .captured
            .map(|c| c.copy)
            .unwrap_or(backup_outcome.result);

        let temp = rm
            .temp_name(&item.target)
            .map_err(|e| item_fs_error(idx, e))?;
        let mode = match desired.metadata().mode {
            Some(perm) => NewMode::Declared(u32::from(perm.bits())),
            None => NewMode::Default,
        };
        let outcome = run_op(
            bound,
            executor.sync,
            FsOp::ReplaceFile {
                expect: &item.observation,
                content: Source::Bytes(desired.bytes()),
                mode,
                temp: &temp,
            },
            OpKind::Replace,
            &item.target,
        )
        .map_err(|e| op_error(idx, unrecovered, &item.target, Some(&backup_path), e))?;

        rm.record(Done::LinkTakenOver {
            result: outcome.result.clone(),
            backup: backup_obs,
        });
        check_written_sha256(
            idx,
            &item.target,
            outcome.written,
            desired.metadata().sha256,
        )?;

        return Ok(ExecutedItem::Written {
            result: outcome.result,
            written: outcome.written,
            backup: Some(backup_path),
            created_dirs: Vec::new(),
        });
    }

    // Regular file takeover.
    let mode_only = item.observation.version().map(|v| v.sha256) == Some(desired.metadata().sha256);
    let snapshot = rm
        .capture(&item.observation, !mode_only)
        .map_err(|e| item_fs_error(idx, e))?;

    ensure_backup_parent(bound, executor.sync, &backup_path).map_err(|e| item_fs_error(idx, e))?;
    let backup_outcome = run_capture_op(
        bound,
        executor.sync,
        FsOp::Backup {
            expect: &item.observation,
            into: &backup_path,
            copy: mode_only,
        },
        OpKind::Backup,
        &item.target,
    )
    .map_err(|e| item_fs_error(idx, e))?;
    let backup_info = backup_outcome
        .captured
        .ok_or_else(|| io_exec_error(Some(idx), &backup_path))?;
    if item.observation.version().map(|v| v.sha256) != Some(backup_info.sha256) {
        return Err(stale_item(idx, &item.target, StaleWhat::Version));
    }

    if mode_only {
        let perm = desired
            .metadata()
            .mode
            .ok_or_else(|| io_exec_error(Some(idx), &item.target))?;
        let outcome = run_op(
            bound,
            executor.sync,
            FsOp::SetMode {
                expect: &item.observation,
                mode: u32::from(perm.bits()),
            },
            OpKind::SetMode,
            &item.target,
        )
        .map_err(|e| op_error(idx, unrecovered, &item.target, Some(&backup_path), e))?;
        rm.record(Done::ModeChanged {
            result: outcome.result.clone(),
            snapshot,
        });
        return Ok(ExecutedItem::Written {
            written: outcome.result.version(),
            result: outcome.result,
            backup: Some(backup_path),
            created_dirs: Vec::new(),
        });
    }

    let temp = rm
        .temp_name(&item.target)
        .map_err(|e| item_fs_error(idx, e))?;
    let mode = match desired.metadata().mode {
        Some(perm) => NewMode::Declared(u32::from(perm.bits())),
        None => NewMode::KeepExisting,
    };
    let outcome = run_op(
        bound,
        executor.sync,
        FsOp::ReplaceFile {
            expect: &item.observation,
            content: Source::Bytes(desired.bytes()),
            mode,
            temp: &temp,
        },
        OpKind::Replace,
        &item.target,
    )
    .map_err(|e| op_error(idx, unrecovered, &item.target, Some(&backup_path), e))?;

    rm.record(Done::Replaced {
        result: outcome.result.clone(),
        snapshot,
        backup: Some(backup_info.copy),
    });
    check_written_sha256(
        idx,
        &item.target,
        outcome.written,
        desired.metadata().sha256,
    )?;

    Ok(ExecutedItem::Written {
        result: outcome.result,
        written: outcome.written,
        backup: Some(backup_path),
        created_dirs: Vec::new(),
    })
}

fn run_delete(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    rm: &mut RecoveryManager<'_>,
    item: &PlanItem,
    idx: usize,
    unrecovered: &mut Option<RecoveryFailure>,
) -> ExecResult<ExecutedItem> {
    let snapshot = rm
        .capture(&item.observation, true)
        .map_err(|e| item_fs_error(idx, e))?;
    let temp = rm
        .temp_name(&item.target)
        .map_err(|e| item_fs_error(idx, e))?;
    let outcome = run_op(
        bound,
        sync,
        FsOp::DeleteFile {
            expect: &item.observation,
            temp: &temp,
        },
        OpKind::Delete,
        &item.target,
    )
    .map_err(|e| op_error(idx, unrecovered, &item.target, None, e))?;

    rm.record(Done::Deleted {
        parent: outcome.result.clone(),
        snapshot,
    });
    Ok(ExecutedItem::Deleted {
        result: outcome.result,
    })
}

/// Creates missing parent directories for a takeover backup with
/// `FsOp::CreateDir { private: true }` (§4.14, §5.12).
fn ensure_backup_parent(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    backup_path: &HomePath,
) -> Result<(), FsError> {
    let Some(parent) = backup_path.parent() else {
        return Ok(());
    };
    let obs = bound
        .observe()
        .inspect(&parent, Content::Discard)?
        .observation;
    match obs.kind() {
        Some(EntryKind::Directory) => return Ok(()),
        Some(_) => return Err(FsError::new(FsErrorKind::AlreadyExists, parent)),
        None => {}
    }
    let ancestors = parent.ancestors_and_self();
    let mut current_parents = obs.parents;
    for dir_path in &ancestors[current_parents.len()..] {
        let expect = Observation {
            at: dir_path.clone(),
            parents: current_parents.clone(),
            entry: EntryState::Missing { blocker: None },
        };
        let outcome = run_op(
            bound,
            sync,
            FsOp::CreateDir {
                expect: &expect,
                private: true,
            },
            OpKind::CreateDir,
            dir_path,
        )?;
        let id = outcome
            .result
            .id()
            .ok_or_else(|| FsError::new(FsErrorKind::Io, dir_path.clone()))?;
        current_parents.push(id);
    }
    Ok(())
}

/// Three-phase bound operation with `BeforeOperation` / `AfterOperation`.
fn run_op(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    op: FsOp<'_>,
    kind: OpKind,
    at: &HomePath,
) -> Result<OpOutcome, FsError> {
    let prepared = bound.prepare(op)?;
    sync.reach(SyncPoint::BeforeOperation, kind, Some(at));
    let executed = prepared.execute()?;
    sync.reach(SyncPoint::AfterOperation, kind, Some(at));
    executed.confirm()
}

/// Three-phase backup/capture operation with `BeforeCapture` / `AfterCapture`.
fn run_capture_op(
    bound: &BoundFs<'_>,
    sync: &dyn SyncHook,
    op: FsOp<'_>,
    kind: OpKind,
    at: &HomePath,
) -> Result<OpOutcome, FsError> {
    let prepared = bound.prepare(op)?;
    sync.reach(SyncPoint::BeforeCapture, kind, Some(at));
    let executed = prepared.execute()?;
    sync.reach(SyncPoint::AfterCapture, kind, Some(at));
    executed.confirm()
}

/// Checks all `Done` items and the state file via `inspect` (§6.6 steps 3 & 5).
fn recheck_all(
    fs: &dyn FsObserve,
    items: &[PlanItem],
    executed: &[ExecutedItem],
    state_path: &HomePath,
    expected_state: &Observation,
    created_dirs: &BTreeMap<HomePath, Observation>,
) -> ExecResult<()> {
    for (idx, (item, exec)) in items.iter().zip(executed).enumerate() {
        match exec {
            ExecutedItem::Retained(_) => continue,
            ExecutedItem::Written {
                result, written, ..
            } => {
                recheck_written(fs, idx, &item.target, result, *written)?;
            }
            ExecutedItem::Deleted { result } => {
                recheck_deleted(fs, idx, &item.target, result, created_dirs)?;
            }
            ExecutedItem::Unchanged => {
                recheck_unchanged(fs, idx, item)?;
            }
        }
    }
    recheck_state(fs, state_path, expected_state)
}

fn recheck_written(
    fs: &dyn FsObserve,
    idx: usize,
    target: &HomePath,
    expected: &Observation,
    written: Option<Version>,
) -> ExecResult<()> {
    let now = fs
        .inspect(target, Content::Discard)
        .map_err(|e| item_fs_error(idx, e))?
        .observation;
    if now.parents != expected.parents {
        return Err(stale_item(idx, target, StaleWhat::PathMoved));
    }
    if now.kind() != expected.kind() {
        return Err(stale_item(idx, target, StaleWhat::Kind));
    }
    if now.id() != expected.id() {
        return Err(stale_item(idx, target, StaleWhat::Identity));
    }
    let want_ver = written.or_else(|| expected.version());
    if now.version() != want_ver {
        return Err(stale_item(idx, target, StaleWhat::Version));
    }
    Ok(())
}

/// A deleted path may now hold a directory this batch created for a later item
/// (§4.12), matched by identity because path spelling can differ on
/// case-insensitive filesystems. Anything else there is `Occupied`.
fn recheck_deleted(
    fs: &dyn FsObserve,
    idx: usize,
    target: &HomePath,
    expected: &Observation,
    created_dirs: &BTreeMap<HomePath, Observation>,
) -> ExecResult<()> {
    let now = fs
        .inspect(target, Content::Discard)
        .map_err(|e| item_fs_error(idx, e))?
        .observation;
    let is_batch_dir = now.kind() == Some(EntryKind::Directory)
        && now
            .id()
            .is_some_and(|id| created_dirs.values().any(|o| o.id() == Some(id)));
    if now.kind().is_some() && !is_batch_dir {
        return Err(stale_item(idx, target, StaleWhat::Occupied));
    }
    if now.parents != expected.parents {
        let depth = now
            .parents
            .iter()
            .zip(&expected.parents)
            .position(|(a, b)| a != b)
            .unwrap_or_else(|| now.parents.len().min(expected.parents.len()));
        return Err(stale_item(idx, target, StaleWhat::Parent { depth }));
    }
    Ok(())
}

fn recheck_unchanged(fs: &dyn FsObserve, idx: usize, item: &PlanItem) -> ExecResult<()> {
    let now = fs
        .inspect(&item.target, Content::Discard)
        .map_err(|e| item_fs_error(idx, e))?
        .observation;
    let expected = &item.observation;
    if now.parents != expected.parents {
        return Err(stale_item(idx, &item.target, StaleWhat::PathMoved));
    }
    if now.kind() != expected.kind() {
        return Err(stale_item(idx, &item.target, StaleWhat::Kind));
    }
    if now.id() != expected.id() {
        return Err(stale_item(idx, &item.target, StaleWhat::Identity));
    }
    if now.version() != expected.version() {
        return Err(stale_item(idx, &item.target, StaleWhat::Version));
    }
    Ok(())
}

fn recheck_state(
    fs: &dyn FsObserve,
    state_path: &HomePath,
    expected: &Observation,
) -> ExecResult<()> {
    let now = fs
        .inspect(state_path, Content::Discard)
        .map_err(|e| state_fs_error(e, state_path))?
        .observation;
    let matches = if expected.kind().is_none() {
        now.kind().is_none() && now.parents == expected.parents
    } else {
        now.parents == expected.parents
            && now.kind() == expected.kind()
            && now.id() == expected.id()
            && now.version() == expected.version()
    };
    if !matches {
        return Err(Box::new(ExecError {
            item: None,
            at: state_path.clone(),
            kind: ExecErrorKind::StateChanged,
        }));
    }
    Ok(())
}

/// Builds the new state for a read-only plan (no FS mutations) to check
/// whether `RecoveryManager::begin` is needed.
fn build_readonly_state(
    fs: &dyn FsObserve,
    base: &StateFile,
    items: &[PlanItem],
) -> ExecResult<StateFile> {
    let mut state = base.clone();
    for (idx, item) in items.iter().enumerate() {
        if matches!(item.disposition, Disposition::Retain(_)) {
            continue;
        }
        apply_record_change(fs, &mut state, item, &item.observation, idx)?;
    }
    Ok(state)
}

/// Builds the new state from `base` and all `Done` items (§4.14).
fn build_new_state(
    fs: &dyn FsObserve,
    base: &StateFile,
    items: &[PlanItem],
    executed: &[ExecutedItem],
) -> ExecResult<StateFile> {
    let mut state = base.clone();
    for (idx, (item, exec)) in items.iter().zip(executed).enumerate() {
        if matches!(exec, ExecutedItem::Retained(_)) {
            continue;
        }
        let obs = exec.observation(&item.observation);
        apply_record_change(fs, &mut state, item, obs, idx)?;
    }
    Ok(state)
}

fn apply_record_change(
    fs: &dyn FsObserve,
    state: &mut StateFile,
    item: &PlanItem,
    obs: &Observation,
    idx: usize,
) -> ExecResult<()> {
    match item.record {
        RecordChange::Keep => {}
        RecordChange::Rename => {
            if let Some(before) = &item.record_before {
                let mut renamed = before.clone();
                renamed.output = item.output.clone();
                state.put(renamed);
            }
        }
        RecordChange::Remove => {
            if let Some(before) = &item.record_before {
                state.remove(&before.target);
            }
        }
        RecordChange::Put { observed, desired } => {
            if let Some(before) = &item.record_before {
                state.remove(&before.target);
            }
            let parent = parent_persistent_id(fs, obs).map_err(|e| item_fs_error(idx, e))?;
            state.put(ManagedOutputRecord {
                output: item.output.clone(),
                target: item.target.clone(),
                parent,
                observed,
                desired,
                forget_pending: false,
            });
        }
    }
    Ok(())
}

fn parent_persistent_id(fs: &dyn FsObserve, obs: &Observation) -> Result<PersistentId, FsError> {
    match obs.parents.last() {
        Some(id) => Ok(id.persistent()),
        None => Ok(fs.home_id()?.persistent()),
    }
}

fn rollback_and_report(
    items: &[PlanItem],
    executed: &[ExecutedItem],
    rm: Option<RecoveryManager<'_>>,
    error: ExecError,
    unrecovered: Option<Unrecovered>,
    diags: &mut Diagnostics,
) -> ApplyReport {
    let batch = rm.as_ref().map(|r| r.batch().clone());
    let recovery = rm.map(|rm| {
        let mut report = rm.rollback(diags);
        match unrecovered {
            Some(Unrecovered::State(reason)) => {
                report.state = StateRecovery::NotRestored(reason);
            }
            Some(Unrecovered::Target(failure))
                if !report.failures.iter().any(|f| f.at == failure.at) =>
            {
                report.failures.push(failure);
            }
            Some(Unrecovered::Target(_)) | None => {}
        }
        report
    });
    build_failed_report(items, executed, batch, error, recovery)
}

fn build_failed_report(
    items: &[PlanItem],
    executed: &[ExecutedItem],
    batch: Option<crate::layout::BatchId>,
    error: ExecError,
    recovery: Option<RecoveryReport>,
) -> ApplyReport {
    let fail_item = error.item;
    let results = items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            if let Disposition::Retain(reason) = item.disposition {
                return ItemResult {
                    output: item.output.clone(),
                    target: item.target.clone(),
                    action: item.action,
                    status: ItemStatus::Retained(reason),
                    backup: None,
                };
            }
            if fail_item == Some(idx) {
                return ItemResult {
                    output: item.output.clone(),
                    target: item.target.clone(),
                    action: item.action,
                    status: ItemStatus::Failed,
                    backup: None,
                };
            }
            let Some(exec) = executed.get(idx) else {
                return ItemResult {
                    output: item.output.clone(),
                    target: item.target.clone(),
                    action: item.action,
                    status: ItemStatus::NotRun,
                    backup: None,
                };
            };
            let not_reverted = recovery
                .as_ref()
                .is_some_and(|r| exec.has_failure_in(&item.target, r));
            let (status, backup) = if not_reverted {
                (ItemStatus::NotReverted, exec.backup().cloned())
            } else {
                (ItemStatus::Reverted, None)
            };
            ItemResult {
                output: item.output.clone(),
                target: item.target.clone(),
                action: item.action,
                status,
                backup,
            }
        })
        .collect();

    ApplyReport {
        batch,
        items: results,
        failure: Some(error),
        recovery,
    }
}

fn require_rm<'a, 'b>(
    rm: Option<&'a mut RecoveryManager<'b>>,
    idx: usize,
    at: &HomePath,
) -> ExecResult<&'a mut RecoveryManager<'b>> {
    rm.ok_or_else(|| io_exec_error(Some(idx), at))
}

fn check_written_sha256(
    idx: usize,
    at: &HomePath,
    written: Option<Version>,
    expected: crate::ports::Sha256,
) -> ExecResult<()> {
    if written.map(|v| v.sha256) != Some(expected) {
        return Err(Box::new(ExecError {
            item: Some(idx),
            at: at.clone(),
            kind: ExecErrorKind::ContentMismatch,
        }));
    }
    Ok(())
}

fn join_relative(base: &HomePath, rel: &HomePath) -> Result<HomePath, FsError> {
    HomePath::parse(&format!("{}/{}", base.as_str(), rel.as_str()))
        .map_err(|_| FsError::new(FsErrorKind::Io, rel.clone()))
}

fn fs_error_kind(err: FsError) -> ExecErrorKind {
    match err.kind {
        FsErrorKind::Stale(what) => ExecErrorKind::Stale(what),
        _ => ExecErrorKind::Fs(err),
    }
}

fn item_fs_error(idx: usize, err: FsError) -> Box<ExecError> {
    Box::new(ExecError {
        item: Some(idx),
        at: err.at.clone(),
        kind: fs_error_kind(err),
    })
}

fn state_fs_error(err: FsError, state_path: &HomePath) -> Box<ExecError> {
    let at = err.at.clone();
    let kind = match err.kind {
        FsErrorKind::Stale(_) if at == *state_path => ExecErrorKind::StateChanged,
        FsErrorKind::Stale(what) => ExecErrorKind::Stale(what),
        _ => ExecErrorKind::Fs(err),
    };
    Box::new(ExecError {
        item: None,
        at,
        kind,
    })
}

fn state_commit_error(err: FsError, state_path: &HomePath) -> ExecError {
    let at = err.at.clone();
    let kind = match err.kind {
        FsErrorKind::Stale(StaleWhat::UnexpectedResult) => ExecErrorKind::ContentMismatch,
        FsErrorKind::Stale(_) if at == *state_path => ExecErrorKind::StateChanged,
        FsErrorKind::Stale(what) => ExecErrorKind::Stale(what),
        _ => ExecErrorKind::Fs(err),
    };
    ExecError {
        item: None,
        at,
        kind,
    }
}

fn stale_item(idx: usize, at: &HomePath, what: StaleWhat) -> Box<ExecError> {
    Box::new(ExecError {
        item: Some(idx),
        at: at.clone(),
        kind: ExecErrorKind::Stale(what),
    })
}

fn io_exec_error(item: Option<usize>, at: &HomePath) -> Box<ExecError> {
    Box::new(ExecError {
        item,
        at: at.clone(),
        kind: ExecErrorKind::Fs(FsError::new(FsErrorKind::Io, at.clone())),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::name::OutputName;
    use crate::recovery::RecoveryFailure;

    fn item_result(status: ItemStatus) -> ItemResult {
        ItemResult {
            output: "a".parse::<OutputName>().unwrap(),
            target: HomePath::parse(".a").unwrap(),
            action: Action::Create,
            status,
            backup: None,
        }
    }

    fn dummy_error() -> ExecError {
        ExecError {
            item: Some(0),
            at: HomePath::parse(".a").unwrap(),
            kind: ExecErrorKind::ContentMismatch,
        }
    }

    #[test]
    fn outcome_without_failure_distinguishes_completed_partial_and_all_retained() {
        let empty = ApplyReport {
            batch: None,
            items: vec![],
            failure: None,
            recovery: None,
        };
        assert_eq!(empty.outcome(), ApplyOutcome::Completed);

        let all_done = ApplyReport {
            batch: None,
            items: vec![item_result(ItemStatus::Done)],
            failure: None,
            recovery: None,
        };
        assert_eq!(all_done.outcome(), ApplyOutcome::Completed);

        let partial = ApplyReport {
            batch: None,
            items: vec![
                item_result(ItemStatus::Done),
                item_result(ItemStatus::Retained(RetainReason::DriftConflict)),
            ],
            failure: None,
            recovery: None,
        };
        assert_eq!(partial.outcome(), ApplyOutcome::Partial);

        let all_retained = ApplyReport {
            batch: None,
            items: vec![item_result(ItemStatus::Retained(
                RetainReason::ForgetPending,
            ))],
            failure: None,
            recovery: None,
        };
        assert_eq!(all_retained.outcome(), ApplyOutcome::AllRetained);
    }

    #[test]
    fn outcome_with_failure_checks_recovery_failures_and_state() {
        let no_batch = ApplyReport {
            batch: None,
            items: vec![item_result(ItemStatus::NotRun)],
            failure: Some(dummy_error()),
            recovery: None,
        };
        assert_eq!(no_batch.outcome(), ApplyOutcome::RolledBack);

        let clean = ApplyReport {
            batch: None,
            items: vec![item_result(ItemStatus::Failed)],
            failure: Some(dummy_error()),
            recovery: Some(RecoveryReport {
                failures: vec![],
                state: StateRecovery::Restored,
            }),
        };
        assert_eq!(clean.outcome(), ApplyOutcome::RolledBack);

        let item_unrestored = ApplyReport {
            batch: None,
            items: vec![item_result(ItemStatus::NotReverted)],
            failure: Some(dummy_error()),
            recovery: Some(RecoveryReport {
                failures: vec![RecoveryFailure {
                    at: HomePath::parse(".a").unwrap(),
                    reason: RecoveryFailureKind::Changed,
                    backup: None,
                }],
                state: StateRecovery::Untouched,
            }),
        };
        assert_eq!(item_unrestored.outcome(), ApplyOutcome::RollbackFailed);

        let state_unrestored = ApplyReport {
            batch: None,
            items: vec![item_result(ItemStatus::Reverted)],
            failure: Some(dummy_error()),
            recovery: Some(RecoveryReport {
                failures: vec![],
                state: StateRecovery::NotRestored(RecoveryFailureKind::Changed),
            }),
        };
        assert_eq!(state_unrestored.outcome(), ApplyOutcome::RollbackFailed);
    }
}
