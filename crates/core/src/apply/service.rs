//! The fixed order of loading, resolving, checking, planning, and running
//! (SDS §4.15).

use std::collections::BTreeMap;

use super::{ApplyReport, ApplyRequest, ApplyService};
use crate::config::{ConfigLoader, LocalSettings};
use crate::diag::{Checked, Diagnostic, Diagnostics, Subject, codes};
use crate::exec::{ApprovedPlan, Executor};
use crate::layout::Layout;
use crate::name::OutputName;
use crate::plan::{ApplyPlan, ItemOrigin, PlanBudget, PlanInput, Planner};
use crate::ports::{OpKind, SyncPoint, WriteLock};
use crate::preflight::{AnalysisContext, PreflightChecker};
use crate::resolve::ValueResolver;
use crate::state::{StateLoadResult, StateStore};
use crate::template::{LoadedSource, RenderLimits, SourceLoader, TemplateEngine};

pub(super) fn preview(
    service: &ApplyService<'_>,
    req: &ApplyRequest,
    diags: &mut Diagnostics,
) -> Checked<ApplyPlan> {
    let loader = ConfigLoader::new(service.fs, service.host);
    let (local, layout) = loader.load_layout(diags)?;
    let state_store = StateStore::new(service.fs, &layout, service.sync);
    build_plan(service, &local, &layout, &state_store, req, req.diff, diags)
}

pub(super) fn apply(
    service: &ApplyService<'_>,
    lock: &WriteLock,
    req: &ApplyRequest,
    diags: &mut Diagnostics,
) -> Checked<ApplyReport> {
    let loader = ConfigLoader::new(service.fs, service.host);
    let (local, layout) = loader.load_layout(diags)?;
    apply_inner(service, lock, &local, &layout, req, diags)
}

pub(super) fn apply_with_layout(
    service: &ApplyService<'_>,
    lock: &WriteLock,
    layout: &Layout,
    req: &ApplyRequest,
    diags: &mut Diagnostics,
) -> Checked<ApplyReport> {
    // The layout stays as given; only the tags and layer-4 values that
    // initialization just merged are read, so the first apply uses them.
    let loader = ConfigLoader::new(service.fs, service.host);
    let local = loader.load_local(layout.config(), diags)?;
    apply_inner(service, lock, &local, layout, req, diags)
}

fn apply_inner(
    service: &ApplyService<'_>,
    lock: &WriteLock,
    local: &LocalSettings,
    layout: &Layout,
    req: &ApplyRequest,
    diags: &mut Diagnostics,
) -> Checked<ApplyReport> {
    let state_store = StateStore::new(service.fs, layout, service.sync);
    let plan = build_plan(service, local, layout, &state_store, req, false, diags)?;

    // Step 8: strict mode check (apply only; preview returns the plan as-is).
    if plan.strict_blocked() {
        let mut reported = None;
        for item in plan.drift_conflicts() {
            let mut diag = Diagnostic::new(
                codes::APPLY_STRICT_CONFLICT,
                format!(
                    "output `{}` at `{}` has a drift conflict in strict mode",
                    item.output, item.target
                ),
            )
            .with_subject(Subject::Output(item.output.clone()))
            .with_subject(Subject::Path(item.target.clone()))
            .with_hint(
                "resolve the conflict with --overwrite or --accept, or run without --strict",
            );
            if let ItemOrigin::Enabled { declared_at, .. } = &item.origin {
                diag = diag.with_primary(declared_at.clone());
            }
            reported = Some(diags.error(diag));
        }
        return Err(reported.unwrap_or_else(|| {
            diags.error(Diagnostic::new(
                codes::APPLY_STRICT_CONFLICT,
                "strict mode blocked by drift conflict",
            ))
        }));
    }

    // Reach AfterPreflight right before building ApprovedPlan and executing (§4.15, §8.5).
    service
        .sync
        .reach(SyncPoint::AfterPreflight, OpKind::StateCommit, None);

    let approved = ApprovedPlan::new(plan);
    let executor = Executor::new(service.fs, layout, service.sync, &state_store);
    Ok(executor.execute(lock, approved, req.started_at, diags))
}

