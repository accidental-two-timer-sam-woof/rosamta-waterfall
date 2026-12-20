//! Host information and checks on the home directory (SDS §4.1, §6.1, C2).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Platform {
    Linux,
    Macos,
    Windows,
}

impl Platform {
    /// `"linux"`, `"macos"`, or `"windows"`, as in `host.os` and the
    /// `target.<platform>` keys.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Windows => "windows",
        }
    }
}

/// A snapshot of the host, collected once by the executable at startup and
/// used for the whole run (04 §2).
#[derive(Debug, Clone)]
pub struct HostContext {
    pub platform: Platform,
    /// IF-011
    pub hostname: String,
    /// The home directory as given, before any normalization (§6.1).
    pub home: PathBuf,
    /// The real path of the home directory, recorded when the executable
    /// opens it (§6.1). `None` when it is not known or equals `home`.
    home_real: Option<PathBuf>,
    env: Vec<(OsString, OsString)>,
}

impl HostContext {
    pub fn new(
        platform: Platform,
        hostname: String,
        home: PathBuf,
        env: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> Self {
        Self {
            platform,
            hostname,
            home,
            home_real: None,
            env: env.into_iter().collect(),
        }
    }

    /// Records the real path of home (`realpath`, or
    /// `GetFinalPathNameByHandleW` on Windows). Path expansion accepts
    /// both spellings of home (§6.1 step 4).
    pub fn with_home_real(mut self, real: PathBuf) -> Self {
        self.home_real = Some(real);
        self
    }

    /// The real path of home, when it was recorded.
    pub fn home_real(&self) -> Option<&Path> {
        self.home_real.as_deref()
    }

    /// Looks up an environment variable. On Windows names are compared
    /// without regard to ASCII case, as the operating system does. When a
    /// name appears twice, the last value wins.
    pub fn env(&self, name: &str) -> Option<&OsStr> {
        let windows = self.platform == Platform::Windows;
        self.env
            .iter()
            .rev()
            .find(|(key, _)| {
                if windows {
                    key.to_str().is_some_and(|k| k.eq_ignore_ascii_case(name))
                } else {
                    key == name
                }
            })
            .map(|(_, value)| value.as_os_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeError {
    /// The home directory is relative or a filesystem root.
    RootHome,
    /// The home directory is not owned by the effective user.
    OwnerMismatch,
    /// Anyone can write to the home directory, as with `HOME=/tmp`.
    WorldWritable,
}

/// Checks Unix home directory metadata: the directory must be owned by the
/// effective user (`st_uid == geteuid()`) and must not be world-writable
/// (`mode & 0o002 == 0`).
///
/// A temporary home that CI creates for the current user passes.
pub fn validate_unix_home_metadata(
    home: &Path,
    st_uid: u32,
    geteuid: u32,
    mode: u32,
) -> Result<(), HomeError> {
    if !home.is_absolute() || home.parent().is_none() {
        return Err(HomeError::RootHome);
    }
    if st_uid != geteuid {
        return Err(HomeError::OwnerMismatch);
    }
    if mode & 0o002 != 0 {
        return Err(HomeError::WorldWritable);
    }
    Ok(())
}

#[cfg(test)]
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
    fn env_lookup_ignores_case_only_on_windows() {
        let env = || {
            [
                (OsString::from("Path"), OsString::from("a")),
                (OsString::from("HOME"), OsString::from("b")),
            ]
        };
        let unix = HostContext::new(Platform::Linux, "h".into(), abs("/home/u"), env());
        assert_eq!(unix.env("PATH"), None);
        assert_eq!(unix.env("HOME"), Some(OsStr::new("b")));
        let windows = HostContext::new(Platform::Windows, "h".into(), abs("/home/u"), env());
        assert_eq!(windows.env("PATH"), Some(OsStr::new("a")));
    }

    #[test]
    fn host_context_rejects_root_world_writable_and_other_uid_home() {
        assert_eq!(
            validate_unix_home_metadata(&abs("/"), 0, 0, 0o755),
            Err(HomeError::RootHome)
        );
        assert_eq!(
            validate_unix_home_metadata(&abs("/tmp"), 1000, 1000, 0o1777),
            Err(HomeError::WorldWritable)
        );
        assert_eq!(
            validate_unix_home_metadata(&abs("/home/other"), 1001, 1000, 0o700),
            Err(HomeError::OwnerMismatch)
        );
        // A temporary home that CI created for the current user (euid 1000, mode 0700).
        assert_eq!(
            validate_unix_home_metadata(&abs("/tmp/ci-home-123"), 1000, 1000, 0o700),
            Ok(())
        );
    }
}
