//! A light scan of template text for error locations (SDS §4.5): where the
//! code inside `{{ }}` and `{% %}` is, where a string literal is left open,
//! and where a dotted path is written.
//!
//! It does not parse the template; MiniJinja does that. It only needs to
//! find the same tags and string literals as MiniJinja's lexer.

use std::ops::Range;

/// The code parts of a template.
#[derive(Debug, Default)]
pub(super) struct Scan {
    /// Byte ranges inside `{{ }}` and `{% %}`, without string literals.
    pub code: Vec<Range<usize>>,
    /// The opening quote of a string literal that never ends.
    pub unterminated_string: Option<usize>,
}

pub(super) fn scan(source: &str) -> Scan {
    let bytes = source.as_bytes();
    let mut out = Scan::default();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] != b'{' {
            i += 1;
            continue;
        }
        let close: &[u8] = match bytes[i + 1] {
            b'#' => {
                i = find(bytes, i + 2, b"#}").map_or(bytes.len(), |end| end + 2);
                continue;
            }
            b'{' => b"}}",
            b'%' => b"%}",
            _ => {
                i += 1;
                continue;
            }
        };
        let tag_start = i + 2;
        match scan_tag(bytes, tag_start, close, &mut out) {
            Some(end) => {
                i = end + 2;
                if close == b"%}" && is_raw_tag(&source[tag_start..end]) {
                    i = skip_raw(source, i);
                }
            }
            None => return out,
        }
    }
    out
}

/// Records the code of one tag and returns where its closing delimiter
/// starts. `None` when the tag or a string in it never ends.
fn scan_tag(bytes: &[u8], start: usize, close: &[u8], out: &mut Scan) -> Option<usize> {
    let mut code_start = start;
    let mut i = start;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'"' | b'\'') => {
                out.code.push(code_start..i);
                match string_end(bytes, i, quote) {
                    Some(end) => {
                        i = end + 1;
                        code_start = i;
                    }
                    None => {
                        out.unterminated_string = Some(i);
                        return None;
                    }
                }
            }
            _ if bytes[i..].starts_with(close) => {
                out.code.push(code_start..i);
                return Some(i);
            }
            _ => i += 1,
        }
    }
    out.code.push(code_start..bytes.len());
    None
}

/// The closing quote of the string literal that opens at `start`.
fn string_end(bytes: &[u8], start: usize, quote: u8) -> Option<usize> {
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b if b == quote => return Some(i),
            _ => i += 1,
        }
    }
    None
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    bytes
        .get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

fn trim_tag(inner: &str) -> &str {
    inner
        .trim_start_matches(['-', '+'])
        .trim_end_matches(['-', '+'])
        .trim()
}

fn is_raw_tag(inner: &str) -> bool {
    trim_tag(inner) == "raw"
}

/// The position after the `{% endraw %}` that closes a raw block.
fn skip_raw(source: &str, from: usize) -> usize {
    let bytes = source.as_bytes();
    let mut i = from;
    while let Some(open) = find(bytes, i, b"{%") {
        let Some(close) = find(bytes, open + 2, b"%}") else {
            break;
        };
        if trim_tag(&source[open + 2..close]) == "endraw" {
            return close + 2;
        }
        i = open + 2;
    }
    bytes.len()
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Every place in the code where `path` (such as `theme.forground`) is
/// written, also with spaces around the dots, as byte offsets of its first
/// character. A match must not be part of a longer name or follow a dot.
pub(super) fn find_path(source: &str, code: &[Range<usize>], path: &str) -> Vec<usize> {
    let segments: Vec<&str> = path.split('.').collect();
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    for range in code {
        let text = &bytes[range.clone()];
        let Some(first) = segments.first() else {
            return found;
        };
        let mut from = 0;
        while let Some(p) = find(text, from, first.as_bytes()) {
            from = p + 1;
            if p > 0 && (is_ident(text[p - 1]) || preceded_by_dot(text, p)) {
                continue;
            }
            if matches_rest(text, p + first.len(), &segments[1..]) {
                found.push(range.start + p);
            }
        }
    }
    found
}

fn preceded_by_dot(text: &[u8], p: usize) -> bool {
    text[..p]
        .iter()
        .rev()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|&b| b == b'.')
}

