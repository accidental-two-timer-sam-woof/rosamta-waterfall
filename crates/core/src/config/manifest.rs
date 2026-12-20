//! Manifest parsing and merging with built-in outputs (SDS §4.3, §5.4, §5.6,
//! §5.13).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use toml_edit::{Document, Item, TableLike};

use super::builtin::BuiltinTemplate;
use super::dup_scan::report_duplicate_outputs;
use super::parse::{
    LineIndex, is_duplicate_toml_error, normalize_lf, report_unknown_key, similar_names,
};
use super::schema::{self, FileKind};
use super::{
    Manifest, OutputDefinition, OutputKind, Ownership, PlatformTargets, SourceSpec, TemplateRef,
};
use crate::diag::{
    Checked, Diagnostic, Diagnostics, Located, Origin, Reported, SourceLocation, Subject, codes,
};
use crate::name::{OutputName, Permissions};
use crate::path::{RawPath, SourceRelPath};

/// Result of parsing `manifest.toml` merged with built-in outputs.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) struct ParsedManifest {
    pub(super) manifest: Manifest,
    pub(super) declared_with_errors: BTreeSet<OutputName>,
    pub(super) had_error: bool,
}

static BUILTIN_OUTPUTS: OnceLock<BTreeMap<OutputName, OutputDefinition>> = OnceLock::new();

/// Built-in output declarations parsed from `builtin/manifest.toml` (§5.6).
pub(super) fn builtin_outputs() -> &'static BTreeMap<OutputName, OutputDefinition> {
    BUILTIN_OUTPUTS.get_or_init(|| {
        let mut diags = Diagnostics::new();
        let origin = Origin::Builtin("builtin:manifest");
        let lf = normalize_lf(include_str!("builtin/manifest.toml"));
        let index = LineIndex::new(lf.clone());
        let doc = match Document::parse(lf) {
            Ok(doc) => doc,
            Err(err) => panic!("built-in manifest.toml failed to parse: {err}"),
        };
        let mut outputs = BTreeMap::new();
        let Some(outputs_table) = doc.as_table().get("outputs").and_then(Item::as_table_like)
        else {
            panic!("built-in manifest.toml must contain an [outputs] table");
        };
        for (key, item) in outputs_table.iter() {
            let name: OutputName = match key.parse() {
                Ok(n) => n,
                Err(err) => panic!("built-in manifest.toml invalid output name {key:?}: {err}"),
            };
            let Some(table) = item.as_table_like() else {
                panic!("built-in manifest.toml output {name} must be a table");
            };
            let declared_at = SourceLocation::new(origin.clone());
            let (def, _broken, err) = parse_user_output(
                name.clone(),
                declared_at,
                table,
                &origin,
                &index,
                OutputKind::Builtin,
                &mut diags,
            );
            assert!(
                err.is_none() && diags.is_empty(),
                "built-in manifest.toml output {name} has errors: {:?}",
                diags.iter().collect::<Vec<_>>()
            );
            if let Some(def) = def {
                outputs.insert(name, def);
            }
        }
        outputs
    })
}

/// Parses `manifest.toml` text without touching the filesystem (`ManifestService`).
pub(super) fn parse_manifest(
    text: &str,
    origin: &Origin,
    diags: &mut Diagnostics,
) -> Checked<Manifest> {
    let parsed = parse_manifest_text(text, origin, diags);
    if let Some(err) = parsed.first_error {
        return Err(err);
    }
    Ok(parsed.manifest)
}

/// Parses `manifest.toml` and merges it with built-in outputs.
///
/// On a TOML parse error, runs the FR-MAN-004 supplementary duplicate-output
/// scan before falling back to `toml_edit`'s diagnostic, and returns an empty
/// manifest (with `had_error = true`).
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn parse_manifest_full(
    text: &str,
    origin: &Origin,
    diags: &mut Diagnostics,
) -> ParsedManifest {
    let parsed = parse_manifest_text(text, origin, diags);
    ParsedManifest {
        manifest: parsed.manifest,
        declared_with_errors: parsed.declared_with_errors,
        had_error: parsed.first_error.is_some(),
    }
}

