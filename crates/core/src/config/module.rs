//! Parsing module files (`modules/**/*.toml` and `builtin/modules.toml`,
//! SDS §4.3, §5.5, §5.6).

use std::collections::{BTreeMap, BTreeSet};

use toml_edit::{Item, TableLike};

use super::parse::{LineIndex, item_to_raw, parse_toml, parse_values_table, report_unknown_key};
use super::schema::{self, FileKind};
use super::{Assignment, FieldDecl, FieldType, KeyFormat, ModuleDecl};
use crate::diag::{Diagnostic, Diagnostics, Origin, SourceLocation, Subject, codes};
use crate::name::{FieldName, FieldRef, ModuleName};

/// Result of parsing a single module TOML file.
pub(super) struct ParsedModuleFile {
    pub(super) modules: Vec<ModuleDecl>,
    pub(super) assignments: Vec<Assignment>,
    pub(super) had_error: bool,
}

/// Parses a module file. When `is_builtin` is true, `default` is accepted on
/// field declarations and `[values.*]` is not expected.
pub(super) fn parse_module_file(
    text: &str,
    origin: &Origin,
    is_builtin: bool,
    diags: &mut Diagnostics,
) -> ParsedModuleFile {
    let Ok(parsed) = parse_toml(text, origin, diags) else {
        return ParsedModuleFile {
            modules: Vec::new(),
            assignments: Vec::new(),
            had_error: true,
        };
    };

    let mut modules = Vec::new();
    let mut assignments = Vec::new();
    let mut had_error = false;
    let allowed_top = schema::allowed_keys(FileKind::Module, "");

    let root = parsed.doc.as_table();
    for (key, item) in root.iter() {
        let key_at = parsed
            .index
            .span_loc(origin, root.key(key).and_then(|k| k.span()));
        match key {
            "modules" => {
                let Some(table) = item.as_table_like() else {
                    diags.error(
                        Diagnostic::new(codes::CONFIG_INVALID_VALUE, "`modules` must be a table")
                            .with_primary(parsed.index.span_loc(origin, item.span())),
                    );
                    had_error = true;
                    continue;
                };
                for (mod_key, mod_item) in table.iter() {
                    let mod_at = parsed
                        .index
                        .span_loc(origin, table.key(mod_key).and_then(|k| k.span()));
                    let name: ModuleName = match mod_key.parse() {
                        Ok(n) => n,
                        Err(err) => {
                            diags.error(
                                Diagnostic::new(codes::CONFIG_INVALID_VALUE, err.to_string())
                                    .with_primary(mod_at),
                            );
                            had_error = true;
                            continue;
                        }
                    };
                    let Some(mod_table) = mod_item.as_table_like() else {
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                format!("modules.{name} must be a table"),
                            )
                            .with_primary(parsed.index.span_loc(origin, mod_item.span()))
                            .with_subject(Subject::Module(name)),
                        );
                        had_error = true;
                        continue;
                    };
                    let header_at = parsed.index.span_loc(
                        origin,
                        mod_item
                            .span()
                            .or_else(|| table.key(mod_key).and_then(|k| k.span())),
                    );
                    let (decl, mod_err) = parse_module_decl(
                        name,
                        header_at,
                        mod_table,
                        origin,
                        &parsed.index,
                        is_builtin,
                        diags,
                    );
                    if mod_err {
                        had_error = true;
                    }
                    if let Some(decl) = decl {
                        modules.push(decl);
                    }
                }
            }
            "values" => {
                let Some(table) = item.as_table_like() else {
                    diags.error(
                        Diagnostic::new(codes::CONFIG_INVALID_VALUE, "`values` must be a table")
                            .with_primary(parsed.index.span_loc(origin, item.span())),
                    );
                    had_error = true;
                    continue;
                };
                let (vals, val_err) = parse_values_table(table, origin, &parsed.index, diags);
                if val_err.is_some() {
                    had_error = true;
                }
                assignments.extend(vals);
            }
            other => {
                report_unknown_key(other, key_at, &allowed_top, diags);
                had_error = true;
            }
        }
    }

    ParsedModuleFile {
        modules,
        assignments,
        had_error,
    }
}

