//! Common TOML reading utilities for configuration files (SDS §4.3, §5.3).

use std::collections::BTreeMap;
use std::ops::Range;

use toml_edit::{Document, Item, TableLike, Value};

use super::{Assignment, RawValue};
use crate::diag::{
    Checked, Diagnostic, Diagnostics, Located, Origin, Reported, SourceLocation, codes,
};
use crate::name::{FieldName, FieldRef, ModuleName};
use crate::ports::FsError;

const BOM: char = '\u{feff}';

/// Maximum size of any configuration file (4 MiB, SDS §4.10).
pub(super) const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;

/// Decodes raw file bytes as UTF-8, reporting `config.not-utf8` with the
/// 1-based line and Unicode column of the first invalid byte (§5.3).
pub(super) fn decode_utf8(
    bytes: &[u8],
    origin: &Origin,
    diags: &mut Diagnostics,
) -> Checked<String> {
    match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_owned()),
        Err(err) => {
            let valid = &bytes[..err.valid_up_to()];
            let valid_str = std::str::from_utf8(valid).unwrap_or("");
            let without_bom = valid_str.strip_prefix(BOM).unwrap_or(valid_str);
            let line = without_bom.bytes().filter(|&b| b == b'\n').count() + 1;
            let last_line = without_bom.rsplit('\n').next().unwrap_or(without_bom);
            let column = last_line.chars().count() + 1;
            let at = SourceLocation::at(
                origin.clone(),
                u32::try_from(line).unwrap_or(u32::MAX),
                u32::try_from(column).unwrap_or(u32::MAX),
            );
            Err(diags.error(
                Diagnostic::new(codes::CONFIG_NOT_UTF8, "file is not valid UTF-8")
                    .with_primary(at)
                    .with_hint("save the file encoded as UTF-8"),
            ))
        }
    }
}

/// Reports a filesystem read failure as `config.read-failed`.
pub(super) fn report_read_failed(
    err: &FsError,
    origin: &Origin,
    diags: &mut Diagnostics,
) -> Reported {
    diags.error(
        Diagnostic::new(codes::CONFIG_READ_FAILED, err.to_string())
            .with_primary(SourceLocation::new(origin.clone())),
    )
}

/// Strips a leading UTF-8 BOM and converts CRLF to LF so line numbers match
/// the original file while multiline string values are identical across
/// platforms (§5.3).
pub(super) fn normalize_lf(text: &str) -> String {
    let body = text.strip_prefix(BOM).unwrap_or(text);
    if body.contains("\r\n") {
        body.replace("\r\n", "\n")
    } else {
        body.to_owned()
    }
}

/// Maps byte offsets in LF-normalized text to 1-based `(line, column)` where
/// `column` counts Unicode scalar values (§4.1).
pub(super) struct LineIndex {
    text: String,
    line_starts: Vec<usize>,
}

impl LineIndex {
    pub(super) fn new(lf: String) -> Self {
        let mut line_starts = vec![0];
        for (i, b) in lf.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        Self {
            text: lf,
            line_starts,
        }
    }

    #[cfg(test)]
    pub(super) fn text(&self) -> &str {
        &self.text
    }

    pub(super) fn location_at(&self, origin: &Origin, byte_offset: usize) -> SourceLocation {
        let offset = byte_offset.min(self.text.len());
        let line_idx = match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line_start = self.line_starts[line_idx];
        let mut col_end = offset;
        while col_end > line_start && !self.text.is_char_boundary(col_end) {
            col_end -= 1;
        }
        let column = self.text[line_start..col_end].chars().count() + 1;
        SourceLocation::at(
            origin.clone(),
            u32::try_from(line_idx + 1).unwrap_or(u32::MAX),
            u32::try_from(column).unwrap_or(u32::MAX),
        )
    }

    pub(super) fn span_loc(&self, origin: &Origin, span: Option<Range<usize>>) -> SourceLocation {
        match span {
            Some(range) => self.location_at(origin, range.start),
            None => SourceLocation::new(origin.clone()),
        }
    }
}

/// A parsed TOML document together with its LF-normalized line index.
pub(super) struct ParsedDoc {
    pub(super) doc: Document<String>,
    pub(super) index: LineIndex,
}

