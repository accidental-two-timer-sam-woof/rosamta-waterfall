//! Path matching and undetermined references for queries (SDS §4.9).

use std::path::Path;

use super::hint::similar;
use super::{
    FindResult, ListingKind, OutputDescription, OutputKey, OutputListing, OutputSummary,
    QueryService, RefQuery, ResolvedValueDescription, TargetDisplay,
};
use crate::config::{EnabledOutputs, FieldDecl, OutputDefinition, OutputKind};
use crate::diag::{Checked, Diagnostic, Diagnostics, Reported, SourceLocation, Subject, codes};
use crate::host::HostContext;
use crate::name::{FieldRef, ModuleName, OutputName};
use crate::path::HomePath;
use crate::ports::Relation;

pub(super) fn list_outputs(
    query: &QueryService<'_>,
    _diags: &mut Diagnostics,
) -> Vec<OutputListing> {
    // `layout` is part of the §4.9 constructor signature; `sources` already
    // holds it for reading templates.
    let _ = query.layout;
    let enabled = query.config.profile.enabled(query.host, query.local);
    let mut listings: Vec<OutputListing> = query
        .config
        .manifest
        .outputs()
        .map(|def| OutputListing {
            summary: output_summary(def, &enabled, query.host),
            kind: listing_kind(def.kind),
            source: Some(def.source.value.clone()),
            ownership: Some(def.ownership.value),
            permissions: def.permissions.as_ref().map(|p| p.value),
            takeover: Some(def.takeover.value),
            enabled_by: enabled_by(query, &enabled, &def.name),
        })
        .collect();

    for (name, _at) in query.config.manifest.removed_builtins() {
        listings.push(OutputListing {
            summary: OutputSummary {
                name: name.clone(),
                target: TargetDisplay::Unavailable("removed built-in output".to_owned()),
                enabled: false,
            },
            kind: ListingKind::BuiltinRemoved,
            source: None,
            ownership: None,
            permissions: None,
            takeover: None,
            enabled_by: Vec::new(),
        });
    }

    listings.sort_by(|a, b| a.summary.name.cmp(&b.summary.name));
    listings
}

pub(super) fn find_outputs(
    query: &QueryService<'_>,
    q: &RefQuery,
    diags: &mut Diagnostics,
) -> Checked<FindResult> {
    match q {
        RefQuery::Module(module) => {
            if query.config.modules.get(module).is_none() {
                return Err(report_unknown_module(query, module, diags));
            }
        }
        RefQuery::Field(field) => {
            lookup_field(query, field, diags)?;
        }
    }

    let enabled = query.config.profile.enabled(query.host, query.local);
    let mut outputs = Vec::new();
    let mut undetermined = Vec::new();

    for def in query.config.manifest.outputs() {
        let summary = output_summary(def, &enabled, query.host);
        match query.sources.references(def, diags) {
            Ok(refs) => {
                let matched = match q {
                    RefQuery::Module(m) => refs.mentions_module(m),
                    RefQuery::Field(f) => refs.mentions_field(f),
                };
                if matched {
                    outputs.push(summary);
                }
            }
            Err(_reported) => {
                undetermined.push(summary);
            }
        }
    }

    Ok(FindResult {
        outputs,
        undetermined,
    })
}

pub(super) fn describe_output(
    query: &QueryService<'_>,
    key: &OutputKey,
    diags: &mut Diagnostics,
) -> Checked<Vec<OutputDescription>> {
    let enabled = query.config.profile.enabled(query.host, query.local);
    match key {
        OutputKey::Name(name) => {
            let Some(def) = query.config.manifest.get(name) else {
                return Err(report_unknown_output(query, name, diags));
            };
            let description = build_description(query, def, &enabled, diags)?;
            Ok(vec![description])
        }
        OutputKey::Path(path) => describe_output_by_path(query, path, &enabled, diags),
    }
}

