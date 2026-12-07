//! The keys of the four configuration files (SDS §4.3, §5.4, §5.5, §5.7,
//! §5.8). `ConfigLoader` and the `schema` command share this data.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Manifest,
    Module,
    Profile,
    Local,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyDoc {
    /// For example `outputs.<name>.target` or `rules[].tags`.
    pub key: &'static str,
    pub toml_type: &'static str,
    pub required: bool,
    pub default: Option<&'static str>,
    pub description: &'static str,
}

pub fn keys(kind: FileKind) -> &'static [KeyDoc] {
    let _ = kind;
    todo!("§4.3 schema keys")
}

/// An example file.
pub fn example(kind: FileKind) -> &'static str {
    let _ = kind;
    todo!("§4.3 schema example")
}
