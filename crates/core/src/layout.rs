//! The directories rosamta uses (SDS §4.3, §5.1, §5.2, C2 `layout`).

use std::time::{SystemTime, UNIX_EPOCH};

use crate::diag::{Checked, Diagnostics, Located};
use crate::host::HostContext;
use crate::path::{HomePath, RawPath};

/// A batch ID (§5.1): the UTC start time as `YYYYMMDDTHHMMSSZ`, with `-2`,
/// `-3`, and so on when the name is taken. `RecoveryManager` picks it
/// (§4.13).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BatchId(String);

impl BatchId {
    /// The ID for a batch started at `started_at`. `attempt` 1 has no
    /// suffix; attempt `n > 1` ends in `-n`.
    pub fn from_start(started_at: SystemTime, attempt: u32) -> Self {
        let secs = started_at
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let days = (secs / 86_400) as i64;
        let rem = secs % 86_400;
        let (y, m, d) = civil_from_days(days);
        let mut id = format!(
            "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
            rem / 3600,
            rem % 3600 / 60,
            rem % 60
        );
        if attempt > 1 {
            id.push_str(&format!("-{attempt}"));
        }
        Self(id)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Days since 1970-01-01 to a proleptic Gregorian date (Howard Hinnant's
/// algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// A reserved location (§5.2). Temporary file names are reserved by their
/// `.rosamta-tmp.` pattern instead of by location.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reserved {
    SourceDir(HomePath),
    ConfigDir(HomePath),
    StateDir(HomePath),
}

impl Reserved {
    pub fn path(&self) -> &HomePath {
        match self {
            Self::SourceDir(p) | Self::ConfigDir(p) | Self::StateDir(p) => p,
        }
    }
}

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

    /// The configuration directory, from `XDG_CONFIG_HOME` or the default
    /// (§5.1).
    pub fn config_dir(host: &HostContext, diags: &mut Diagnostics) -> Checked<HomePath> {
        let _ = (host, diags);
        todo!("§5.1 configuration directory")
    }

    /// The state directory, from `XDG_STATE_HOME` or the default. Used
    /// before taking the lock (§6.7).
    pub fn state_dir(host: &HostContext, diags: &mut Diagnostics) -> Checked<HomePath> {
        let _ = (host, diags);
        todo!("§5.1 state directory")
    }

    /// All three directories, with the source directory from the local
    /// `source` or the default. Reports `layout.overlap` when any of them is
    /// home or the component sequences contain each other. This is
    /// `Layout::new` in SDS §4.3; [`Layout::new`] keeps the pure check.
    pub fn resolve(
        host: &HostContext,
        source: Option<&Located<RawPath>>,
        diags: &mut Diagnostics,
    ) -> Checked<Layout> {
        let _ = (host, source, diags);
        todo!("§4.3 layout from the local settings")
    }

    /// The same checks as [`Layout::resolve`] with a given source
    /// directory; used by initialization (§4.16).
    pub fn with_source(
        host: &HostContext,
        source: HomePath,
        diags: &mut Diagnostics,
    ) -> Checked<Layout> {
        let _ = (host, source, diags);
        todo!("§4.16 layout with an explicit source")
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

    /// `<config>/local.toml`
    pub fn local_settings(&self) -> HomePath {
        self.config.join_known("local.toml")
    }

    /// `<source>/manifest.toml`
    pub fn manifest(&self) -> HomePath {
        self.source.join_known("manifest.toml")
    }

    /// `<source>/profile.toml`
    pub fn profile(&self) -> HomePath {
        self.source.join_known("profile.toml")
    }

    /// `<source>/modules`
    pub fn modules(&self) -> HomePath {
        self.source.join_known("modules")
    }

    /// `<state>/state.json`
    pub fn state_file(&self) -> HomePath {
        self.state.join_known("state.json")
    }

    /// `<state>/lock`
    pub fn lock_file(&self) -> HomePath {
        self.state.join_known("lock")
    }

    /// `<state>/txn`
    pub fn txn_root(state_dir: &HomePath) -> HomePath {
        state_dir.join_known("txn")
    }

    /// `<state>/txn/<batch>`
    pub fn txn_dir(&self, batch: &BatchId) -> HomePath {
        Self::txn_root(&self.state).join_known(batch.as_str())
    }

    /// `<state>/backups/<batch>`
    pub fn backup_dir(&self, batch: &BatchId) -> HomePath {
        self.state.join_known("backups").join_known(batch.as_str())
    }

    /// The reserved directories of §5.2.
    pub fn reserved(&self) -> Vec<Reserved> {
        vec![
            Reserved::SourceDir(self.source.clone()),
            Reserved::ConfigDir(self.config.clone()),
            Reserved::StateDir(self.state.clone()),
        ]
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
    fn batch_ids_use_utc_start_time_and_suffixes() {
        let t = UNIX_EPOCH + std::time::Duration::from_secs(1_794_276_184);
        assert_eq!(BatchId::from_start(t, 1).as_str(), "20261110T020304Z");
        assert_eq!(BatchId::from_start(t, 2).as_str(), "20261110T020304Z-2");
        assert_eq!(
            BatchId::from_start(UNIX_EPOCH, 1).as_str(),
            "19700101T000000Z"
        );
    }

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
