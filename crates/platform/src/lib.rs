//! Unix and Windows adapters for the `rosamta-core` ports (SDS C9, §3.3).
//!
//! The executable builds the filesystem adapter with [`default_fs`], which
//! returns the platform type that implements the filesystem ports.

#[cfg(unix)]
use std::path::Path;

pub mod git;
pub mod host;

#[cfg(unix)]
mod unix;

#[cfg(unix)]
pub use unix::UnixFs;

pub use host::{HomeInvalid, HomeReason};

/// The filesystem adapter of this platform.
#[cfg(unix)]
pub type DefaultFs = UnixFs;

/// Opens and checks `home` (§6.1) and returns the filesystem adapter that
/// walks from it.
#[cfg(unix)]
pub fn default_fs(home: &Path) -> Result<DefaultFs, HomeInvalid> {
    UnixFs::open(home)
}
