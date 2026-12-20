//! The three preflight stages (SDS §4.6).

use std::collections::{BTreeMap, BTreeSet};

use super::AnalysisContext;
use super::hint::similar;
use crate::config::{
    Assignment, ElementKey, FieldValue, ModuleSet, OutputDefinition, PlatformTargets, RawValue,
    builtin,
};
use crate::diag::{
    Checked, Diagnostic, Diagnostics, Located, Origin, Reported, SourceLocation, Subject, codes,
};
use crate::layout::Reserved;
use crate::name::{FieldName, FieldRef, ModuleName, OutputName};
use crate::path::{HomePath, PathError};
use crate::plan::{Action, ApplyPlan, Choice, Disposition, ItemOrigin, TargetEntry, TargetSet};
use crate::ports::{EntryKind, EntryState, FsErrorKind, LocationKey, OtherKind, Relation};
use crate::resolve::Layer;
use crate::state::StateLoadResult;
use crate::template::{HostValues, LoadedSource, TemplateEngine, TemplateValues};

const HOST_ATTRIBUTES: &[&str] = &["os", "hostname", "tags"];

pub(super) fn check_inputs(
    ctx: &AnalysisContext<'_>,
    diags: &mut Diagnostics,
) -> Checked<TemplateValues> {
    let mut first_err: Option<Reported> = None;
    let mut note = |r: Reported| {
        first_err.get_or_insert(r);
    };

    check_state(ctx, diags, &mut note);
    check_module_names(ctx, diags, &mut note);
    check_all_assignments(ctx, diags, &mut note);

    let (template_modules, has_conflicted) = check_required_and_collect(ctx, diags, &mut note);
    let has_missing_source = check_enabled_outputs(ctx, diags, &mut note);

    if let Some(reported) = first_err {
        return Err(reported);
    }
    if has_conflicted || has_missing_source {
        if let Some(reported) = diags.reported() {
            return Err(reported);
        }
        // Fallback when a caller invokes `check_inputs` directly without
        // passing the diagnostics produced by `ValueResolver` or `SourceLoader`.
        let code = if has_missing_source {
            codes::TEMPLATE_READ_FAILED
        } else {
            codes::VALUES_DUPLICATE
        };
        return Err(diags.error(Diagnostic::new(
            code,
            "preflight inputs are incomplete due to an earlier error",
        )));
    }

    let host = HostValues {
        os: ctx.host.platform,
        hostname: ctx.host.hostname.clone(),
        tags: ctx.local.tags.clone(),
    };
    Ok(TemplateValues::new(template_modules, host))
}

pub(super) fn check_targets(
    _ctx: &AnalysisContext<'_>,
    targets: &TargetSet,
    diags: &mut Diagnostics,
) -> Checked<()> {
    let mut first_err: Option<Reported> = None;
    let mut note = |r: Reported| {
        first_err.get_or_insert(r);
    };

    for entry in &targets.entries {
        check_target_walk(entry, diags, &mut note);
        check_target_reserved(entry, &targets.reserved, diags, &mut note);
    }

    check_target_collisions(&targets.entries, diags, &mut note);

    match first_err {
        Some(r) => Err(r),
        None => Ok(()),
    }
}

