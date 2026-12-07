//! Format-preserving TOML editing (SDS §4.7). Text only: no file access and
//! no knowledge of what the settings mean.

mod editor;

use crate::diag::{Checked, Diagnostics, Origin};

/// A parsed document that keeps its formatting, line endings, and BOM.
#[derive(Debug, Clone)]
pub struct TomlEditor {
    doc: editor::Document,
}

#[derive(Debug, Clone, PartialEq)]
pub enum EditValue {
    String(String),
    Integer(i64),
    Float(f64),
    Bool(bool),
    Array(Vec<EditValue>),
    InlineTable(Vec<(String, EditValue)>),
}

impl TomlEditor {
    /// Rejects mixed LF and CRLF line endings (§5.3).
    pub fn parse(text: &str, origin: &Origin, diags: &mut Diagnostics) -> Checked<Self> {
        editor::parse(text, origin, diags).map(|doc| Self { doc })
    }

    /// `path` is a key sequence such as `["outputs", "nvim", "target", "linux"]`.
    pub fn get(&self, path: &[&str]) -> Option<EditValue> {
        editor::get(&self.doc, path)
    }

    pub fn has_table(&self, path: &[&str]) -> bool {
        editor::has_table(&self.doc, path)
    }

    /// Sets a value, creating missing tables.
    pub fn set(&mut self, path: &[&str], value: EditValue) {
        editor::set(&mut self.doc, path, value);
    }

    pub fn remove(&mut self, path: &[&str]) -> bool {
        editor::remove(&mut self.doc, path)
    }

    /// Removes a whole table with the comments right above it (§5.3).
    pub fn remove_table(&mut self, path: &[&str]) -> bool {
        editor::remove_table(&mut self.doc, path)
    }

    /// The full text with the original line endings and BOM restored.
    pub fn to_text(&self) -> String {
        editor::to_text(&self.doc)
    }
}
