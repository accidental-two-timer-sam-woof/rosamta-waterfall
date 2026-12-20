//! Supplementary duplicate-output scanner for `manifest.toml` (SDS §4.3,
//! FR-MAN-004).
//!
//! Only called when `toml_edit::Document::parse` fails. It builds an index of
//! `outputs.<name>` declaration positions so every duplicate declaration of
//! every duplicated output name is reported in file order, without stopping at
//! the first duplicate.

use std::collections::BTreeMap;

use super::parse::LineIndex;
use crate::diag::{Diagnostic, Diagnostics, Origin, Reported, SourceLocation, Subject, codes};
use crate::name::OutputName;

#[derive(Debug, Clone)]
enum OutputState {
    /// Implicit parent created by a subtable header like `[outputs.x.target]`.
    /// May receive one explicit `[outputs.x]` header without being a duplicate.
    ImplicitSuperTable { first_at: usize },
    /// Defined via dotted keys like `outputs.x.copy = "..."` from outside.
    DottedDefined { first_at: usize },
    /// Explicitly defined via `[outputs.x]` or `outputs.x = { ... }`.
    Explicit { closed_inline: bool },
}

#[derive(Debug)]
struct OutputRecord {
    state: OutputState,
    /// Confirmed declaration byte offsets in file order.
    decls: Vec<usize>,
    /// True once a genuine duplicate definition has been observed.
    duplicated: bool,
}

impl OutputRecord {
    fn new(state: OutputState, pos: usize) -> Self {
        Self {
            state,
            decls: vec![pos],
            duplicated: false,
        }
    }

    fn record_dup(&mut self, pos: usize) {
        if !self.decls.contains(&pos) {
            self.decls.push(pos);
        }
        self.duplicated = true;
    }
}

/// Scans LF-normalized manifest text for duplicate `outputs.<name>`
/// declarations and records one `config.duplicate` diagnostic per duplicated
/// output name. Returns `Some(Reported)` if at least one duplicate output was
/// reported.
pub(super) fn report_duplicate_outputs(
    lf: &str,
    index: &LineIndex,
    origin: &Origin,
    diags: &mut Diagnostics,
) -> Option<Reported> {
    let mut scanner = Scanner::new(lf);
    scanner.scan();

    let mut first: Option<Reported> = None;
    for (name, mut rec) in scanner.outputs {
        if !rec.duplicated {
            continue;
        }
        rec.decls.sort_unstable();
        rec.decls.dedup();
        if rec.decls.len() < 2 {
            continue;
        }
        let locs: Vec<SourceLocation> = rec
            .decls
            .iter()
            .map(|&off| index.location_at(origin, off))
            .collect();
        let mut diag = Diagnostic::new(
            codes::CONFIG_DUPLICATE,
            format!("duplicate output declaration {name:?}"),
        )
        .with_primary(locs[0].clone());
        for loc in &locs[1..] {
            diag = diag.with_related(loc.clone(), format!("also declared here as {name:?}"));
        }
        if let Ok(output_name) = name.parse::<OutputName>() {
            diag = diag.with_subject(Subject::Output(output_name));
        }
        let r = diags.error(diag);
        if first.is_none() {
            first = Some(r);
        }
    }
    first
}

struct Scanner<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    current_table: Vec<String>,
    outputs: BTreeMap<String, OutputRecord>,
}

