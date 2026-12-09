//! The journal file format, temporary file cleanup, and stale batch
//! cleanup (SDS §4.13).
//!
//! Each line is an 8-digit hexadecimal CRC32, a space, and a JSON object
//! with `parent`, `dir_id`, and `name`. `parent` is `null` when the
//! temporary file sits directly in home (for example next to
//! `~/.gitconfig`), and `dir_id` is then the identity of home itself; it is
//! passed to `BoundFs::remove_temp` as `None`.

use crate::diag::Diagnostics;
use crate::host::HostContext;
use crate::path::HomePath;
use crate::ports::{
    BoundFs, FsError, FsLockProbe, FsObserve, Observation, PersistentId, StagedTemp,
};

pub(super) struct Journal<'a> {
    bound: &'a BoundFs<'a>,
    /// The batch directory as `open` created it; `finish` checks the
    /// `list_tree` root against it (§4.13).
    dir: Observation,
    file: HomePath,
    staged: Vec<Entry>,
}

/// One journal line as `stage` wrote it. `finish` passes these to
/// `BoundFs::remove_temp` as they are, so the directory is checked against
/// the identity taken when the name was registered, without reading the
/// journal again.
#[allow(dead_code, reason = "TempJournal::stage and finish will use it")]
struct Entry {
    parent: Option<HomePath>,
    dir_id: PersistentId,
    name: String,
}

pub(super) fn open<'a>(
    bound: &'a BoundFs<'a>,
    state_dir: &HomePath,
    op_id: &str,
) -> Result<Journal<'a>, FsError> {
    let _ = (bound, state_dir, op_id);
    todo!("§4.13 TempJournal::open")
}

pub(super) fn stage(journal: &mut Journal<'_>, target: &HomePath) -> Result<StagedTemp, FsError> {
    let _ = (journal.bound, &journal.file, &journal.staged, target);
    todo!("§4.13 TempJournal::stage")
}

pub(super) fn finish(journal: Journal<'_>, diags: &mut Diagnostics) {
    let _ = (journal.dir, journal.staged, diags);
    todo!("§4.13 TempJournal::finish")
}

pub(super) fn clean_stale(bound: &BoundFs<'_>, host: &HostContext, diags: &mut Diagnostics) {
    let _ = (bound, host, diags);
    todo!("§4.13 TempJournal::clean_stale")
}

pub(super) fn report_stale(
    fs: &dyn FsObserve,
    probe: &dyn FsLockProbe,
    host: &HostContext,
    diags: &mut Diagnostics,
) {
    let _ = (fs, probe, host, diags);
    todo!("§4.13 TempJournal::report_stale")
}