pub(super) fn check_plan(
    ctx: &AnalysisContext<'_>,
    plan: &ApplyPlan,
    diags: &mut Diagnostics,
) -> Checked<()> {
    let mut first_err: Option<Reported> = None;
    let mut note = |r: Reported| {
        first_err.get_or_insert(r);
    };

    let deleted_in_batch: BTreeSet<&HomePath> = plan
        .items()
        .iter()
        .filter(|item| {
            item.action == Action::Delete
                && matches!(
                    item.disposition,
                    Disposition::Proceed | Disposition::Resolve(Choice::Delete)
                )
        })
        .map(|item| &item.target)
        .collect();

    let state_device_id = plan
        .state()
        .observation
        .parents
        .last()
        .or_else(|| match ctx.state {
            StateLoadResult::Loaded(s) => s.observation.parents.last(),
            _ => None,
        });

    for item in plan.items() {
        let declared_at = match &item.origin {
            ItemOrigin::Enabled { declared_at, .. } => Some(declared_at.clone()),
            ItemOrigin::Cleanup => None,
        };

        // 1. Unsupported target type when the item must operate on the target.
        let will_write = !matches!(
            item.disposition,
            Disposition::Retain(_) | Disposition::Resolve(Choice::Accept)
        ) && item.action != Action::Unchanged;
        if will_write
            && let Some(kind @ (EntryKind::Directory | EntryKind::Other(_))) =
                item.observation.kind()
        {
            let mut d = Diagnostic::new(
                codes::PREFLIGHT_UNSUPPORTED_TYPE,
                format!(
                    "cannot overwrite {} at {} for output {:?}: only regular files and symlinks can be taken over",
                    kind_name(kind),
                    item.target,
                    item.output.as_str(),
                ),
            )
            .with_subject(Subject::Output(item.output.clone()))
            .with_subject(Subject::Path(item.target.clone()))
            .with_hint(
                "remove or move the existing entry manually, or change the target path in manifest.toml",
            );
            if let Some(at) = declared_at.clone() {
                d = d.with_primary(at);
            }
            note(diags.error(d));
        }

        // 2. Missing target whose ancestor exists and is not a directory, and is
        // not being deleted in this batch.
        if !matches!(item.disposition, Disposition::Retain(_))
            && matches!(item.action, Action::Create | Action::Update)
            && let EntryState::Missing {
                blocker: Some((blocker_path, blocker_kind)),
            } = &item.observation.entry
            && !deleted_in_batch.contains(blocker_path)
        {
            let mut d = Diagnostic::new(
                codes::TARGET_ANCESTOR_NOT_DIR,
                format!(
                    "cannot create target {} for output {:?}: ancestor {} exists and is a {}",
                    item.target,
                    item.output.as_str(),
                    blocker_path,
                    kind_name(*blocker_kind),
                ),
            )
            .with_subject(Subject::Output(item.output.clone()))
            .with_subject(Subject::Path(item.target.clone()))
            .with_subject(Subject::Path(blocker_path.clone()))
            .with_hint(
                "remove or move the blocking entry, or change the target path in manifest.toml",
            );
            if let Some(at) = declared_at.clone() {
                d = d.with_primary(at);
            }
            note(diags.error(d));
        }

        // 3. Symlink takeover requires hard-link backup on the same filesystem as
        // the state directory (§6.5).
        if item.disposition == Disposition::Takeover
            && let EntryState::Present {
                kind: EntryKind::Symlink,
                id: link_id,
                ..
            } = item.observation.entry
            && let Some(state_id) = state_device_id
            && !link_id.same_device(state_id)
        {
            let mut d = Diagnostic::new(
                codes::PREFLIGHT_BACKUP_DEVICE,
                format!(
                    "cannot take over symlink {} for output {:?}: it is on a different filesystem from state directory {}",
                    item.target,
                    item.output.as_str(),
                    ctx.layout.state(),
                ),
            )
            .with_subject(Subject::Output(item.output.clone()))
            .with_subject(Subject::Path(item.target.clone()))
            .with_subject(Subject::Path(ctx.layout.state().clone()))
            .with_hint(
                "move XDG_STATE_HOME to the same filesystem as the target, or replace the symlink manually",
            );
            if let Some(at) = declared_at {
                d = d.with_primary(at);
            }
            note(diags.error(d));
        }
    }

    match first_err {
        Some(r) => Err(r),
        None => Ok(()),
    }
}

