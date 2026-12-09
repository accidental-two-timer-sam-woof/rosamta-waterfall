//! Bound operations and their results (SDS §4.10, §6.3).

#[cfg(windows)]
use std::path::Path;

#[cfg(unix)]
use std::os::fd::BorrowedFd;

use super::observe::{Observation, Sha256, TreeListing, Version};
use super::temp::StagedTemp;
use crate::path::HomePath;

/// An operation for [`FsMutate::prepare`](super::FsMutate::prepare).
///
/// Every `expect` is the observation that the platform checks again before
/// and after the system call.
#[derive(Debug)]
pub enum FsOp<'a> {
    CreateFile {
        expect: &'a Observation,
        content: Source<'a>,
        mode: NewMode,
        temp: &'a StagedTemp,
    },
    ReplaceFile {
        expect: &'a Observation,
        content: Source<'a>,
        mode: NewMode,
        temp: &'a StagedTemp,
    },
    DeleteFile {
        expect: &'a Observation,
        temp: &'a StagedTemp,
    },
    SetMode {
        expect: &'a Observation,
        mode: u32,
    },
    CreateDir {
        expect: &'a Observation,
        private: bool,
    },
    /// The directory must be empty.
    RemoveDir {
        expect: &'a Observation,
    },
    /// Copies to a new `0600` file, never overwriting.
    Capture {
        expect: &'a Observation,
        into: &'a HomePath,
    },
    /// With `copy` false, tries a hard link first and copies when that
    /// fails; links can only be hard-linked.
    Backup {
        expect: &'a Observation,
        into: &'a HomePath,
        copy: bool,
    },
    /// Renames the backup of a link back over `expect`.
    RestoreLink {
        backup: &'a Observation,
        expect: &'a Observation,
    },
    /// A rename that never overwrites (§6.3, initialization).
    MoveDir {
        expect: &'a Observation,
        to: &'a Observation,
    },
    /// Only for the initialization staging directory and rosamta's own
    /// batch directories under `txn/` (§4.13); deletes only entries in
    /// `listing` whose identity still matches.
    RemoveTree {
        expect: &'a Observation,
        listing: &'a TreeListing,
    },
}

#[derive(Debug, Clone, Copy)]
pub enum Source<'a> {
    Bytes(&'a [u8]),
    /// Rollback reads the snapshot, checking its SHA-256 while reading.
    Snapshot {
        copy: &'a Observation,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewMode {
    /// The declared permissions (FR-MAN-015).
    Declared(u32),
    /// The permissions of the replaced file; Windows copies the DACL
    /// (FR-MAN-016).
    KeepExisting,
    /// `0666` minus the umask; Windows inherits the directory ACL.
    Default,
    /// Rollback: the permissions or DACL recorded with the snapshot.
    Restore(SecurityInfo),
}

/// The permission bits on Linux and macOS, or the DACL on Windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityInfo {
    mode: Option<u32>,
    dacl: Option<Vec<u8>>,
}

impl SecurityInfo {
    pub fn unix_mode(mode: u32) -> Self {
        Self {
            mode: Some(mode),
            dacl: None,
        }
    }

    pub fn windows_dacl(dacl: Vec<u8>) -> Self {
        Self {
            mode: None,
            dacl: Some(dacl),
        }
    }

    pub fn mode(&self) -> Option<u32> {
        self.mode
    }

    pub fn dacl(&self) -> Option<&[u8]> {
        self.dacl.as_deref()
    }
}

/// What [`Executed::confirm`](super::Executed::confirm) returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpOutcome {
    /// The target after the operation; `Missing` after a delete.
    pub result: Observation,
    /// For create and replace: what was actually written.
    pub written: Option<Version>,
    /// For capture and backup.
    pub captured: Option<CaptureInfo>,
    /// What `prepare_read` read.
    pub content: Option<Vec<u8>>,
    /// Entries that `RemoveTree` kept, as relative paths.
    pub kept: Vec<String>,
}

impl OpOutcome {
    /// An outcome with only the resulting observation.
    pub fn new(result: Observation) -> Self {
        Self {
            result,
            written: None,
            captured: None,
            content: None,
            kept: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureInfo {
    pub copy: Observation,
    pub sha256: Sha256,
    pub security: SecurityInfo,
    pub linked: bool,
}

/// The working directory for git: the held directory fd on Linux and
/// macOS, the real path on Windows (every level is held).
#[derive(Debug, Clone, Copy)]
pub enum WorkDir<'a> {
    #[cfg(unix)]
    Fd(BorrowedFd<'a>),
    #[cfg(windows)]
    Path(&'a Path),
}
