//! Parsing `profile.toml` (SDS §4.3, §5.7).

use std::collections::{BTreeMap, BTreeSet};

use toml_edit::{Item, TableLike, Value};

use super::parse::{LineIndex, parse_toml, parse_values_table, report_unknown_key};
use super::schema::{self, FileKind};
use super::{Profile, ProfileRule};
use crate::diag::{Diagnostic, Diagnostics, Located, Origin, SourceLocation, codes};
use crate::host::Platform;
use crate::name::{OutputName, Tag};

/// Parses `profile.toml` text into a [`Profile`]. Returns `(profile, had_error)`.
///
/// Each `[[rules]]` entry is checked independently so an error in one rule
/// does not hide errors in others (§4.3).
pub(super) fn parse_profile(
    text: &str,
    origin: &Origin,
    diags: &mut Diagnostics,
) -> (Profile, bool) {
    let Ok(parsed) = parse_toml(text, origin, diags) else {
        return (Profile::default(), true);
    };

    let allowed_top = schema::allowed_keys(FileKind::Profile, "");
    let mut rules = Vec::new();
    let mut had_error = false;
    let mut seen_ids: BTreeMap<String, SourceLocation> = BTreeMap::new();

    let root = parsed.doc.as_table();
    for (key, item) in root.iter() {
        let key_at = parsed
            .index
            .span_loc(origin, root.key(key).and_then(|k| k.span()));
        match key {
            "rules" => match item {
                Item::ArrayOfTables(aot) => {
                    for (idx, table) in aot.iter().enumerate() {
                        let declared_at = parsed.index.span_loc(origin, table.span());
                        match parse_rule(
                            idx,
                            declared_at,
                            table,
                            origin,
                            &parsed.index,
                            &mut seen_ids,
                            diags,
                        ) {
                            Some(rule) => rules.push(rule),
                            None => had_error = true,
                        }
                    }
                }
                Item::Value(Value::Array(arr)) => {
                    for (idx, elem) in arr.iter().enumerate() {
                        let elem_at = parsed.index.span_loc(origin, elem.span());
                        let Some(table) = elem.as_inline_table() else {
                            diags.error(
                                Diagnostic::new(
                                    codes::CONFIG_INVALID_VALUE,
                                    "each entry in `rules` must be a table",
                                )
                                .with_primary(elem_at),
                            );
                            had_error = true;
                            continue;
                        };
                        match parse_rule(
                            idx,
                            elem_at,
                            table,
                            origin,
                            &parsed.index,
                            &mut seen_ids,
                            diags,
                        ) {
                            Some(rule) => rules.push(rule),
                            None => had_error = true,
                        }
                    }
                }
                _ => {
                    diags.error(
                        Diagnostic::new(
                            codes::CONFIG_INVALID_VALUE,
                            "`rules` must be an array of tables (`[[rules]]`)",
                        )
                        .with_primary(parsed.index.span_loc(origin, item.span())),
                    );
                    had_error = true;
                }
            },
            other => {
                report_unknown_key(other, key_at, &allowed_top, diags);
                had_error = true;
            }
        }
    }

    (Profile { rules }, had_error)
}

