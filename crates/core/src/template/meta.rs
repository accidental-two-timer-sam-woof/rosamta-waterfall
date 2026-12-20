//! Template metadata: a leading `{#- rosamta ... -#}` comment holding TOML
//! (SDS §5.9).

use std::collections::BTreeMap;
use std::ops::Range;

use toml_edit::{Document, Item, Value};

use super::TemplateMeta;
use super::scan::line_column;
use crate::diag::{Checked, Diagnostic, Diagnostics, Located, Origin, SourceLocation, codes};
use crate::name::ModuleName;

const OPEN: &str = "{#- rosamta";

/// The metadata of `source`; the default when the template has none.
/// Every problem is reported, with lines of the template file.
pub(super) fn parse(
    source: &str,
    origin: &Origin,
    diags: &mut Diagnostics,
) -> Checked<TemplateMeta> {
    let Some(start) = body_start(source) else {
        return Ok(TemplateMeta::default());
    };
    // An unclosed comment is a syntax error that compilation reports.
    let Some(close) = source[start..].find("#}").map(|p| p + start) else {
        return Ok(TemplateMeta::default());
    };
    let end = if source[..close].ends_with(['-', '+']) {
        close - 1
    } else {
        close
    };
    let body = &source[start..end.max(start)];
    let mut parser = MetaParser {
        source,
        offset: start,
        origin,
        diags,
        failed: None,
    };
    let meta = parser.parse(body);
    match parser.failed {
        Some(reported) => Err(reported),
        None => Ok(meta),
    }
}

/// The offset after `{#- rosamta` and its line break, when the template
/// starts with exactly that.
fn body_start(source: &str) -> Option<usize> {
    let rest = source.strip_prefix(OPEN)?;
    let newline = if rest.starts_with("\r\n") {
        2
    } else if rest.starts_with('\n') {
        1
    } else {
        return None;
    };
    Some(OPEN.len() + newline)
}

struct MetaParser<'a> {
    source: &'a str,
    /// Where the TOML body starts in `source`.
    offset: usize,
    origin: &'a Origin,
    diags: &'a mut Diagnostics,
    failed: Option<crate::diag::Reported>,
}

