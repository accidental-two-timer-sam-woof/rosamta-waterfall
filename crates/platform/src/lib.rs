//! Unix and Windows adapters for the `rosamta-core` ports (SDS C9, §3.3).
//!
//! The executable builds the filesystem adapter with [`default_fs`], which
//! returns the platform type that implements all four filesystem ports.
//! Only the Linux and macOS adapter is implemented; the Windows one is a
//! stub that fails with `Unsupported`.

use std::path::Path;

pub mod git;
pub mod host;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use unix::UnixFs;
#[cfg(windows)]
pub use windows::WindowsFs;

pub use git::SystemGit;
pub use host::{HomeInvalid, HomeReason, HostError, collect_host_context};

/// The filesystem adapter of this platform.
#[cfg(unix)]
pub type DefaultFs = UnixFs;
/// The filesystem adapter of this platform.
#[cfg(windows)]
pub type DefaultFs = WindowsFs;

/// Opens and checks `home` (§6.1) and returns the filesystem adapter that
/// walks from it. `umask` comes from [`read_umask`].
pub fn default_fs(home: &Path, umask: u32) -> Result<DefaultFs, HomeInvalid> {
    DefaultFs::open(home, umask)
}

/// Reads the process umask by setting it and restoring it at once (§6.4).
///
/// Call it once at startup, before any other thread exists: another thread
/// creating a file in between would get the temporary umask of `0`.
#[cfg(unix)]
pub fn read_umask() -> u32 {
    use rustix::fs::Mode;
    let old = rustix::process::umask(Mode::empty());
    rustix::process::umask(old);
    old.bits() as u32
}

/// Windows has no umask.
#[cfg(windows)]
pub fn read_umask() -> u32 {
    0
}