struct ParsedManifestInternal {
    manifest: Manifest,
    declared_with_errors: BTreeSet<OutputName>,
    first_error: Option<Reported>,
}

fn parse_manifest_text(
    text: &str,
    origin: &Origin,
    diags: &mut Diagnostics,
) -> ParsedManifestInternal {
    let lf = normalize_lf(text);
    let index = LineIndex::new(lf.clone());
    let doc = match Document::parse(lf.clone()) {
        Ok(doc) => doc,
        Err(err) => {
            let err_is_dup = is_duplicate_toml_error(&err);
            let dup_reported = report_duplicate_outputs(&lf, &index, origin, diags);
            let toml_reported = if dup_reported.is_none() || !err_is_dup {
                let at = index.span_loc(origin, err.span());
                let code = if err_is_dup {
                    codes::CONFIG_DUPLICATE
                } else {
                    codes::CONFIG_SYNTAX
                };
                Some(diags.error(Diagnostic::new(code, err.message().to_owned()).with_primary(at)))
            } else {
                None
            };
            return ParsedManifestInternal {
                manifest: Manifest::default(),
                declared_with_errors: BTreeSet::new(),
                first_error: dup_reported.or(toml_reported),
            };
        }
    };

    let builtins = builtin_outputs();
    let mut outputs: BTreeMap<OutputName, OutputDefinition> = builtins.clone();
    let mut removed_builtins: BTreeMap<OutputName, SourceLocation> = BTreeMap::new();
    let mut broken_targets: BTreeMap<OutputName, PlatformTargets> = BTreeMap::new();
    let mut declared_with_errors: BTreeSet<OutputName> = BTreeSet::new();
    let mut first_error: Option<Reported> = None;

    let mut note_err = |r: Reported| {
        if first_error.is_none() {
            first_error = Some(r);
        }
    };

    let allowed_top = schema::allowed_keys(FileKind::Manifest, "");
    let root = doc.as_table();

    for (key, item) in root.iter() {
        let key_at = index.span_loc(origin, root.key(key).and_then(|k| k.span()));
        match key {
            "outputs" => {
                let Some(table) = item.as_table_like() else {
                    note_err(
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                "`outputs` must be a table",
                            )
                            .with_primary(index.span_loc(origin, item.span())),
                        ),
                    );
                    continue;
                };
                for (name_str, out_item) in table.iter() {
                    let name_at =
                        index.span_loc(origin, table.key(name_str).and_then(|k| k.span()));
                    let name: OutputName = match name_str.parse() {
                        Ok(n) => n,
                        Err(err) => {
                            note_err(
                                diags.error(
                                    Diagnostic::new(codes::CONFIG_INVALID_VALUE, err.to_string())
                                        .with_primary(name_at),
                                ),
                            );
                            continue;
                        }
                    };
                    let header_at = index.span_loc(
                        origin,
                        out_item
                            .span()
                            .or_else(|| table.key(name_str).and_then(|k| k.span())),
                    );
                    if builtins.contains_key(&name) {
                        note_err(
                            diags.error(
                                Diagnostic::new(
                                    codes::CONFIG_BUILTIN_NAME,
                                    format!("output {name:?} uses the name of a built-in output"),
                                )
                                .with_primary(header_at)
                                .with_subject(Subject::Output(name.clone()))
                                .with_hint(format!(
                                    "use [builtin.{name}] to override or remove a built-in output"
                                )),
                            ),
                        );
                        declared_with_errors.insert(name);
                        continue;
                    }
                    let Some(out_table) = out_item.as_table_like() else {
                        note_err(
                            diags.error(
                                Diagnostic::new(
                                    codes::CONFIG_INVALID_VALUE,
                                    format!("outputs.{name} must be a table"),
                                )
                                .with_primary(index.span_loc(origin, out_item.span()))
                                .with_subject(Subject::Output(name.clone())),
                            ),
                        );
                        declared_with_errors.insert(name);
                        continue;
                    };
                    let (def, partial_targets, out_err) = parse_user_output(
                        name.clone(),
                        header_at,
                        out_table,
                        origin,
                        &index,
                        OutputKind::User,
                        diags,
                    );
                    if let Some(r) = out_err {
                        note_err(r);
                        declared_with_errors.insert(name.clone());
                        if has_any_target(&partial_targets) {
                            broken_targets.insert(name, partial_targets);
                        }
                    } else if let Some(def) = def {
                        outputs.insert(name, def);
                    }
                }
            }
            "builtin" => {
                let Some(table) = item.as_table_like() else {
                    note_err(
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                "`builtin` must be a table",
                            )
                            .with_primary(index.span_loc(origin, item.span())),
                        ),
                    );
                    continue;
                };
                for (name_str, out_item) in table.iter() {
                    let name_at =
                        index.span_loc(origin, table.key(name_str).and_then(|k| k.span()));
                    let name: OutputName = match name_str.parse() {
                        Ok(n) => n,
                        Err(err) => {
                            note_err(
                                diags.error(
                                    Diagnostic::new(codes::CONFIG_INVALID_VALUE, err.to_string())
                                        .with_primary(name_at),
                                ),
                            );
                            continue;
                        }
                    };
                    let header_at = index.span_loc(
                        origin,
                        out_item
                            .span()
                            .or_else(|| table.key(name_str).and_then(|k| k.span())),
                    );
                    let Some(base) = builtins.get(&name) else {
                        let similar =
                            similar_names(name.as_str(), builtins.keys().map(OutputName::as_str));
                        let mut diag = Diagnostic::new(
                            codes::CONFIG_UNKNOWN_BUILTIN,
                            format!("unknown built-in output {name:?}"),
                        )
                        .with_primary(header_at)
                        .with_subject(Subject::Output(name));
                        if !similar.is_empty() {
                            diag = diag.with_hint(format!("did you mean {}?", similar.join(", ")));
                        } else {
                            let all: Vec<_> = builtins.keys().map(OutputName::as_str).collect();
                            diag = diag.with_hint(format!(
                                "available built-in outputs: {}",
                                all.join(", ")
                            ));
                        }
                        note_err(diags.error(diag));
                        continue;
                    };
                    let Some(out_table) = out_item.as_table_like() else {
                        note_err(
                            diags.error(
                                Diagnostic::new(
                                    codes::CONFIG_INVALID_VALUE,
                                    format!("builtin.{name} must be a table"),
                                )
                                .with_primary(index.span_loc(origin, out_item.span()))
                                .with_subject(Subject::Output(name.clone())),
                            ),
                        );
                        outputs.remove(&name);
                        declared_with_errors.insert(name);
                        continue;
                    };
                    match parse_builtin_override(base, header_at, out_table, origin, &index, diags)
                    {
                        BuiltinResult::Removed(at) => {
                            outputs.remove(&name);
                            removed_builtins.insert(name, at);
                        }
                        BuiltinResult::Overridden(def) => {
                            outputs.insert(name, *def);
                        }
                        BuiltinResult::Broken(partial_targets, r) => {
                            note_err(r);
                            outputs.remove(&name);
                            declared_with_errors.insert(name.clone());
                            if has_any_target(&partial_targets) {
                                broken_targets.insert(name, *partial_targets);
                            }
                        }
                    }
                }
            }
            other => {
                note_err(report_unknown_key(other, key_at, &allowed_top, diags));
            }
        }
    }

    ParsedManifestInternal {
        manifest: Manifest {
            outputs,
            removed_builtins,
            broken_targets,
        },
        declared_with_errors,
        first_error,
    }
}