/// Shared steps 1 (source load) through 7 of §4.15.
fn build_plan(
    service: &ApplyService<'_>,
    local: &LocalSettings,
    layout: &Layout,
    state_store: &StateStore<'_>,
    req: &ApplyRequest,
    keep_current: bool,
    diags: &mut Diagnostics,
) -> Checked<ApplyPlan> {
    // Step 1: Load source directory configuration.
    let loader = ConfigLoader::new(service.fs, service.host);
    let config = loader.load(layout, diags);

    // Step 2: Load state file.
    let state_result = state_store.load();

    // Step 3: Resolve override layers and determine enabled outputs.
    let values = ValueResolver::resolve(&config, service.host, local, diags);
    let enabled = config.profile.enabled(service.host, local);

    // Step 4: Load sources for each enabled output in the manifest.
    let engine = TemplateEngine::new(RenderLimits::default());
    let source_loader = SourceLoader::new(service.fs, layout, &engine);
    let mut budget = PlanBudget::default();
    let mut sources: BTreeMap<OutputName, LoadedSource> = BTreeMap::new();

    for output in config.manifest.outputs() {
        if !enabled.contains(&output.name) {
            continue;
        }
        let remaining = budget.max_total_bytes.saturating_sub(budget.used_bytes);
        let before = diags.len();
        match source_loader.load(output, Some(remaining), diags) {
            Ok(loaded) => {
                if let LoadedSource::Verbatim { ref bytes, .. } = loaded {
                    budget.used_bytes = budget.used_bytes.saturating_add(bytes.len() as u64);
                }
                sources.insert(output.name.clone(), loaded);
            }
            Err(reported) => {
                if diags
                    .iter()
                    .skip(before)
                    .any(|d| d.code == codes::PLAN_BUDGET_EXCEEDED)
                {
                    return Err(reported);
                }
            }
        }
    }

    // Step 5: Compute targets.
    let planner = Planner::new(service.fs, service.host, layout);
    let targets = planner.targets(&config, &enabled);

    // Step 6: Run both check_inputs and check_targets so all errors report together (USE-004).
    let ctx = AnalysisContext {
        host: service.host,
        layout,
        local,
        config: &config,
        values: &values,
        enabled: &enabled,
        sources: &sources,
        state: &state_result,
    };
    let inputs_result = PreflightChecker::check_inputs(&ctx, diags);
    let targets_result = PreflightChecker::check_targets(&ctx, &targets, diags);

    let template_values = match (inputs_result, targets_result) {
        (Ok(tv), Ok(())) => {
            if !config.is_complete() {
                return Err(diags.reported().unwrap_or_else(|| {
                    diags.error(Diagnostic::new(
                        codes::CONFIG_READ_FAILED,
                        "configuration is incomplete",
                    ))
                }));
            }
            tv
        }
        (Err(r), _) | (_, Err(r)) => return Err(r),
    };

    let StateLoadResult::Loaded(ref loaded_state) = state_result else {
        return Err(diags.reported().unwrap_or_else(|| {
            diags.error(Diagnostic::new(
                codes::PREFLIGHT_STATE,
                "state file could not be loaded",
            ))
        }));
    };

    // Step 7: Build plan and run check_plan.
    let plan_input = PlanInput {
        config: &config,
        enabled: &enabled,
        sources: &sources,
        values: &template_values,
        state: loaded_state,
        targets: &targets,
        choices: &req.choices,
        keep_current,
    };
    let plan = planner.plan(&plan_input, &budget, diags)?;
    PreflightChecker::check_plan(&ctx, &plan, diags)?;

    Ok(plan)
}