fn check_state(
    ctx: &AnalysisContext<'_>,
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) {
    let state_path = ctx.layout.state_file();
    match ctx.state {
        StateLoadResult::Loaded(_) => {}
        StateLoadResult::Corrupt { reason, line } => {
            let mut at = SourceLocation::new(Origin::Home(state_path.clone()));
            at.line = *line;
            note(diags.error(
                Diagnostic::new(
                    codes::PREFLIGHT_STATE,
                    format!("state file {state_path} is corrupt: {reason}"),
                )
                .with_primary(at)
                .with_subject(Subject::Path(state_path))
                .with_hint(
                    "inspect or remove the corrupt state file before applying; rosamta will not overwrite it",
                ),
            ));
        }
        StateLoadResult::Newer { format } => {
            note(diags.error(
                Diagnostic::new(
                    codes::PREFLIGHT_STATE,
                    format!(
                        "state file {state_path} was written by a newer version of rosamta (format version {format})"
                    ),
                )
                .with_primary(SourceLocation::new(Origin::Home(state_path.clone())))
                .with_subject(Subject::Path(state_path))
                .with_hint("upgrade rosamta to a version that supports this state file format"),
            ));
        }
        StateLoadResult::Unreadable(err) => {
            let hint = match &err.kind {
                FsErrorKind::LinkInPath { .. } => {
                    "rosamta does not follow symlinks in the state directory path"
                }
                _ => "check permissions and file type of the state file",
            };
            note(
                diags.error(
                    Diagnostic::new(
                        codes::PREFLIGHT_STATE,
                        format!("cannot read state file {state_path}: {err}"),
                    )
                    .with_primary(SourceLocation::new(Origin::Home(state_path.clone())))
                    .with_subject(Subject::Path(state_path))
                    .with_hint(hint),
                ),
            );
        }
    }
}

fn check_module_names(
    ctx: &AnalysisContext<'_>,
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) {
    let builtins = builtin::modules();
    let globals = TemplateEngine::global_names();

    for decl in ctx.config.modules.iter().filter(|m| !m.builtin) {
        if builtins.get(&decl.name).is_some() {
            note(diags.error(
                Diagnostic::new(
                    codes::PREFLIGHT_MODULE_NAME,
                    format!(
                        "user module {:?} has the same name as a built-in module",
                        decl.name.as_str()
                    ),
                )
                .with_primary(decl.declared_at.clone())
                .with_subject(Subject::Module(decl.name.clone()))
                .with_hint(
                    "choose a different module name; set built-in module values under [values.<module>]",
                ),
            ));
        } else if globals.contains(&decl.name.as_str()) {
            note(
                diags.error(
                    Diagnostic::new(
                        codes::PREFLIGHT_MODULE_NAME,
                        format!(
                            "user module {:?} has the same name as a reserved template global",
                            decl.name.as_str()
                        ),
                    )
                    .with_primary(decl.declared_at.clone())
                    .with_subject(Subject::Module(decl.name.clone()))
                    .with_hint(format!(
                        "choose a different module name; reserved template globals are: {}",
                        globals.join(", ")
                    )),
                ),
            );
        }
    }
}

fn check_all_assignments(
    ctx: &AnalysisContext<'_>,
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) {
    let mut checked: BTreeSet<(FieldRef, SourceLocation)> = BTreeSet::new();

    let mut visit = |a: &Assignment| {
        checked.insert((a.field.clone(), a.value.at.clone()));
        check_assignment(
            &a.field,
            &a.value,
            &a.key_at,
            &ctx.config.modules,
            diags,
            note,
        );
    };

    // Layer 2: user modules.
    for a in &ctx.config.assignments {
        visit(a);
    }
    // Layer 3: all profile rules, including rules that do not match this host.
    for rule in &ctx.config.profile.rules {
        for a in &rule.values {
            visit(a);
        }
    }
    // Layer 4: local settings.
    for a in &ctx.local.values {
        visit(a);
    }

    // Also check any non-builtin resolved values that were not present in the
    // raw assignment lists (for example in unit tests built with
    // `ResolvedValues::builder()`).
    for (field, resolved) in ctx.values.iter() {
        if resolved.source().layer == Layer::BuiltinDefault {
            continue;
        }
        let key = (field.clone(), resolved.value().at.clone());
        if checked.contains(&key) {
            continue;
        }
        check_assignment(
            field,
            resolved.value(),
            &resolved.source().at,
            &ctx.config.modules,
            diags,
            note,
        );
    }
}

