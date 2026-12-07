//! In-memory filesystem that records every mutating call.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    BindProof, FsError, FsErrorKind, FsIdentity, FsLockAcquire, FsLockProbe, FsMutate, FsObserve,
    InstanceToken, LockGuard, LockProbe, SharedGuard,
};

/// Lock state shared with the guards, so dropping a guard releases its lock
/// even after the `RecordingFs` itself has moved or been dropped.
#[derive(Default)]
struct LockState {
    lock_file_exists: Cell<bool>,
    writer_locked: Cell<bool>,
    shared_locks: Cell<usize>,
}

/// Exclusive lock taken by `lock_exclusive`; dropping it frees the writer slot.
struct WriteGuard {
    state: Rc<LockState>,
}

impl LockGuard for WriteGuard {}

impl Drop for WriteGuard {
    fn drop(&mut self) {
        self.state.writer_locked.set(false);
    }
}

/// Shared lock taken by `probe`; while one is alive no writer can lock.
struct SharedLockGuard {
    state: Rc<LockState>,
}

impl SharedGuard for SharedLockGuard {}

impl Drop for SharedLockGuard {
    fn drop(&mut self) {
        let held = self.state.shared_locks.get();
        self.state.shared_locks.set(held.saturating_sub(1));
    }
}

/// In-memory adapter for all four filesystem ports.
///
/// Every call that changes state, including taking the exclusive lock, is
/// recorded so a test can assert that a read-only path made none.
pub struct RecordingFs {
    token: InstanceToken,
    files: RefCell<BTreeMap<String, Vec<u8>>>,
    dirs: RefCell<BTreeSet<String>>,
    lock: Rc<LockState>,
    mutating_calls: RefCell<Vec<String>>,
}

impl RecordingFs {
    pub fn new() -> Self {
        Self {
            token: InstanceToken::new(),
            files: RefCell::new(BTreeMap::new()),
            dirs: RefCell::new(BTreeSet::new()),
            lock: Rc::new(LockState::default()),
            mutating_calls: RefCell::new(Vec::new()),
        }
    }

    pub fn seed_file(&self, path: &str, bytes: &[u8]) {
        self.files
            .borrow_mut()
            .insert(path.to_owned(), bytes.to_vec());
    }

    pub fn seed_dir(&self, path: &str) {
        self.dirs.borrow_mut().insert(path.to_owned());
    }

    /// Simulates another process: creates the lock file, and holds the
    /// exclusive lock when `held` is true.
    pub fn set_external_write_lock(&self, held: bool) {
        self.lock.lock_file_exists.set(true);
        self.lock.writer_locked.set(held);
    }

    pub fn mutating_calls(&self) -> Vec<String> {
        self.mutating_calls.borrow().clone()
    }

    fn record(&self, call: String) {
        self.mutating_calls.borrow_mut().push(call);
    }
}

impl Default for RecordingFs {
    fn default() -> Self {
        Self::new()
    }
}

impl FsIdentity for RecordingFs {
    fn instance(&self) -> &InstanceToken {
        &self.token
    }
}

impl FsObserve for RecordingFs {
    fn read_file(&self, at: &HomePath, max_bytes: u64) -> Result<Vec<u8>, FsError> {
        let files = self.files.borrow();
        let data = files.get(at.as_str()).ok_or_else(|| FsError {
            kind: FsErrorKind::NotFound,
            path: at.as_str().to_owned(),
        })?;
        let actual = data.len() as u64;
        if actual > max_bytes {
            return Err(FsError {
                kind: FsErrorKind::TooLarge {
                    actual,
                    limit: max_bytes,
                },
                path: at.as_str().to_owned(),
            });
        }
        Ok(data.clone())
    }

    fn dir_exists(&self, at: &HomePath) -> bool {
        self.dirs.borrow().contains(at.as_str())
    }
}

impl FsLockProbe for RecordingFs {
    fn probe(&self, _state_dir: &HomePath) -> Result<LockProbe, FsError> {
        if !self.lock.lock_file_exists.get() {
            Ok(LockProbe::Absent)
        } else if self.lock.writer_locked.get() {
            Ok(LockProbe::HeldByWriter)
        } else {
            self.lock.shared_locks.set(self.lock.shared_locks.get() + 1);
            Ok(LockProbe::Free(Box::new(SharedLockGuard {
                state: Rc::clone(&self.lock),
            })))
        }
    }
}

impl FsLockAcquire for RecordingFs {
    fn lock_exclusive(&self, state_dir: &HomePath) -> Result<Box<dyn LockGuard>, FsError> {
        if self.lock.writer_locked.get() || self.lock.shared_locks.get() > 0 {
            return Err(FsError {
                kind: FsErrorKind::Locked,
                path: state_dir.as_str().to_owned(),
            });
        }
        self.dirs.borrow_mut().insert(state_dir.as_str().to_owned());
        self.lock.lock_file_exists.set(true);
        self.lock.writer_locked.set(true);
        self.record(format!("lock_exclusive({})", state_dir.as_str()));
        Ok(Box::new(WriteGuard {
            state: Rc::clone(&self.lock),
        }))
    }
}

impl FsMutate for RecordingFs {
    fn ensure_private_dir(&self, _proof: &BindProof<'_>, at: &HomePath) -> Result<(), FsError> {
        self.record(format!("ensure_private_dir({})", at.as_str()));
        self.dirs.borrow_mut().insert(at.as_str().to_owned());
        Ok(())
    }

    fn write_atomic(
        &self,
        _proof: &BindProof<'_>,
        at: &HomePath,
        data: &[u8],
    ) -> Result<(), FsError> {
        self.record(format!("write_atomic({})", at.as_str()));
        self.files
            .borrow_mut()
            .insert(at.as_str().to_owned(), data.to_vec());
        Ok(())
    }

    fn raw_temp_name(&self, _proof: &BindProof<'_>, at: &HomePath) -> HomePath {
        HomePath::parse(&format!("{}.rosamta-tmp.1", at.as_str()))
            .expect("a suffix keeps the path normalized")
    }
}
