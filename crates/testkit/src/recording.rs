//! In-memory filesystem that records every mutating call.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    BindProof, FsError, FsErrorKind, FsIdentity, FsLockAcquire, FsLockProbe, FsMutate, FsObserve,
    InstanceToken, LockGuard, LockProbe, SharedGuard,
};

struct DummyGuard;
impl LockGuard for DummyGuard {}
impl SharedGuard for DummyGuard {}

/// In-memory adapter for all four filesystem ports.
///
/// Every call that changes state, including taking the exclusive lock, is
/// recorded so a test can assert that a read-only path made none.
pub struct RecordingFs {
    token: InstanceToken,
    files: RefCell<BTreeMap<String, Vec<u8>>>,
    dirs: RefCell<BTreeSet<String>>,
    lock_file_exists: Cell<bool>,
    writer_locked: Cell<bool>,
    mutating_calls: RefCell<Vec<String>>,
}

impl RecordingFs {
    pub fn new() -> Self {
        Self {
            token: InstanceToken::new(),
            files: RefCell::new(BTreeMap::new()),
            dirs: RefCell::new(BTreeSet::new()),
            lock_file_exists: Cell::new(false),
            writer_locked: Cell::new(false),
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
        self.lock_file_exists.set(true);
        self.writer_locked.set(held);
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
        if !self.lock_file_exists.get() {
            Ok(LockProbe::Absent)
        } else if self.writer_locked.get() {
            Ok(LockProbe::HeldByWriter)
        } else {
            Ok(LockProbe::Free(Box::new(DummyGuard)))
        }
    }
}

impl FsLockAcquire for RecordingFs {
    fn lock_exclusive(&self, state_dir: &HomePath) -> Result<Box<dyn LockGuard>, FsError> {
        if self.writer_locked.get() {
            return Err(FsError {
                kind: FsErrorKind::Locked,
                path: state_dir.as_str().to_owned(),
            });
        }
        self.dirs.borrow_mut().insert(state_dir.as_str().to_owned());
        self.lock_file_exists.set(true);
        self.writer_locked.set(true);
        self.record(format!("lock_exclusive({})", state_dir.as_str()));
        Ok(Box::new(DummyGuard))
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
