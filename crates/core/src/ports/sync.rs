//! Synchronization points, the test seam of SDS §8.2.

use crate::path::HomePath;

/// Called by core at each synchronization point. It is a test seam, not an
/// observer: core calls one fixed object.
pub trait SyncHook {
    fn reach(&self, point: SyncPoint, op: OpKind, at: Option<&HomePath>);
}

/// The hook for real runs: does nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoSync;

impl SyncHook for NoSync {
    fn reach(&self, _point: SyncPoint, _op: OpKind, _at: Option<&HomePath>) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SyncPoint {
    AfterPreflight,
    BeforeCapture,
    AfterCapture,
    BeforeOperation,
    AfterOperation,
    BeforeRecheck,
    BeforeCommit,
    BeforeCompletion,
    BeforeRollback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpKind {
    // The state file
    StateLoad,
    StateCapture,
    StateCommit,
    StateRollback,
    // Targets
    Capture,
    Backup,
    Create,
    Replace,
    Delete,
    SetMode,
    CreateDir,
    // Rollback
    RevertDelete,
    RevertReplace,
    RevertCreate,
    RevertSetMode,
    RevertRemoveDir,
    // Management and initialization
    ManifestWrite,
    LocalWrite,
    SourceCopy,
    SourceMoveIn,
    // Initialization clone and source withdrawal (§4.16)
    SourceClone,
    SourceWithdraw,
    SourceRemove,
}
