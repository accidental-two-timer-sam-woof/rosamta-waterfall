//! Bound reads: `FsObserve::prepare_read` (SDS §4.10, §6.3).

use std::os::windows::io::AsHandle;

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    EntryKind, Executed, FsError, FsErrorKind, Observation, OpOutcome, Prepared, StaleWhat,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

use super::WindowsFs;
use super::sys::{self, Chain};

struct PendingRead<'a> {
    fs: &'a WindowsFs,
    expect: Observation,
    _held: Chain,
    max_bytes: u64,
}

struct DoneRead<'a> {
    fs: &'a WindowsFs,
    expect: Observation,
    content: Vec<u8>,
}

/// Steps 1 and 2: walks and checks that `at` is a regular file.
pub(super) fn prepare<'a>(
    fs: &'a WindowsFs,
    at: &HomePath,
    max_bytes: u64,
) -> Result<Box<dyn Prepared<'a> + 'a>, FsError> {
    let (expect, _, chain) = fs.observe(at, None)?;
    match (expect.kind(), chain) {
        (Some(EntryKind::Regular), Some(chain)) => Ok(Box::new(PendingRead {
            fs,
            expect,
            _held: chain,
            max_bytes,
        })),
        (Some(kind), _) => Err(FsError::new(FsErrorKind::NotRegular(kind), at.clone())),
        (None, _) => Err(FsError::new(FsErrorKind::NotFound, at.clone())),
    }
}

impl<'a> Prepared<'a> for PendingRead<'a> {
    /// Step 3: walks again, then reads through the opened handle and checks
    /// it against the observation of `prepare`.
    fn execute(self: Box<Self>) -> Result<Box<dyn Executed + 'a>, FsError> {
        let at = &self.expect.at;
        let chain = self.fs.walk_expected(at, &self.expect.parents)?;
        let dir_path = chain.path(self.fs.home_path());
        let handle = match sys::open_read_file(
            dir_path,
            at.file_name(),
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        ) {
            Ok(h) => h,
            Err(e) if sys::is_not_found(e) => return Err(sys::stale(StaleWhat::Identity, at)),
            Err(e) => return Err(sys::os_error(e, at)),
        };
        let kind = sys::kind_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        if kind != EntryKind::Regular {
            return Err(sys::stale(StaleWhat::Kind, at));
        }
        let id = sys::file_id_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        if Some(id) != self.expect.id() {
            return Err(sys::stale(StaleWhat::Identity, at));
        }
        let (version, content) = sys::version_of(handle, Some(self.max_bytes), at)?;
        if Some(version) != self.expect.version() {
            return Err(sys::stale(StaleWhat::Version, at));
        }
        Ok(Box::new(DoneRead {
            fs: self.fs,
            content: content.unwrap_or_default(),
            expect: self.expect,
        }))
    }
}

impl Executed for DoneRead<'_> {
    /// Steps 4 and 5: the path still leads to the same version.
    fn confirm(self: Box<Self>) -> Result<OpOutcome, FsError> {
        let at = &self.expect.at;
        let now = match self.fs.observe(at, None) {
            Ok((now, _, _)) if now.parents == self.expect.parents => now,
            _ => return Err(sys::stale(StaleWhat::PathMoved, at)),
        };
        if now.id() != self.expect.id() || now.version() != self.expect.version() {
            return Err(sys::stale(StaleWhat::UnexpectedResult, at));
        }
        let mut outcome = OpOutcome::new(now);
        outcome.content = Some(self.content);
        Ok(outcome)
    }
}
