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
    #[allow(dead_code, reason = "TempJournal::stage will call it")]
    pub(crate) fn new(at: HomePath) -> Self {
        Self { at }
    }

    /// A name that skips the journal, for adapter tests such as the
    /// `FsMutate` conformance suite.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_tests(at: HomePath) -> Self {
        Self::new(at)
    }

    pub fn at(&self) -> &HomePath {
        &self.at
    }
}