fn has_any_target(targets: &PlatformTargets) -> bool {
    targets.linux.is_some() || targets.macos.is_some() || targets.windows.is_some()
}

fn parse_user_output(
    name: OutputName,
    declared_at: SourceLocation,
    table: &dyn TableLike,
    origin: &Origin,
    index: &LineIndex,
    kind: OutputKind,
    diags: &mut Diagnostics,
) -> (Option<OutputDefinition>, PlatformTargets, Option<Reported>) {
    let allowed = schema::allowed_keys(FileKind::Manifest, "outputs.<name>.");
    let mut first_err: Option<Reported> = None;
    let mut note = |r: Reported| {
        if first_err.is_none() {
            first_err = Some(r);
        }
    };
    let mut template_item: Option<&Item> = None;
    let mut copy_item: Option<&Item> = None;
    let mut target_item: Option<&Item> = None;
    let mut ownership = Located::new(Ownership::Full, declared_at.clone());
    let mut permissions: Option<Located<Permissions>> = None;
    let mut takeover = Located::new(false, declared_at.clone());

    for (key, item) in table.iter() {
        let key_at = index.span_loc(origin, table.key(key).and_then(|k| k.span()));
        match key {
            "template" => template_item = Some(item),
            "copy" => copy_item = Some(item),
            "target" => target_item = Some(item),
            "ownership" => match parse_ownership(item, &name, origin, index, diags) {
                Ok(v) => ownership = v,
                Err(r) => note(r),
            },
            "permissions" => match parse_permissions(item, &name, origin, index, diags) {
                Ok(v) => permissions = Some(v),
                Err(r) => note(r),
            },
            "takeover" => match parse_takeover(item, &name, origin, index, diags) {
                Ok(v) => takeover = v,
                Err(r) => note(r),
            },
            other => note(report_unknown_key(other, key_at, &allowed, diags)),
        }
    }

    let source = match (template_item, copy_item) {
        (Some(t), None) => parse_template_spec(t, &name, origin, index, diags),
        (None, Some(c)) => parse_copy_spec(c, &name, origin, index, diags),
        (Some(_), Some(_)) => Err(diags.error(
            Diagnostic::new(
                codes::CONFIG_SOURCE_CHOICE,
                format!("output {name:?} must not set both `template` and `copy`"),
            )
            .with_primary(declared_at.clone())
            .with_subject(Subject::Output(name.clone())),
        )),
        (None, None) => Err(diags.error(
            Diagnostic::new(
                codes::CONFIG_SOURCE_CHOICE,
                format!("output {name:?} must set either `template` or `copy`"),
            )
            .with_primary(declared_at.clone())
            .with_subject(Subject::Output(name.clone())),
        )),
    };
    let source = match source {
        Ok(s) => Some(s),
        Err(r) => {
            note(r);
            None
        }
    };

    let targets = match target_item {
        Some(item) => {
            let (t, t_err) = parse_target_item(
                item,
                &PlatformTargets::default(),
                &name,
                origin,
                index,
                diags,
            );
            if let Some(r) = t_err {
                note(r);
            }
            t
        }
        None => {
            note(
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_MISSING_KEY,
                        format!("output {name:?} is missing required key `target`"),
                    )
                    .with_primary(declared_at.clone())
                    .with_subject(Subject::Output(name.clone())),
                ),
            );
            PlatformTargets::default()
        }
    };

    if let Some(err) = first_err {
        (None, targets, Some(err))
    } else if let Some(source) = source {
        (
            Some(OutputDefinition {
                name,
                kind,
                declared_at,
                source,
                targets: targets.clone(),
                ownership,
                permissions,
                takeover,
            }),
            targets,
            None,
        )
    } else {
        unreachable!("source is None only when first_err is Some")
    }
}

