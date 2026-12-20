//! In-memory filesystem that records every mutating call.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::SystemTime;

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    BindProof, Content, DirEntry, EntryKind, EntryState, Executed, FileId, FileInspection, FsError,
    FsErrorKind, FsIdentity, FsLockAcquire, FsLockProbe, FsMutate, FsObserve, FsOp, HeldDir,
    InstanceToken, LocationKey, LockGuard, LockProbe, Observation, OpOutcome, PersistentId,
    Prepared, Sha256, SharedGuard, TreeEntry, TreeListing, Version,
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
/// recorded so a test can assert that a read-only path made none. It keeps
/// only paths and bytes: bound operations (`prepare`, `hold_dir`) are
/// recorded and then fail with `Unsupported`. Use `MemFs` for those.
pub struct RecordingFs {
    token: InstanceToken,
    files: RefCell<BTreeMap<String, Vec<u8>>>,
    dirs: RefCell<BTreeSet<String>>,
    lock: Rc<LockState>,
    mutating_calls: RefCell<Vec<String>>,
    temp_seq: Cell<u64>,
}

impl RecordingFs {
    pub fn new() -> Self {
        Self {
            token: InstanceToken::new(),
            files: RefCell::new(BTreeMap::new()),
            dirs: RefCell::new(BTreeSet::new()),
            lock: Rc::new(LockState::default()),
            mutating_calls: RefCell::new(Vec::new()),
            temp_seq: Cell::new(0),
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

    /// The bytes of a file, if it exists.
    pub fn file(&self, path: &str) -> Option<Vec<u8>> {
        self.files.borrow().get(path).cloned()
    }

    fn record(&self, call: String) {
        self.mutating_calls.borrow_mut().push(call);
    }

    /// A stable fake identity derived from the path.
    fn id_of(path: &str) -> FileId {
        let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        FileId::unix(1, hash)
    }

    fn observe(&self, at: &HomePath) -> Observation {
        let path = at.as_str();
        let entry = if let Some(data) = self.files.borrow().get(path) {
            EntryState::Present {
                kind: EntryKind::Regular,
                id: Self::id_of(path),
                version: Some(Version {
                    sha256: Sha256::digest(data),
                    mode: None,
                }),
            }
        } else if self.dirs.borrow().contains(path) {
            EntryState::Present {
                kind: EntryKind::Directory,
                id: Self::id_of(path),
                version: None,
            }
        } else {
            EntryState::Missing { blocker: None }
        };
        Observation {
            at: at.clone(),
            parents: Vec::new(),
            entry,
        }
    }

    fn unsupported(&self, call: String, at: &HomePath) -> FsError {
        self.record(call);
        FsError::new(FsErrorKind::Unsupported, at.clone())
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

/// A read that already has its result; `execute` applies the size limit.
struct ReadPrepared {
    observation: Observation,
    data: Vec<u8>,
    max_bytes: u64,
}

impl<'a> Prepared<'a> for ReadPrepared {
    fn execute(self: Box<Self>) -> Result<Box<dyn Executed + 'a>, FsError> {
        let size = self.data.len() as u64;
        if size > self.max_bytes {
            return Err(FsError::new(
                FsErrorKind::TooLarge {
                    limit: self.max_bytes,
                    size,
                },
                self.observation.at.clone(),
            ));
        }
        Ok(self)
    }
}

impl Executed for ReadPrepared {
    fn confirm(self: Box<Self>) -> Result<OpOutcome, FsError> {
        let mut outcome = OpOutcome::new(self.observation);
        outcome.content = Some(self.data);
        Ok(outcome)
    }
}

impl FsObserve for RecordingFs {
    fn inspect(&self, at: &HomePath, content: Content) -> Result<FileInspection, FsError> {
        let observation = self.observe(at);
        let kept = match (content, self.files.borrow().get(at.as_str())) {
            (Content::Keep { max_bytes }, Some(data)) => {
                let size = data.len() as u64;
                if size > max_bytes {
                    return Err(FsError::new(
                        FsErrorKind::TooLarge {
                            limit: max_bytes,
                            size,
                        },
                        at.clone(),
                    ));
                }
                Some(data.clone())
            }
            _ => None,
        };
        Ok(FileInspection {
            observation,
            content: kept,
        })
    }

    fn list_dir(&self, at: &HomePath) -> Result<Vec<DirEntry>, FsError> {
        let prefix = format!("{}/", at.as_str());
        let direct = |path: &String| {
            path.strip_prefix(&prefix)
                .filter(|rest| !rest.contains('/'))
                .map(str::to_owned)
        };
        let mut out: Vec<DirEntry> = self
            .files
            .borrow()
            .keys()
            .filter_map(direct)
            .map(|name| DirEntry {
                name,
                kind: EntryKind::Regular,
            })
            .collect();
        out.extend(
            self.dirs
                .borrow()
                .iter()
                .filter_map(direct)
                .map(|name| DirEntry {
                    name,
                    kind: EntryKind::Directory,
                }),
        );
        out.sort();
        Ok(out)
    }

    fn location_key(&self, at: &HomePath) -> Result<LocationKey, FsError> {
        Ok(LocationKey::new(
            Vec::new(),
            at.components().map(str::to_owned).collect(),
        ))
    }

    fn case_sensitive(&self, _dir: &HomePath) -> Result<bool, FsError> {
        Ok(true)
    }

    /// Home is the empty path in the fake identity scheme.
    fn home_id(&self) -> Result<FileId, FsError> {
        Ok(Self::id_of(""))
    }

    fn list_tree(&self, at: &HomePath) -> Result<TreeListing, FsError> {
        let prefix = format!("{}/", at.as_str());
        let mut entries = BTreeMap::new();
        let mut add = |path: &str, kind: EntryKind, size: u64| {
            if let Some(rel) = path.strip_prefix(&prefix) {
                entries.insert(
                    rel.to_owned(),
                    TreeEntry {
                        kind,
                        id: Self::id_of(path),
                        size,
                        modified: SystemTime::UNIX_EPOCH,
                        changed: SystemTime::UNIX_EPOCH,
                    },
                );
            }
        };
        for (path, data) in self.files.borrow().iter() {
            add(path, EntryKind::Regular, data.len() as u64);
        }
        for path in self.dirs.borrow().iter() {
            add(path, EntryKind::Directory, 0);
        }
        Ok(TreeListing {
            root: self.observe(at),
            entries,
        })
    }

    fn prepare_read<'a>(
        &'a self,
        at: &HomePath,
        max_bytes: u64,
    ) -> Result<Box<dyn Prepared<'a> + 'a>, FsError> {
        let observation = self.observe(at);
        match observation.kind() {
            Some(EntryKind::Regular) => {}
            Some(kind) => return Err(FsError::new(FsErrorKind::NotRegular(kind), at.clone())),
            None => return Err(FsError::new(FsErrorKind::NotFound, at.clone())),
        }
        let data = self
            .files
            .borrow()
            .get(at.as_str())
            .cloned()
            .unwrap_or_default();
        Ok(Box::new(ReadPrepared {
            observation,
            data,
            max_bytes,
        }))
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
            return Err(FsError::new(FsErrorKind::Locked, state_dir.clone()));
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

    fn hold_dir<'a>(
        &'a self,
        _proof: &BindProof<'_>,
        expect: &Observation,
    ) -> Result<Box<dyn HeldDir + 'a>, FsError> {
        Err(self.unsupported(format!("hold_dir({})", expect.at.as_str()), &expect.at))
    }

    fn append_line(
        &self,
        _proof: &BindProof<'_>,
        file: &HomePath,
        line: &str,
    ) -> Result<(), FsError> {
        self.record(format!("append_line({})", file.as_str()));
        let mut files = self.files.borrow_mut();
        let data = files.entry(file.as_str().to_owned()).or_default();
        data.extend_from_slice(line.as_bytes());
        data.push(b'\n');
        Ok(())
    }

    fn prepare<'a>(
        &'a self,
        _proof: &'a BindProof<'_>,
        op: FsOp<'a>,
    ) -> Result<Box<dyn Prepared<'a> + 'a>, FsError> {
        let at = match &op {
            FsOp::CreateFile { expect, .. }
            | FsOp::ReplaceFile { expect, .. }
            | FsOp::DeleteFile { expect, .. }
            | FsOp::SetMode { expect, .. }
            | FsOp::CreateDir { expect, .. }
            | FsOp::RemoveDir { expect }
            | FsOp::Capture { expect, .. }
            | FsOp::Backup { expect, .. }
            | FsOp::RestoreLink { expect, .. }
            | FsOp::MoveDir { expect, .. }
            | FsOp::RemoveTree { expect, .. } => expect.at.clone(),
        };
        Err(self.unsupported(format!("prepare({})", at.as_str()), &at))
    }

    fn raw_temp_name(&self, _proof: &BindProof<'_>, at: &HomePath) -> HomePath {
        let seq = self.temp_seq.get() + 1;
        self.temp_seq.set(seq);
        let name = format!(".{}.rosamta-tmp.1.{seq}", at.file_name());
        match at.parent() {
            Some(parent) => parent.join(&name),
            None => HomePath::parse(&name),
        }
        .expect("a temporary name is a valid component")
    }

    fn remove_temp(
        &self,
        _proof: &BindProof<'_>,
        parent: Option<&HomePath>,
        _dir_id: &PersistentId,
        name: &str,
    ) -> Result<(), FsError> {
        let at = match parent {
            Some(parent) => format!("{}/{name}", parent.as_str()),
            None => name.to_owned(),
        };
        self.record(format!("remove_temp({at})"));
        self.files.borrow_mut().remove(&at);
        Ok(())
    }
}
