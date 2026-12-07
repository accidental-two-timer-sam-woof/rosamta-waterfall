//! Rollback snapshots, rollback, and stale batch cleanup (SDS §4.13, §6.5,
//! §6.6).

mod manager;
#[cfg(any(test, feature = "test-support"))]
mod testing;

use std::time::SystemTime;

use crate::diag::Diagnostics;
use crate::host::HostContext;
use crate::layout::{BatchId, Layout};
use crate::path::HomePath;
use crate::ports::{BoundFs, FsError, FsLockProbe, FsObserve, Observation, StagedTemp, SyncHook};
use crate::state::LoadedState;

/// Keeps snapshots and every completed operation of one batch, and undoes
/// them in reverse order when the batch fails.
pub struct RecoveryManager<'a> {
    inner: manager::Batch<'a>,
}

/// A snapshot taken by [`RecoveryManager::capture`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SnapshotId(u32);

impl SnapshotId {
    /// Snapshots are numbered from 1 within a batch.
    pub fn new(seq: u32) -> Self {
        Self(seq)
    }

    pub fn seq(self) -> u32 {
        self.0
    }
}

impl<'a> RecoveryManager<'a> {
    /// §6.6 step 1: picks the batch ID, creates `txn/<batch>/`, and takes a
    /// snapshot of the state file when it exists.
    pub fn begin(
        bound: &'a BoundFs<'a>,
        layout: &'a Layout,
        sync: &'a dyn SyncHook,
        started_at: SystemTime,
        state: &LoadedState,
    ) -> Result<Self, FsError> {
        manager::begin(bound, layout, sync, started_at, state).map(|inner| Self { inner })
    }

    pub fn batch(&self) -> &BatchId {
        manager::batch(&self.inner)
    }

    /// A temporary name from the `TempJournal` this manager holds; it does
    /// not create `StagedTemp` itself.
    pub fn temp_name(&mut self, at: &HomePath) -> Result<StagedTemp, FsError> {
        manager::temp_name(&mut self.inner, at)
    }

    /// Takes a snapshot (§6.5 steps 1–3). With `content` false the file is
    /// not opened and only the observed permissions are kept.
    pub fn capture(&mut self, expect: &Observation, content: bool) -> Result<SnapshotId, FsError> {
        manager::capture(&mut self.inner, expect, content)
    }

    /// Records an operation that took effect and what undoing it needs.
    pub fn record(&mut self, done: Done) {
        manager::record(&mut self.inner, done);
    }

    pub fn rollback(self, diags: &mut Diagnostics) -> RecoveryReport {
        manager::rollback(self.inner, diags)
    }

    /// The batch succeeded: cleans temporary files from the journal and
    /// removes `txn/<batch>/`.
    pub fn finish(self, diags: &mut Diagnostics) {
        manager::finish(self.inner, diags);
    }

    /// After taking the lock and before planning, cleans stale batch
    /// directories (§6.5). Called by the executable.
    pub fn clean_stale(bound: &BoundFs<'_>, host: &HostContext, diags: &mut Diagnostics) {
        manager::clean_stale(bound, host, diags);
    }

    /// For commands that do not take the lock: only reports stale batch
    /// directories.
    pub fn report_stale(
        fs: &dyn FsObserve,
        probe: &dyn FsLockProbe,
        host: &HostContext,
        diags: &mut Diagnostics,
    ) {
        manager::report_stale(fs, probe, host, diags);
    }
}

/// An operation that took effect.
#[derive(Debug, Clone, PartialEq)]
pub enum Done {
    Created {
        result: Observation,
    },
    Replaced {
        result: Observation,
        snapshot: SnapshotId,
        backup: Option<Observation>,
    },
    LinkTakenOver {
        result: Observation,
        backup: Observation,
    },
    Deleted {
        parent: Observation,
        snapshot: SnapshotId,
    },
    ModeChanged {
        result: Observation,
        snapshot: SnapshotId,
    },
    DirCreated {
        result: Observation,
    },
    StateCommitted {
        result: Observation,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryReport {
    /// Empty when everything was restored (FR-APL-003).
    pub failures: Vec<RecoveryFailure>,
    pub state: StateRecovery,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StateRecovery {
    Untouched,
    Restored,
    NotRestored(RecoveryFailureKind),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryFailure {
    pub at: HomePath,
    pub reason: RecoveryFailureKind,
    /// Where the backup is, for a taken-over target that could not be
    /// restored (§5.12).
    pub backup: Option<HomePath>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecoveryFailureKind {
    /// The check before undoing failed.
    Changed,
    /// The snapshot's SHA-256 differs from the capture (A16).
    SnapshotMismatch,
    /// The location is taken (A22).
    Occupied,
    /// Another program put entries into a directory this batch created.
    DirNotEmpty,
    Fs(FsError),
}

impl RecoveryFailureKind {
    /// The fixed code of each value (§4.13, §9.6).
    pub fn code(&self) -> crate::diag::DiagCode {
        use crate::diag::codes;
        match self {
            Self::Changed => codes::RECOVERY_CHANGED,
            Self::SnapshotMismatch => codes::RECOVERY_SNAPSHOT_MISMATCH,
            Self::Occupied => codes::RECOVERY_OCCUPIED,
            Self::DirNotEmpty => codes::RECOVERY_DIR_NOT_EMPTY,
            Self::Fs(_) => codes::RECOVERY_FAILED,
        }
    }
}