enum BuiltinResult {
    Removed(SourceLocation),
    Overridden(Box<OutputDefinition>),
    Broken(Box<PlatformTargets>, Reported),
}

fn parse_builtin_override(
    base: &OutputDefinition,
    declared_at: SourceLocation,
    table: &dyn TableLike,
    origin: &Origin,
    index: &LineIndex,
    diags: &mut Diagnostics,
) -> BuiltinResult {
    let name = &base.name;
    let allowed = schema::allowed_keys(FileKind::Manifest, "builtin.<name>.");
    let mut first_err: Option<Reported> = None;
    let mut note = |r: Reported| {
        if first_err.is_none() {
            first_err = Some(r);
        }
    };
    let mut removed = false;
    let mut other_keys = false;
    let mut template_item: Option<&Item> = None;
    let mut copy_item: Option<&Item> = None;
    let mut target_item: Option<&Item> = None;

    let mut def = base.clone();
    def.kind = OutputKind::BuiltinOverridden;
    def.declared_at = declared_at.clone();

    for (key, item) in table.iter() {
        let key_at = index.span_loc(origin, table.key(key).and_then(|k| k.span()));
        if key != "removed" {
            other_keys = true;
        }
        match key {
            "removed" => match item.as_bool() {
                Some(b) => removed = b,
                None => note(
                    diags.error(
                        Diagnostic::new(
                            codes::CONFIG_INVALID_VALUE,
                            format!("builtin.{name}.removed must be a boolean"),
                        )
                        .with_primary(index.span_loc(origin, item.span()))
                        .with_subject(Subject::Output(name.clone())),
                    ),
                ),
            },
            "template" => template_item = Some(item),
            "copy" => copy_item = Some(item),
            "target" => target_item = Some(item),
            "ownership" => match parse_ownership(item, name, origin, index, diags) {
                Ok(v) => def.ownership = v,
                Err(r) => note(r),
            },
            "permissions" => match parse_permissions(item, name, origin, index, diags) {
                Ok(v) => def.permissions = Some(v),
                Err(r) => note(r),
            },
            "takeover" => match parse_takeover(item, name, origin, index, diags) {
                Ok(v) => def.takeover = v,
                Err(r) => note(r),
            },
            other => note(report_unknown_key(other, key_at, &allowed, diags)),
        }
    }

    if removed {
        if other_keys {
            let r = diags.error(
                Diagnostic::new(
                    codes::CONFIG_REMOVED_WITH_PROPERTIES,
                    format!(
                        "builtin.{name} has `removed = true` and must not have other properties"
                    ),
                )
                .with_primary(declared_at)
                .with_subject(Subject::Output(name.clone()))
                .with_hint("remove the other keys from this table, or set removed = false"),
            );
            return BuiltinResult::Broken(Box::default(), first_err.unwrap_or(r));
        }
        return BuiltinResult::Removed(declared_at);
    }

    match (template_item, copy_item) {
        (Some(_), Some(_)) => note(
            diags.error(
                Diagnostic::new(
                    codes::CONFIG_SOURCE_CHOICE,
                    format!("builtin.{name} must not set both `template` and `copy`"),
                )
                .with_primary(declared_at)
                .with_subject(Subject::Output(name.clone())),
            ),
        ),
        (Some(t), None) => match parse_template_spec(t, name, origin, index, diags) {
            Ok(spec) => def.source = spec,
            Err(r) => note(r),
        },
        (None, Some(c)) => match parse_copy_spec(c, name, origin, index, diags) {
            Ok(spec) => def.source = spec,
            Err(r) => note(r),
        },
        (None, None) => {}
    }

    if let Some(item) = target_item {
        let (merged, t_err) = parse_target_item(item, &base.targets, name, origin, index, diags);
        def.targets = merged;
        if let Some(r) = t_err {
            note(r);
        }
    }

    match first_err {
        Some(r) => BuiltinResult::Broken(Box::new(def.targets), r),
        None => BuiltinResult::Overridden(Box::new(def)),
    }
}

