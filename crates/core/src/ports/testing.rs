//! Observation builders for tests (feature `test-support`).

use super::{EntryKind, EntryState, FileId, Observation, Sha256, Version};
use crate::path::HomePath;

impl Observation {
    /// A missing target with no blocker.
    pub fn missing_for_tests(at: HomePath, parents: Vec<FileId>) -> Self {
        Self {
            at,
            parents,
            entry: EntryState::Missing { blocker: None },
        }
    }

    /// A regular file with `content` and `mode`.
    pub fn regular_for_tests(
        at: HomePath,
        parents: Vec<FileId>,
        id: FileId,
        content: &[u8],
        mode: Option<u32>,
    ) -> Self {
        Self {
            at,
            parents,
            entry: EntryState::Present {
                kind: EntryKind::Regular,
                id,
                version: Some(Version {
                    sha256: Sha256::digest(content),
                    mode,
                }),
            },
        }
    }

    /// An entry of `kind` other than a regular file.
    pub fn present_for_tests(
        at: HomePath,
        parents: Vec<FileId>,
        id: FileId,
        kind: EntryKind,
    ) -> Self {
        Self {
            at,
            parents,
            entry: EntryState::Present {
                kind,
                id,
                version: None,
            },
        }
    }
}