/// Parses TOML text with `toml_edit::Document`, applying the §5.3 BOM and
/// CRLF rules. Syntax errors are reported as `config.syntax`, and duplicate
/// keys/tables as `config.duplicate`.
pub(super) fn parse_toml(
    text: &str,
    origin: &Origin,
    diags: &mut Diagnostics,
) -> Checked<ParsedDoc> {
    let lf = normalize_lf(text);
    let index = LineIndex::new(lf.clone());
    match Document::parse(lf) {
        Ok(doc) => Ok(ParsedDoc { doc, index }),
        Err(err) => {
            let at = index.span_loc(origin, err.span());
            let code = if is_duplicate_toml_error(&err) {
                codes::CONFIG_DUPLICATE
            } else {
                codes::CONFIG_SYNTAX
            };
            Err(diags.error(Diagnostic::new(code, err.message().to_owned()).with_primary(at)))
        }
    }
}

pub(super) fn is_duplicate_toml_error(err: &toml_edit::TomlError) -> bool {
    err.message().to_ascii_lowercase().contains("duplicate")
}

/// Converts a `toml_edit::Item` to a [`Located<RawValue>`].
pub(super) fn item_to_raw(
    item: &Item,
    origin: &Origin,
    index: &LineIndex,
) -> Option<Located<RawValue>> {
    match item {
        Item::Value(v) => Some(value_to_raw(v, origin, index)),
        Item::Table(t) => {
            let mut map = BTreeMap::new();
            for (k, v) in t.iter() {
                if let Some(raw) = item_to_raw(v, origin, index) {
                    map.insert(k.to_owned(), raw);
                }
            }
            Some(Located::new(
                RawValue::Table(map),
                index.span_loc(origin, t.span()),
            ))
        }
        Item::ArrayOfTables(aot) => {
            let mut arr = Vec::new();
            for t in aot.iter() {
                let mut map = BTreeMap::new();
                for (k, v) in t.iter() {
                    if let Some(raw) = item_to_raw(v, origin, index) {
                        map.insert(k.to_owned(), raw);
                    }
                }
                arr.push(Located::new(
                    RawValue::Table(map),
                    index.span_loc(origin, t.span()),
                ));
            }
            Some(Located::new(
                RawValue::Array(arr),
                index.span_loc(origin, aot.span()),
            ))
        }
        Item::None => None,
    }
}

fn value_to_raw(value: &Value, origin: &Origin, index: &LineIndex) -> Located<RawValue> {
    let at = index.span_loc(origin, value.span());
    let raw = match value {
        Value::String(s) => RawValue::String(s.value().clone()),
        Value::Integer(i) => RawValue::Integer(*i.value()),
        Value::Float(f) => RawValue::Float(*f.value()),
        Value::Boolean(b) => RawValue::Boolean(*b.value()),
        Value::Datetime(dt) => RawValue::Datetime(dt.value().to_string()),
        Value::Array(arr) => {
            RawValue::Array(arr.iter().map(|v| value_to_raw(v, origin, index)).collect())
        }
        Value::InlineTable(it) => {
            let mut map = BTreeMap::new();
            for (k, v) in it.iter() {
                map.insert(k.to_owned(), value_to_raw(v, origin, index));
            }
            RawValue::Table(map)
        }
    };
    Located::new(raw, at)
}

