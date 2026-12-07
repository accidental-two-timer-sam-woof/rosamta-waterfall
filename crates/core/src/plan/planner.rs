//! Target sets, record matching, and the §5.11 decision table (SDS §4.12).

use super::{ApplyPlan, PlanBudget, PlanInput, Planner, TargetSet};
use crate::config::{EffectiveConfig, EnabledOutputs};
use crate::diag::{Checked, Diagnostics};

pub(super) fn targets(
    planner: &Planner<'_>,
    config: &EffectiveConfig,
    enabled: &EnabledOutputs,
) -> TargetSet {
    let _ = (planner.fs, planner.host, planner.layout);
    let _ = (config, enabled);
    todo!("§4.12 Planner::targets")
}

pub(super) fn plan(
    planner: &Planner<'_>,
    input: &PlanInput<'_>,
    budget: &PlanBudget,
    diags: &mut Diagnostics,
) -> Checked<ApplyPlan> {
    let _ = (planner, input, budget, diags);
    todo!("§4.12 Planner::plan")
}
