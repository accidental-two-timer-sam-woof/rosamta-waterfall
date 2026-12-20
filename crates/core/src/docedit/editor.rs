//! The `toml_edit` document behind `TomlEditor` (SDS §4.7, §5.3).
//!
//! `toml_edit` keeps comments and whitespace in the `decor` of keys, values,
//! and table headers. The rules here keep every line that an edit does not
//! touch byte-for-byte identical:
//!
//! - The text is parsed as LF. A CRLF file is converted on the way in and
//!   back on the way out, and a BOM is cut off and put back.
//! - A replaced value takes over the decor of the old value.
//! - A new key copies the indentation of the last key of its table.
//! - A new table goes to the end of the file, after one blank line.
//! - A removed table takes the comment lines right above its header.

use std::borrow::Cow;
use std::collections::HashSet;

use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};

use super::EditValue;
use crate::diag::{Checked, Diagnostic, Diagnostics, Origin, SourceLocation, codes};

const BOM: char = '\u{feff}';

/// The parsed document, its line ending style, and whether it had a BOM.
#[derive(Debug, Clone)]
pub(super) struct Document {
    doc: DocumentMut,
    crlf: bool,
    bom: bool,
    /// The last line of a file that does not end with a newline.
    /// `toml_edit` adds the newline when it writes the document.
    unterminated_last_line: Option<String>,
}