/// Parses a `[values]` table (`<module>.<field> = <value>`) into
/// [`Assignment`]s. Returns `(assignments, first_error)`.
pub(super) fn parse_values_table(
    table: &dyn TableLike,
    origin: &Origin,
    index: &LineIndex,
    diags: &mut Diagnostics,
) -> (Vec<Assignment>, Option<Reported>) {
    let mut out = Vec::new();
    let mut first_err: Option<Reported> = None;
    let mut note = |r: Reported| {
        if first_err.is_none() {
            first_err = Some(r);
        }
    };
    for (mod_name_str, mod_item) in table.iter() {
        let mod_key_at = index.span_loc(origin, table.key(mod_name_str).and_then(|k| k.span()));
        let module: ModuleName = match mod_name_str.parse() {
            Ok(name) => name,
            Err(err) => {
                note(
                    diags.error(
                        Diagnostic::new(codes::CONFIG_INVALID_VALUE, err.to_string())
                            .with_primary(mod_key_at),
                    ),
                );
                continue;
            }
        };
        let Some(mod_table) = mod_item.as_table_like() else {
            note(
                diags.error(
                    Diagnostic::new(
                        codes::CONFIG_INVALID_VALUE,
                        format!("values.{module} must be a table of field assignments"),
                    )
                    .with_primary(index.span_loc(origin, mod_item.span())),
                ),
            );
            continue;
        };
        for (field_name_str, field_item) in mod_table.iter() {
            let key_at =
                index.span_loc(origin, mod_table.key(field_name_str).and_then(|k| k.span()));
            let field: FieldName = match field_name_str.parse() {
                Ok(name) => name,
                Err(err) => {
                    note(
                        diags.error(
                            Diagnostic::new(codes::CONFIG_INVALID_VALUE, err.to_string())
                                .with_primary(key_at),
                        ),
                    );
                    continue;
                }
            };
            if let Some(value) = item_to_raw(field_item, origin, index) {
                out.push(Assignment {
                    field: FieldRef {
                        module: module.clone(),
                        field,
                    },
                    value,
                    key_at,
                });
            }
        }
    }
    (out, first_err)
}

/// Reports `config.unknown-key` listing the keys allowed at this position
/// (FR-MAN-029).
pub(super) fn report_unknown_key(
    key: &str,
    at: SourceLocation,
    allowed: &[&str],
    diags: &mut Diagnostics,
) -> crate::diag::Reported {
    let allowed_list = allowed.join(", ");
    let mut diag = Diagnostic::new(
        codes::CONFIG_UNKNOWN_KEY,
        format!("unknown key {key:?}; allowed keys here: {allowed_list}"),
    )
    .with_primary(at);
    let suggestions = similar_names(key, allowed.iter().copied());
    if !suggestions.is_empty() {
        diag = diag.with_hint(format!("did you mean {}?", suggestions.join(", ")));
    }
    diags.error(diag)
}

/// Returns candidate names close to `target` by Levenshtein edit distance,
/// sorted by distance then lexicographically.
pub(super) fn similar_names<'a>(
    target: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    let max_dist = (target.chars().count() / 2).clamp(1, 3);
    let mut matches: Vec<(usize, &'a str)> = candidates
        .into_iter()
        .filter_map(|cand| {
            let dist = levenshtein(target, cand);
            (dist <= max_dist).then_some((dist, cand))
        })
        .collect();
    matches.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    matches.into_iter().map(|(_, cand)| cand).collect()
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0; b.len() + 1];
    for (i, &ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn origin() -> Origin {
        Origin::Builtin("builtin:test")
    }

    #[test]
    fn line_index_counts_unicode_columns_and_preserves_crlf_lines() {
        let lf = normalize_lf("\u{feff}a = \"你好\"\r\nb = 2\r\n");
        let index = LineIndex::new(lf);
        // Line 1: `a = "你好"` -> `你` is at byte 5 (col 6), `好` is at byte 8 (col 7)
        assert_eq!(
            index.location_at(&origin(), 8),
            SourceLocation::at(origin(), 1, 7)
        );
        // Line 2 starts after `a = "你好"\n` (5 + 6 + 1 + 1 = 13 bytes)
        let b_pos = index.text().find('b').unwrap();
        assert_eq!(
            index.location_at(&origin(), b_pos),
            SourceLocation::at(origin(), 2, 1)
        );
    }

    #[test]
    fn duplicate_key_in_toml_reports_config_duplicate() {
        let mut diags = Diagnostics::new();
        assert!(parse_toml("a = 1\na = 2\n", &origin(), &mut diags).is_err());
        let d = diags.iter().next().unwrap();
        assert_eq!(d.code, codes::CONFIG_DUPLICATE);
    }

    #[test]
    fn similar_names_finds_typos() {
        assert_eq!(
            similar_names("ghotty", ["ghostty", "alacritty", "posix-shell"]),
            ["ghostty"]
        );
        assert!(similar_names("zzzzzz", ["ghostty", "alacritty"]).is_empty());
    }
}