impl<'a> Scanner<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            current_table: Vec::new(),
            outputs: BTreeMap::new(),
        }
    }

    fn scan(&mut self) {
        while self.pos < self.bytes.len() {
            self.skip_ws_and_comments();
            if self.pos >= self.bytes.len() {
                break;
            }
            match self.peek() {
                Some(b'\n') => {
                    self.pos += 1;
                }
                Some(b'[') => {
                    if !self.scan_table_header() {
                        break;
                    }
                }
                _ => {
                    if !self.scan_key_value() {
                        break;
                    }
                }
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    fn skip_inline_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.pos += 1;
        }
    }

    fn skip_ws_and_comments(&mut self) {
        loop {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\r')) {
                self.pos += 1;
            }
            if self.peek() == Some(b'#') {
                while let Some(b) = self.peek() {
                    self.pos += 1;
                    if b == b'\n' {
                        break;
                    }
                }
                continue;
            }
            break;
        }
    }

    fn skip_ws_newlines_and_comments(&mut self) {
        loop {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\r' | b'\n')) {
                self.pos += 1;
            }
            if self.peek() == Some(b'#') {
                while let Some(b) = self.peek() {
                    self.pos += 1;
                    if b == b'\n' {
                        break;
                    }
                }
                continue;
            }
            break;
        }
    }

    fn scan_table_header(&mut self) -> bool {
        let is_array = self.peek_at(1) == Some(b'[');
        self.pos += if is_array { 2 } else { 1 };
        let Some(path) = self.scan_key_path() else {
            return false;
        };
        self.skip_inline_ws();
        if is_array {
            if self.peek() != Some(b']') || self.peek_at(1) != Some(b']') {
                return false;
            }
            self.pos += 2;
        } else {
            if self.peek() != Some(b']') {
                return false;
            }
            self.pos += 1;
        }
        self.skip_inline_ws();
        if matches!(self.peek(), Some(b'#')) {
            while let Some(b) = self.peek() {
                self.pos += 1;
                if b == b'\n' {
                    break;
                }
            }
        } else if self.peek() == Some(b'\n') {
            self.pos += 1;
        } else if self.peek().is_some() {
            return false;
        }

        if !is_array {
            self.handle_table_header(&path);
        }
        self.current_table = path.into_iter().map(|(name, _)| name).collect();
        true
    }

    fn handle_table_header(&mut self, path: &[(String, usize)]) {
        if path.first().map(|(s, _)| s.as_str()) != Some("outputs") {
            return;
        }
        if path.len() == 2 {
            let (ref name, pos) = path[1];
            match self.outputs.get_mut(name) {
                None => {
                    self.outputs.insert(
                        name.clone(),
                        OutputRecord::new(
                            OutputState::Explicit {
                                closed_inline: false,
                            },
                            pos,
                        ),
                    );
                }
                Some(rec) => match rec.state {
                    OutputState::ImplicitSuperTable { .. } => {
                        rec.state = OutputState::Explicit {
                            closed_inline: false,
                        };
                        rec.decls = vec![pos];
                    }
                    OutputState::DottedDefined { first_at } => {
                        rec.decls = vec![first_at, pos];
                        rec.duplicated = true;
                        rec.state = OutputState::Explicit {
                            closed_inline: false,
                        };
                    }
                    OutputState::Explicit { .. } => {
                        rec.record_dup(pos);
                    }
                },
            }
        } else if path.len() >= 3 {
            let (ref name, pos) = path[1];
            match self.outputs.get_mut(name) {
                None => {
                    self.outputs.insert(
                        name.clone(),
                        OutputRecord::new(OutputState::ImplicitSuperTable { first_at: pos }, pos),
                    );
                }
                Some(rec) => {
                    if let OutputState::Explicit {
                        closed_inline: true,
                    } = rec.state
                    {
                        rec.record_dup(pos);
                    }
                }
            }
        }
    }

    fn scan_key_value(&mut self) -> bool {
        let Some(rel_path) = self.scan_key_path() else {
            return false;
        };
        self.skip_inline_ws();
        if self.peek() != Some(b'=') {
            return false;
        }
        self.pos += 1;
        self.skip_inline_ws();

        // Build full path from current_table + rel_path.
        let mut full: Vec<(String, usize)> =
            self.current_table.iter().map(|s| (s.clone(), 0)).collect();
        let in_output_subtable =
            self.current_table.len() >= 2 && self.current_table[0] == "outputs";
        full.extend(rel_path);

        if full.len() == 1 && full[0].0 == "outputs" && self.peek() == Some(b'{') {
            return self.scan_outputs_inline_table();
        }

        if !in_output_subtable && full.first().map(|(s, _)| s.as_str()) == Some("outputs") {
            if full.len() == 2 {
                let (ref name, pos) = full[1];
                self.record_explicit_value_output(name, pos);
            } else if full.len() >= 3 {
                let (ref name, pos) = full[1];
                self.record_dotted_property_output(name, pos);
            }
        }

        self.skip_value()
    }

    fn record_explicit_value_output(&mut self, name: &str, pos: usize) {
        match self.outputs.get_mut(name) {
            None => {
                self.outputs.insert(
                    name.to_owned(),
                    OutputRecord::new(
                        OutputState::Explicit {
                            closed_inline: true,
                        },
                        pos,
                    ),
                );
            }
            Some(rec) => match rec.state {
                OutputState::ImplicitSuperTable { first_at }
                | OutputState::DottedDefined { first_at } => {
                    rec.decls = vec![first_at, pos];
                    rec.duplicated = true;
                    rec.state = OutputState::Explicit {
                        closed_inline: true,
                    };
                }
                OutputState::Explicit { .. } => {
                    rec.record_dup(pos);
                }
            },
        }
    }

    fn record_dotted_property_output(&mut self, name: &str, pos: usize) {
        match self.outputs.get_mut(name) {
            None => {
                self.outputs.insert(
                    name.to_owned(),
                    OutputRecord::new(OutputState::DottedDefined { first_at: pos }, pos),
                );
            }
            Some(rec) => match rec.state {
                OutputState::DottedDefined { .. } | OutputState::ImplicitSuperTable { .. } => {}
                OutputState::Explicit { .. } => {
                    rec.record_dup(pos);
                }
            },
        }
    }

    /// Scans `outputs = { name1 = { ... }, name2 = { ... } }` recording each
    /// top-level key inside the inline table as an explicit output definition.
    fn scan_outputs_inline_table(&mut self) -> bool {
        self.pos += 1; // consume '{'
        loop {
            self.skip_ws_newlines_and_comments();
            match self.peek() {
                Some(b'}') => {
                    self.pos += 1;
                    return true;
                }
                None => return false,
                _ => {}
            }
            let Some(path) = self.scan_key_path() else {
                return false;
            };
            self.skip_ws_newlines_and_comments();
            if self.peek() != Some(b'=') {
                return false;
            }
            self.pos += 1;
            self.skip_ws_newlines_and_comments();

            if path.len() == 1 {
                let (ref name, pos) = path[0];
                self.record_explicit_value_output(name, pos);
            } else if path.len() >= 2 {
                let (ref name, pos) = path[0];
                self.record_dotted_property_output(name, pos);
            }

            if !self.skip_value() {
                return false;
            }
            self.skip_ws_newlines_and_comments();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return true;
                }
                _ => return false,
            }
        }
    }

    fn scan_key_path(&mut self) -> Option<Vec<(String, usize)>> {
        let mut parts = Vec::new();
        loop {
            self.skip_inline_ws();
            let part = self.scan_single_key()?;
            parts.push(part);
            self.skip_inline_ws();
            if self.peek() == Some(b'.') {
                self.pos += 1;
            } else {
                break;
            }
        }
        Some(parts)
    }

    fn scan_single_key(&mut self) -> Option<(String, usize)> {
        let start = self.pos;
        match self.peek()? {
            b'"' => {
                let decoded = self.scan_basic_string()?;
                Some((decoded, start))
            }
            b'\'' => {
                let decoded = self.scan_literal_string()?;
                Some((decoded, start))
            }
            b if is_bare_key_byte(b) => {
                while self.peek().is_some_and(is_bare_key_byte) {
                    self.pos += 1;
                }
                Some((self.src[start..self.pos].to_owned(), start))
            }
            _ => None,
        }
    }

    fn scan_basic_string(&mut self) -> Option<String> {
        // Multiline basic strings are not valid TOML keys, only single-line `"..."`.
        if self.peek_at(1) == Some(b'"') && self.peek_at(2) == Some(b'"') {
            return None;
        }
        self.pos += 1; // opening '"'
        let mut out = String::new();
        while let Some(b) = self.peek() {
            match b {
                b'"' => {
                    self.pos += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let esc = self.peek()?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'e' => out.push('\u{001b}'),
                        b'x' => out.push(self.scan_hex_char(2)?),
                        b'u' => out.push(self.scan_hex_char(4)?),
                        b'U' => out.push(self.scan_hex_char(8)?),
                        _ => return None,
                    }
                }
                b'\n' => return None,
                _ => {
                    let ch = self.src[self.pos..].chars().next()?;
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        None
    }

    fn scan_hex_char(&mut self, digits: usize) -> Option<char> {
        let end = self.pos.checked_add(digits)?;
        let slice = self.src.get(self.pos..end)?;
        let code = u32::from_str_radix(slice, 16).ok()?;
        let ch = char::from_u32(code)?;
        self.pos = end;
        Some(ch)
    }

    fn scan_literal_string(&mut self) -> Option<String> {
        if self.peek_at(1) == Some(b'\'') && self.peek_at(2) == Some(b'\'') {
            return None;
        }
        self.pos += 1; // opening '\''
        let start = self.pos;
        while let Some(b) = self.peek() {
            match b {
                b'\'' => {
                    let s = self.src[start..self.pos].to_owned();
                    self.pos += 1;
                    return Some(s);
                }
                b'\n' => return None,
                _ => self.pos += 1,
            }
        }
        None
    }

    fn skip_value(&mut self) -> bool {
        match self.peek() {
            Some(b'"') => self.skip_any_basic_string(),
            Some(b'\'') => self.skip_any_literal_string(),
            Some(b'[') => self.skip_bracketed(b'[', b']'),
            Some(b'{') => self.skip_bracketed(b'{', b'}'),
            None | Some(b'\n' | b'#') => false,
            Some(_) => {
                while let Some(b) = self.peek() {
                    if matches!(b, b'\n' | b'#' | b',' | b']' | b'}') {
                        break;
                    }
                    self.pos += 1;
                }
                true
            }
        }
    }

    fn skip_any_basic_string(&mut self) -> bool {
        if self.peek_at(1) == Some(b'"') && self.peek_at(2) == Some(b'"') {
            self.pos += 3;
            while self.pos < self.bytes.len() {
                match self.peek() {
                    Some(b'\\') => {
                        self.pos += 1;
                        if self.pos < self.bytes.len() {
                            self.pos += 1;
                        }
                    }
                    Some(b'"') => {
                        let mut quotes = 0;
                        while self.peek() == Some(b'"') {
                            self.pos += 1;
                            quotes += 1;
                        }
                        if quotes >= 3 {
                            return true;
                        }
                    }
                    Some(_) => self.pos += 1,
                    None => return false,
                }
            }
            false
        } else {
            self.scan_basic_string().is_some()
        }
    }

    fn skip_any_literal_string(&mut self) -> bool {
        if self.peek_at(1) == Some(b'\'') && self.peek_at(2) == Some(b'\'') {
            self.pos += 3;
            while self.pos < self.bytes.len() {
                if self.peek() == Some(b'\'') {
                    let mut quotes = 0;
                    while self.peek() == Some(b'\'') {
                        self.pos += 1;
                        quotes += 1;
                    }
                    if quotes >= 3 {
                        return true;
                    }
                } else {
                    self.pos += 1;
                }
            }
            false
        } else {
            self.scan_literal_string().is_some()
        }
    }

    fn skip_bracketed(&mut self, open: u8, close: u8) -> bool {
        self.pos += 1; // consume open
        let mut depth = 1usize;
        while self.pos < self.bytes.len() && depth > 0 {
            match self.peek() {
                Some(b'"') => {
                    if !self.skip_any_basic_string() {
                        return false;
                    }
                }
                Some(b'\'') => {
                    if !self.skip_any_literal_string() {
                        return false;
                    }
                }
                Some(b'#') => {
                    while let Some(b) = self.peek() {
                        self.pos += 1;
                        if b == b'\n' {
                            break;
                        }
                    }
                }
                Some(b) if b == open => {
                    depth += 1;
                    self.pos += 1;
                }
                Some(b) if b == close => {
                    depth -= 1;
                    self.pos += 1;
                }
                Some(_) => self.pos += 1,
                None => return false,
            }
        }
        depth == 0
    }
}

fn is_bare_key_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::config::parse::normalize_lf;

    fn scan(text: &str) -> Diagnostics {
        let lf = normalize_lf(text);
        let index = LineIndex::new(lf.clone());
        let origin = Origin::Builtin("builtin:test");
        let mut diags = Diagnostics::new();
        report_duplicate_outputs(&lf, &index, &origin, &mut diags);
        diags
    }

    #[test]
    fn reports_three_declarations_and_quoted_key_equivalence() {
        let text = "\
outputs.same = { copy = \"c\", target = \"~/.c\" }

[outputs.same]
copy = \"a\"
target = \"~/.a\"

[outputs . \"same\"]
copy = \"b\"
target = \"~/.b\"
";
        let diags = scan(text);
        assert_eq!(diags.len(), 1);
        let d = diags.iter().next().unwrap();
        assert_eq!(d.code, codes::CONFIG_DUPLICATE);
        assert_eq!(d.primary.as_ref().and_then(|l| l.line), Some(1));
        let related_lines: Vec<_> = d.related.iter().filter_map(|(l, _)| l.line).collect();
        assert_eq!(related_lines, [3, 7]);
    }

    #[test]
    fn ignores_bracketed_strings_inside_values() {
        let text = "\
[outputs.a]
copy = \"[outputs.a]\"
target = \"\"\"
[outputs.a]
\"\"\"
";
        let diags = scan(text);
        assert!(diags.is_empty());
    }

    #[test]
    fn implicit_super_table_and_dotted_properties_are_not_duplicates() {
        let text = "\
[outputs.a.target]
linux = \"~/.a\"

[outputs.a]
copy = \"files/a\"

outputs.b.copy = \"files/b\"
outputs.b.target.linux = \"~/.b\"
";
        let diags = scan(text);
        assert!(diags.is_empty());
    }

    #[test]
    fn dotted_definition_followed_by_explicit_header_is_duplicate() {
        let text = "\
outputs.a.copy = \"files/a\"

[outputs.a]
target = \"~/.a\"
";
        let diags = scan(text);
        assert_eq!(diags.len(), 1);
        let d = diags.iter().next().unwrap();
        assert_eq!(d.primary.as_ref().and_then(|l| l.line), Some(1));
        assert_eq!(d.related[0].0.line, Some(3));
    }

    #[test]
    fn continues_scanning_after_first_duplicate_to_report_others() {
        let text = "\
[outputs.a]
copy = \"1\"
[outputs.a]
copy = \"2\"
[outputs.b]
copy = \"3\"
[outputs.b]
copy = \"4\"
";
        let diags = scan(text);
        assert_eq!(diags.len(), 2);
    }
}
