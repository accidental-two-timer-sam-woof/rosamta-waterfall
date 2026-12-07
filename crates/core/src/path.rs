//! Home-relative paths (SDS C2 `path`).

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
}
