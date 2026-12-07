//! Preview, status, and apply (SDS §4.15, C6).

mod service;

use std::time::SystemTime;

use crate::diag::{Checked, Diagnostics};
use crate::host::HostContext;
use crate::layout::Layout;
use crate::plan::{ApplyPlan, Choices};
use crate::ports::{FsMutate, SyncHook, WriteLock};

pub use crate::exec::{ApplyOutcome, ApplyReport};

/// Apply behind a trait; initialization runs the first apply through it
/// (§4.16).
pub trait ApplyUseCase {
    /// Applies with a layout the caller has already checked, without
    /// reading the local settings again.
    fn apply_with_layout(
        &self,
        lock: &WriteLock,
        layout: &Layout,
        req: &ApplyRequest,
        diags: &mut Diagnostics,
    ) -> Checked<ApplyReport>;
}

pub struct ApplyService<'a> {
    fs: &'a dyn FsMutate,
    host: &'a HostContext,
    sync: &'a dyn SyncHook,
}

impl ApplyUseCase for ApplyService<'_> {
    fn apply_with_layout(
        &self,
        lock: &WriteLock,
        layout: &Layout,
        req: &ApplyRequest,
        diags: &mut Diagnostics,
    ) -> Checked<ApplyReport> {
        service::apply_with_layout(self, lock, layout, req, diags)
    }
}

impl<'a> ApplyService<'a> {
    pub fn new(fs: &'a dyn FsMutate, host: &'a HostContext, sync: &'a dyn SyncHook) -> Self {
        Self { fs, host, sync }
    }

    /// Preview and status (FR-QRY-005). Takes no lock and writes nothing.
    pub fn preview(&self, req: &ApplyRequest, diags: &mut Diagnostics) -> Checked<ApplyPlan> {
        service::preview(self, req, diags)
    }

    /// Gets the layout with `ConfigLoader::load_layout`, then calls
    /// `apply_with_layout`.
    pub fn apply(
        &self,
        lock: &WriteLock,
        req: &ApplyRequest,
        diags: &mut Diagnostics,
    ) -> Checked<ApplyReport> {
        service::apply(self, lock, req, diags)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApplyRequest {
    /// Strict mode and the chosen handling (§4.12).
    pub choices: Choices,
    /// Whether the preview shows content differences; false for status and
    /// apply.
    pub diff: bool,
    /// The batch ID (§5.1, §8.1); the executable reads the clock.
    pub started_at: SystemTime,
}