fn check_assignment(
    field: &FieldRef,
    value: &Located<RawValue>,
    key_at: &SourceLocation,
    modules: &ModuleSet,
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) {
    let Some(module) = modules.get(&field.module) else {
        let mut d = Diagnostic::new(
            codes::PREFLIGHT_UNKNOWN_FIELD,
            format!(
                "unknown module {:?} in setting {}",
                field.module.as_str(),
                field
            ),
        )
        .with_primary(key_at.clone())
        .with_subject(Subject::Field(field.clone()));
        if let Some(hint) = similar(
            field.module.as_str(),
            modules.iter().map(|m| m.name.as_str()),
            "available modules are",
        ) {
            d = d.with_hint(hint);
        }
        note(diags.error(d));
        return;
    };

    let Some(decl) = module.fields.get(&field.field) else {
        let mut d = Diagnostic::new(
            codes::PREFLIGHT_UNKNOWN_FIELD,
            format!(
                "unknown field {:?} in module {:?}",
                field.field.as_str(),
                field.module.as_str()
            ),
        )
        .with_primary(key_at.clone())
        .with_subject(Subject::Field(field.clone()));
        if let Some(hint) = similar(
            field.field.as_str(),
            module.fields.keys().map(|f| f.as_str()),
            "available fields are",
        ) {
            d = d.with_hint(hint);
        }
        note(diags.error(d));
        return;
    };

    if let Err(violation) = decl.ty.check(value) {
        let path = format_element_path(field, &violation.element);
        note(
            diags.error(
                Diagnostic::new(
                    codes::PREFLIGHT_INVALID_VALUE,
                    format!("invalid value for {path}: expected {}", violation.condition),
                )
                .with_primary(violation.at)
                .with_subject(Subject::Field(field.clone()))
                .with_hint(format!("provide {}", violation.condition)),
            ),
        );
    }
}

fn format_element_path(field: &FieldRef, elements: &[ElementKey]) -> String {
    let mut out = field.to_string();
    for elem in elements {
        match elem {
            ElementKey::Index(i) => out.push_str(&format!("[{i}]")),
            ElementKey::Key(k) => {
                out.push('.');
                out.push_str(k);
            }
        }
    }
    out
}

fn check_required_and_collect(
    ctx: &AnalysisContext<'_>,
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) -> (
    BTreeMap<ModuleName, BTreeMap<FieldName, Option<FieldValue>>>,
    bool,
) {
    let mut modules_out: BTreeMap<ModuleName, BTreeMap<FieldName, Option<FieldValue>>> =
        BTreeMap::new();
    let mut has_conflicted = false;

    for module in ctx.config.modules.iter() {
        let mut fields_out: BTreeMap<FieldName, Option<FieldValue>> = BTreeMap::new();
        for decl in module.fields.values() {
            let field_ref = FieldRef {
                module: module.name.clone(),
                field: decl.name.clone(),
            };
            if ctx.values.is_conflicted(&field_ref) {
                has_conflicted = true;
                continue;
            }
            match ctx.values.get(&field_ref) {
                Some(resolved) => {
                    if let Ok(val) = decl.ty.check(resolved.value()) {
                        fields_out.insert(decl.name.clone(), Some(val));
                    }
                }
                None => {
                    if decl.required {
                        note(
                            diags.error(
                                Diagnostic::new(
                                    codes::PREFLIGHT_MISSING_VALUE,
                                    format!("missing value for required field {field_ref}"),
                                )
                                .with_primary(decl.declared_at.clone())
                                .with_subject(Subject::Field(field_ref.clone()))
                                .with_hint(format!(
                                    "set {field_ref} in a module file, profile.toml, or local.toml"
                                )),
                            ),
                        );
                    } else {
                        fields_out.insert(decl.name.clone(), None);
                    }
                }
            }
        }
        modules_out.insert(module.name.clone(), fields_out);
    }

    (modules_out, has_conflicted)
}

