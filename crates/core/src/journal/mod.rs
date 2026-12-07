//! Temporary file registration (SDS §4.13, §6.5). `TempJournal` is the only
//! issuer of `StagedTemp`, shared by apply, management, and initialization.

mod log;

use crate::diag::Diagnostics;
use crate::path::HomePath;
use crate::ports::{BoundFs, FsError, StagedTemp};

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

    /// Removes the staged temporary files that still exist with
    /// `BoundFs::remove_temp`, then removes `txn/<op_id>/`. Failures are
    /// only `apply.cleanup` warnings.
    pub fn finish(self, diags: &mut Diagnostics) {
        log::finish(self.inner, diags);
    }
}
