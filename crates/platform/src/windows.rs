//! STUB: the Windows filesystem adapter is not implemented yet (SDS §3.3).
//!
//! It exists so that the crate compiles on Windows. Opening home fails, and
//! every port method fails with `FsErrorKind::Unsupported`. The real adapter
//! (`CreateFileW`, `SetFileInformationByHandle`, `MoveFileExW`, `LockFileEx`,
//! ...) is a separate task.

use std::io;
use std::path::Path;

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    BindProof, Content, DirEntry, FileId, FileInspection, FsError, FsErrorKind, FsIdentity,
    FsLockAcquire, FsLockProbe, FsMutate, FsObserve, FsOp, HeldDir, InstanceToken, LocationKey,
    LockGuard, LockProbe, Observation, PersistentId, Prepared, TreeListing,
};

use crate::host::{HomeInvalid, HomeReason};

/// STUB: the Windows filesystem adapter. Every method fails with
/// `Unsupported`.
#[derive(Debug)]
pub struct WindowsFs {
    token: InstanceToken,
}

impl WindowsFs {
    /// STUB: always fails, since no operation is implemented.
    pub fn open(home: &Path, _umask: u32) -> Result<Self, HomeInvalid> {
        Err(HomeInvalid {
            home: home.to_path_buf(),
            reason: HomeReason::Io(io::Error::new(
                io::ErrorKind::Unsupported,
                "the Windows filesystem adapter is not implemented yet",
            )),
        })
    }
}

fn unsupported(at: &HomePath) -> FsError {
    FsError::new(FsErrorKind::Unsupported, at.clone())
}

fn home_anchor() -> HomePath {
    HomePath::parse("_").unwrap_or_else(|_| unreachable!("a valid component"))
}

impl FsIdentity for WindowsFs {
    fn instance(&self) -> &InstanceToken {
        &self.token
    }
}

impl FsObserve for WindowsFs {
    fn inspect(&self, at: &HomePath, _content: Content) -> Result<FileInspection, FsError> {
        Err(unsupported(at))
    }

    fn list_dir(&self, at: &HomePath) -> Result<Vec<DirEntry>, FsError> {
        Err(unsupported(at))
    }

    fn location_key(&self, at: &HomePath) -> Result<LocationKey, FsError> {
        Err(unsupported(at))
    }

    fn case_sensitive(&self, dir: &HomePath) -> Result<bool, FsError> {
        Err(unsupported(dir))
    }

    fn home_id(&self) -> Result<FileId, FsError> {
        Err(unsupported(&home_anchor()))
    }

    fn list_tree(&self, at: &HomePath) -> Result<TreeListing, FsError> {
        Err(unsupported(at))
    }

    fn prepare_read<'a>(
        &'a self,
        at: &HomePath,
        _max_bytes: u64,
    ) -> Result<Box<dyn Prepared<'a> + 'a>, FsError> {
        Err(unsupported(at))
    }
}

impl FsLockProbe for WindowsFs {
    fn probe(&self, state_dir: &HomePath) -> Result<LockProbe, FsError> {
        Err(unsupported(state_dir))
    }
}

impl FsLockAcquire for WindowsFs {
    fn lock_exclusive(&self, state_dir: &HomePath) -> Result<Box<dyn LockGuard>, FsError> {
        Err(unsupported(state_dir))
    }
}

impl FsMutate for WindowsFs {
    fn ensure_private_dir(&self, _proof: &BindProof<'_>, at: &HomePath) -> Result<(), FsError> {
        Err(unsupported(at))
    }

    fn hold_dir<'a>(
        &'a self,
        _proof: &BindProof<'_>,
        expect: &Observation,
    ) -> Result<Box<dyn HeldDir + 'a>, FsError> {
        Err(unsupported(&expect.at))
    }

    fn append_line(
        &self,
        _proof: &BindProof<'_>,
        file: &HomePath,
        _line: &str,
    ) -> Result<(), FsError> {
        Err(unsupported(file))
    }

    fn prepare<'a>(
        &'a self,
        _proof: &'a BindProof<'_>,
        _op: FsOp<'a>,
    ) -> Result<Box<dyn Prepared<'a> + 'a>, FsError> {
        Err(unsupported(&home_anchor()))
    }

    fn raw_temp_name(&self, _proof: &BindProof<'_>, at: &HomePath) -> HomePath {
        at.clone()
    }

    fn remove_temp(
        &self,
        _proof: &BindProof<'_>,
        parent: Option<&HomePath>,
        _dir_id: &PersistentId,
        _name: &str,
    ) -> Result<(), FsError> {
        Err(unsupported(parent.unwrap_or(&home_anchor())))
    }
}