fn parse_rule(
    index_in_file: usize,
    declared_at: SourceLocation,
    table: &dyn TableLike,
    origin: &Origin,
    index: &LineIndex,
    seen_ids: &mut BTreeMap<String, SourceLocation>,
    diags: &mut Diagnostics,
) -> Option<ProfileRule> {
    let allowed = schema::allowed_keys(FileKind::Profile, "rules[].");
    let mut id: Option<String> = None;
    let mut os: Option<Platform> = None;
    let mut hostname: Option<String> = None;
    let mut tags: BTreeSet<Tag> = BTreeSet::new();
    let mut enable: Vec<Located<OutputName>> = Vec::new();
    let mut values = Vec::new();
    let mut had_error = false;

    for (key, item) in table.iter() {
        let key_at = index.span_loc(origin, table.key(key).and_then(|k| k.span()));
        match key {
            "id" => {
                let at = index.span_loc(origin, item.span());
                match item.as_str().map(str::parse::<OutputName>) {
                    Some(Ok(valid_id)) => {
                        let id_str = valid_id.as_str().to_owned();
                        if let Some(first_at) = seen_ids.get(&id_str) {
                            diags.error(
                                Diagnostic::new(
                                    codes::PROFILE_DUPLICATE_RULE_ID,
                                    format!("duplicate profile rule id {id_str:?}"),
                                )
                                .with_primary(at)
                                .with_related(
                                    first_at.clone(),
                                    format!("first rule with id {id_str:?} declared here"),
                                ),
                            );
                            had_error = true;
                        } else {
                            seen_ids.insert(id_str.clone(), at);
                            id = Some(id_str);
                        }
                    }
                    Some(Err(err)) => {
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                format!("invalid rule id: {err}"),
                            )
                            .with_primary(at),
                        );
                        had_error = true;
                    }
                    None => {
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                "rule `id` must be a string",
                            )
                            .with_primary(at),
                        );
                        had_error = true;
                    }
                }
            }
            "os" => {
                let at = index.span_loc(origin, item.span());
                match item.as_str() {
                    Some("linux") => os = Some(Platform::Linux),
                    Some("macos") => os = Some(Platform::Macos),
                    Some("windows") => os = Some(Platform::Windows),
                    _ => {
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                "rule `os` must be \"linux\", \"macos\", or \"windows\"",
                            )
                            .with_primary(at),
                        );
                        had_error = true;
                    }
                }
            }
            "hostname" => {
                let at = index.span_loc(origin, item.span());
                match item.as_str() {
                    Some(s) if !s.is_empty() => hostname = Some(s.to_owned()),
                    _ => {
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                "rule `hostname` must be a non-empty string",
                            )
                            .with_primary(at),
                        );
                        had_error = true;
                    }
                }
            }
            "tags" => {
                let at = index.span_loc(origin, item.span());
                let Some(arr) = item.as_array() else {
                    diags.error(
                        Diagnostic::new(
                            codes::CONFIG_INVALID_VALUE,
                            "rule `tags` must be an array of strings",
                        )
                        .with_primary(at),
                    );
                    had_error = true;
                    continue;
                };
                for elem in arr.iter() {
                    let elem_at = index.span_loc(origin, elem.span());
                    match elem.as_str().map(str::parse::<Tag>) {
                        Some(Ok(tag)) => {
                            tags.insert(tag);
                        }
                        Some(Err(err)) => {
                            diags.error(
                                Diagnostic::new(codes::CONFIG_INVALID_VALUE, err.to_string())
                                    .with_primary(elem_at),
                            );
                            had_error = true;
                        }
                        None => {
                            diags.error(
                                Diagnostic::new(
                                    codes::CONFIG_INVALID_VALUE,
                                    "every entry in `tags` must be a string",
                                )
                                .with_primary(elem_at),
                            );
                            had_error = true;
                        }
                    }
                }
            }
            "enable" => {
                let at = index.span_loc(origin, item.span());
                let Some(arr) = item.as_array() else {
                    diags.error(
                        Diagnostic::new(
                            codes::CONFIG_INVALID_VALUE,
                            "rule `enable` must be an array of output names",
                        )
                        .with_primary(at),
                    );
                    had_error = true;
                    continue;
                };
                for elem in arr.iter() {
                    let elem_at = index.span_loc(origin, elem.span());
                    match elem.as_str().map(str::parse::<OutputName>) {
                        Some(Ok(name)) => enable.push(Located::new(name, elem_at)),
                        Some(Err(err)) => {
                            diags.error(
                                Diagnostic::new(codes::CONFIG_INVALID_VALUE, err.to_string())
                                    .with_primary(elem_at),
                            );
                            had_error = true;
                        }
                        None => {
                            diags.error(
                                Diagnostic::new(
                                    codes::CONFIG_INVALID_VALUE,
                                    "every entry in `enable` must be a string",
                                )
                                .with_primary(elem_at),
                            );
                            had_error = true;
                        }
                    }
                }
            }
            "values" => {
                let Some(val_table) = item.as_table_like() else {
                    diags.error(
                        Diagnostic::new(
                            codes::CONFIG_INVALID_VALUE,
                            "rule `values` must be a table",
                        )
                        .with_primary(index.span_loc(origin, item.span())),
                    );
                    had_error = true;
                    continue;
                };
                let (vals, err) = parse_values_table(val_table, origin, index, diags);
                if err.is_some() {
                    had_error = true;
                }
                values.extend(vals);
            }
            other => {
                report_unknown_key(other, key_at, &allowed, diags);
                had_error = true;
            }
        }
    }

    if had_error {
        None
    } else {
        Some(ProfileRule {
            id,
            index: index_in_file,
            os,
            hostname,
            tags,
            enable,
            values,
            declared_at,
        })
    }
}