fn parse_module_decl(
    name: ModuleName,
    declared_at: SourceLocation,
    table: &dyn TableLike,
    origin: &Origin,
    index: &LineIndex,
    is_builtin: bool,
    diags: &mut Diagnostics,
) -> (Option<ModuleDecl>, bool) {
    let allowed = schema::allowed_keys(FileKind::Module, "modules.<name>.");
    let mut version: Option<u32> = None;
    let mut fields: BTreeMap<FieldName, FieldDecl> = BTreeMap::new();
    let mut had_error = false;

    for (key, item) in table.iter() {
        let key_at = index.span_loc(origin, table.key(key).and_then(|k| k.span()));
        match key {
            "version" => {
                let val_at = index.span_loc(origin, item.span());
                match item.as_integer() {
                    Some(v) if v >= 1 => match u32::try_from(v) {
                        Ok(u) => version = Some(u),
                        Err(_) => {
                            diags.error(
                                Diagnostic::new(
                                    codes::CONFIG_INVALID_VALUE,
                                    format!("modules.{name}.version is out of range for u32"),
                                )
                                .with_primary(val_at)
                                .with_subject(Subject::Module(name.clone())),
                            );
                            had_error = true;
                        }
                    },
                    _ => {
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                format!("modules.{name}.version must be a positive integer"),
                            )
                            .with_primary(val_at)
                            .with_subject(Subject::Module(name.clone())),
                        );
                        had_error = true;
                    }
                }
            }
            "fields" => {
                let Some(fields_table) = item.as_table_like() else {
                    diags.error(
                        Diagnostic::new(
                            codes::CONFIG_INVALID_VALUE,
                            format!("modules.{name}.fields must be a table"),
                        )
                        .with_primary(index.span_loc(origin, item.span()))
                        .with_subject(Subject::Module(name.clone())),
                    );
                    had_error = true;
                    continue;
                };
                for (field_key, field_item) in fields_table.iter() {
                    let field_key_at =
                        index.span_loc(origin, fields_table.key(field_key).and_then(|k| k.span()));
                    let field_name: FieldName = match field_key.parse() {
                        Ok(f) => f,
                        Err(err) => {
                            diags.error(
                                Diagnostic::new(codes::CONFIG_INVALID_VALUE, err.to_string())
                                    .with_primary(field_key_at)
                                    .with_subject(Subject::Module(name.clone())),
                            );
                            had_error = true;
                            continue;
                        }
                    };
                    let field_ref = FieldRef {
                        module: name.clone(),
                        field: field_name.clone(),
                    };
                    let Some(field_table) = field_item.as_table_like() else {
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                format!("modules.{name}.fields.{field_name} must be a table"),
                            )
                            .with_primary(index.span_loc(origin, field_item.span()))
                            .with_subject(Subject::Field(field_ref)),
                        );
                        had_error = true;
                        continue;
                    };
                    let field_at = index.span_loc(
                        origin,
                        field_item
                            .span()
                            .or_else(|| fields_table.key(field_key).and_then(|k| k.span())),
                    );
                    match parse_field_decl(
                        field_name,
                        &field_ref,
                        field_at,
                        field_table,
                        origin,
                        index,
                        is_builtin,
                        diags,
                    ) {
                        Some(decl) => {
                            fields.insert(decl.name.clone(), decl);
                        }
                        None => {
                            had_error = true;
                        }
                    }
                }
            }
            other => {
                report_unknown_key(other, key_at, &allowed, diags);
                had_error = true;
            }
        }
    }

    if had_error {
        (None, true)
    } else {
        (
            Some(ModuleDecl {
                name,
                builtin: is_builtin,
                version,
                fields,
                declared_at,
            }),
            false,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_field_decl(
    name: FieldName,
    field_ref: &FieldRef,
    declared_at: SourceLocation,
    table: &dyn TableLike,
    origin: &Origin,
    index: &LineIndex,
    is_builtin: bool,
    diags: &mut Diagnostics,
) -> Option<FieldDecl> {
    let mut allowed = schema::allowed_keys(FileKind::Module, "modules.<name>.fields.<field>.");
    if is_builtin {
        allowed.push("default");
    }

    let mut had_error = false;
    let mut required = false;
    let mut description: Option<String> = None;
    let mut default_item: Option<&Item> = None;

    // Check for unknown keys first and extract top-level-only attributes.
    for (key, item) in table.iter() {
        let key_at = index.span_loc(origin, table.key(key).and_then(|k| k.span()));
        if !allowed.contains(&key) {
            if key == "default" && !is_builtin {
                let allowed_list = allowed.join(", ");
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_UNKNOWN_KEY,
                        format!("unknown key \"default\"; allowed keys here: {allowed_list}"),
                    )
                    .with_primary(key_at)
                    .with_subject(Subject::Field(field_ref.clone()))
                    .with_hint(
                        "only built-in modules may declare defaults; set user module values under [values.<module>]",
                    ),
                );
            } else {
                report_unknown_key(key, key_at, &allowed, diags);
            }
            had_error = true;
            continue;
        }
        match key {
            "required" => match item.as_bool() {
                Some(b) => required = b,
                None => {
                    diags.error(
                        Diagnostic::new(
                            codes::CONFIG_INVALID_VALUE,
                            format!("{field_ref}.required must be a boolean"),
                        )
                        .with_primary(index.span_loc(origin, item.span()))
                        .with_subject(Subject::Field(field_ref.clone())),
                    );
                    had_error = true;
                }
            },
            "description" => match item.as_str() {
                Some(s) => description = Some(s.to_owned()),
                None => {
                    diags.error(
                        Diagnostic::new(
                            codes::CONFIG_INVALID_VALUE,
                            format!("{field_ref}.description must be a string"),
                        )
                        .with_primary(index.span_loc(origin, item.span()))
                        .with_subject(Subject::Field(field_ref.clone())),
                    );
                    had_error = true;
                }
            },
            "default" => {
                default_item = Some(item);
            }
            _ => {}
        }
    }

    let ty = parse_field_type(field_ref, &declared_at, table, origin, index, false, diags);

    let ty = ty?;

    let default = match default_item {
        Some(item) => match item_to_raw(item, origin, index) {
            Some(raw) => match ty.check(&raw) {
                Ok(val) => Some(val),
                Err(violation) => {
                    diags.error(
                        Diagnostic::new(
                            codes::CONFIG_INVALID_VALUE,
                            format!(
                                "invalid default for {field_ref}: expected {}",
                                violation.condition
                            ),
                        )
                        .with_primary(violation.at)
                        .with_subject(Subject::Field(field_ref.clone())),
                    );
                    had_error = true;
                    None
                }
            },
            None => None,
        },
        None => None,
    };

    if had_error {
        None
    } else {
        Some(FieldDecl {
            name,
            ty,
            required,
            description,
            default,
            declared_at,
        })
    }
}