fn matches_rest(text: &[u8], mut i: usize, rest: &[&str]) -> bool {
    for segment in rest {
        i = skip_spaces(text, i);
        if text.get(i) != Some(&b'.') {
            return false;
        }
        i = skip_spaces(text, i + 1);
        if !text[i..].starts_with(segment.as_bytes()) {
            return false;
        }
        i += segment.len();
    }
    !text.get(i).is_some_and(|&b| is_ident(b))
}

fn skip_spaces(text: &[u8], mut i: usize) -> usize {
    while text.get(i).is_some_and(u8::is_ascii_whitespace) {
        i += 1;
    }
    i
}

/// Line and column, both from 1; the column counts characters.
pub(super) fn line_column(source: &str, offset: usize) -> (u32, u32) {
    let offset = offset.min(source.len());
    let before = source.get(..offset).unwrap_or(source);
    let line = before.matches('\n').count() + 1;
    let line_start = before.rfind('\n').map_or(0, |p| p + 1);
    let column = before[line_start..].chars().count() + 1;
    (to_u32(line), to_u32(column))
}

/// The number of the last line: the line of the last character.
pub(super) fn last_line(source: &str) -> usize {
    source.lines().count().max(1)
}

pub(super) fn to_u32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code_text(source: &str) -> Vec<&str> {
        scan(source)
            .code
            .iter()
            .map(|r| source[r.clone()].trim())
            .filter(|t| !t.is_empty())
            .collect()
    }

    #[test]
    fn code_excludes_text_comments_strings_and_raw_blocks() {
        let source =
            "a {{ x.y }} {# {{ no }} #}{% if z == \"}}\" %}{% raw %}{{ raw }}{% endraw %}{{ w }}";
        assert_eq!(code_text(source), ["x.y", "if z ==", "raw", "w"]);
        assert_eq!(scan(source).unterminated_string, None);
    }

    #[test]
    fn unterminated_string_is_found_at_its_quote() {
        let source = "a\n{{ \"oops }}\nb\nc\n";
        let s = scan(source);
        assert_eq!(s.unterminated_string, Some(5));
        assert_eq!(line_column(source, 5), (2, 4));
        assert_eq!(last_line(source), 4);
    }

    #[test]
    fn escaped_quotes_do_not_end_a_string() {
        let source = r#"{{ "a\"}}" }}{{ 'it''s' }}"#;
        let s = scan(source);
        assert_eq!(s.unterminated_string, None);
        assert_eq!(code_text(source).len(), 0);
    }

    #[test]
    fn paths_are_found_with_spaces_and_word_boundaries() {
        let source = "{{ theme.forground }}\n{{ theme . forground }}\n{{ xtheme.forground }}\n\
                      {{ a.theme.forground }}\n{{ theme.forgrounds }}\n{{ \"theme.forground\" }}\n\
                      theme.forground\n{% if theme\n  .forground %}";
        let s = scan(source);
        let lines: Vec<u32> = find_path(source, &s.code, "theme.forground")
            .into_iter()
            .map(|p| line_column(source, p).0)
            .collect();
        assert_eq!(lines, [1, 2, 8]);
        let whole: Vec<u32> = find_path(source, &s.code, "theme")
            .into_iter()
            .map(|p| line_column(source, p).0)
            .collect();
        assert_eq!(whole, [1, 2, 5, 8]);
    }

    #[test]
    fn columns_count_characters() {
        assert_eq!(line_column("é{{ x }}", 5), (1, 5));
        assert_eq!(line_column("", 0), (1, 1));
    }
}
