//! `StateFile` and `LoadedState` builders for tests (feature
//! `test-support`).

use super::{LoadedState, ManagedOutputRecord, StateFile};
use crate::path::HomePath;
use crate::ports::Observation;

impl StateFile {
    pub fn from_records(records: impl IntoIterator<Item = ManagedOutputRecord>) -> Self {
        let mut file = Self::default();
        for record in records {
            file.put(record);
        }
        file
    }
}

impl LoadedState {
    /// The state of a missing state file at `at`.
    pub fn empty_for_tests(at: HomePath) -> Self {
        Self {
            file: StateFile::default(),
            observation: Observation::missing_for_tests(at, Vec::new()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::name::OutputName;
    use crate::ports::{PersistentId, Sha256};
    use crate::state::ComparisonMetadata;

    #[test]
    fn state_builders_key_records_by_target() {
        let meta = ComparisonMetadata {
            sha256: Sha256::digest(b"x"),
            mode: None,
        };
        let name: OutputName = "ssh-config".parse().unwrap();
        let record = |target: &str| ManagedOutputRecord {
            output: name.clone(),
            target: HomePath::parse(target).unwrap(),
            parent: PersistentId {
                volume: None,
                file: 0x2f1,
            },
            observed: meta,
            desired: meta,
            forget_pending: false,
        };
        let file =
            StateFile::from_records([record(".ssh/config"), record(".ssh/config"), record(".b")]);
        assert_eq!(file.records().count(), 2);
        assert_eq!(file.by_output(&name).len(), 2);

        let at = HomePath::parse(".local/state/rosamta/state.json").unwrap();
        let loaded = LoadedState::empty_for_tests(at.clone());
        assert_eq!(loaded.observation.at, at);
        assert_eq!(loaded.observation.kind(), None);
        assert_eq!(loaded.file.records().count(), 0);
    }
}