pub(super) fn parse(text: &str, origin: &Origin, diags: &mut Diagnostics) -> Checked<Document> {
    let (bom, body) = match text.strip_prefix(BOM) {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let crlf = match line_ending_style(body) {
        Ok(crlf) => crlf,
        Err(line) => {
            let at = SourceLocation::at(origin.clone(), line, 1);
            return Err(diags.error(
                Diagnostic::new(
                    codes::CONFIG_MIXED_LINE_ENDINGS,
                    format!("the file mixes LF and CRLF line endings; line {line} differs from the first line"),
                )
                .with_primary(at)
                .with_hint("make every line end the same way, then run the command again"),
            ));
        }
    };
    // Only the line endings change, so line numbers still match the file.
    let lf = if crlf {
        Cow::Owned(body.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(body)
    };
    match lf.parse::<DocumentMut>() {
        Ok(doc) => {
            let unterminated_last_line = (doc.to_string().len() == lf.len() + 1)
                .then(|| lf.rsplit('\n').next().unwrap_or_default().to_owned());
            Ok(Document {
                doc,
                crlf,
                bom,
                unterminated_last_line,
            })
        }
        Err(err) => {
            let at = match err.span() {
                Some(span) => {
                    let (line, column) = line_and_column(&lf, span.start);
                    SourceLocation::at(origin.clone(), line, column)
                }
                None => SourceLocation::new(origin.clone()),
            };
            Err(diags.error(
                Diagnostic::new(codes::CONFIG_SYNTAX, err.message().to_owned()).with_primary(at),
            ))
        }
    }
}

/// Whether the file uses CRLF, or the 1-based line whose ending differs from
/// the first line ending.
fn line_ending_style(text: &str) -> Result<bool, u32> {
    let mut first: Option<bool> = None;
    for (index, (at, _)) in text.match_indices('\n').enumerate() {
        let is_crlf = text[..at].ends_with('\r');
        match first {
            None => first = Some(is_crlf),
            Some(expected) if expected != is_crlf => {
                return Err(u32::try_from(index + 1).unwrap_or(u32::MAX));
            }
            Some(_) => {}
        }
    }
    Ok(first.unwrap_or(false))
}

/// The 1-based line and character column of a byte offset.
fn line_and_column(text: &str, offset: usize) -> (u32, u32) {
    let before = text.get(..offset).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map_or(0, |last| last.chars().count())
        + 1;
    (
        u32::try_from(line).unwrap_or(u32::MAX),
        u32::try_from(column).unwrap_or(u32::MAX),
    )
}

pub(super) fn to_text(doc: &Document) -> String {
    let mut text = doc.doc.to_string();
    // Keep a missing final newline while the last line is still the same one.
    if let Some(last_line) = &doc.unterminated_last_line
        && let Some(body) = text.strip_suffix('\n')
        && (body == last_line || body.ends_with(&format!("\n{last_line}")))
    {
        text.truncate(body.len());
    }
    let text = if doc.crlf {
        text.replace('\n', "\r\n")
    } else {
        text
    };
    if doc.bom {
        format!("{BOM}{text}")
    } else {
        text
    }
}

// ---- Reading ----

/// A place in the document, seen from outside: a table or a value.
#[derive(Clone, Copy)]
enum Node<'a> {
    Item(&'a Item),
    Value(&'a Value),
}

impl<'a> Node<'a> {
    fn child(self, key: &str) -> Option<Node<'a>> {
        match self {
            Node::Item(Item::Table(table)) => table.get(key).map(Node::Item),
            Node::Item(Item::Value(value)) | Node::Value(value) => {
                value.as_inline_table()?.get(key).map(Node::Value)
            }
            Node::Item(_) => None,
        }
    }

    fn kind(self) -> Kind {
        match self {
            Node::Item(Item::Table(table)) if table.is_dotted() => Kind::DottedTable,
            Node::Item(Item::Table(_)) => Kind::HeaderTable,
            Node::Item(Item::Value(value)) | Node::Value(value) => match value {
                Value::InlineTable(_) => Kind::InlineTable,
                _ => Kind::Other,
            },
            Node::Item(_) => Kind::Other,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `[a.b]`, including a table that exists only as a parent of another.
    HeaderTable,
    /// `a.b = 1` creates the table `a` this way.
    DottedTable,
    InlineTable,
    Other,
}

fn node_at<'a>(doc: &'a Document, path: &[&str]) -> Option<Node<'a>> {
    path.iter()
        .try_fold(Node::Item(doc.doc.as_item()), |node, key| node.child(key))
}

pub(super) fn get(doc: &Document, path: &[&str]) -> Option<EditValue> {
    if path.is_empty() {
        return None;
    }
    match node_at(doc, path)? {
        Node::Item(item) => item_to_edit(item),
        Node::Value(value) => value_to_edit(value),
    }
}

pub(super) fn has_table(doc: &Document, path: &[&str]) -> bool {
    node_at(doc, path).is_some_and(|node| node.kind() != Kind::Other)
}

fn item_to_edit(item: &Item) -> Option<EditValue> {
    match item {
        Item::Value(value) => value_to_edit(value),
        Item::Table(table) => table
            .iter()
            .map(|(key, item)| Some((key.to_owned(), item_to_edit(item)?)))
            .collect::<Option<Vec<_>>>()
            .map(EditValue::InlineTable),
        Item::ArrayOfTables(tables) => tables
            .iter()
            .map(|table| item_to_edit(&Item::Table(table.clone())))
            .collect::<Option<Vec<_>>>()
            .map(EditValue::Array),
        Item::None => None,
    }
}

/// `None` for a date or time, which `EditValue` does not carry.
fn value_to_edit(value: &Value) -> Option<EditValue> {
    match value {
        Value::String(s) => Some(EditValue::String(s.value().clone())),
        Value::Integer(i) => Some(EditValue::Integer(*i.value())),
        Value::Float(f) => Some(EditValue::Float(*f.value())),
        Value::Boolean(b) => Some(EditValue::Bool(*b.value())),
        Value::Datetime(_) => None,
        Value::Array(array) => array
            .iter()
            .map(value_to_edit)
            .collect::<Option<Vec<_>>>()
            .map(EditValue::Array),
        Value::InlineTable(table) => table
            .iter()
            .map(|(key, value)| Some((key.to_owned(), value_to_edit(value)?)))
            .collect::<Option<Vec<_>>>()
            .map(EditValue::InlineTable),
    }
}

fn edit_to_value(value: &EditValue) -> Value {
    match value {
        EditValue::String(s) => Value::from(s.as_str()),
        EditValue::Integer(i) => Value::from(*i),
        EditValue::Float(f) => Value::from(*f),
        EditValue::Bool(b) => Value::from(*b),
        EditValue::Array(items) => {
            let mut array = Array::new();
            for item in items {
                array.push(edit_to_value(item));
            }
            Value::Array(array)
        }
        EditValue::InlineTable(entries) => {
            let mut table = InlineTable::new();
            for (key, value) in entries {
                table.insert(key.as_str(), edit_to_value(value));
            }
            Value::InlineTable(table)
        }
    }
}

// ---- set ----

/// A table or inline table that holds the key being edited.
enum Container<'a> {
    Table(&'a mut Table),
    Inline(&'a mut InlineTable),
}

impl<'a> Container<'a> {
    /// The child table, created when it is missing.
    ///
    /// A new table is implicit (no header of its own) until a key lands in it.
    /// Under a dotted table it is dotted too, because a header cannot extend
    /// a table that dotted keys define.
    fn child_or_create(self, key: &str) -> Option<Container<'a>> {
        match self {
            Container::Table(table) => {
                if !table.contains_key(key) {
                    let mut child = Table::new();
                    if table.is_dotted() {
                        child.set_dotted(true);
                    } else {
                        child.set_implicit(true);
                    }
                    table.insert(key, Item::Table(child));
                }
                match table.get_mut(key)? {
                    Item::Table(child) => Some(Container::Table(child)),
                    Item::Value(Value::InlineTable(child)) => Some(Container::Inline(child)),
                    _ => None,
                }
            }
            Container::Inline(table) => {
                if !table.contains_key(key) {
                    insert_in_inline_table(table, key, Value::InlineTable(InlineTable::new()));
                }
                match table.get_mut(key)? {
                    Value::InlineTable(child) => Some(Container::Inline(child)),
                    _ => None,
                }
            }
        }
    }
}

/// Where a new table header goes, and the text before it.
struct Placement {
    position: isize,
    prefix: String,
}

pub(super) fn set(doc: &mut Document, path: &[&str], value: EditValue) {
    let Some((leaf, parents)) = path.split_last() else {
        return;
    };
    // A key under something that is not a table cannot be set.
    let Some(needs_header) = needs_new_header(&doc.doc, parents) else {
        return;
    };
    let placement = needs_header.then(|| reserve_end_of_file(&mut doc.doc));

    let mut container = Container::Table(doc.doc.as_table_mut());
    for key in parents {
        match container.child_or_create(key) {
            Some(next) => container = next,
            None => return,
        }
    }
    let new = edit_to_value(&value);
    match container {
        Container::Table(table) => {
            if let Some(placement) = placement {
                table.set_implicit(false);
                table.set_position(Some(placement.position));
                table.decor_mut().set_prefix(placement.prefix);
            }
            set_in_table(table, leaf, new);
        }
        Container::Inline(table) => set_in_inline_table(table, leaf, new),
    }
}

/// Whether setting a key in the table at `parents` needs a new table header:
/// the table is missing, or only exists as the parent of other tables.
/// `None` when something that is not a table is in the way.
fn needs_new_header(doc: &DocumentMut, parents: &[&str]) -> Option<bool> {
    let mut node = Node::Item(doc.as_item());
    for key in parents {
        node = match node.child(key) {
            Some(child) => child,
            None => {
                return match node.kind() {
                    Kind::HeaderTable => Some(true),
                    Kind::DottedTable | Kind::InlineTable => Some(false),
                    Kind::Other => None,
                };
            }
        };
    }
    match (node, node.kind()) {
        (Node::Item(Item::Table(table)), Kind::HeaderTable) => Some(table.is_implicit()),
        (_, Kind::Other) => None,
        _ => Some(false),
    }
}

/// Plans a header at the end of the file. The comments and blank lines after
/// the last table stay before the new header, so nothing existing moves.
fn reserve_end_of_file(doc: &mut DocumentMut) -> Placement {
    let mut last_position = 0;
    visit_tables(doc.as_table(), &mut |table| {
        last_position = last_position.max(table.position().unwrap_or(0));
    });
    let trailing = doc.trailing().as_str().unwrap_or_default().to_owned();
    let text = doc.to_string();
    let separator = if text.is_empty() || text.ends_with("\n\n") {
        ""
    } else if text.ends_with('\n') || trailing.is_empty() {
        // Without `\n` at the end, the last key line gets its newline from
        // `toml_edit`, so one more is the blank line.
        "\n"
    } else {
        "\n\n"
    };
    doc.set_trailing("");
    Placement {
        position: last_position + 1,
        prefix: format!("{trailing}{separator}"),
    }
}

fn set_in_table(table: &mut Table, key: &str, mut new: Value) {
    if let Some(item) = table.get_mut(key) {
        if let Item::Value(old) = item {
            *new.decor_mut() = old.decor().clone();
        }
        *item = Item::Value(new);
        return;
    }
    let indent = last_key_indentation(table);
    table.insert(key, Item::Value(new));
    if !indent.is_empty()
        && let Some(mut key) = table.key_mut(key)
    {
        key.leaf_decor_mut().set_prefix(indent);
    }
}

/// The whitespace in front of the last key of `table`, without the comment
/// and blank lines before it. Empty when the table has no key.
fn last_key_indentation(table: &Table) -> String {
    table
        .get_values()
        .last()
        .and_then(|(path, _)| path.last().copied())
        .and_then(|key| key.leaf_decor().prefix())
        .and_then(|prefix| prefix.as_str())
        .and_then(|prefix| prefix.rsplit('\n').next())
        .unwrap_or_default()
        .to_owned()
}

fn set_in_inline_table(table: &mut InlineTable, key: &str, mut new: Value) {
    if let Some(old) = table.get_mut(key) {
        *new.decor_mut() = old.decor().clone();
        *old = new;
        return;
    }
    insert_in_inline_table(table, key, new);
}

/// Adds a new key at the end. The space before the closing brace sits in the
/// suffix of the last value, so the new last value takes it over.
fn insert_in_inline_table(table: &mut InlineTable, key: &str, mut new: Value) {
    if let Some((_, last)) = table.iter_mut().last() {
        let suffix = last.decor().suffix().cloned();
        last.decor_mut().set_suffix("");
        if let Some(suffix) = suffix {
            new.decor_mut().set_suffix(suffix);
        }
    }
    table.insert(key, new);
}

// ---- remove ----

pub(super) fn remove(doc: &mut Document, path: &[&str]) -> bool {
    if path.is_empty() {
        return false;
    }
    match node_at(doc, path).map(Node::kind) {
        Some(Kind::HeaderTable) => remove_header_table(doc, path),
        Some(_) => remove_in_table(doc.doc.as_table_mut(), path),
        None => false,
    }
}

pub(super) fn remove_table(doc: &mut Document, path: &[&str]) -> bool {
    if path.is_empty() {
        return false;
    }
    match node_at(doc, path).map(Node::kind) {
        Some(Kind::HeaderTable) => remove_header_table(doc, path),
        Some(Kind::DottedTable | Kind::InlineTable) => {
            remove_in_table(doc.doc.as_table_mut(), path)
        }
        Some(Kind::Other) | None => false,
    }
}

/// Removes the key at `path`, and the tables above it that become empty
/// without having a header of their own.
fn remove_in_table(table: &mut Table, path: &[&str]) -> bool {
    let [key, rest @ ..] = path else {
        return false;
    };
    if rest.is_empty() {
        return table.remove(key).is_some();
    }
    let removed = match table.get_mut(key) {
        Some(Item::Table(child)) => remove_in_table(child, rest),
        Some(Item::Value(Value::InlineTable(child))) => remove_in_inline_table(child, rest),
        _ => false,
    };
    let leftover = matches!(
        table.get(key),
        Some(Item::Table(child)) if child.is_empty() && (child.is_dotted() || child.is_implicit())
    );
    if removed && leftover {
        table.remove(key);
    }
    removed
}

fn remove_in_inline_table(table: &mut InlineTable, path: &[&str]) -> bool {
    let [key, rest @ ..] = path else {
        return false;
    };
    if !rest.is_empty() {
        return match table.get_mut(key) {
            Some(Value::InlineTable(child)) => remove_in_inline_table(child, rest),
            _ => false,
        };
    }
    // Give the space before the closing brace to the new last value.
    let is_last = table.iter().last().is_some_and(|(last, _)| last == *key);
    let suffix = table
        .get(key)
        .and_then(|value| value.decor().suffix().cloned());
    if table.remove(key).is_none() {
        return false;
    }
    if is_last && let (Some(suffix), Some((_, new_last))) = (suffix, table.iter_mut().last()) {
        new_last.decor_mut().set_suffix(suffix);
    }
    true
}

/// Removes the table at `path` and everything inside it. The comment lines
/// right above each header, and the blank lines above those, go with it.
fn remove_header_table(doc: &mut Document, path: &[&str]) -> bool {
    let Some(Node::Item(Item::Table(target))) = node_at(doc, path) else {
        return false;
    };

    // What is kept of the text above each removed header (a comment about
    // the whole file, for example), and where it was.
    let mut removed = HashSet::new();
    let mut kept_text: Vec<(isize, String)> = Vec::new();
    visit_tables(target, &mut |table| {
        let Some(position) = table.position() else {
            return;
        };
        removed.insert(position);
        let prefix = table.decor().prefix().and_then(|p| p.as_str());
        let kept = text_above_header_to_keep(prefix.unwrap_or_default());
        if !kept.is_empty() {
            kept_text.push((position, kept));
        }
    });
    let mut remaining = Vec::new();
    visit_tables(doc.doc.as_table(), &mut |table| {
        if let Some(position) = table.position()
            && !removed.contains(&position)
        {
            remaining.push(position);
        }
    });

    // Text goes before the next table that stays, or to the end of the file.
    kept_text.sort_by_key(|(position, _)| std::cmp::Reverse(*position));
    for (position, text) in kept_text {
        let next = remaining.iter().copied().filter(|p| *p > position).min();
        match next {
            Some(next) => prepend_to_header_prefix(doc.doc.as_table_mut(), next, &text),
            None => {
                let trailing = doc.doc.trailing().as_str().unwrap_or_default();
                let trailing = format!("{text}{trailing}");
                doc.doc.set_trailing(trailing);
            }
        }
    }

    remove_in_table(doc.doc.as_table_mut(), path)
}

/// The text above a header that is not part of the header's declaration:
/// everything except the comment lines right above the header and the blank
/// lines before them. The indentation of the header itself is dropped.
fn text_above_header_to_keep(prefix: &str) -> String {
    let mut lines: Vec<&str> = prefix.split_inclusive('\n').collect();
    if lines.last().is_some_and(|line| !line.ends_with('\n')) {
        lines.pop();
    }
    while lines
        .last()
        .is_some_and(|line| line.trim_start().starts_with('#'))
    {
        lines.pop();
    }
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    lines.concat()
}

fn prepend_to_header_prefix(root: &mut Table, position: isize, text: &str) {
    visit_tables_mut(root, &mut |table| {
        if table.position() == Some(position) {
            let old = table.decor().prefix().and_then(|p| p.as_str());
            let new = format!("{text}{}", old.unwrap_or_default());
            table.decor_mut().set_prefix(new);
        }
    });
}

// ---- Walking the tables ----

/// Visits `table` and every table with its own header below it, in tree order.
/// That includes the tables of `[[arrays]]`.
fn visit_tables<'a>(table: &'a Table, f: &mut impl FnMut(&'a Table)) {
    f(table);
    for (_, item) in table {
        match item {
            Item::Table(child) if !child.is_dotted() => visit_tables(child, f),
            Item::ArrayOfTables(children) => {
                for child in children {
                    visit_tables(child, f);
                }
            }
            _ => {}
        }
    }
}

fn visit_tables_mut(table: &mut Table, f: &mut impl FnMut(&mut Table)) {
    f(table);
    for (_, item) in table.iter_mut() {
        match item {
            Item::Table(child) if !child.is_dotted() => visit_tables_mut(child, f),
            Item::ArrayOfTables(children) => {
                for child in children.iter_mut() {
                    visit_tables_mut(child, f);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
