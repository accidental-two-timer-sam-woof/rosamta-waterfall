//! Running an approved plan (SDS §4.14, §6.6, C3).

mod executor;
mod outcome;
#[cfg(any(test, feature = "test-support"))]
mod testing;

use std::time::SystemTime;

use crate::diag::{DiagCode, Diagnostics, codes};
use crate::layout::{BatchId, Layout};
use crate::name::OutputName;
use crate::path::HomePath;
use crate::plan::{Action, ApplyPlan, RetainReason};
use crate::ports::{FsError, FsMutate, StaleWhat, SyncHook, WriteLock};
use crate::recovery::RecoveryReport;
use crate::state::{LoadedState, StateStore};

pub use outcome::ApplyOutcome;

/// A plan that passed `check_plan` and the mode check. The constructor is
/// `pub(crate)`; only `ApplyService` builds one (§11.3).
#[derive(Debug)]
pub struct ApprovedPlan(ApplyPlan);

impl ApprovedPlan {
    #[allow(dead_code, reason = "ApplyService::apply will call it")]
    pub(crate) fn new(plan: ApplyPlan) -> Self {
        Self(plan)
    }

    pub fn plan(&self) -> &ApplyPlan {
        &self.0
    }

    /// The state loaded while planning; both `RecoveryManager::begin` and
    /// `StateStore::commit` use it as the base.
    #[allow(dead_code, reason = "Executor::execute will call it")]
    pub(crate) fn state_base(&self) -> &LoadedState {
        self.0.state()
    }
}

pub struct Executor<'a> {
    fs: &'a dyn FsMutate,
    layout: &'a Layout,
    sync: &'a dyn SyncHook,
    state: &'a StateStore<'a>,
}

impl<'a> Executor<'a> {
    pub fn new(
        fs: &'a dyn FsMutate,
        layout: &'a Layout,
        sync: &'a dyn SyncHook,
        state: &'a StateStore<'a>,
    ) -> Self {
        Self {
            fs,
            layout,
            sync,
            state,
        }
    }

    pub fn execute(
        &self,
        lock: &WriteLock,
        plan: ApprovedPlan,
        started_at: SystemTime,
        diags: &mut Diagnostics,
    ) -> ApplyReport {
        executor::execute(self, lock, plan, started_at, diags)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApplyReport {
    pub batch: Option<BatchId>,
    /// One per plan item, in the same order.
    pub items: Vec<ItemResult>,
    /// The original execution error (FR-APL-003).
    pub failure: Option<ExecError>,
    /// Present when a rollback ran (FR-APL-003, FR-APL-004).
    pub recovery: Option<RecoveryReport>,
}

impl ApplyReport {
    pub fn outcome(&self) -> ApplyOutcome {
        executor::outcome(self)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ItemResult {
    pub output: OutputName,
    pub target: HomePath,
    pub action: Action,
    pub status: ItemStatus,
    /// Where the takeover backup is (FR-MAN-019).
    pub backup: Option<HomePath>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemStatus {
    Done,
    Retained(RetainReason),
    /// The item with the execution error; the cause is in
    /// `ApplyReport::failure`.
    Failed,
    Reverted,
    /// The cause is in `RecoveryReport`.
    NotReverted,
    /// Not reached when the error happened.
    NotRun,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExecError {
    /// The plan item; `None` for the state file.
    pub item: Option<usize>,
    pub at: HomePath,
    pub kind: ExecErrorKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExecErrorKind {
    /// Create, replace, delete, permission, snapshot, or backup failed.
    Fs(FsError),
    /// The observation no longer holds (§6.3).
    Stale(StaleWhat),
    /// What was written is not the desired content.
    ContentMismatch,
    /// The state file is neither the loaded version nor one this batch
    /// wrote.
    StateChanged,
}

impl ExecErrorKind {
    /// The fixed code of each value (§4.14).
    pub fn code(&self) -> DiagCode {
        match self {
            Self::Fs(_) => codes::EXEC_WRITE_FAILED,
            Self::Stale(_) => codes::EXEC_STALE,
            Self::ContentMismatch => codes::EXEC_CONTENT_MISMATCH,
            Self::StateChanged => codes::EXEC_STATE_CHANGED,
        }
    }
}
