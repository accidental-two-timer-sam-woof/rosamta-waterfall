//! Temporary file registration and stale batch cleanup (SDS §4.13, §6.5).
//! `TempJournal` is the only issuer of `StagedTemp`, shared by apply,
//! management, and initialization. It also cleans the batch directories
//! that an earlier run left under `txn/`.

mod log;

use crate::diag::Diagnostics;
use crate::host::HostContext;
use crate::path::HomePath;
use crate::ports::{BoundFs, FsError, FsLockProbe, FsObserve, StagedTemp};

/// A journal at `<state>/txn/<op_id>/` and the names staged in it.
pub struct TempJournal<'a> {
    inner: log::Journal<'a>,
}

impl<'a> TempJournal<'a> {
    /// Creates `<state>/txn/<op_id>/` and its journal without overwriting;
    /// when the name is taken, adds `-2`, `-3`, and so on (§5.1).
    pub fn open(
        bound: &'a BoundFs<'a>,
        state_dir: &HomePath,
        op_id: &str,
    ) -> Result<Self, FsError> {
        log::open(bound, state_dir, op_id).map(|inner| Self { inner })
    }

    /// Names a temporary file next to `target` with `raw_temp_name`, appends
    /// a line to the journal and syncs it, and only then returns.
    pub fn stage(&mut self, target: &HomePath) -> Result<StagedTemp, FsError> {
        log::stage(&mut self.inner, target)
    }

    /// The batch directory `open` created, which may carry a `-n` suffix.
    pub(crate) fn dir(&self) -> &HomePath {
        log::dir(&self.inner)
    }

    /// Removes the staged temporary files with `BoundFs::remove_temp`.
    /// Only when none remain, takes `txn/<op_id>/` with `list_tree`, checks
    /// that the listing's `root` is the directory `open` created, and
    /// deletes it with `FsOp::RemoveTree`. Failures are only
    /// `apply.cleanup` warnings.
    pub fn finish(self, diags: &mut Diagnostics) {
        log::finish(self.inner, diags);
    }

    /// After taking the lock and before planning, cleans stale batch
    /// directories (§6.5). Called by the executable.
    ///
    /// Each stale `txn/<op_id>/` is cleaned like [`finish`](Self::finish),
    /// except that the batch directory's identity is taken before reading
    /// its journal. A temp that remains (a missing temp or parent does not
    /// count) keeps the whole directory and journal; a `root` that differs
    /// from that identity means the directory was swapped after reading,
    /// so it is kept too. Both, and entries in `kept`, are `apply.cleanup`.
    /// Only registered names are deleted; it never scans by name.
    ///
    /// Warns with `apply.stale-batch` that leftover temporary files from
    /// an earlier run were found and whether they were cleaned this time.
    /// The warning does not claim the earlier run stopped early: it may
    /// have succeeded and only failed to clean up.
    pub fn clean_stale(bound: &BoundFs<'_>, host: &HostContext, diags: &mut Diagnostics) {
        log::clean_stale(bound, host, diags);
    }

    /// For commands that do not take the lock: only reports stale batch
    /// directories, holding the probe's shared guard for the whole `txn/`
    /// scan (§6.7).
    pub fn report_stale(
        fs: &dyn FsObserve,
        probe: &dyn FsLockProbe,
        host: &HostContext,
        diags: &mut Diagnostics,
    ) {
        log::report_stale(fs, probe, host, diags);
    }
}
