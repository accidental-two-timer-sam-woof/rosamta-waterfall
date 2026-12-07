//! Temporary file names recorded in a journal (SDS §4.13).

use crate::path::HomePath;

/// A temporary file name that is already recorded in the journal.
///
/// Only `TempJournal::stage` creates one (§11.3), so every temporary file
/// that a bound operation writes can be cleaned up after a crash.
#[derive(Debug, PartialEq, Eq)]
pub struct StagedTemp {
    at: HomePath,
}

impl StagedTemp {
    #[expect(dead_code, reason = "TempJournal::stage is not implemented yet")]
    pub(crate) fn new(at: HomePath) -> Self {
        Self { at }
    }

    pub fn at(&self) -> &HomePath {
        &self.at
    }
}
