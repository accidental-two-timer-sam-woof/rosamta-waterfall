//! Host information and the home directory checks (SDS §3.3, §6.1).

use std::fmt;
use std::io;
use std::path::PathBuf;

use rosamta_core::host::HomeError;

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
