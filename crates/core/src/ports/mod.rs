//! Layer 0 filesystem ports (SDS C9).
//!
//! The filesystem is split into four capabilities so that each service only
//! receives what it needs:
//!
//! - [`FsObserve`]: read-only observation, with no way to write or lock.
//! - [`FsLockProbe`]: a non-creating probe of the write lock.
//! - [`FsLockAcquire`]: exclusive lock acquisition, called only by
//!   [`WriteLock::acquire`].
//! - [`FsMutate`]: every method requires a [`BindProof`], which only
//!   [`WriteLock::bind`] can create. Holding `&dyn FsMutate` alone cannot
//!   change anything.

mod lock;
mod repo_url;

use std::fmt;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::path::HomePath;

pub use lock::{BindProof, BoundFs, LockGuard, LockProbe, SharedGuard, WriteLock};
pub use repo_url::{RepoUrl, RepoUrlError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsErrorKind {
    NotFound,
    Locked,
    ForeignLock,
    TooLarge { actual: u64, limit: u64 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsError {
    pub kind: FsErrorKind,
    pub path: String,
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.kind {
            FsErrorKind::NotFound => write!(f, "{}: not found", self.path),
            FsErrorKind::Locked => write!(f, "{}: locked by another writer", self.path),
            FsErrorKind::ForeignLock => {
                f.write_str("write lock belongs to another filesystem instance")
            }
            FsErrorKind::TooLarge { actual, limit } => {
                write!(
                    f,
                    "{}: {actual} bytes exceeds the {limit} byte limit",
                    self.path
                )
            }
        }
    }
}

impl std::error::Error for FsError {}

static NEXT_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

/// Identity of one filesystem adapter instance.
///
/// Ids come from a process-wide monotonic counter and the token is not
/// `Clone`, so a new adapter at a reused address (ABA) never matches an old
/// lock, and moving an adapter after locking keeps its identity.
#[derive(Debug)]
pub struct InstanceToken {
    id: NonZeroU64,
}

impl InstanceToken {
    pub fn new() -> Self {
        let raw = NEXT_INSTANCE_ID.fetch_add(1, Ordering::Relaxed);
        match NonZeroU64::new(raw) {
            Some(id) => Self { id },
            // Only reachable after 2^64 adapters in one process.
            None => panic!("filesystem instance counter exhausted"),
        }
    }

    pub(crate) fn id(&self) -> NonZeroU64 {
        self.id
    }
}

impl Default for InstanceToken {
    fn default() -> Self {
        Self::new()
    }
}

/// Exposes the adapter's [`InstanceToken`]. Decorators forward the inner
/// adapter's token.
pub trait FsIdentity {
    fn instance(&self) -> &InstanceToken;
}

/// Read-only filesystem observation, with no writing or locking methods.
pub trait FsObserve {
    /// Reads a whole file, failing with [`FsErrorKind::TooLarge`] when it is
    /// larger than `max_bytes`.
    fn read_file(&self, at: &HomePath, max_bytes: u64) -> Result<Vec<u8>, FsError>;
    fn dir_exists(&self, at: &HomePath) -> bool;
}

/// Read-only lock probe. It never creates the state directory or the lock
/// file.
pub trait FsLockProbe {
    fn probe(&self, state_dir: &HomePath) -> Result<LockProbe, FsError>;
}

/// Exclusive lock acquisition, called only by [`WriteLock::acquire`].
pub trait FsLockAcquire: FsIdentity {
    /// Creates `state_dir` with private permissions if needed and takes the
    /// exclusive lock.
    fn lock_exclusive(&self, state_dir: &HomePath) -> Result<Box<dyn LockGuard>, FsError>;
}

/// Mutating filesystem port. Every method requires a [`BindProof`].
pub trait FsMutate: FsObserve + FsIdentity {
    fn ensure_private_dir(&self, proof: &BindProof<'_>, at: &HomePath) -> Result<(), FsError>;
    fn write_atomic(
        &self,
        proof: &BindProof<'_>,
        at: &HomePath,
        data: &[u8],
    ) -> Result<(), FsError>;
    /// Names a temporary file next to `at`. Only `TempJournal` may call it.
    fn raw_temp_name(&self, proof: &BindProof<'_>, at: &HomePath) -> HomePath;
}
