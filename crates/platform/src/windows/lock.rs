//! The write lock: `LockFileEx` on `<state_dir>/lock` (SDS §6.7, ASM-20).

use std::mem::zeroed;
use std::os::windows::io::{AsHandle, AsRawHandle, OwnedHandle};
use std::ptr::null;
use std::thread;
use std::time::{Duration, Instant};

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    EntryKind, FsError, FsErrorKind, FsLockAcquire, FsLockProbe, LockGuard, LockProbe, SharedGuard,
};
use windows_sys::Win32::Foundation::ERROR_LOCK_VIOLATION;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_NORMAL, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_DATA,
    LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, LockFileEx, OPEN_ALWAYS, OPEN_EXISTING,
    UnlockFileEx,
};
use windows_sys::Win32::System::IO::OVERLAPPED;

use super::WindowsFs;
use super::sys;

/// How long a writer retries while another process holds the lock (§6.7).
const RETRY_FOR: Duration = Duration::from_millis(500);
const FIRST_BACKOFF: Duration = Duration::from_millis(10);
const MAX_BACKOFF: Duration = Duration::from_millis(100);

const LOCK_NAME: &str = "lock";

/// Holds the exclusive `LockFileEx`; unlocks and closes on drop.
struct Exclusive(OwnedHandle);

impl Drop for Exclusive {
    fn drop(&mut self) {
        let mut overlapped: OVERLAPPED = unsafe { zeroed() };
        // SAFETY: `self.0` is an open file handle locked over byte `[0, 1)`.
        unsafe {
            UnlockFileEx(self.0.as_raw_handle(), 0, 1, 0, &mut overlapped);
        }
    }
}

impl LockGuard for Exclusive {}

/// Holds a shared `LockFileEx`; unlocks and closes on drop.
struct Shared(OwnedHandle);

impl Drop for Shared {
    fn drop(&mut self) {
        let mut overlapped: OVERLAPPED = unsafe { zeroed() };
        // SAFETY: `self.0` is an open file handle locked over byte `[0, 1)`.
        unsafe {
            UnlockFileEx(self.0.as_raw_handle(), 0, 1, 0, &mut overlapped);
        }
    }
}

impl SharedGuard for Shared {}

fn lock_path(state_dir: &HomePath) -> HomePath {
    state_dir
        .join(LOCK_NAME)
        .unwrap_or_else(|_| state_dir.clone())
}

/// Fails unless the opened lock file is a regular file.
fn check_regular(handle: &OwnedHandle, at: &HomePath) -> Result<(), FsError> {
    match sys::kind_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))? {
        EntryKind::Regular => Ok(()),
        kind => Err(FsError::new(FsErrorKind::NotRegular(kind), at.clone())),
    }
}

fn try_lock(
    handle: &OwnedHandle,
    exclusive: bool,
) -> Result<(), windows_sys::Win32::Foundation::WIN32_ERROR> {
    let mut flags = LOCKFILE_FAIL_IMMEDIATELY;
    if exclusive {
        flags |= LOCKFILE_EXCLUSIVE_LOCK;
    }
    let mut overlapped: OVERLAPPED = unsafe { zeroed() };
    // SAFETY: `handle` is open and `overlapped` is zero-initialized (offset 0).
    let ok = unsafe { LockFileEx(handle.as_raw_handle(), flags, 0, 1, 0, &mut overlapped) };
    if ok == 0 {
        Err(sys::last_error())
    } else {
        Ok(())
    }
}

impl FsLockProbe for WindowsFs {
    /// Never creates the state directory or the lock file (§6.7).
    fn probe(&self, state_dir: &HomePath) -> Result<LockProbe, FsError> {
        let at = lock_path(state_dir);
        let dir = match sys::walk_dir(self.home_path(), state_dir) {
            Ok((_, dir)) => dir,
            Err(FsError {
                kind: FsErrorKind::NotFound,
                ..
            }) => return Ok(LockProbe::Absent),
            Err(e) => return Err(e),
        };
        let path = sys::extended_child(&dir.path, LOCK_NAME);
        let handle = match sys::create_file_w(
            &path,
            FILE_READ_DATA | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null(),
        ) {
            Ok(h) => h,
            Err(e) if sys::is_not_found(e) => return Ok(LockProbe::Absent),
            Err(e) => return Err(sys::os_error(e, &at)),
        };
        check_regular(&handle, &at)?;
        match try_lock(&handle, false) {
            Ok(()) => Ok(LockProbe::Free(Box::new(Shared(handle)))),
            Err(ERROR_LOCK_VIOLATION) => Ok(LockProbe::HeldByWriter),
            Err(e) => Err(sys::os_error(e, &at)),
        }
    }
}

impl FsLockAcquire for WindowsFs {
    fn lock_exclusive(&self, state_dir: &HomePath) -> Result<Box<dyn LockGuard>, FsError> {
        let at = lock_path(state_dir);
        let dir = self.make_dirs(state_dir, true)?;
        let path = sys::extended_child(&dir.path, LOCK_NAME);
        let handle = sys::create_file_w(
            &path,
            FILE_READ_DATA | FILE_WRITE_DATA | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null(),
        )
        .map_err(|e| sys::os_error(e, &at))?;
        check_regular(&handle, &at)?;

        let deadline = Instant::now() + RETRY_FOR;
        let mut backoff = FIRST_BACKOFF;
        loop {
            match try_lock(&handle, true) {
                Ok(()) => return Ok(Box::new(Exclusive(handle))),
                Err(ERROR_LOCK_VIOLATION) => {}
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
