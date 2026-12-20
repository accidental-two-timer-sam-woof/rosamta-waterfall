//! Host information and the home directory checks (SDS §3.3, §6.1).

use std::fmt;
use std::io;
use std::path::PathBuf;

use rosamta_core::host::{HomeError, HostContext, Platform};

/// The platform this binary was built for. Other Unix systems count as
/// Linux, the closest of the three.
pub const fn current_platform() -> Platform {
    if cfg!(windows) {
        Platform::Windows
    } else if cfg!(target_vendor = "apple") {
        Platform::Macos
    } else {
        Platform::Linux
    }
}

/// Collects the host snapshot used for the whole run (§3.3, §6.1, 04 §2):
/// the platform, the hostname (IF-011), home from `std::env::home_dir`
/// with its real path, and the environment.
///
/// Home is only looked up here; [`crate::default_fs`] opens and checks it.
pub fn collect_host_context() -> Result<HostContext, HostError> {
    let home = std::env::home_dir()
        .filter(|home| !home.as_os_str().is_empty())
        .ok_or_else(|| {
            HostError::Home(HomeInvalid {
                home: PathBuf::new(),
                reason: HomeReason::Unset,
            })
        })?;
    let hostname = hostname::get()
        .map_err(HostError::Hostname)?
        .to_string_lossy()
        .into_owned();
    let real = canonical_home(&home);
    let mut host = HostContext::new(current_platform(), hostname, home, std::env::vars_os());
    if let Some(real) = real.filter(|real| *real != host.home) {
        host = host.with_home_real(real);
    }
    Ok(host)
}

/// Resolves the real path of `home`. On Windows, strips the `\\?\` prefix
/// added by `std::fs::canonicalize` for drive-letter paths so `HostContext`
/// path normalization (§6.1 step 2–4) accepts it.
fn canonical_home(home: &std::path::Path) -> Option<PathBuf> {
    let real = std::fs::canonicalize(home).ok()?;
    #[cfg(windows)]
    {
        if let Some(rest) = real.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
            let mut chars = rest.chars();
            if matches!(
                (chars.next(), chars.next(), chars.next()),
                (Some(c), Some(':'), Some('\\')) if c.is_ascii_alphabetic()
            ) {
                return Some(PathBuf::from(rest));
            }
        }
    }
    Some(real)
}

/// Why the host snapshot cannot be collected.
#[derive(Debug)]
pub enum HostError {
    /// Reported as `host.home-invalid`.
    Home(HomeInvalid),
    Hostname(io::Error),
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Home(home) => home.fmt(f),
            Self::Hostname(e) => write!(f, "cannot read the hostname: {e}"),
        }
    }
}

impl std::error::Error for HostError {}

/// Why the home directory cannot be used. The executable reports it as
/// `host.home-invalid` with the value of home and the reason (§6.1).
#[derive(Debug)]
pub struct HomeInvalid {
    pub home: PathBuf,
    pub reason: HomeReason,
}

#[derive(Debug)]
pub enum HomeReason {
    /// `HOME` (`USERPROFILE` on Windows) is unset or empty and the user
    /// database has no home either.
    Unset,
    NotFound,
    NotDirectory,
    /// Relative, the root, owned by another user, or world-writable.
    Rejected(HomeError),
    Io(io::Error),
}

impl fmt::Display for HomeInvalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "home directory {:?}: ", self.home)?;
        match &self.reason {
            HomeReason::Unset => f.write_str("not set"),
            HomeReason::NotFound => f.write_str("does not exist"),
            HomeReason::NotDirectory => f.write_str("is not a directory"),
            HomeReason::Rejected(HomeError::RootHome) => {
                f.write_str("is relative or the filesystem root")
            }
            HomeReason::Rejected(HomeError::OwnerMismatch) => {
                f.write_str("is not owned by the current user")
            }
            HomeReason::Rejected(HomeError::WorldWritable) => {
                f.write_str("can be written by other users")
            }
            HomeReason::Io(e) => write!(f, "cannot be opened ({e})"),
        }
    }
}

impl std::error::Error for HomeInvalid {}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn host_context_reflects_this_process() {
        let host = collect_host_context().unwrap();
        assert_eq!(host.platform, current_platform());
        assert!(!host.hostname.is_empty());
        assert!(host.home.is_absolute());
        assert_eq!(host.env("PATH"), std::env::var_os("PATH").as_deref());
        if let Some(real) = host.home_real() {
            assert_eq!(Some(real), canonical_home(&host.home).as_deref());
        }
    }

    #[test]
    fn home_errors_name_the_reason() {
        let err = HomeInvalid {
            home: PathBuf::from("/tmp"),
            reason: HomeReason::Rejected(HomeError::WorldWritable),
        };
        assert_eq!(
            err.to_string(),
            "home directory \"/tmp\": can be written by other users"
        );
    }
}
