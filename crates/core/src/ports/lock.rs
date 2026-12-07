//! The write lock and the capability tokens derived from it (SDS §4.10, §6.7).

use std::marker::PhantomData;
use std::num::NonZeroU64;

use super::{
    FsError, FsErrorKind, FsLockAcquire, FsMutate, FsObserve, FsOp, HeldDir, Observation,
    PersistentId, Prepared,
};
use crate::diag::{Checked, Diagnostic, Diagnostics, Subject, codes};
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
    /// Another process holds the exclusive lock.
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
/// [`WriteLock::acquire`] is the only constructor. It is held until the
/// process ends.
pub struct WriteLock {
    instance_id: NonZeroU64,
    state_dir: HomePath,
    _guard: Box<dyn LockGuard>,
    _local: PhantomData<*const ()>,
}

impl WriteLock {
    /// Calls `fs.lock_exclusive` and records `fs`'s [`InstanceToken`](super::InstanceToken).
    ///
    /// Reports `lock.busy` when another writer holds the lock and
    /// `lock.failed` for any other error.
    pub fn acquire(
        fs: &dyn FsLockAcquire,
        state_dir: &HomePath,
        diags: &mut Diagnostics,
    ) -> Checked<Self> {
        match fs.lock_exclusive(state_dir) {
            Ok(guard) => Ok(Self {
                instance_id: fs.instance().id(),
                state_dir: state_dir.clone(),
                _guard: guard,
                _local: PhantomData,
            }),
            Err(error) => {
                let lock_file = state_dir.join("lock").unwrap_or_else(|_| state_dir.clone());
                let diag = match error.kind {
                    FsErrorKind::Locked => Diagnostic::new(
                        codes::LOCK_BUSY,
                        format!("another rosamta process holds {lock_file}; retried for 500 ms"),
                    )
                    .with_hint("wait for the other rosamta process to finish, then retry"),
                    _ => Diagnostic::new(codes::LOCK_FAILED, format!("cannot lock: {error}")),
                };
                Err(diags.error(diag.with_subject(Subject::Path(lock_file))))
            }
        }
    }

    /// Binds the lock to `fs`, failing with [`FsErrorKind::ForeignLock`]
    /// when `fs` is not the adapter instance that took the lock.
    pub fn bind<'a>(&'a self, fs: &'a dyn FsMutate) -> Result<BoundFs<'a>, FsError> {
        if fs.instance().id() != self.instance_id {
            return Err(FsError::new(
                FsErrorKind::ForeignLock,
                self.state_dir.clone(),
            ));
        }
        Ok(BoundFs {
            fs,
            proof: BindProof {
                _bound: PhantomData,
            },
        })
    }

    /// The state directory that holds the lock file.
    pub fn state_dir(&self) -> &HomePath {
        &self.state_dir
    }
}

/// An adapter bound to a [`WriteLock`]. Passed as `&BoundFs<'_>` to the
/// write helpers, it forwards its proof to every [`FsMutate`] call.
pub struct BoundFs<'a> {
    fs: &'a dyn FsMutate,
    proof: BindProof<'a>,
}

impl<'a> BoundFs<'a> {
    pub fn observe(&self) -> &'a dyn FsObserve {
        self.fs
    }

    pub fn ensure_private_dir(&self, at: &HomePath) -> Result<(), FsError> {
        self.fs.ensure_private_dir(&self.proof, at)
    }

    pub fn hold_dir(&self, expect: &Observation) -> Result<Box<dyn HeldDir + 'a>, FsError> {
        self.fs.hold_dir(&self.proof, expect)
    }

    pub fn append_line(&self, file: &HomePath, line: &str) -> Result<(), FsError> {
        self.fs.append_line(&self.proof, file, line)
    }

    /// The result borrows `self`, and through it the [`WriteLock`], until
    /// [`Executed::confirm`](super::Executed::confirm) returns.
    pub fn prepare<'b>(&'b self, op: FsOp<'b>) -> Result<Box<dyn Prepared<'b> + 'b>, FsError> {
        self.fs.prepare(&self.proof, op)
    }

    /// Only `TempJournal` calls this (§11.3).
    pub fn raw_temp_name(&self, at: &HomePath) -> HomePath {
        self.fs.raw_temp_name(&self.proof, at)
    }

    /// Only `TempJournal` and `RecoveryManager` call this (§11.3). `parent`
    /// is `None` for a temporary file directly in home.
    pub fn remove_temp(
        &self,
        parent: Option<&HomePath>,
        dir_id: &PersistentId,
        name: &str,
    ) -> Result<(), FsError> {
        self.fs.remove_temp(&self.proof, parent, dir_id, name)
    }
}
