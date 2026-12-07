//! Snapshots, rollback order, and stale batch cleanup (SDS §4.13, §6.6).

use std::time::SystemTime;

use super::{Done, RecoveryReport, SnapshotId};
use crate::diag::Diagnostics;
use crate::host::HostContext;
use crate::journal::TempJournal;
use crate::layout::{BatchId, Layout};
use crate::path::HomePath;
use crate::ports::{BoundFs, FsError, FsLockProbe, FsObserve, Observation, StagedTemp, SyncHook};
use crate::state::LoadedState;

pub(super) struct Batch<'a> {
    bound: &'a BoundFs<'a>,
    layout: &'a Layout,
    sync: &'a dyn SyncHook,
    batch: BatchId,
    journal: TempJournal<'a>,
    done: Vec<Done>,
}

pub(super) fn begin<'a>(
    bound: &'a BoundFs<'a>,
    layout: &'a Layout,
    sync: &'a dyn SyncHook,
    started_at: SystemTime,
    state: &LoadedState,
) -> Result<Batch<'a>, FsError> {
    let _ = (bound, layout, sync, started_at, state);
    todo!("§4.13 RecoveryManager::begin")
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
    let _ = (batch.bound, batch.layout, batch.sync, expect, content);
    todo!("§4.13 RecoveryManager::capture")
}

pub(super) fn record(batch: &mut Batch<'_>, done: Done) {
    batch.done.push(done);
}

pub(super) fn rollback(batch: Batch<'_>, diags: &mut Diagnostics) -> RecoveryReport {
    let _ = (batch, diags);
    todo!("§4.13 RecoveryManager::rollback")
}

pub(super) fn finish(batch: Batch<'_>, diags: &mut Diagnostics) {
    batch.journal.finish(diags);
}

pub(super) fn clean_stale(bound: &BoundFs<'_>, host: &HostContext, diags: &mut Diagnostics) {
    let _ = (bound, host, diags);
    todo!("§4.13 RecoveryManager::clean_stale")
}

pub(super) fn report_stale(
    fs: &dyn FsObserve,
    probe: &dyn FsLockProbe,
    host: &HostContext,
    diags: &mut Diagnostics,
) {
    let _ = (fs, probe, host, diags);
    todo!("§4.13 RecoveryManager::report_stale")
}
