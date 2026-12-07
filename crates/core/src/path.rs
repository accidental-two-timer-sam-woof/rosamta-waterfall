//! Home-relative paths (SDS C2 `path`).

/// A normalized path relative to the home directory, with `/` as the separator.
///
/// It is never empty, never absolute, and has no `.`, `..`, or empty components.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HomePath(String);

impl HomePath {
    pub fn parse(rel: &str) -> Result<Self, &'static str> {
        if rel.is_empty() || rel.starts_with('/') || rel.contains('\\') {
            return Err("must be a non-empty normalized relative path");
        }
        for comp in rel.split('/') {
            if comp.is_empty() || comp == "." || comp == ".." {
                return Err("path contains unnormalized component");
            }
        }
        Ok(Self(rel.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}