fn check_enabled_outputs(
    ctx: &AnalysisContext<'_>,
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) -> bool {
    let mut has_missing_source = false;
    let broken_targets: BTreeMap<&OutputName, &PlatformTargets> =
        ctx.config.manifest.broken_targets().collect();

    for (output_name, rule_indices) in ctx.enabled.iter() {
        if !ctx.config.is_declared(output_name) {
            warn_unknown_output(ctx, output_name, rule_indices, diags);
            continue;
        }

        if let Some(def) = ctx.config.manifest.get(output_name) {
            check_output_target(ctx, def, rule_indices, diags, note);
            match ctx.sources.get(output_name) {
                None => {
                    has_missing_source = true;
                }
                Some(LoadedSource::Verbatim { .. }) => {}
                Some(LoadedSource::Template(compiled)) => {
                    check_template_requires(ctx, def, compiled, diags, note);
                    check_template_unknown_refs(ctx, def, compiled, diags, note);
                }
            }
        } else if let Some(targets) = broken_targets.get(output_name)
            && let Some(raw) = targets.get(ctx.host.platform)
            && let Err(err) = raw.value.expand(ctx.host)
        {
            report_target_path_error(output_name, raw, &err, diags, note);
        }
    }

    has_missing_source
}

fn enable_locations(
    ctx: &AnalysisContext<'_>,
    output_name: &OutputName,
    rule_indices: &[usize],
) -> Vec<SourceLocation> {
    let mut locs = Vec::new();
    for &idx in rule_indices {
        let Some(rule) = ctx.config.profile.rules.get(idx) else {
            continue;
        };
        for entry in &rule.enable {
            if entry.value == *output_name {
                locs.push(entry.at.clone());
            }
        }
    }
    locs
}

fn warn_unknown_output(
    ctx: &AnalysisContext<'_>,
    output_name: &OutputName,
    rule_indices: &[usize],
    diags: &mut Diagnostics,
) {
    let mut d = Diagnostic::new(
        codes::PREFLIGHT_UNKNOWN_OUTPUT,
        format!("profile enables unknown output {:?}", output_name.as_str()),
    )
    .with_subject(Subject::Output(output_name.clone()));

    let locs = enable_locations(ctx, output_name, rule_indices);
    if let Some((first, rest)) = locs.split_first() {
        d = d.with_primary(first.clone());
        for extra in rest {
            d = d.with_related(extra.clone(), "also enabled here");
        }
    }

    let hint = similar(
        output_name.as_str(),
        ctx.config.manifest.outputs().map(|o| o.name.as_str()),
        "declared outputs are",
    )
    .unwrap_or_else(|| "remove it from profile.toml or declare it in manifest.toml".to_owned());
    d = d.with_hint(hint);

    diags.warning(d);
}

fn check_output_target(
    ctx: &AnalysisContext<'_>,
    def: &OutputDefinition,
    rule_indices: &[usize],
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) {
    let Some(raw) = def.targets.get(ctx.host.platform) else {
        let mut d = Diagnostic::new(
            codes::PREFLIGHT_NO_TARGET,
            format!(
                "enabled output {:?} has no target for {}",
                def.name.as_str(),
                ctx.host.platform.as_str()
            ),
        )
        .with_primary(def.declared_at.clone())
        .with_subject(Subject::Output(def.name.clone()))
        .with_hint(format!(
            "add target.{} in manifest.toml or restrict the profile rule to supported platforms",
            ctx.host.platform.as_str()
        ));
        for loc in enable_locations(ctx, &def.name, rule_indices) {
            d = d.with_related(loc, "enabled here");
        }
        note(diags.error(d));
        return;
    };

    if let Err(err) = raw.value.expand(ctx.host) {
        report_target_path_error(&def.name, raw, &err, diags, note);
    }
}

fn report_target_path_error(
    output_name: &OutputName,
    raw: &Located<crate::path::RawPath>,
    err: &PathError,
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) {
    let hint = match err {
        PathError::UndefinedVariable(var) => {
            format!("set environment variable {var} or change the target path in manifest.toml")
        }
        PathError::OutsideHome(_) | PathError::IsHome => {
            "target paths must resolve to a location inside the home directory".to_owned()
        }
        PathError::NotAbsolute(_) => {
            "target paths must expand to an absolute path inside the home directory".to_owned()
        }
        PathError::InvalidComponent { .. } | PathError::NotUtf8 => {
            "change the target path in manifest.toml to use valid path components".to_owned()
        }
    };
    note(
        diags.error(
            Diagnostic::new(
                codes::PREFLIGHT_TARGET_PATH,
                format!(
                    "invalid target {:?} for output {:?}: {err}",
                    raw.value.as_str(),
                    output_name.as_str()
                ),
            )
            .with_primary(raw.at.clone())
            .with_subject(Subject::Output(output_name.clone()))
            .with_hint(hint),
        ),
    );
}

