//! Home-relative paths (SDS C2 `path`).

use std::fmt;
use std::path::{Component, Path};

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

    /// The number of components.
    pub fn depth(&self) -> usize {
        self.components().count()
    }

    /// The last component.
    pub fn file_name(&self) -> &str {
        self.0.rsplit('/').next().unwrap_or(&self.0)
    }

    /// The parent directory, or `None` for a path directly under home.
    pub fn parent(&self) -> Option<HomePath> {
        self.0
            .rsplit_once('/')
            .map(|(parent, _)| Self(parent.to_owned()))
    }

    /// Appends one component.
    pub fn join(&self, name: &str) -> Result<HomePath, &'static str> {
        Self::parse(&format!("{}/{name}", self.0))
    }

    /// Whether `self` is `other` or lies inside it, comparing whole
    /// components.
    pub fn starts_with(&self, other: &HomePath) -> bool {
        let mut mine = self.components();
        other.components().all(|c| mine.next() == Some(c))
    }

    /// The paths from the first component down to `self`, shortest first.
    pub fn ancestors_and_self(&self) -> Vec<HomePath> {
        let mut out = Vec::new();
        let mut end = 0;
        for comp in self.components() {
            end += comp.len();
            out.push(Self(self.0[..end].to_owned()));
            end += 1;
        }
        out
    }
}

impl fmt::Display for HomePath {
    /// Shown as `~/a/b`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "~/{}", self.0)
    }
}

/// Why a path in a configuration file or argument was rejected (§5.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathSyntaxError {
    pub text: String,
    pub reason: &'static str,
}

impl fmt::Display for PathSyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid path {:?}: {}", self.text, self.reason)
    }
}

impl std::error::Error for PathSyntaxError {}

/// A relative path inside the source directory: the `template` and `copy`
/// keys of the manifest (§4.1).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceRelPath(String);

impl SourceRelPath {
    /// Accepts only `/`-separated relative paths without `\`. Drops `.`
    /// and empty components; `..` removes the previous component and fails
    /// when it would leave the source directory. Each component follows the
    /// §6.1 step 5 rules on every platform.
    pub fn parse(text: &str) -> Result<Self, PathSyntaxError> {
        let error = |reason| PathSyntaxError {
            text: text.to_owned(),
            reason,
        };
        if text.starts_with('/') {
            return Err(error("must be relative to the source directory"));
        }
        if text.contains('\\') {
            return Err(error("must use / as the separator"));
        }
        let mut parts: Vec<&str> = Vec::new();
        for comp in text.split('/') {
            match comp {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Err(error("leaves the source directory"));
                    }
                }
                name => {
                    if let Err(reason) = check_component(name) {
                        return Err(error(reason));
                    }
                    parts.push(name);
                }
            }
        }
        if parts.is_empty() {
            return Err(error("must name a file in the source directory"));
        }
        Ok(Self(parts.join("/")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }
}

impl fmt::Display for SourceRelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The §6.1 step 5 component rules, checked on every platform.
pub(crate) fn check_component(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("path contains an empty component");
    }
    if name
        .chars()
        .any(|c| c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
    {
        return Err("path component contains a character Windows does not allow");
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err("path component ends with a dot or a space");
    }
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    if reserved {
        return Err("path component is a reserved Windows device name");
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomePathError {
    /// The home directory is relative or a filesystem root.
    RootHome,
    OutsideHome,
    Invalid(&'static str),
}

/// Strips `home` from `target`, comparing whole path components so that
/// `/home/bob2/.bashrc` is not inside `/home/bob`.
///
/// `home` must be absolute and must not be a filesystem root such as `/` or
/// `C:\`.
pub fn strip_home_prefix(home: &Path, target: &Path) -> Result<HomePath, HomePathError> {
    if !home.is_absolute() || home.parent().is_none() {
        return Err(HomePathError::RootHome);
    }
    let rel = target
        .strip_prefix(home)
        .map_err(|_| HomePathError::OutsideHome)?;
    let mut parts = Vec::new();
    for component in rel.components() {
        let Component::Normal(name) = component else {
            return Err(HomePathError::Invalid(
                "path contains unnormalized component",
            ));
        };
        parts.push(
            name.to_str()
                .ok_or(HomePathError::Invalid("non-UTF-8 path"))?,
        );
    }
    HomePath::parse(&parts.join("/")).map_err(HomePathError::Invalid)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// Turns a Unix-style absolute path into an absolute path on this platform.
    fn abs(unix: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!("C:{}", unix.replace('/', "\\")))
        } else {
            PathBuf::from(unix)
        }
    }

    #[test]
    fn path_containment_is_component_wise_and_rejects_root_home() {
        assert_eq!(
            strip_home_prefix(&abs("/"), &abs("/etc/passwd")),
            Err(HomePathError::RootHome)
        );
        assert_eq!(
            strip_home_prefix(&abs("/home/bob"), &abs("/home/bob2/.bashrc")),
            Err(HomePathError::OutsideHome)
        );
        let ok = strip_home_prefix(&abs("/home/bob"), &abs("/home/bob/.config/app.toml")).unwrap();
        assert_eq!(ok.as_str(), ".config/app.toml");
    }

    #[test]
    fn home_path_navigation_is_component_wise() {
        let p = HomePath::parse(".config/app/init.lua").unwrap();
        assert_eq!(p.file_name(), "init.lua");
        assert_eq!(p.parent().unwrap().as_str(), ".config/app");
        assert_eq!(p.depth(), 3);
        assert!(p.starts_with(&HomePath::parse(".config").unwrap()));
        assert!(!p.starts_with(&HomePath::parse(".conf").unwrap()));
        let chain: Vec<_> = p
            .ancestors_and_self()
            .iter()
            .map(|a| a.to_string())
            .collect();
        assert_eq!(
            chain,
            ["~/.config", "~/.config/app", "~/.config/app/init.lua"]
        );
        assert!(HomePath::parse("x").unwrap().parent().is_none());
        assert!(p.join("..").is_err());
    }

    #[test]
    fn source_rel_path_normalizes_and_stays_inside_the_source() {
        let ok = SourceRelPath::parse("templates/./a//../ghostty.j2").unwrap();
        assert_eq!(ok.as_str(), "templates/ghostty.j2");
        for bad in [
            "../x",
            "/abs",
            "a\\b",
            "",
            ".",
            "a/CON.txt",
            "a/b.",
            "a:b",
            "com1",
        ] {
            assert!(SourceRelPath::parse(bad).is_err(), "{bad:?}");
        }
        assert!(SourceRelPath::parse("console.txt").is_ok());
        assert!(SourceRelPath::parse("com10").is_ok());
    }
}