pub(super) fn describe_value(
    query: &QueryService<'_>,
    field: &FieldRef,
    diags: &mut Diagnostics,
) -> Checked<ResolvedValueDescription> {
    let decl = lookup_field(query, field, diags)?;

    if query.values.is_conflicted(field) {
        if has_duplicate_diagnostic(diags, field)
            && let Some(reported) = diags.reported()
        {
            return Err(reported);
        }
        return Err(diags.error(
            Diagnostic::new(
                codes::VALUES_DUPLICATE,
                format!("{field} is set more than once in the same layer"),
            )
            .with_primary(decl.declared_at.clone())
            .with_subject(Subject::Field(field.clone()))
            .with_hint("keep one setting; values in the same layer do not override each other"),
        ));
    }

    match query.values.get(field) {
        Some(resolved) => Ok(ResolvedValueDescription {
            field: field.clone(),
            declared_at: decl.declared_at.clone(),
            value: Some(resolved.value().clone()),
            source: Some(resolved.source().clone()),
            overridden: resolved.overridden().to_vec(),
        }),
        None => Ok(ResolvedValueDescription {
            field: field.clone(),
            declared_at: decl.declared_at.clone(),
            value: None,
            source: None,
            overridden: Vec::new(),
        }),
    }
}

fn describe_output_by_path(
    query: &QueryService<'_>,
    path: &Path,
    enabled: &EnabledOutputs,
    diags: &mut Diagnostics,
) -> Checked<Vec<OutputDescription>> {
    let target_home = HomePath::from_absolute(path, query.host).map_err(|err| {
        diags.error(
            Diagnostic::new(
                codes::QUERY_PATH,
                format!("invalid path {:?}: {err}", path.display()),
            )
            .with_hint("provide an absolute path inside the home directory"),
        )
    })?;

    let target_key = query.fs.location_key(&target_home).map_err(|err| {
        diags.error(
            Diagnostic::new(
                codes::QUERY_PATH,
                format!("cannot inspect path {target_home}: {err}"),
            )
            .with_subject(Subject::Path(target_home.clone()))
            .with_hint("check that the path and its parent directories are accessible"),
        )
    })?;

    let mut matched = Vec::new();
    for def in query.config.manifest.outputs() {
        let Some(raw_target) = def.targets.get(query.host.platform) else {
            continue;
        };
        let Ok(def_home) = raw_target.value.expand(query.host) else {
            continue;
        };
        let Ok(def_key) = query.fs.location_key(&def_home) else {
            continue;
        };
        if target_key.relation(&def_key) == Relation::Same {
            matched.push(def);
        }
    }

    if matched.is_empty() {
        return Err(diags.error(
            Diagnostic::new(
                codes::QUERY_NO_MATCH,
                format!("no output targets {target_home}"),
            )
            .with_subject(Subject::Path(target_home))
            .with_hint("run `rosamta list` to see declared outputs and their targets"),
        ));
    }

    let mut descriptions = Vec::with_capacity(matched.len());
    let mut failed: Option<Reported> = None;
    for def in matched {
        match build_description(query, def, enabled, diags) {
            Ok(desc) => descriptions.push(desc),
            Err(reported) => failed = Some(reported),
        }
    }
    if let Some(reported) = failed {
        return Err(reported);
    }
    Ok(descriptions)
}

fn build_description(
    query: &QueryService<'_>,
    def: &OutputDefinition,
    enabled: &EnabledOutputs,
    diags: &mut Diagnostics,
) -> Checked<OutputDescription> {
    let references = query.sources.references(def, diags)?;
    Ok(OutputDescription {
        summary: output_summary(def, enabled, query.host),
        source: def.source.value.clone(),
        references,
    })
}

fn output_summary(
    def: &OutputDefinition,
    enabled: &EnabledOutputs,
    host: &HostContext,
) -> OutputSummary {
    OutputSummary {
        name: def.name.clone(),
        target: target_display(def, host),
        enabled: enabled.contains(&def.name),
    }
}