fn check_template_requires(
    ctx: &AnalysisContext<'_>,
    def: &OutputDefinition,
    compiled: &crate::template::CompiledTemplate,
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) {
    for (mod_name, required) in &compiled.meta().requires {
        let req_display = format_versions(&required.value);
        match ctx.config.modules.get(mod_name) {
            None => {
                let mut d = Diagnostic::new(
                    codes::PREFLIGHT_INCOMPATIBLE_TEMPLATE,
                    format!(
                        "template for output {:?} requires module {:?} version {req_display}, but that module is not declared",
                        def.name.as_str(),
                        mod_name.as_str(),
                    ),
                )
                .with_primary(required.at.clone())
                .with_subject(Subject::Output(def.name.clone()))
                .with_subject(Subject::Module(mod_name.clone()));
                if let Some(hint) = similar(
                    mod_name.as_str(),
                    ctx.config.modules.iter().map(|m| m.name.as_str()),
                    "declared modules are",
                ) {
                    d = d.with_hint(hint);
                }
                note(diags.error(d));
            }
            Some(decl) => match decl.version {
                None => {
                    note(diags.error(
                        Diagnostic::new(
                            codes::PREFLIGHT_INCOMPATIBLE_TEMPLATE,
                            format!(
                                "template for output {:?} requires module {:?} version {req_display}, but the module declares no version",
                                def.name.as_str(),
                                mod_name.as_str(),
                            ),
                        )
                        .with_primary(required.at.clone())
                        .with_related(
                            decl.declared_at.clone(),
                            format!("module {:?} declared here without a version", mod_name.as_str()),
                        )
                        .with_subject(Subject::Output(def.name.clone()))
                        .with_subject(Subject::Module(mod_name.clone()))
                        .with_hint(format!(
                            "declare a compatible `version` on [modules.{}] or update the template's requires header",
                            mod_name.as_str()
                        )),
                    ));
                }
                Some(actual) if !required.value.contains(&actual) => {
                    note(diags.error(
                        Diagnostic::new(
                            codes::PREFLIGHT_INCOMPATIBLE_TEMPLATE,
                            format!(
                                "template for output {:?} requires module {:?} version {req_display}, but the module is version {actual}",
                                def.name.as_str(),
                                mod_name.as_str(),
                            ),
                        )
                        .with_primary(required.at.clone())
                        .with_related(
                            decl.declared_at.clone(),
                            format!("module {:?} is version {actual}", mod_name.as_str()),
                        )
                        .with_subject(Subject::Output(def.name.clone()))
                        .with_subject(Subject::Module(mod_name.clone()))
                        .with_hint(format!(
                            "update the template or module {:?} so their format versions match",
                            mod_name.as_str()
                        )),
                    ));
                }
                Some(_) => {}
            },
        }
    }
}

