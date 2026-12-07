//! The per-item operations and the six steps of §6.6 (SDS §4.14).

use std::time::SystemTime;

use super::{ApplyOutcome, ApplyReport, ApprovedPlan, Executor};
use crate::diag::Diagnostics;
use crate::ports::WriteLock;

pub(super) fn execute(
    executor: &Executor<'_>,
    lock: &WriteLock,
    plan: ApprovedPlan,
    started_at: SystemTime,
    diags: &mut Diagnostics,
) -> ApplyReport {
    let _ = (executor.fs, executor.layout, executor.sync, executor.state);
    let _ = (lock, plan, started_at, diags);
    todo!("§4.14 Executor::execute")
}

pub(super) fn outcome(report: &ApplyReport) -> ApplyOutcome {
    let _ = report;
    todo!("§4.14 ApplyReport::outcome")
}
