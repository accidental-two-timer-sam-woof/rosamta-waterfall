//! Parsing `local.toml` (SDS §4.3, §5.8).

use std::collections::BTreeSet;

use super::LocalSettings;
use super::parse::{parse_toml, parse_values_table, report_unknown_key};
use super::schema::{self, FileKind};
use crate::diag::{Checked, Diagnostic, Diagnostics, Located, Origin, Reported, codes};
use crate::name::Tag;
use crate::path::RawPath;

/// Parses `local.toml` text into [`LocalSettings`] (without `file`, which
/// [`super::loader::load_local`] attaches).
pub(super) fn parse_local(
    text: &str,
    origin: &Origin,
    diags: &mut Diagnostics,
) -> Checked<LocalSettings> {
    let parsed = parse_toml(text, origin, diags)?;
    let allowed = schema::allowed_keys(FileKind::Local, "");
    let mut source: Option<Located<RawPath>> = None;
    let mut tags: BTreeSet<Tag> = BTreeSet::new();
    let mut values = Vec::new();
    let mut first_err: Option<Reported> = None;
    let mut note = |r: Reported| {
        if first_err.is_none() {
            first_err = Some(r);
        }
    };

    let root = parsed.doc.as_table();
    for (key, item) in root.iter() {
        let key_at = parsed
            .index
            .span_loc(origin, root.key(key).and_then(|k| k.span()));
        match key {
            "source" => {
                let at = parsed.index.span_loc(origin, item.span());
                match item.as_str().map(RawPath::parse) {
                    Some(Ok(raw)) => source = Some(Located::new(raw, at)),
                    Some(Err(err)) => note(
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                format!("invalid `source` path: {err}"),
                            )
                            .with_primary(at),
                        ),
                    ),
                    None => note(
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                "`source` must be a string",
                            )
                            .with_primary(at),
                        ),
                    ),
                }
            }
            "tags" => {
                let at = parsed.index.span_loc(origin, item.span());
                let Some(arr) = item.as_array() else {
                    note(
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                "`tags` must be an array of strings",
                            )
                            .with_primary(at),
                        ),
                    );
                    continue;
                };
                for elem in arr.iter() {
                    let elem_at = parsed.index.span_loc(origin, elem.span());
                    match elem.as_str().map(str::parse::<Tag>) {
                        Some(Ok(tag)) => {
                            tags.insert(tag);
                        }
                        Some(Err(err)) => note(
                            diags.error(
                                Diagnostic::new(codes::CONFIG_INVALID_VALUE, err.to_string())
                                    .with_primary(elem_at),
                            ),
                        ),
                        None => note(
                            diags.error(
                                Diagnostic::new(
                                    codes::CONFIG_INVALID_VALUE,
                                    "every entry in `tags` must be a string",
                                )
                                .with_primary(elem_at),
                            ),
                        ),
                    }
                }
            }
            "values" => {
                let Some(table) = item.as_table_like() else {
                    note(
                        diags.error(
                            Diagnostic::new(
                                codes::CONFIG_INVALID_VALUE,
                                "`values` must be a table",
                            )
                            .with_primary(parsed.index.span_loc(origin, item.span())),
                        ),
                    );
                    continue;
                };
                let (vals, err) = parse_values_table(table, origin, &parsed.index, diags);
                if let Some(r) = err {
                    note(r);
                }
                values.extend(vals);
            }
            other => note(report_unknown_key(other, key_at, &allowed, diags)),
        }
    }

    if let Some(err) = first_err {
        return Err(err);
    }

    Ok(LocalSettings {
        source,
        tags,
        values,
        file: None,
    })
}
