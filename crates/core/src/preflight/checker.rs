//! The three preflight stages (SDS §4.6).

use super::AnalysisContext;
use crate::diag::{Checked, Diagnostics};
use crate::plan::{ApplyPlan, TargetSet};
use crate::template::TemplateValues;

pub(super) fn check_inputs(
    ctx: &AnalysisContext<'_>,
    diags: &mut Diagnostics,
) -> Checked<TemplateValues> {
    let _ = (ctx, diags);
    todo!("§4.6 check_inputs")
}

pub(super) fn check_targets(
    ctx: &AnalysisContext<'_>,
    targets: &TargetSet,
    diags: &mut Diagnostics,
) -> Checked<()> {
    let _ = (ctx, targets, diags);
    todo!("§4.6 check_targets")
}

pub(super) fn check_plan(
    ctx: &AnalysisContext<'_>,
    plan: &ApplyPlan,
    diags: &mut Diagnostics,
) -> Checked<()> {
    let _ = (ctx, plan, diags);
    todo!("§4.6 check_plan")
}