impl MetaParser<'_> {
    fn at(&self, span: Option<Range<usize>>) -> SourceLocation {
        match span {
            Some(span) => {
                let (line, column) = line_column(self.source, self.offset + span.start);
                SourceLocation::at(self.origin.clone(), line, column)
            }
            None => SourceLocation::new(self.origin.clone()),
        }
    }

    fn error(&mut self, span: Option<Range<usize>>, message: String, hint: &str) {
        let d = Diagnostic::new(codes::TEMPLATE_META, message)
            .with_primary(self.at(span))
            .with_hint(hint);
        self.failed = Some(self.diags.error(d));
    }

    fn parse(&mut self, body: &str) -> TemplateMeta {
        let mut meta = TemplateMeta::default();
        let doc = match Document::parse(body) {
            Ok(doc) => doc,
            Err(e) => {
                self.error(
                    e.span(),
                    format!("the template metadata is not valid TOML: {}", e.message()),
                    "write the metadata as TOML, for example program = \"ghostty\"",
                );
                return meta;
            }
        };
        for (key, item) in doc.as_table().iter() {
            let key_span = doc.as_table().key(key).and_then(|k| k.span());
            match key {
                "program" => meta.program = self.string(key, item),
                "format_version" => meta.format_version = self.string(key, item),
                "requires" => meta.requires = self.requires(item),
                _ => self.error(
                    key_span,
                    format!("unknown template metadata key `{key}`"),
                    "the keys are program, format_version, and requires",
                ),
            }
        }
        meta
    }

    fn string(&mut self, key: &str, item: &Item) -> Option<String> {
        match item.as_str() {
            Some(s) => Some(s.to_owned()),
            None => {
                self.error(
                    item.span(),
                    format!("`{key}` must be a string, not {}", item.type_name()),
                    "quote the value, for example format_version = \"1.2\"",
                );
                None
            }
        }
    }

    fn requires(&mut self, item: &Item) -> BTreeMap<ModuleName, Located<Vec<u32>>> {
        let mut out = BTreeMap::new();
        let Some(table) = item.as_table_like() else {
            self.error(
                item.span(),
                format!("`requires` must be a table, not {}", item.type_name()),
                "write [requires] followed by lines such as theme = 1",
            );
            return out;
        };
        for (key, value) in table.iter() {
            let key_span = table.key(key).and_then(|k| k.span());
            let Ok(module) = key.parse::<ModuleName>() else {
                self.error(
                    key_span,
                    format!("`{key}` in `requires` is not a module name"),
                    "module names have the form [A-Za-z_][A-Za-z0-9_]*",
                );
                continue;
            };
            if let Some(versions) = self.versions(key, value) {
                let at = self.at(value.span());
                out.insert(module, Located::new(versions, at));
            }
        }
        out
    }

    fn versions(&mut self, key: &str, item: &Item) -> Option<Vec<u32>> {
        let hint = "write one version or a list, for example theme = 1 or theme = [1, 2]";
        let values: Vec<&Value> = match item.as_value() {
            Some(Value::Array(array)) => array.iter().collect(),
            Some(value) => vec![value],
            None => Vec::new(),
        };
        let parsed: Option<Vec<u32>> = values
            .iter()
            .map(|v| v.as_integer().and_then(|n| u32::try_from(n).ok()))
            .collect();
        match parsed {
            Some(versions) if !versions.is_empty() => Some(versions),
            _ => {
                self.error(
                    item.span(),
                    format!("`requires.{key}` must be a version number or a list of them"),
                    hint,
                );
                None
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::path::SourceRelPath;

    fn origin() -> Origin {
        Origin::Source(SourceRelPath::parse("templates/a.j2").unwrap())
    }

    fn parse_ok(source: &str) -> TemplateMeta {
        let mut diags = Diagnostics::new();
        let meta = parse(source, &origin(), &mut diags).unwrap();
        assert!(diags.is_empty(), "{diags:?}");
        meta
    }

    fn parse_err(source: &str) -> Vec<(String, Option<u32>)> {
        let mut diags = Diagnostics::new();
        assert!(parse(source, &origin(), &mut diags).is_err());
        diags
            .iter()
            .map(|d| {
                assert_eq!(d.code, codes::TEMPLATE_META);
                assert!(d.hint.is_some());
                (d.message.clone(), d.primary.as_ref().and_then(|p| p.line))
            })
            .collect()
    }

    #[test]
    fn metadata_is_read_from_the_leading_comment() {
        let meta = parse_ok(
            "{#- rosamta\nprogram = \"ghostty\"\nformat_version = \"1.1\"\n[requires]\ntheme = 1\nfont = [1, 2]\n-#}\nx\n",
        );
        assert_eq!(meta.program.as_deref(), Some("ghostty"));
        assert_eq!(meta.format_version.as_deref(), Some("1.1"));
        let theme: ModuleName = "theme".parse().unwrap();
        let font: ModuleName = "font".parse().unwrap();
        assert_eq!(meta.requires[&theme].value, [1]);
        assert_eq!(meta.requires[&theme].at.line, Some(5));
        assert_eq!(meta.requires[&font].value, [1, 2]);
        assert_eq!(meta.requires[&font].at.line, Some(6));
    }

    #[test]
    fn crlf_and_plain_close_are_accepted() {
        let meta = parse_ok("{#- rosamta\r\nprogram = \"sh\"\r\n#}\r\n");
        assert_eq!(meta.program.as_deref(), Some("sh"));
    }

    #[test]
    fn other_leading_comments_are_not_metadata() {
        for source in [
            "{# rosamta\nprogram = 1\n#}",
            "\n{#- rosamta\nprogram = 1\n-#}",
            "{#- rosamta program = 1 -#}",
            "{#- rosamtax\nprogram = 1\n-#}",
            "plain text",
            "{#- rosamta\nprogram = 1\n",
        ] {
            assert_eq!(parse_ok(source), TemplateMeta::default(), "{source:?}");
        }
    }

    #[test]
    fn errors_point_at_template_lines() {
        let errs = parse_err("{#- rosamta\nprogram = \"x\"\nformat_version = 1.2\n-#}\n");
        assert_eq!(errs.len(), 1);
        assert!(errs[0].0.contains("format_version"), "{errs:?}");
        assert_eq!(errs[0].1, Some(3));

        let errs = parse_err("{#- rosamta\n\nprogram = \n-#}\n");
        assert_eq!(errs.len(), 1);
        assert!(errs[0].0.contains("not valid TOML"), "{errs:?}");
        assert_eq!(errs[0].1, Some(3));
    }

    #[test]
    fn every_problem_is_reported() {
        let errs = parse_err(
            "{#- rosamta\nprogam = \"x\"\n[requires]\ntheme = \"1\"\nfont = [1, -2]\n9x = 1\nshell = []\n-#}\n",
        );
        let lines: Vec<_> = errs.iter().map(|e| e.1).collect();
        assert_eq!(
            lines,
            [Some(2), Some(4), Some(5), Some(6), Some(7)],
            "{errs:?}"
        );
        assert!(errs[0].0.contains("progam"));
    }

    #[test]
    fn requires_must_be_a_table() {
        let errs = parse_err("{#- rosamta\nrequires = 1\n-#}\n");
        assert_eq!(errs[0].1, Some(2));
    }
}
