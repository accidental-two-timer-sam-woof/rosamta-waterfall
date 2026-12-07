//! The fixed order of loading, resolving, checking, planning, and running
//! (SDS §4.15).

use super::{ApplyReport, ApplyRequest, ApplyService};
use crate::diag::{Checked, Diagnostics};
use crate::layout::Layout;
use crate::plan::ApplyPlan;
use crate::ports::WriteLock;

pub(super) fn preview(
    service: &ApplyService<'_>,
    req: &ApplyRequest,
    diags: &mut Diagnostics,
) -> Checked<ApplyPlan> {
    let _ = (service.fs, service.host, service.sync);
    let _ = (req, diags);
    todo!("§4.15 ApplyService::preview")
}

pub(super) fn apply(
    service: &ApplyService<'_>,
    lock: &WriteLock,
    req: &ApplyRequest,
    diags: &mut Diagnostics,
) -> Checked<ApplyReport> {
    let _ = (service, lock, req, diags);
    todo!("§4.15 ApplyService::apply")
}

pub(super) fn apply_with_layout(
    service: &ApplyService<'_>,
    lock: &WriteLock,
    layout: &Layout,
    req: &ApplyRequest,
    diags: &mut Diagnostics,
) -> Checked<ApplyReport> {
    let _ = (service, lock, layout, req, diags);
    todo!("§4.15 ApplyUseCase::apply_with_layout")
}
