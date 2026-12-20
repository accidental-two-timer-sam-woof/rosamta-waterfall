//! Layer 0 filesystem and git ports (SDS §4.10, §4.16, C9).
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
//!
//! Every operation that changes a file runs as three calls, `prepare`,
//! [`Prepared::execute`], and [`Executed::confirm`], so that core can reach
//! a synchronization point between them (§6.3, §8.2).

mod error;
mod git;
mod lock;
mod observe;
mod op;
mod repo_url;
mod sync;
mod temp;
#[cfg(any(test, feature = "test-support"))]
mod testing;

use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::path::HomePath;

pub use error::{Applied, FsError, FsErrorKind, OsErrorInfo, StaleWhat};
pub use git::{GitClient, GitError};
pub use lock::{BindProof, BoundFs, LockGuard, LockProbe, SharedGuard, WriteLock};
pub use observe::{
    ChangeKind, Content, DirEntry, EntryKind, EntryState, FileChange, FileId, FileInspection,
    LocationKey, Observation, OtherKind, PersistentId, Relation, Sha256, TreeEntry, TreeListing,
    Version,
};
pub use op::{CaptureInfo, FsOp, NewMode, OpOutcome, SecurityInfo, Source, WorkDir};
pub use repo_url::{RepoUrl, RepoUrlError};
pub use sync::{NoSync, OpKind, SyncHook, SyncPoint};
pub use temp::StagedTemp;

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

/// Read-only observation. Walks never follow links (§6.1), and there is no
/// way to write or lock.
pub trait FsObserve {
    /// Observes `at` without opening anything but regular files. With
    /// [`Content::Discard`] only the SHA-256 is computed, with no size limit.
    fn inspect(&self, at: &HomePath, content: Content) -> Result<FileInspection, FsError>;

    /// The entries of a directory, without following links.
    fn list_dir(&self, at: &HomePath) -> Result<Vec<DirEntry>, FsError>;

    fn location_key(&self, at: &HomePath) -> Result<LocationKey, FsError>;

    /// Whether names in `dir` are case-sensitive.
    fn case_sensitive(&self, dir: &HomePath) -> Result<bool, FsError>;

    /// The identity of home itself. `HomePath` cannot name home and
    /// `Observation::parents` leaves it out, so this is separate. The
    /// platform returns the identity of the home handle it opened at
    /// startup (§6.1).
    fn home_id(&self) -> Result<FileId, FsError>;

    /// Walks the whole tree under `at` through handles held from home, and
    /// checks at the end that the path still leads to `at` (§6.3 step 4).
    fn list_tree(&self, at: &HomePath) -> Result<TreeListing, FsError>;

    /// Reads a bound version of a regular file: `prepare` walks and checks
    /// the kind, `execute` reads through the held handle, `confirm` walks
    /// again (§6.3). Other kinds fail with [`FsErrorKind::NotRegular`]. A
    /// file larger than `max_bytes` fails in `execute` with
    /// [`FsErrorKind::TooLarge`] and is not read.
    fn prepare_read<'a>(
        &'a self,
        at: &HomePath,
        max_bytes: u64,
    ) -> Result<Box<dyn Prepared<'a> + 'a>, FsError>;

    /// The three calls of [`FsObserve::prepare_read`] with no
    /// synchronization point between them. Fails with [`FsErrorKind::Io`]
    /// when `confirm` returns no content: an empty file is `Some(vec![])`,
    /// so `None` means the adapter broke the read contract (§4.10).
    fn read_file(&self, at: &HomePath, max_bytes: u64) -> Result<(Vec<u8>, Observation), FsError> {
        let outcome = self.prepare_read(at, max_bytes)?.execute()?.confirm()?;
        match outcome.content {
            Some(bytes) => Ok((bytes, outcome.result)),
            None => Err(FsError::new(FsErrorKind::Io, at.clone())),
        }
    }
}

/// Read-only lock probe for commands that do not write (§6.7). It never
/// creates the state directory or the lock file.
pub trait FsLockProbe {
    fn probe(&self, state_dir: &HomePath) -> Result<LockProbe, FsError>;
}

/// Exclusive lock acquisition, called only by [`WriteLock::acquire`]
/// (§11.3).
pub trait FsLockAcquire: FsIdentity {
    /// Creates a missing `state_dir` with private permissions (§5.1), then
    /// takes the exclusive lock on `<state_dir>/lock`. When shared locks are
    /// held it retries with backoff for up to 500 ms, then fails with
    /// [`FsErrorKind::Locked`] (§6.7).
    fn lock_exclusive(&self, state_dir: &HomePath) -> Result<Box<dyn LockGuard>, FsError>;
}

/// Operations that change files. Every method requires a [`BindProof`],
/// which only [`WriteLock::bind`] creates.
pub trait FsMutate: FsObserve + FsIdentity {
    /// rosamta's own directories (§5.1).
    fn ensure_private_dir(&self, proof: &BindProof<'_>, at: &HomePath) -> Result<(), FsError>;

    /// Walks from home to the directory in `expect`, checking each level,
    /// and holds every handle until the result is dropped (§6.3).
    fn hold_dir<'a>(
        &'a self,
        proof: &BindProof<'_>,
        expect: &Observation,
    ) -> Result<Box<dyn HeldDir + 'a>, FsError>;

    /// Appends one line to a journal (§6.5) and syncs it.
    fn append_line(
        &self,
        proof: &BindProof<'_>,
        file: &HomePath,
        line: &str,
    ) -> Result<(), FsError>;

