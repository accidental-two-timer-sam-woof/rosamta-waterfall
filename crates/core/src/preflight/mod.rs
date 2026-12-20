//! Whole-batch checks before writing (SDS §4.6). Checks only; never writes
//! and never decides the exit code.

mod checker;
mod hint;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use crate::config::{EffectiveConfig, EnabledOutputs, LocalSettings};
use crate::diag::{Checked, Diagnostics};
use crate::host::HostContext;
use crate::layout::Layout;
use crate::name::OutputName;
use crate::plan::{ApplyPlan, TargetSet};
use crate::resolve::ResolvedValues;
use crate::state::StateLoadResult;
use crate::template::{LoadedSource, TemplateValues};

/// Everything the checks read.
pub struct AnalysisContext<'a> {
    pub host: &'a HostContext,
    pub layout: &'a Layout,
    pub local: &'a LocalSettings,
    pub config: &'a EffectiveConfig,
    pub values: &'a ResolvedValues,
    pub enabled: &'a EnabledOutputs,
    /// The sources of enabled outputs that loaded.
    pub sources: &'a BTreeMap<OutputName, LoadedSource>,
    pub state: &'a StateLoadResult,
}

pub struct PreflightChecker;

impl PreflightChecker {
    /// Stage 1: checks that need no target observation. Returns the values
    /// for templates when everything passes.
    pub fn check_inputs(
        ctx: &AnalysisContext<'_>,
        diags: &mut Diagnostics,
    ) -> Checked<TemplateValues> {
        checker::check_inputs(ctx, diags)
    }

    /// Stage 2: target collisions and reserved locations.
    pub fn check_targets(
        ctx: &AnalysisContext<'_>,
        targets: &TargetSet,
        diags: &mut Diagnostics,
    ) -> Checked<()> {
        checker::check_targets(ctx, targets, diags)
    }

    /// Stage 3: the targets and sources observed in the plan.
    pub fn check_plan(
        ctx: &AnalysisContext<'_>,
        plan: &ApplyPlan,
        diags: &mut Diagnostics,
    ) -> Checked<()> {
        checker::check_plan(ctx, plan, diags)
    }
}
