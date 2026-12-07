//! The state file: format, loading, and commits (SDS §4.11, §5.10, C3).

mod store;
#[cfg(any(test, feature = "test-support"))]
mod testing;

use std::collections::BTreeMap;

use crate::layout::Layout;
use crate::name::{OutputName, Permissions};
use crate::path::HomePath;
use crate::ports::{
    BoundFs, FsError, FsObserve, Observation, PersistentId, Sha256, StagedTemp, SyncHook,
};

/// The records of the state file, keyed by target.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StateFile {
    records: BTreeMap<HomePath, ManagedOutputRecord>,
}

impl StateFile {
    /// Sorted by target.
    pub fn records(&self) -> impl Iterator<Item = &ManagedOutputRecord> {
        self.records.values()
    }

    pub fn get(&self, target: &HomePath) -> Option<&ManagedOutputRecord> {
        self.records.get(target)
    }

    /// Replaces the record with the same target.
    pub fn put(&mut self, record: ManagedOutputRecord) {
        self.records.insert(record.target.clone(), record);
    }

    pub fn remove(&mut self, target: &HomePath) -> bool {
        self.records.remove(target).is_some()
    }

    pub fn by_output(&self, name: &OutputName) -> Vec<&ManagedOutputRecord> {
        self.records().filter(|r| r.output == *name).collect()
    }

    /// The §5.10 JSON, sorted by target. Equal states are equal bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        store::to_bytes(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedOutputRecord {
    pub output: OutputName,
    pub target: HomePath,
    pub parent: PersistentId,
    /// O
    pub observed: ComparisonMetadata,
    /// D
    pub desired: ComparisonMetadata,
    pub forget_pending: bool,
}

/// §5.10
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComparisonMetadata {
    pub sha256: Sha256,
    pub mode: Option<Permissions>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StateLoadResult {
    Loaded(LoadedState),
    /// Corrupt per §5.10.
    Corrupt {
        reason: String,
        line: Option<u32>,
    },
    /// Written by a newer version.
    Newer {
        format: u64,
    },
    /// Read failed, a link on the path, or not a regular file.
    Unreadable(FsError),
}

/// A loaded state. When the file does not exist, `file` is empty and
/// `observation` is `Missing`.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedState {
    pub file: StateFile,
    pub observation: Observation,
}

/// Loads with `FsObserve` only, so previews can load the state too; a
/// commit needs a [`BoundFs`].
pub struct StateStore<'a> {
    fs: &'a dyn FsObserve,
    layout: &'a Layout,
    sync: &'a dyn SyncHook,
}

impl<'a> StateStore<'a> {
    pub fn new(fs: &'a dyn FsObserve, layout: &'a Layout, sync: &'a dyn SyncHook) -> Self {
        Self { fs, layout, sync }
    }

    pub fn load(&self) -> StateLoadResult {
        store::load(self)
    }

    /// Writes `new`; the replaced file must be `base` (A23). Returns the new
    /// base for the next commit in the same command.
    pub fn commit(
        &self,
        bound: &BoundFs<'_>,
        base: &LoadedState,
        new: &StateFile,
        temp: StagedTemp,
    ) -> Result<LoadedState, FsError> {
        store::commit(self, bound, base, new, temp)
    }

    pub fn path(&self) -> HomePath {
        self.layout.state_file()
    }
}
