//! Directory layout (SDS C2 `layout`).

use crate::path::HomePath;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutError {
    /// Two directories are equal or one contains the other.
    Overlap { a: &'static str, b: &'static str },
}

/// The source, config, and state directories.
///
/// The fields are private, so a layout whose directories overlap cannot be
/// built with a struct literal outside this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    source: HomePath,
    config: HomePath,
    state: HomePath,
}

impl Layout {
    /// Fails when any two directories are equal or one contains the other.
    pub fn new(source: HomePath, config: HomePath, state: HomePath) -> Result<Self, LayoutError> {
        let pairs = [
            ("source", &source, "config", &config),
            ("source", &source, "state", &state),
            ("config", &config, "state", &state),
        ];
        for (a, path_a, b, path_b) in pairs {
            if overlaps(path_a, path_b) {
                return Err(LayoutError::Overlap { a, b });
            }
        }
        Ok(Self {
            source,
            config,
            state,
        })
    }

    pub fn source(&self) -> &HomePath {
        &self.source
    }

    pub fn config(&self) -> &HomePath {
        &self.config
    }

    pub fn state(&self) -> &HomePath {
        &self.state
    }
}

/// Compares whole components, so `.config/app` and `.config/app2` do not
/// overlap.
fn overlaps(a: &HomePath, b: &HomePath) -> bool {
    a.components().zip(b.components()).all(|(x, y)| x == y)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn layout_rejects_equal_or_nested_directories() {
        let s = HomePath::parse(".local/share/rosamta").unwrap();
        let c = HomePath::parse(".config/rosamta").unwrap();
        let st = HomePath::parse(".local/state/rosamta").unwrap();
        assert!(Layout::new(s.clone(), c.clone(), st.clone()).is_ok());

        assert_eq!(
            Layout::new(st.clone(), c.clone(), st.clone()),
            Err(LayoutError::Overlap {
                a: "source",
                b: "state"
            })
        );
        let nested = HomePath::parse(".config/rosamta/source").unwrap();
        assert_eq!(
            Layout::new(nested, c, st),
            Err(LayoutError::Overlap {
                a: "source",
                b: "config"
            })
        );
    }
}
