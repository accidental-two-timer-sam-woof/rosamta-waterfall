//! The journal file format and temporary file cleanup (SDS §4.13).
//!
//! Each line is an 8-digit hexadecimal CRC32, a space, and a JSON object
//! with `parent`, `dir_id`, and `name`. `parent` is `null` when the
//! temporary file sits directly in home (for example next to
//! `~/.gitconfig`), and `dir_id` is then the identity of home itself; it is
//! passed to `BoundFs::remove_temp` as `None`.

use crate::diag::Diagnostics;
use crate::path::HomePath;
use crate::ports::{BoundFs, FsError, StagedTemp};

pub(super) struct Journal<'a> {
    bound: &'a BoundFs<'a>,
    file: HomePath,
    staged: Vec<HomePath>,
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
    let _ = (journal.staged, diags);
    todo!("§4.13 TempJournal::finish")
}