/// Parses a `FieldType` from a field declaration table or an inline
/// `items`/`values` table. When `inline` is true, `required`, `description`,
/// and `default` are rejected as unknown keys (§5.5).
fn parse_field_type(
    field_ref: &FieldRef,
    table_at: &SourceLocation,
    table: &dyn TableLike,
    origin: &Origin,
    index: &LineIndex,
    inline: bool,
    diags: &mut Diagnostics,
) -> Option<FieldType> {
    let mut had_error = false;
    if inline {
        let allowed: Vec<&str> =
            schema::allowed_keys(FileKind::Module, "modules.<name>.fields.<field>.")
                .into_iter()
                .filter(|&k| k != "required" && k != "description")
                .collect();
        for (key, _) in table.iter() {
            if !allowed.contains(&key) {
                let key_at = index.span_loc(origin, table.key(key).and_then(|k| k.span()));
                report_unknown_key(key, key_at, &allowed, diags);
                had_error = true;
            }
        }
    }

    let Some(type_item) = table.get("type") else {
        diags.error(
            Diagnostic::new(
                codes::CONFIG_MISSING_KEY,
                format!("missing required key `type` in field {field_ref}"),
            )
            .with_primary(table_at.clone())
            .with_subject(Subject::Field(field_ref.clone())),
        );
        return None;
    };

    let type_at = index.span_loc(origin, type_item.span());
    let Some(type_name) = type_item.as_str() else {
        diags.error(
            Diagnostic::new(
                codes::CONFIG_INVALID_VALUE,
                format!("{field_ref}.type must be a string"),
            )
            .with_primary(type_at)
            .with_subject(Subject::Field(field_ref.clone())),
        );
        return None;
    };

    let allowed_for_type: &[&str] = match type_name {
        "string" | "boolean" | "color" => &[],
        "integer" | "decimal" => &["min", "max"],
        "enum" => &["options"],
        "list" => &["items", "min_items", "max_items"],
        "map" => &["keys", "values"],
        _ => {
            diags.error(
                Diagnostic::new(
                    codes::CONFIG_INVALID_VALUE,
                    format!(
                        "unknown field type {type_name:?} in {field_ref}; expected one of: string, integer, decimal, boolean, color, enum, list, map"
                    ),
                )
                .with_primary(type_at)
                .with_subject(Subject::Field(field_ref.clone())),
            );
            return None;
        }
    };

    // Check that type-specific keys are only used with applicable types.
    const TYPE_SPECIFIC: &[&str] = &[
        "min",
        "max",
        "options",
        "items",
        "min_items",
        "max_items",
        "keys",
        "values",
    ];
    for &spec_key in TYPE_SPECIFIC {
        if table.contains_key(spec_key) && !allowed_for_type.contains(&spec_key) {
            let key_at = index.span_loc(origin, table.key(spec_key).and_then(|k| k.span()));
            diags.error(
                Diagnostic::new(
                    codes::CONFIG_INVALID_FIELD_DECL,
                    format!(
                        "`{spec_key}` is not valid for field type {type_name:?} in {field_ref}"
                    ),
                )
                .with_primary(key_at)
                .with_subject(Subject::Field(field_ref.clone())),
            );
            had_error = true;
        }
    }

    let ty = match type_name {
        "string" => FieldType::String,
        "boolean" => FieldType::Boolean,
        "color" => FieldType::Color,
        "integer" => {
            let min = parse_opt_i64(
                table,
                "min",
                field_ref,
                origin,
                index,
                diags,
                &mut had_error,
            );
            let max = parse_opt_i64(
                table,
                "max",
                field_ref,
                origin,
                index,
                diags,
                &mut had_error,
            );
            if let (Some(lo), Some(hi)) = (min, max)
                && lo > hi
            {
                let at = index.span_loc(origin, table.key("min").and_then(|k| k.span()));
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_INVALID_FIELD_DECL,
                        format!("`min` ({lo}) is greater than `max` ({hi}) in {field_ref}"),
                    )
                    .with_primary(at)
                    .with_subject(Subject::Field(field_ref.clone())),
                );
                had_error = true;
            }
            FieldType::Integer { min, max }
        }
        "decimal" => {
            let min = parse_opt_f64(
                table,
                "min",
                field_ref,
                origin,
                index,
                diags,
                &mut had_error,
            );
            let max = parse_opt_f64(
                table,
                "max",
                field_ref,
                origin,
                index,
                diags,
                &mut had_error,
            );
            if let (Some(lo), Some(hi)) = (min, max)
                && lo > hi
            {
                let at = index.span_loc(origin, table.key("min").and_then(|k| k.span()));
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_INVALID_FIELD_DECL,
                        format!("`min` ({lo}) is greater than `max` ({hi}) in {field_ref}"),
                    )
                    .with_primary(at)
                    .with_subject(Subject::Field(field_ref.clone())),
                );
                had_error = true;
            }
            FieldType::Decimal { min, max }
        }
        "enum" => {
            let Some(opts_item) = table.get("options") else {
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_MISSING_KEY,
                        format!("enum field {field_ref} is missing required key `options`"),
                    )
                    .with_primary(table_at.clone())
                    .with_subject(Subject::Field(field_ref.clone())),
                );
                return None;
            };
            let opts_at = index.span_loc(origin, opts_item.span());
            let Some(arr) = opts_item.as_array() else {
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_INVALID_VALUE,
                        format!("{field_ref}.options must be an array of strings"),
                    )
                    .with_primary(opts_at)
                    .with_subject(Subject::Field(field_ref.clone())),
                );
                return None;
            };
            let mut options = Vec::new();
            let mut seen = BTreeSet::new();
            for elem in arr.iter() {
                let elem_at = index.span_loc(origin, elem.span());
                match elem.as_str() {
                    Some(s) => {
                        if !seen.insert(s.to_owned()) {
                            diags.error(
                                Diagnostic::new(
                                    codes::CONFIG_INVALID_FIELD_DECL,
                                    format!("duplicate option {s:?} in {field_ref}.options"),
                                )
                                .with_primary(elem_at)
                                .with_subject(Subject::Field(field_ref.clone())),
                            );
                            had_error = true;
                        } else {
                            options.push(s.to_owned());
                        }
                    }
                    None => {
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                format!("every entry in {field_ref}.options must be a string"),
                            )
                            .with_primary(elem_at)
                            .with_subject(Subject::Field(field_ref.clone())),
                        );
                        had_error = true;
                    }
                }
            }
            if options.is_empty() && !had_error {
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_INVALID_FIELD_DECL,
                        format!("{field_ref}.options must not be empty"),
                    )
                    .with_primary(opts_at)
                    .with_subject(Subject::Field(field_ref.clone())),
                );
                had_error = true;
            }
            FieldType::Enum { options }
        }
        "list" => {
            let min_items = parse_opt_usize(
                table,
                "min_items",
                field_ref,
                origin,
                index,
                diags,
                &mut had_error,
            );
            let max_items = parse_opt_usize(
                table,
                "max_items",
                field_ref,
                origin,
                index,
                diags,
                &mut had_error,
            );
            if let (Some(lo), Some(hi)) = (min_items, max_items)
                && lo > hi
            {
                let at = index.span_loc(origin, table.key("min_items").and_then(|k| k.span()));
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_INVALID_FIELD_DECL,
                        format!(
                            "`min_items` ({lo}) is greater than `max_items` ({hi}) in {field_ref}"
                        ),
                    )
                    .with_primary(at)
                    .with_subject(Subject::Field(field_ref.clone())),
                );
                had_error = true;
            }
            let Some(items_item) = table.get("items") else {
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_MISSING_KEY,
                        format!("list field {field_ref} is missing required key `items`"),
                    )
                    .with_primary(table_at.clone())
                    .with_subject(Subject::Field(field_ref.clone())),
                );
                return None;
            };
            let items_at = index.span_loc(origin, items_item.span());
            let Some(items_table) = items_item.as_table_like() else {
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_INVALID_VALUE,
                        format!("{field_ref}.items must be an inline table"),
                    )
                    .with_primary(items_at)
                    .with_subject(Subject::Field(field_ref.clone())),
                );
                return None;
            };
            let items = parse_field_type(
                field_ref,
                &items_at,
                items_table,
                origin,
                index,
                true,
                diags,
            )?;
            FieldType::List {
                items: Box::new(items),
                min_items,
                max_items,
            }
        }
        "map" => {
            let keys = match table.get("keys") {
                None => KeyFormat::Word,
                Some(item) => {
                    let at = index.span_loc(origin, item.span());
                    match item.as_str() {
                        Some("identifier") => KeyFormat::Identifier,
                        Some("word") => KeyFormat::Word,
                        _ => {
                            diags.error(
                                Diagnostic::new(
                                    codes::CONFIG_INVALID_VALUE,
                                    format!("{field_ref}.keys must be \"identifier\" or \"word\""),
                                )
                                .with_primary(at)
                                .with_subject(Subject::Field(field_ref.clone())),
                            );
                            had_error = true;
                            KeyFormat::Word
                        }
                    }
                }
            };
            let Some(values_item) = table.get("values") else {
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_MISSING_KEY,
                        format!("map field {field_ref} is missing required key `values`"),
                    )
                    .with_primary(table_at.clone())
                    .with_subject(Subject::Field(field_ref.clone())),
                );
                return None;
            };
            let values_at = index.span_loc(origin, values_item.span());
            let Some(values_table) = values_item.as_table_like() else {
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_INVALID_VALUE,
                        format!("{field_ref}.values must be an inline table"),
                    )
                    .with_primary(values_at)
                    .with_subject(Subject::Field(field_ref.clone())),
                );
                return None;
            };
            let values = parse_field_type(
                field_ref,
                &values_at,
                values_table,
                origin,
                index,
                true,
                diags,
            )?;
            FieldType::Map {
                keys,
                values: Box::new(values),
            }
        }
        _ => return None,
    };

    if had_error { None } else { Some(ty) }
}