fn format_versions(versions: &[u32]) -> String {
    match versions {
        [v] => v.to_string(),
        many => format!(
            "[{}]",
            many.iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn check_template_unknown_refs(
    ctx: &AnalysisContext<'_>,
    def: &OutputDefinition,
    compiled: &crate::template::CompiledTemplate,
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) {
    for unk in compiled.unknown_references(&ctx.config.modules) {
        let mut d = Diagnostic::new(
            codes::TEMPLATE_UNKNOWN_REFERENCE,
            format!(
                "template for output {:?} references unknown {:?}",
                def.name.as_str(),
                unk.path
            ),
        )
        .with_subject(Subject::Output(def.name.clone()));

        if let Some((first, rest)) = unk.at.split_first() {
            d = d.with_primary(first.clone());
            for extra in rest {
                d = d.with_related(extra.clone(), "also referenced here");
            }
        } else {
            d = d.with_primary(def.source.at.clone());
        }

        if let Ok(field_ref) = unk.path.parse::<FieldRef>() {
            d = d.with_subject(Subject::Field(field_ref));
        } else if unk.path != "host"
            && let Ok(mod_name) = unk.path.parse::<ModuleName>()
        {
            d = d.with_subject(Subject::Module(mod_name));
        }

        if let Some(hint) = unknown_ref_hint(&unk.path, &ctx.config.modules) {
            d = d.with_hint(hint);
        }

        note(diags.error(d));
    }
}

fn unknown_ref_hint(path: &str, modules: &ModuleSet) -> Option<String> {
    let mut parts = path.split('.');
    let first = parts.next()?;
    let second = parts.next();

    if first == "host" {
        return second.and_then(|attr| {
            similar(attr, HOST_ATTRIBUTES.iter().copied(), "host attributes are")
        });
    }

    if let Some(field) = second
        && let Ok(mod_name) = first.parse::<ModuleName>()
        && let Some(decl) = modules.get(&mod_name)
    {
        return similar(
            field,
            decl.fields.keys().map(|f| f.as_str()),
            "available fields are",
        );
    }

    similar(
        first,
        modules
            .iter()
            .map(|m| m.name.as_str())
            .chain(std::iter::once("host")),
        "available modules are",
    )
}

fn check_target_walk(
    entry: &TargetEntry,
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) {
    let Err(err) = &entry.key else {
        return;
    };
    match &err.kind {
        FsErrorKind::LinkInPath {
            component,
            points_to,
        } => {
            let msg = match points_to {
                Some(dest) => format!(
                    "parent directory {component} of target {} (output {:?}) is a symlink pointing to {dest:?}",
                    entry.path,
                    entry.output.as_str()
                ),
                None => format!(
                    "parent directory {component} of target {} (output {:?}) is a symlink",
                    entry.path,
                    entry.output.as_str()
                ),
            };
            note(diags.error(
                Diagnostic::new(codes::PREFLIGHT_LINKED_PARENT, msg)
                    .with_primary(entry.declared_at.clone())
                    .with_subject(Subject::Output(entry.output.clone()))
                    .with_subject(Subject::Path(entry.path.clone()))
                    .with_hint(
                        "rosamta does not follow symlinks in parent directories; set target to the real path",
                    ),
            ));
        }
        _ => {
            note(
                diags.error(
                    Diagnostic::new(
                        codes::PREFLIGHT_TARGET_PATH,
                        format!(
                            "cannot inspect parent directory of target {} (output {:?}): {err}",
                            entry.path,
                            entry.output.as_str()
                        ),
                    )
                    .with_primary(entry.declared_at.clone())
                    .with_subject(Subject::Output(entry.output.clone()))
                    .with_subject(Subject::Path(entry.path.clone()))
                    .with_hint("check permissions and parent directories on the target path"),
                ),
            );
        }
    }
}

fn check_target_reserved(
    entry: &TargetEntry,
    reserved: &[(Reserved, LocationKey)],
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) {
    if entry.path.file_name().contains(".rosamta-tmp.") {
        note(diags.error(
            Diagnostic::new(
                codes::PREFLIGHT_RESERVED,
                format!(
                    "target {} of output {:?} uses a reserved temporary file name containing \".rosamta-tmp.\"",
                    entry.path,
                    entry.output.as_str()
                ),
            )
            .with_primary(entry.declared_at.clone())
            .with_subject(Subject::Output(entry.output.clone()))
            .with_subject(Subject::Path(entry.path.clone()))
            .with_hint("choose a target file name that does not contain \".rosamta-tmp.\""),
        ));
    }

    let Ok(entry_key) = &entry.key else {
        return;
    };

    for (res, res_key) in reserved {
        let rel_desc = match entry_key.relation(res_key) {
            Relation::Same => "is the",
            Relation::Descendant => "is inside the",
            Relation::Ancestor => "is an ancestor of the",
            Relation::Unrelated => continue,
        };
        let kind_label = match res {
            Reserved::SourceDir(_) => "source directory",
            Reserved::ConfigDir(_) => "config directory",
            Reserved::StateDir(_) => "state directory",
        };
        note(
            diags.error(
                Diagnostic::new(
                    codes::PREFLIGHT_RESERVED,
                    format!(
                        "target {} of output {:?} {rel_desc} reserved {kind_label} {}",
                        entry.path,
                        entry.output.as_str(),
                        res.path()
                    ),
                )
                .with_primary(entry.declared_at.clone())
                .with_subject(Subject::Output(entry.output.clone()))
                .with_subject(Subject::Path(entry.path.clone()))
                .with_hint(format!("choose a target outside the rosamta {kind_label}")),
            ),
        );
    }
}

fn check_target_collisions(
    entries: &[TargetEntry],
    diags: &mut Diagnostics,
    note: &mut impl FnMut(Reported),
) {
    // Group entries that resolve to the exact same LocationKey.
    let mut groups: Vec<(&LocationKey, Vec<&TargetEntry>)> = Vec::new();
    for entry in entries {
        let Ok(key) = &entry.key else {
            continue;
        };
        if let Some((_, group)) = groups
            .iter_mut()
            .find(|(k, _)| k.relation(key) == Relation::Same)
        {
            group.push(entry);
        } else {
            groups.push((key, vec![entry]));
        }
    }

    // Report exact-location collisions (2+ outputs targeting the same location).
    for (_, group) in &groups {
        if group.len() < 2 {
            continue;
        }
        let first = group[0];
        let names = group
            .iter()
            .map(|e| format!("{:?} ({})", e.output.as_str(), e.path))
            .collect::<Vec<_>>()
            .join(", ");
        let mut d = Diagnostic::new(
            codes::PREFLIGHT_COLLISION,
            format!("multiple outputs target the same location: {names}"),
        )
        .with_primary(first.declared_at.clone())
        .with_subject(Subject::Output(first.output.clone()))
        .with_subject(Subject::Path(first.path.clone()))
        .with_hint("give each enabled output a distinct target path in manifest.toml");
        for other in &group[1..] {
            d = d
                .with_related(
                    other.declared_at.clone(),
                    format!(
                        "output {:?} also targets {}",
                        other.output.as_str(),
                        other.path
                    ),
                )
                .with_subject(Subject::Output(other.output.clone()));
        }
        note(diags.error(d));
    }

    // Report ancestor/descendant collisions between distinct target locations.
    for i in 0..groups.len() {
        for j in (i + 1)..groups.len() {
            let (key_a, group_a) = &groups[i];
            let (key_b, group_b) = &groups[j];
            let (parent, child) = match key_a.relation(key_b) {
                Relation::Ancestor => (group_a[0], group_b[0]),
                Relation::Descendant => (group_b[0], group_a[0]),
                Relation::Same | Relation::Unrelated => continue,
            };
            note(diags.error(
                Diagnostic::new(
                    codes::PREFLIGHT_COLLISION,
                    format!(
                        "target {} of output {:?} is an ancestor of target {} of output {:?}",
                        parent.path,
                        parent.output.as_str(),
                        child.path,
                        child.output.as_str(),
                    ),
                )
                .with_primary(parent.declared_at.clone())
                .with_related(
                    child.declared_at.clone(),
                    format!("output {:?} targets {}", child.output.as_str(), child.path),
                )
                .with_subject(Subject::Output(parent.output.clone()))
                .with_subject(Subject::Output(child.output.clone()))
                .with_subject(Subject::Path(parent.path.clone()))
                .with_subject(Subject::Path(child.path.clone()))
                .with_hint(
                    "a path cannot be both a file and a parent directory; change one of the target paths in manifest.toml",
                ),
            ));
        }
    }
}

fn kind_name(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Regular => "regular file",
        EntryKind::Directory => "directory",
        EntryKind::Symlink => "symlink",
        EntryKind::Other(OtherKind::Fifo) => "FIFO",
        EntryKind::Other(OtherKind::Device) => "device file",
        EntryKind::Other(OtherKind::Socket) => "socket",
        EntryKind::Other(OtherKind::ReparsePoint) => "reparse point",
    }
}
