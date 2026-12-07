//! The `toml_edit` document behind `TomlEditor` (SDS §4.7, §5.3).

use super::EditValue;
use crate::diag::{Checked, Diagnostics, Origin};

/// The parsed document, its line ending style, and whether it had a BOM.
#[derive(Debug, Clone)]
pub(super) struct Document {
    text: String,
}

pub(super) fn parse(text: &str, origin: &Origin, diags: &mut Diagnostics) -> Checked<Document> {
    let _ = (
        origin,
        diags,
        Document {
            text: text.to_owned(),
        }
        .text,
    );
    todo!("§4.7 TomlEditor::parse")
}

pub(super) fn get(doc: &Document, path: &[&str]) -> Option<EditValue> {
    let _ = (doc, path);
    todo!("§4.7 TomlEditor::get")
}

pub(super) fn has_table(doc: &Document, path: &[&str]) -> bool {
    let _ = (doc, path);
    todo!("§4.7 TomlEditor::has_table")
}

pub(super) fn set(doc: &mut Document, path: &[&str], value: EditValue) {
    let _ = (doc, path, value);
    todo!("§4.7 TomlEditor::set")
}

pub(super) fn remove(doc: &mut Document, path: &[&str]) -> bool {
    let _ = (doc, path);
    todo!("§4.7 TomlEditor::remove")
}

pub(super) fn remove_table(doc: &mut Document, path: &[&str]) -> bool {
    let _ = (doc, path);
    todo!("§4.7 TomlEditor::remove_table")
}

pub(super) fn to_text(doc: &Document) -> String {
    let _ = doc;
    todo!("§4.7 TomlEditor::to_text")
}