fn parse_template_spec(
    item: &Item,
    name: &OutputName,
    origin: &Origin,
    index: &LineIndex,
    diags: &mut Diagnostics,
) -> Checked<Located<SourceSpec>> {
    let at = index.span_loc(origin, item.span());
    let Some(text) = item.as_str() else {
        return Err(diags.error(
            Diagnostic::new(
                codes::CONFIG_INVALID_VALUE,
                format!("output {name:?}: `template` must be a string"),
            )
            .with_primary(at)
            .with_subject(Subject::Output(name.clone())),
        ));
    };
    if let Some(builtin_name) = text.strip_prefix("builtin:") {
        match BuiltinTemplate::from_name(builtin_name) {
            Some(t) => Ok(Located::new(
                SourceSpec::Template(TemplateRef::Builtin(t)),
                at,
            )),
            None => {
                let similar =
                    similar_names(builtin_name, BuiltinTemplate::ALL.iter().map(|t| t.name()));
                let mut diag = Diagnostic::new(
                    codes::CONFIG_INVALID_VALUE,
                    format!("output {name:?}: unknown built-in template {text:?}"),
                )
                .with_primary(at)
                .with_subject(Subject::Output(name.clone()));
                if !similar.is_empty() {
                    diag = diag.with_hint(format!(
                        "did you mean {}?",
                        similar
                            .into_iter()
                            .map(|s| format!("builtin:{s}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                Err(diags.error(diag))
            }
        }
    } else {
        match SourceRelPath::parse(text) {
            Ok(rel) => Ok(Located::new(
                SourceSpec::Template(TemplateRef::User(rel)),
                at,
            )),
            Err(err) => Err(diags.error(
                Diagnostic::new(
                    codes::CONFIG_INVALID_VALUE,
                    format!("output {name:?}: invalid template path: {err}"),
                )
                .with_primary(at)
                .with_subject(Subject::Output(name.clone())),
            )),
        }
    }
}

fn parse_copy_spec(
    item: &Item,
    name: &OutputName,
    origin: &Origin,
    index: &LineIndex,
    diags: &mut Diagnostics,
) -> Checked<Located<SourceSpec>> {
    let at = index.span_loc(origin, item.span());
    let Some(text) = item.as_str() else {
        return Err(diags.error(
            Diagnostic::new(
                codes::CONFIG_INVALID_VALUE,
                format!("output {name:?}: `copy` must be a string"),
            )
            .with_primary(at)
            .with_subject(Subject::Output(name.clone())),
        ));
    };
    match SourceRelPath::parse(text) {
        Ok(rel) => Ok(Located::new(SourceSpec::Verbatim(rel), at)),
        Err(err) => Err(diags.error(
            Diagnostic::new(
                codes::CONFIG_INVALID_VALUE,
                format!("output {name:?}: invalid copy path: {err}"),
            )
            .with_primary(at)
            .with_subject(Subject::Output(name.clone())),
        )),
    }
}

fn parse_target_item(
    item: &Item,
    base: &PlatformTargets,
    name: &OutputName,
    origin: &Origin,
    index: &LineIndex,
    diags: &mut Diagnostics,
) -> (PlatformTargets, Option<Reported>) {
    let at = index.span_loc(origin, item.span());
    if let Some(text) = item.as_str() {
        match RawPath::parse(text) {
            Ok(raw) => {
                let loc = Located::new(raw, at);
                (
                    PlatformTargets::new(Some(loc.clone()), Some(loc.clone()), Some(loc)),
                    None,
                )
            }
            Err(err) => {
                let r = diags.error(
                    Diagnostic::new(
                        codes::CONFIG_INVALID_VALUE,
                        format!("output {name:?}: invalid target path: {err}"),
                    )
                    .with_primary(at)
                    .with_subject(Subject::Output(name.clone())),
                );
                (PlatformTargets::default(), Some(r))
            }
        }
    } else if let Some(table) = item.as_table_like() {
        let allowed = schema::allowed_keys(FileKind::Manifest, "outputs.<name>.target.");
        let mut linux = base.linux.clone();
        let mut macos = base.macos.clone();
        let mut windows = base.windows.clone();
        let mut first_err: Option<Reported> = None;
        let mut note = |r: Reported| {
            if first_err.is_none() {
                first_err = Some(r);
            }
        };
        for (plat, plat_item) in table.iter() {
            let key_at = index.span_loc(origin, table.key(plat).and_then(|k| k.span()));
            let slot = match plat {
                "linux" => &mut linux,
                "macos" => &mut macos,
                "windows" => &mut windows,
                other => {
                    note(report_unknown_key(other, key_at, &allowed, diags));
                    continue;
                }
            };
            let val_at = index.span_loc(origin, plat_item.span());
            match plat_item.as_str().map(RawPath::parse) {
                Some(Ok(raw)) => *slot = Some(Located::new(raw, val_at)),
                Some(Err(err)) => {
                    *slot = None;
                    note(
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                format!("output {name:?}: invalid target.{plat}: {err}"),
                            )
                            .with_primary(val_at)
                            .with_subject(Subject::Output(name.clone())),
                        ),
                    );
                }
                None => {
                    *slot = None;
                    note(
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                format!("output {name:?}: target.{plat} must be a string"),
                            )
                            .with_primary(val_at)
                            .with_subject(Subject::Output(name.clone())),
                        ),
                    );
                }
            }
        }
        (PlatformTargets::new(linux, macos, windows), first_err)
    } else {
        let r = diags.error(
            Diagnostic::new(
                codes::CONFIG_INVALID_VALUE,
                format!("output {name:?}: `target` must be a string or a table"),
            )
            .with_primary(at)
            .with_subject(Subject::Output(name.clone())),
        );
        (PlatformTargets::default(), Some(r))
    }
}

fn parse_ownership(
    item: &Item,
    name: &OutputName,
    origin: &Origin,
    index: &LineIndex,
    diags: &mut Diagnostics,
) -> Checked<Located<Ownership>> {
    let at = index.span_loc(origin, item.span());
    match item.as_str() {
        Some("full") => Ok(Located::new(Ownership::Full, at)),
        Some("create-only") => Ok(Located::new(Ownership::CreateOnly, at)),
        _ => Err(diags.error(
            Diagnostic::new(
                codes::CONFIG_INVALID_VALUE,
                format!("output {name:?}: `ownership` must be \"full\" or \"create-only\""),
            )
            .with_primary(at)
            .with_subject(Subject::Output(name.clone())),
        )),
    }
}

fn parse_permissions(
    item: &Item,
    name: &OutputName,
    origin: &Origin,
    index: &LineIndex,
    diags: &mut Diagnostics,
) -> Checked<Located<Permissions>> {
    let at = index.span_loc(origin, item.span());
    let Some(text) = item.as_str() else {
        return Err(diags.error(
            Diagnostic::new(
                codes::CONFIG_INVALID_VALUE,
                format!("output {name:?}: `permissions` must be an octal string like \"0600\""),
            )
            .with_primary(at)
            .with_subject(Subject::Output(name.clone())),
        ));
    };
    let valid_len = text.len() == 3 || (text.len() == 4 && text.starts_with('0'));
    let parsed = if valid_len && text.bytes().all(|b| matches!(b, b'0'..=b'7')) {
        u16::from_str_radix(text, 8).ok()
    } else {
        None
    };
    match parsed.and_then(|bits| {
        ((bits & 0o400) != 0)
            .then(|| Permissions::new(bits))
            .flatten()
    }) {
        Some(perms) => Ok(Located::new(perms, at)),
        None => Err(diags.error(
            Diagnostic::new(
                codes::CONFIG_INVALID_VALUE,
                format!(
                    "output {name:?}: invalid permissions {text:?}; expected octal \"400\" to \"777\" with owner read bit 0400"
                ),
            )
            .with_primary(at)
            .with_subject(Subject::Output(name.clone()))
            .with_hint("use an octal string such as \"0600\", \"0644\", or \"0400\""),
        )),
    }
}

fn parse_takeover(
    item: &Item,
    name: &OutputName,
    origin: &Origin,
    index: &LineIndex,
    diags: &mut Diagnostics,
) -> Checked<Located<bool>> {
    let at = index.span_loc(origin, item.span());
    match item.as_bool() {
        Some(b) => Ok(Located::new(b, at)),
        None => Err(diags.error(
            Diagnostic::new(
                codes::CONFIG_INVALID_VALUE,
                format!("output {name:?}: `takeover` must be a boolean"),
            )
            .with_primary(at)
            .with_subject(Subject::Output(name.clone())),
        )),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::host::Platform;

    fn origin() -> Origin {
        Origin::Source(SourceRelPath::parse("manifest.toml").unwrap())
    }

    #[test]
    fn builtin_manifest_loads_all_four_outputs_cleanly() {
        let builtins = builtin_outputs();
        let names: Vec<_> = builtins.keys().map(OutputName::as_str).collect();
        assert_eq!(names, ["alacritty", "ghostty", "posix-shell", "powershell"]);
        let ghostty = &builtins[&"ghostty".parse().unwrap()];
        assert_eq!(ghostty.kind, OutputKind::Builtin);
        assert!(ghostty.targets.get(Platform::Linux).is_some());
        assert!(ghostty.targets.get(Platform::Macos).is_some());
        assert!(ghostty.targets.get(Platform::Windows).is_none());
    }

    #[test]
    fn builtin_override_merges_per_attribute_and_per_platform() {
        let text = "\
[builtin.alacritty]
target.linux = \"~/.config/alacritty/custom.toml\"
takeover = true
";
        let mut diags = Diagnostics::new();
        let manifest = parse_manifest(text, &origin(), &mut diags).unwrap();
        assert!(diags.is_empty());
        let def = manifest.get(&"alacritty".parse().unwrap()).unwrap();
        assert_eq!(def.kind, OutputKind::BuiltinOverridden);
        assert_eq!(
            def.targets.get(Platform::Linux).unwrap().value.as_str(),
            "~/.config/alacritty/custom.toml"
        );
        assert_eq!(
            def.targets.get(Platform::Linux).unwrap().at.origin,
            origin()
        );
        // macOS and Windows keep built-in targets with Origin::Builtin.
        assert_eq!(
            def.targets.get(Platform::Macos).unwrap().value.as_str(),
            "~/.config/alacritty/alacritty.toml"
        );
        assert_eq!(
            def.targets.get(Platform::Macos).unwrap().at.origin,
            Origin::Builtin("builtin:manifest")
        );
        assert!(def.targets.get(Platform::Windows).is_some());
        assert!(def.takeover.value);
    }

    #[test]
    fn builtin_string_target_replaces_all_three_platforms() {
        let text = "\
[builtin.ghostty]
target = \"~/.ghostty\"
";
        let mut diags = Diagnostics::new();
        let manifest = parse_manifest(text, &origin(), &mut diags).unwrap();
        let def = manifest.get(&"ghostty".parse().unwrap()).unwrap();
        for p in [Platform::Linux, Platform::Macos, Platform::Windows] {
            assert_eq!(def.targets.get(p).unwrap().value.as_str(), "~/.ghostty");
        }
    }

    #[test]
    fn permissions_requires_owner_read_bit_and_octal_range() {
        for ok in ["400", "0400", "600", "0600", "644", "0755", "777", "0777"] {
            let text = format!(
                "[outputs.a]\ncopy = \"files/a\"\ntarget = \"~/.a\"\npermissions = \"{ok}\"\n"
            );
            let mut diags = Diagnostics::new();
            assert!(
                parse_manifest(&text, &origin(), &mut diags).is_ok(),
                "{ok}: {:?}",
                diags.iter().collect::<Vec<_>>()
            );
        }
        for bad in ["0200", "200", "0000", "0377", "4755", "06000", "64", "abc"] {
            let text = format!(
                "[outputs.a]\ncopy = \"files/a\"\ntarget = \"~/.a\"\npermissions = \"{bad}\"\n"
            );
            let mut diags = Diagnostics::new();
            assert!(
                parse_manifest(&text, &origin(), &mut diags).is_err(),
                "{bad}"
            );
            assert!(diags.contains(codes::CONFIG_INVALID_VALUE), "{bad}");
        }
    }

    #[test]
    fn broken_output_keeps_valid_platform_targets_only() {
        let text = "\
[outputs.app]
copy = \"files/app\"
target.linux = \"~/.app\"
target.windows = \"C:\\\\bad\"
permissions = \"0200\"
";
        let mut diags = Diagnostics::new();
        let parsed = parse_manifest_full(text, &origin(), &mut diags);
        assert!(parsed.had_error);
        let name: OutputName = "app".parse().unwrap();
        assert!(parsed.manifest.get(&name).is_none());
        assert!(parsed.declared_with_errors.contains(&name));
        let broken: Vec<_> = parsed.manifest.broken_targets().collect();
        assert_eq!(broken.len(), 1);
        assert_eq!(broken[0].0, &name);
        assert!(broken[0].1.get(Platform::Linux).is_some());
        assert!(broken[0].1.get(Platform::Windows).is_none());
    }
}