fn target_display(def: &OutputDefinition, host: &HostContext) -> TargetDisplay {
    let Some(raw) = def.targets.get(host.platform) else {
        return TargetDisplay::Unavailable(format!("no target for {}", host.platform.as_str()));
    };
    match raw.value.expand(host) {
        Ok(path) => TargetDisplay::Path(path),
        Err(err) => TargetDisplay::Unavailable(err.to_string()),
    }
}

fn listing_kind(kind: OutputKind) -> ListingKind {
    match kind {
        OutputKind::User => ListingKind::User,
        OutputKind::Builtin => ListingKind::Builtin,
        OutputKind::BuiltinOverridden => ListingKind::BuiltinOverridden,
    }
}

fn enabled_by(
    query: &QueryService<'_>,
    enabled: &EnabledOutputs,
    name: &OutputName,
) -> Vec<SourceLocation> {
    enabled
        .rules(name)
        .iter()
        .filter_map(|&idx| query.config.profile.rules.get(idx))
        .map(|rule| rule.declared_at.clone())
        .collect()
}

fn lookup_field<'a>(
    query: &'a QueryService<'_>,
    field: &FieldRef,
    diags: &mut Diagnostics,
) -> Checked<&'a FieldDecl> {
    let Some(module) = query.config.modules.get(&field.module) else {
        return Err(report_unknown_module(query, &field.module, diags));
    };
    let Some(decl) = module.fields.get(&field.field) else {
        let mut d = Diagnostic::new(
            codes::QUERY_UNKNOWN_FIELD,
            format!(
                "unknown field {:?} in module {:?}",
                field.field.as_str(),
                field.module.as_str()
            ),
        )
        .with_subject(Subject::Field(field.clone()));
        if let Some(hint) = similar(
            field.field.as_str(),
            module.fields.keys().map(|f| f.as_str()),
            "available fields are",
        ) {
            d = d.with_hint(hint);
        }
        return Err(diags.error(d));
    };
    Ok(decl)
}

fn report_unknown_module(
    query: &QueryService<'_>,
    module: &ModuleName,
    diags: &mut Diagnostics,
) -> Reported {
    let mut d = Diagnostic::new(
        codes::QUERY_UNKNOWN_MODULE,
        format!("unknown module {:?}", module.as_str()),
    )
    .with_subject(Subject::Module(module.clone()));
    if let Some(hint) = similar(
        module.as_str(),
        query.config.modules.iter().map(|m| m.name.as_str()),
        "available modules are",
    ) {
        d = d.with_hint(hint);
    }
    diags.error(d)
}

fn report_unknown_output(
    query: &QueryService<'_>,
    name: &OutputName,
    diags: &mut Diagnostics,
) -> Reported {
    let removed_at = query
        .config
        .manifest
        .removed_builtins()
        .find(|&(n, _)| n == name)
        .map(|(_, at)| at.clone());

    let mut d = Diagnostic::new(
        codes::QUERY_UNKNOWN_OUTPUT,
        if removed_at.is_some() {
            format!("built-in output {:?} has been removed", name.as_str())
        } else {
            format!("unknown output {:?}", name.as_str())
        },
    )
    .with_subject(Subject::Output(name.clone()));

    if let Some(at) = removed_at {
        d = d.with_primary(at).with_hint(
            "remove `removed = true` from manifest.toml to restore this built-in output",
        );
    } else if let Some(hint) = similar(
        name.as_str(),
        query.config.manifest.outputs().map(|o| o.name.as_str()),
        "available outputs are",
    ) {
        d = d.with_hint(hint);
    }
    diags.error(d)
}

fn has_duplicate_diagnostic(diags: &Diagnostics, field: &FieldRef) -> bool {
    let target = Subject::Field(field.clone());
    diags
        .iter()
        .any(|d| d.code == codes::VALUES_DUPLICATE && d.subjects.contains(&target))
}
