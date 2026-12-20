//! The directories rosamta uses (SDS §4.3, §5.1, §5.2, C2 `layout`).

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::diag::{
    Checked, Diagnostic, Diagnostics, Located, Origin, SourceLocation, Subject, codes,
};
use crate::host::HostContext;
use crate::path::{HomePath, PathError, RawPath};

/// The directory name under each XDG base directory.
const APP_DIR: &str = "rosamta";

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
        xdg_dir(host, "XDG_CONFIG_HOME", ".config", diags)
    }

    /// The state directory, from `XDG_STATE_HOME` or the default. Used
    /// before taking the lock (§6.7).
    pub fn state_dir(host: &HostContext, diags: &mut Diagnostics) -> Checked<HomePath> {
        xdg_dir(host, "XDG_STATE_HOME", ".local/state", diags)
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
        let source = match source {
            Some(located) => expand_source(host, located, diags),
            None => xdg_dir(host, "XDG_DATA_HOME", ".local/share", diags),
        };
        // Check every directory before giving up, so that one run reports
        // all the problems.
        let config = Self::config_dir(host, diags);
        let state = Self::state_dir(host, diags);
        check_layout(source?, config?, state?, diags)
    }

    /// The same checks as [`Layout::resolve`] with a given source
    /// directory; used by initialization (§4.16).
    pub fn with_source(
        host: &HostContext,
        source: HomePath,
        diags: &mut Diagnostics,
    ) -> Checked<Layout> {
        let config = Self::config_dir(host, diags);
        let state = Self::state_dir(host, diags);
        check_layout(source, config?, state?, diags)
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

/// The program's directory under the XDG base directory `var`, or under
/// `default` in home when `var` is unset or empty (§5.1).
fn xdg_dir(
    host: &HostContext,
    var: &str,
    default: &str,
    diags: &mut Diagnostics,
) -> Checked<HomePath> {
    let invalid = |diags: &mut Diagnostics, value: &str, reason: String| {
        diags.error(
            Diagnostic::new(
                codes::CONFIG_INVALID_VALUE,
                format!("{var} is {value:?}, which {reason}"),
            )
            .with_primary(SourceLocation::new(Origin::Environment(var.to_owned())))
            .with_hint(format!(
                "set {var} to an absolute path inside the home directory, or unset it"
            )),
        )
    };
    let value = match host.env(var) {
        Some(value) if !value.is_empty() => value,
        _ => return Ok(default_dir(default)),
    };
    let Some(text) = value.to_str() else {
        return Err(invalid(
            diags,
            &value.to_string_lossy(),
            PathError::NotUtf8.to_string(),
        ));
    };
    // The value itself may be home, so expand the program's directory
    // rather than the value.
    HomePath::from_absolute(Path::new(&format!("{text}/{APP_DIR}")), host)
        .map_err(|err| invalid(diags, text, err.to_string()))
}

/// `<default>/rosamta`, for a default that is a valid relative path.
fn default_dir(default: &str) -> HomePath {
    match HomePath::parse(default) {
        Ok(base) => base.join_known(APP_DIR),
        Err(_) => unreachable!("the default directories are valid paths"),
    }
}

/// Expands the local `source`. A source that is home itself is reported as
/// an overlap (§4.3).
fn expand_source(
    host: &HostContext,
    source: &Located<RawPath>,
    diags: &mut Diagnostics,
) -> Checked<HomePath> {
    source.value.expand(host).map_err(|err| {
        let (code, message) = match err {
            PathError::IsHome => (
                codes::LAYOUT_OVERLAP,
                "the source directory is the home directory".to_owned(),
            ),
            err => (
                codes::CONFIG_INVALID_VALUE,
                format!("source {:?}: {err}", source.value.as_str()),
            ),
        };
        diags.error(
            Diagnostic::new(code, message)
                .with_primary(source.at.clone())
                .with_hint("set source to a path inside the home directory"),
        )
    })
}

/// [`Layout::new`], with the overlap reported as a diagnostic.
fn check_layout(
    source: HomePath,
    config: HomePath,
    state: HomePath,
    diags: &mut Diagnostics,
) -> Checked<Layout> {
    Layout::new(source.clone(), config.clone(), state.clone()).map_err(|err| {
        let LayoutError::Overlap { a, b } = err;
        let path_of = |name: &str| match name {
            "source" => source.clone(),
            "config" => config.clone(),
            _ => state.clone(),
        };
        let (path_a, path_b) = (path_of(a), path_of(b));
        diags.error(
            Diagnostic::new(
                codes::LAYOUT_OVERLAP,
                format!("the {a} directory {path_a} and the {b} directory {path_b} overlap"),
            )
            .with_subject(Subject::Path(path_a))
            .with_subject(Subject::Path(path_b))
            .with_hint(
                "separate them with XDG_DATA_HOME, XDG_CONFIG_HOME, XDG_STATE_HOME, or `source`",
            ),
        )
    })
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

    use std::path::PathBuf;

    use crate::diag::Severity;
    use crate::host::Platform;

    fn host(platform: Platform, home: &str, env: &[(&str, &str)]) -> HostContext {
        HostContext::new(
            platform,
            "host".into(),
            PathBuf::from(home),
            env.iter().map(|(k, v)| ((*k).into(), (*v).into())),
        )
    }

    fn linux(env: &[(&str, &str)]) -> HostContext {
        host(Platform::Linux, "/home/u", env)
    }

    fn home_path(text: &str) -> HomePath {
        HomePath::parse(text).unwrap()
    }

    fn source_setting(text: &str) -> Located<RawPath> {
        Located::new(
            RawPath::parse(text).unwrap(),
            SourceLocation::at(Origin::Home(home_path(".config/rosamta/local.toml")), 2, 10),
        )
    }

    /// The single diagnostic that a failed call recorded.
    fn only(diags: &Diagnostics) -> &Diagnostic {
        assert_eq!(diags.len(), 1, "{:?}", diags.iter().collect::<Vec<_>>());
        let d = diags.iter().next().unwrap();
        assert_eq!(d.severity, Severity::Error);
        d
    }

    #[test]
    fn directories_default_to_the_xdg_defaults_under_home() {
        let h = linux(&[]);
        let mut diags = Diagnostics::new();
        assert_eq!(
            Layout::config_dir(&h, &mut diags).unwrap().as_str(),
            ".config/rosamta"
        );
        assert_eq!(
            Layout::state_dir(&h, &mut diags).unwrap().as_str(),
            ".local/state/rosamta"
        );
        let layout = Layout::resolve(&h, None, &mut diags).unwrap();
        assert_eq!(layout.source().as_str(), ".local/share/rosamta");
        assert_eq!(layout.config().as_str(), ".config/rosamta");
        assert_eq!(layout.state().as_str(), ".local/state/rosamta");
        assert!(diags.is_empty());
    }

    #[test]
    fn xdg_variables_move_the_directories() {
        let h = linux(&[
            ("XDG_CONFIG_HOME", "/home/u/cfg"),
            ("XDG_STATE_HOME", "/home/u/var/state/"),
            ("XDG_DATA_HOME", "/home/u/data/./x/.."),
        ]);
        let mut diags = Diagnostics::new();
        let layout = Layout::resolve(&h, None, &mut diags).unwrap();
        assert_eq!(layout.config().as_str(), "cfg/rosamta");
        assert_eq!(layout.state().as_str(), "var/state/rosamta");
        assert_eq!(layout.source().as_str(), "data/rosamta");
        assert_eq!(layout.local_settings().as_str(), "cfg/rosamta/local.toml");
        assert!(diags.is_empty());
    }

    #[test]
    fn an_xdg_variable_may_be_home_itself() {
        let h = linux(&[("XDG_CONFIG_HOME", "/home/u")]);
        let mut diags = Diagnostics::new();
        assert_eq!(
            Layout::config_dir(&h, &mut diags).unwrap().as_str(),
            "rosamta"
        );
    }

    #[test]
    fn an_empty_xdg_variable_counts_as_unset() {
        let h = linux(&[("XDG_STATE_HOME", "")]);
        let mut diags = Diagnostics::new();
        assert_eq!(
            Layout::state_dir(&h, &mut diags).unwrap().as_str(),
            ".local/state/rosamta"
        );
    }

    #[test]
    fn bad_xdg_values_are_reported_with_the_variable_and_value() {
        let cases = [
            ("XDG_CONFIG_HOME", "relative/dir"),
            ("XDG_CONFIG_HOME", "~/cfg"),
            ("XDG_CONFIG_HOME", "/etc"),
            ("XDG_CONFIG_HOME", "/home/u/.."),
            ("XDG_CONFIG_HOME", "/home/u2/cfg"),
            ("XDG_STATE_HOME", "/tmp/state"),
        ];
        for (var, value) in cases {
            let h = linux(&[(var, value)]);
            let mut diags = Diagnostics::new();
            let result = if var == "XDG_CONFIG_HOME" {
                Layout::config_dir(&h, &mut diags)
            } else {
                Layout::state_dir(&h, &mut diags)
            };
            assert!(result.is_err(), "{var}={value}");
            let d = only(&diags);
            assert_eq!(d.code, codes::CONFIG_INVALID_VALUE);
            assert_eq!(
                d.primary,
                Some(SourceLocation::new(Origin::Environment(var.to_owned())))
            );
            assert!(
                d.message.contains(var) && d.message.contains(value),
                "{}",
                d.message
            );
            assert!(d.hint.is_some());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_non_utf8_xdg_value_is_reported() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;

        let h = HostContext::new(
            Platform::Linux,
            "host".into(),
            PathBuf::from("/home/u"),
            [(
                OsString::from("XDG_STATE_HOME"),
                OsString::from_vec(b"/home/u/\xff".to_vec()),
            )],
        );
        let mut diags = Diagnostics::new();
        assert!(Layout::state_dir(&h, &mut diags).is_err());
        assert_eq!(only(&diags).code, codes::CONFIG_INVALID_VALUE);
    }

    #[test]
    fn windows_xdg_values_use_drive_paths_and_either_separator() {
        let h = host(
            Platform::Windows,
            "C:\\Users\\u",
            &[
                ("XDG_CONFIG_HOME", "C:\\Users\\u\\cfg"),
                ("XDG_STATE_HOME", "c:/users/U/state"),
            ],
        );
        let mut diags = Diagnostics::new();
        assert_eq!(
            Layout::config_dir(&h, &mut diags).unwrap().as_str(),
            "cfg/rosamta"
        );
        assert_eq!(
            Layout::state_dir(&h, &mut diags).unwrap().as_str(),
            "state/rosamta"
        );
        let h = host(
            Platform::Windows,
            "C:\\Users\\u",
            &[("XDG_CONFIG_HOME", "D:\\cfg")],
        );
        assert!(Layout::config_dir(&h, &mut diags).is_err());
    }

    #[test]
    fn the_local_source_replaces_the_default_and_xdg_data_home() {
        let h = linux(&[("XDG_DATA_HOME", "/home/u/data")]);
        let mut diags = Diagnostics::new();
        let source = source_setting("~/dotfiles");
        let layout = Layout::resolve(&h, Some(&source), &mut diags).unwrap();
        assert_eq!(layout.source().as_str(), "dotfiles");

        let source = source_setting("${SRC}/a/../dots");
        let h = linux(&[("SRC", "/home/u/src")]);
        let layout = Layout::resolve(&h, Some(&source), &mut diags).unwrap();
        assert_eq!(layout.source().as_str(), "src/dots");
        assert!(diags.is_empty());
    }

    #[test]
    fn a_bad_local_source_is_reported_at_its_line() {
        let cases = [
            ("${NOPE}/x", codes::CONFIG_INVALID_VALUE),
            ("/etc/dots", codes::CONFIG_INVALID_VALUE),
            ("dots", codes::CONFIG_INVALID_VALUE),
            ("~", codes::LAYOUT_OVERLAP),
            ("~/a/..", codes::LAYOUT_OVERLAP),
        ];
        for (text, code) in cases {
            let source = source_setting(text);
            let mut diags = Diagnostics::new();
            assert!(Layout::resolve(&linux(&[]), Some(&source), &mut diags).is_err());
            let d = only(&diags);
            assert_eq!(d.code, code, "{text}");
            assert_eq!(d.primary.as_ref(), Some(&source.at), "{text}");
        }
    }

    #[test]
    fn every_directory_error_is_reported_in_one_run() {
        let h = linux(&[("XDG_CONFIG_HOME", "/tmp/c"), ("XDG_STATE_HOME", "/tmp/s")]);
        let source = source_setting("/tmp/src");
        let mut diags = Diagnostics::new();
        assert!(Layout::resolve(&h, Some(&source), &mut diags).is_err());
        assert_eq!(diags.len(), 3);
        assert!(diags.iter().all(|d| d.code == codes::CONFIG_INVALID_VALUE));
    }

    #[test]
    fn overlapping_directories_report_layout_overlap() {
        // The same XDG value for config and state.
        let h = linux(&[
            ("XDG_CONFIG_HOME", "/home/u/x"),
            ("XDG_STATE_HOME", "/home/u/x"),
        ]);
        let mut diags = Diagnostics::new();
        assert!(Layout::resolve(&h, None, &mut diags).is_err());
        let d = only(&diags);
        assert_eq!(d.code, codes::LAYOUT_OVERLAP);
        assert_eq!(
            d.subjects,
            [
                Subject::Path(home_path("x/rosamta")),
                Subject::Path(home_path("x/rosamta"))
            ]
        );
        assert!(d.message.contains("config") && d.message.contains("state"));

        // A source inside the config directory.
        let source = source_setting("~/.config/rosamta/src");
        let mut diags = Diagnostics::new();
        assert!(Layout::resolve(&linux(&[]), Some(&source), &mut diags).is_err());
        assert_eq!(only(&diags).code, codes::LAYOUT_OVERLAP);

        // A source that contains the state directory.
        let source = source_setting("~/.local");
        let mut diags = Diagnostics::new();
        assert!(Layout::resolve(&linux(&[]), Some(&source), &mut diags).is_err());
        assert_eq!(only(&diags).code, codes::LAYOUT_OVERLAP);

        // Whole components only: a sibling with a longer name is fine.
        let source = source_setting("~/.config/rosamta2");
        let mut diags = Diagnostics::new();
        assert!(Layout::resolve(&linux(&[]), Some(&source), &mut diags).is_ok());
    }

    #[test]
    fn with_source_applies_the_same_checks() {
        let h = linux(&[]);
        let mut diags = Diagnostics::new();
        let layout = Layout::with_source(&h, home_path("dots"), &mut diags).unwrap();
        assert_eq!(layout.source().as_str(), "dots");
        assert_eq!(layout.config().as_str(), ".config/rosamta");

        let mut diags = Diagnostics::new();
        assert!(
            Layout::with_source(&h, home_path(".local/state/rosamta/src"), &mut diags).is_err()
        );
        assert_eq!(only(&diags).code, codes::LAYOUT_OVERLAP);

        let h = linux(&[("XDG_CONFIG_HOME", "relative")]);
        let mut diags = Diagnostics::new();
        assert!(Layout::with_source(&h, home_path("dots"), &mut diags).is_err());
        assert_eq!(only(&diags).code, codes::CONFIG_INVALID_VALUE);
    }
}