fn parse_opt_i64(
    table: &dyn TableLike,
    key: &str,
    field_ref: &FieldRef,
    origin: &Origin,
    index: &LineIndex,
    diags: &mut Diagnostics,
    had_error: &mut bool,
) -> Option<i64> {
    let item = table.get(key)?;
    match item.as_integer() {
        Some(n) => Some(n),
        None => {
            diags.error(
                Diagnostic::new(
                    codes::CONFIG_INVALID_VALUE,
                    format!("{field_ref}.{key} must be an integer"),
                )
                .with_primary(index.span_loc(origin, item.span()))
                .with_subject(Subject::Field(field_ref.clone())),
            );
            *had_error = true;
            None
        }
    }
}

fn parse_opt_f64(
    table: &dyn TableLike,
    key: &str,
    field_ref: &FieldRef,
    origin: &Origin,
    index: &LineIndex,
    diags: &mut Diagnostics,
    had_error: &mut bool,
) -> Option<f64> {
    let item = table.get(key)?;
    let num = item
        .as_float()
        .or_else(|| item.as_integer().map(|n| n as f64));
    match num {
        Some(f) if f.is_finite() => Some(f),
        _ => {
            diags.error(
                Diagnostic::new(
                    codes::CONFIG_INVALID_VALUE,
                    format!("{field_ref}.{key} must be a finite number"),
                )
                .with_primary(index.span_loc(origin, item.span()))
                .with_subject(Subject::Field(field_ref.clone())),
            );
            *had_error = true;
            None
        }
    }
}

fn parse_opt_usize(
    table: &dyn TableLike,
    key: &str,
    field_ref: &FieldRef,
    origin: &Origin,
    index: &LineIndex,
    diags: &mut Diagnostics,
    had_error: &mut bool,
) -> Option<usize> {
    let item = table.get(key)?;
    match item.as_integer().and_then(|n| usize::try_from(n).ok()) {
        Some(n) => Some(n),
        None => {
            diags.error(
                Diagnostic::new(
                    codes::CONFIG_INVALID_VALUE,
                    format!("{field_ref}.{key} must be a non-negative integer"),
                )
                .with_primary(index.span_loc(origin, item.span()))
                .with_subject(Subject::Field(field_ref.clone())),
            );
            *had_error = true;
            None
        }
    }
}
