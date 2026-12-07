//! Filesystem errors (SDS §4.10).

use std::fmt;

use super::observe::EntryKind;
use crate::path::HomePath;

/// An error from a filesystem port. It is not a diagnostic: each caller
/// turns it into its own code, such as `config.read-failed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsError {
    pub kind: FsErrorKind,
    pub at: HomePath,
    /// The operating system's error code and message.
    pub os: Option<OsErrorInfo>,
    /// Whether the operation took effect.
    pub applied: Applied,
}

impl FsError {
    /// An error with no OS details that did not take effect.
    pub fn new(kind: FsErrorKind, at: HomePath) -> Self {
        Self {
            kind,
            at,
            os: None,
            applied: Applied::No,
        }
    }

    pub fn with_os(mut self, os: OsErrorInfo) -> Self {
        self.os = Some(os);
        self
    }

    pub fn with_applied(mut self, applied: Applied) -> Self {
        self.applied = applied;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsErrorInfo {
    pub code: i32,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applied {
    No,
    /// Undone through the held handles.
    Undone,
    Yes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsErrorKind {
    /// A directory on the path is a link (§6.1).
    LinkInPath {
        component: HomePath,
        points_to: Option<String>,
    },
    NotRegular(EntryKind),
    /// The operating system reported that the path does not exist. Only
    /// this kind counts as missing (03 C4).
    NotFound,
    /// The observation no longer holds (§6.3).
    Stale(StaleWhat),
    /// A create or rename that never overwrites found an entry (A15, A22).
    AlreadyExists,
    /// Another process holds the lock (§6.7).
    Locked,
    /// The lock belongs to another adapter instance (`WriteLock::bind`).
    ForeignLock,
    PermissionDenied,
    NoSpace,
    /// A hard link cannot cross file systems.
    CrossDevice,
    Unsupported,
    /// The file is larger than the caller's limit.
    TooLarge {
        limit: u64,
        size: u64,
    },
    /// The name given to `remove_temp` is not a temporary file name.
    NotTempName,
    Io,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaleWhat {
    /// A parent directory has another identity or is gone.
    Parent {
        depth: usize,
    },
    Kind,
    Identity,
    Version,
    /// A target that should not exist does.
    Occupied,
    /// After the operation the path no longer leads to the held directory
    /// (ASM-06).
    PathMoved,
    /// After the operation the target is not the expected result.
    UnexpectedResult,
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.at)?;
        match &self.kind {
            FsErrorKind::LinkInPath { component, .. } => {
                write!(f, "{component} on the path is a link")?;
            }
            FsErrorKind::NotRegular(kind) => write!(f, "not a regular file ({kind:?})")?,
            FsErrorKind::NotFound => f.write_str("not found")?,
            FsErrorKind::Stale(what) => write!(f, "changed since it was observed ({what:?})")?,
            FsErrorKind::AlreadyExists => f.write_str("already exists")?,
            FsErrorKind::Locked => f.write_str("locked by another writer")?,
            FsErrorKind::ForeignLock => {
                f.write_str("write lock belongs to another filesystem instance")?;
            }
            FsErrorKind::PermissionDenied => f.write_str("permission denied")?,
            FsErrorKind::NoSpace => f.write_str("no space left")?,
            FsErrorKind::CrossDevice => f.write_str("on another file system")?,
            FsErrorKind::Unsupported => f.write_str("not supported")?,
            FsErrorKind::TooLarge { limit, size } => {
                write!(f, "{size} bytes exceeds the {limit} byte limit")?;
            }
            FsErrorKind::NotTempName => f.write_str("not a temporary file name")?,
            FsErrorKind::Io => f.write_str("I/O error")?,
        }
        if let Some(os) = &self.os {
            write!(f, " ({})", os.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for FsError {}
