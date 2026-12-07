//! The write lock and the capability tokens derived from it.

use std::marker::PhantomData;
use std::num::NonZeroU64;

use super::{FsError, FsErrorKind, FsLockAcquire, FsMutate, FsObserve};
use crate::path::HomePath;

/// Held while an exclusive lock is in place; dropping it releases the lock.
pub trait LockGuard {}

/// Held while a shared lock is in place; dropping it releases the lock.
pub trait SharedGuard {}

/// Result of [`FsLockProbe::probe`](super::FsLockProbe::probe).
pub enum LockProbe {
    /// The lock file has never been created.
    Absent,
    /// No writer holds the lock. The shared guard keeps it that way while
    /// the caller scans.
    Free(Box<dyn SharedGuard>),
    HeldByWriter,
}

/// Proof that [`WriteLock::bind`] checked the adapter's identity.
///
/// The field is private, so code outside `ports` cannot create one.
pub struct BindProof<'a> {
    _bound: PhantomData<&'a ()>,
}

/// Exclusive write capability.
///
/// Not `Clone`, `Send`, or `Sync`. The fields are private, so
/// [`WriteLock::acquire`] is the only constructor.
pub struct WriteLock {
    instance_id: NonZeroU64,
    _guard: Box<dyn LockGuard>,
    _local: PhantomData<*const ()>,
}

impl WriteLock {
    pub fn acquire(fs: &dyn FsLockAcquire, state_dir: &HomePath) -> Result<Self, FsError> {
        let guard = fs.lock_exclusive(state_dir)?;
        Ok(Self {
            instance_id: fs.instance().id(),
            _guard: guard,
            _local: PhantomData,
        })
    }

    /// Binds the lock to `fs`, failing with [`FsErrorKind::ForeignLock`]
    /// when `fs` is not the adapter instance that took the lock.
    pub fn bind<'a>(&'a self, fs: &'a dyn FsMutate) -> Result<BoundFs<'a>, FsError> {
        if fs.instance().id() != self.instance_id {
            return Err(FsError {
                kind: FsErrorKind::ForeignLock,
                path: String::new(),
            });
        }
        Ok(BoundFs {
            fs,
            proof: BindProof {
                _bound: PhantomData,
            },
        })
    }
}

/// An adapter bound to a [`WriteLock`]. Passed as `&BoundFs<'_>` to the
/// write helpers, it forwards its proof to every [`FsMutate`] call.
pub struct BoundFs<'a> {
    fs: &'a dyn FsMutate,
    proof: BindProof<'a>,
}

impl BoundFs<'_> {
    pub fn observe(&self) -> &dyn FsObserve {
        self.fs
    }

    pub fn ensure_private_dir(&self, at: &HomePath) -> Result<(), FsError> {
        self.fs.ensure_private_dir(&self.proof, at)
    }

    pub fn write_atomic(&self, at: &HomePath, data: &[u8]) -> Result<(), FsError> {
        self.fs.write_atomic(&self.proof, at, data)
    }

    pub fn raw_temp_name(&self, at: &HomePath) -> HomePath {
        self.fs.raw_temp_name(&self.proof, at)
    }
}
