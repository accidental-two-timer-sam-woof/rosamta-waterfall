//! Checks on the host's home directory (SDS C2 `host`).

use std::path::Path;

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
