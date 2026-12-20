//! The write lock: `flock` on `<state_dir>/lock` (SDS §6.7, ASM-20).

use std::os::fd::{AsFd, OwnedFd};
use std::thread;
use std::time::{Duration, Instant};

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    EntryKind, FsError, FsErrorKind, FsLockAcquire, FsLockProbe, LockGuard, LockProbe, SharedGuard,
};
use rustix::fs::{FlockOperation, Mode, OFlags};
use rustix::io::Errno;

use super::UnixFs;
use super::sys;

/// How long a writer retries while another process holds the lock.
const RETRY_FOR: Duration = Duration::from_millis(500);
const FIRST_BACKOFF: Duration = Duration::from_millis(10);
const MAX_BACKOFF: Duration = Duration::from_millis(100);

const LOCK_NAME: &str = "lock";

/// Holds the exclusive `flock`; closing the descriptor releases it.
struct Exclusive(#[allow(dead_code, reason = "held for its lock")] OwnedFd);

impl LockGuard for Exclusive {}

/// Holds a shared `flock`; closing the descriptor releases it.
struct Shared(#[allow(dead_code, reason = "held for its lock")] OwnedFd);

impl SharedGuard for Shared {}

fn lock_path(state_dir: &HomePath) -> HomePath {
    state_dir
        .join(LOCK_NAME)
        .unwrap_or_else(|_| state_dir.clone())
}

/// Fails unless the opened lock file is a regular file.
fn check_regular(fd: &OwnedFd, at: &HomePath) -> Result<(), FsError> {
    let st = rustix::fs::fstat(fd).map_err(|e| sys::os_error(e, at))?;
    match sys::kind_of(&st) {
        EntryKind::Regular => Ok(()),
        kind => Err(FsError::new(FsErrorKind::NotRegular(kind), at.clone())),
    }
}

fn link_error(errno: Errno, at: &HomePath) -> FsError {
    if errno == Errno::LOOP {
        FsError::new(FsErrorKind::NotRegular(EntryKind::Symlink), at.clone())
    } else {
        sys::os_error(errno, at)
    }
}

impl FsLockProbe for UnixFs {
    /// Never creates the state directory or the lock file.
    fn probe(&self, state_dir: &HomePath) -> Result<LockProbe, FsError> {
        let at = lock_path(state_dir);
        let dir = match sys::walk_dir(self.home(), state_dir) {
            Ok((_, dir)) => dir,
            Err(FsError {
                kind: FsErrorKind::NotFound,
                ..
            }) => return Ok(LockProbe::Absent),
            Err(e) => return Err(e),
        };
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd = match rustix::fs::openat(dir.fd.as_fd(), LOCK_NAME, flags, Mode::empty()) {
            Ok(fd) => fd,
            Err(Errno::NOENT) => return Ok(LockProbe::Absent),
            Err(e) => return Err(link_error(e, &at)),
        };
        check_regular(&fd, &at)?;
        match rustix::fs::flock(&fd, FlockOperation::NonBlockingLockShared) {
            Ok(()) => Ok(LockProbe::Free(Box::new(Shared(fd)))),
            Err(Errno::WOULDBLOCK) => Ok(LockProbe::HeldByWriter),
            Err(e) => Err(sys::os_error(e, &at)),
        }
    }
}

impl FsLockAcquire for UnixFs {
    fn lock_exclusive(&self, state_dir: &HomePath) -> Result<Box<dyn LockGuard>, FsError> {
        let at = lock_path(state_dir);
        let dir = self.make_dirs(state_dir, 0o700)?;
        let flags =
            OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd = rustix::fs::openat(dir.fd.as_fd(), LOCK_NAME, flags, sys::mode(0o600))
            .map_err(|e| link_error(e, &at))?;
        check_regular(&fd, &at)?;
        let deadline = Instant::now() + RETRY_FOR;
        let mut backoff = FIRST_BACKOFF;
        loop {
            match rustix::fs::flock(&fd, FlockOperation::NonBlockingLockExclusive) {
                Ok(()) => return Ok(Box::new(Exclusive(fd))),
                Err(Errno::WOULDBLOCK) => {}
                Err(e) => return Err(sys::os_error(e, &at)),
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(FsError::new(FsErrorKind::Locked, at));
            }
            thread::sleep(backoff.min(deadline - now));
            backoff = (backoff * 2).min(MAX_BACKOFF);
        }
    }
}