    /// The first of the three calls of a bound operation (§6.3). The
    /// result borrows `proof`, so it cannot outlive the [`WriteLock`].
    fn prepare<'a>(
        &'a self,
        proof: &'a BindProof<'_>,
        op: FsOp<'a>,
    ) -> Result<Box<dyn Prepared<'a> + 'a>, FsError>;

    /// A temporary name in the same directory as `at`:
    /// `.<name>.rosamta-tmp.<pid>.<seq>` (§5.1). Only `TempJournal` calls
    /// it (§11.3).
    fn raw_temp_name(&self, proof: &BindProof<'_>, at: &HomePath) -> HomePath;

    /// Checks `parent` against `dir_id`, checks that `name` is a temporary
    /// name and a regular file (without following links), and deletes it.
    /// A name, its parent, or an ancestor that no longer exists counts as
    /// success: rollback may already have removed a directory this batch
    /// created (§4.10). Only `TempJournal` calls it (§11.3).
    ///
    /// `parent` is `None` when the temporary file sits directly in home,
    /// such as the one staged for `~/.gitconfig`; `dir_id` is then the
    /// identity of home itself.
    fn remove_temp(
        &self,
        proof: &BindProof<'_>,
        parent: Option<&HomePath>,
        dir_id: &PersistentId,
        name: &str,
    ) -> Result<(), FsError>;
}

/// Step 3 of a bound operation: the system call.
///
/// `'a` is the borrow of the adapter and, for [`FsMutate::prepare`], of the
/// [`BindProof`]. The [`Executed`] it returns keeps the same borrow, because
/// `confirm` may still write to undo the operation: it cannot be called
/// after the [`WriteLock`] is dropped.
pub trait Prepared<'a> {
    fn execute(self: Box<Self>) -> Result<Box<dyn Executed + 'a>, FsError>;
}

/// Steps 4 and 5 of a bound operation: walk again and check the result.
pub trait Executed {
    fn confirm(self: Box<Self>) -> Result<OpOutcome, FsError>;
}

/// A directory held from home down (§6.3, initialization).
pub trait HeldDir {
    fn at(&self) -> &HomePath;

    /// The working directory for git.
    fn work_dir(&self) -> WorkDir<'_>;

    /// §6.3 step 4: walks from home again and checks that the path still
    /// leads to the held directory.
    fn recheck(&self) -> Result<(), FsError>;
}

/// Whether `name` has the temporary file format
/// `^\.[^/]+\.rosamta-tmp\.[0-9]+(\.[0-9]+)?$` (§4.13).
pub fn is_temp_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('.') else {
        return false;
    };
    let Some((stem, numbers)) = rest.rsplit_once(".rosamta-tmp.") else {
        return false;
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let numbers_ok = match numbers.split_once('.') {
        Some((pid, seq)) => digits(pid) && digits(seq),
        None => digits(numbers),
    };
    !stem.is_empty() && !stem.contains('/') && numbers_ok
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// An adapter whose read confirms with `content` left out.
    struct ReadWithoutContent;

    impl<'a> Prepared<'a> for ReadWithoutContent {
        fn execute(self: Box<Self>) -> Result<Box<dyn Executed + 'a>, FsError> {
            Ok(self)
        }
    }

    impl Executed for ReadWithoutContent {
        fn confirm(self: Box<Self>) -> Result<OpOutcome, FsError> {
            let at = HomePath::parse(".config/app.conf").unwrap();
            let observed =
                Observation::regular_for_tests(at, vec![], FileId::unix(1, 2), b"", None);
            Ok(OpOutcome::new(observed))
        }
    }

    impl FsObserve for ReadWithoutContent {
        fn inspect(&self, _: &HomePath, _: Content) -> Result<FileInspection, FsError> {
            unreachable!()
        }
        fn list_dir(&self, _: &HomePath) -> Result<Vec<DirEntry>, FsError> {
            unreachable!()
        }
        fn location_key(&self, _: &HomePath) -> Result<LocationKey, FsError> {
            unreachable!()
        }
        fn case_sensitive(&self, _: &HomePath) -> Result<bool, FsError> {
            unreachable!()
        }
        fn home_id(&self) -> Result<FileId, FsError> {
            unreachable!()
        }
        fn list_tree(&self, _: &HomePath) -> Result<TreeListing, FsError> {
            unreachable!()
        }
        fn prepare_read<'a>(
            &'a self,
            _: &HomePath,
            _: u64,
        ) -> Result<Box<dyn Prepared<'a> + 'a>, FsError> {
            Ok(Box::new(ReadWithoutContent))
        }
    }

    #[test]
    fn read_file_rejects_a_confirmed_read_without_content() {
        let at = HomePath::parse(".config/app.conf").unwrap();
        let err = ReadWithoutContent.read_file(&at, 1024).unwrap_err();
        assert_eq!(err.kind, FsErrorKind::Io);
        assert_eq!(err.at, at);
        assert_eq!(err.applied, Applied::No);
    }

    #[test]
    fn temp_names_follow_the_journal_format() {
        assert!(is_temp_name(".config.rosamta-tmp.4242.3"));
        assert!(is_temp_name(".a.rosamta-tmp.1"));
        for bad in [
            "config.rosamta-tmp.1",
            "..rosamta-tmp.1",
            ".a.rosamta-tmp.",
            ".a.rosamta-tmp.1.x",
            ".a.rosamta-tmp.1.2.3",
            ".a/b.rosamta-tmp.1",
        ] {
            assert!(!is_temp_name(bad), "{bad:?}");
        }
    }
}
