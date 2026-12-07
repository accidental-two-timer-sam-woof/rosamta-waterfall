//! `Done` builders for tests (feature `test-support`).

use super::{Done, SnapshotId};
use crate::ports::Observation;

impl Done {
    pub fn created_for_tests(result: Observation) -> Self {
        Self::Created { result }
    }

    pub fn replaced_for_tests(result: Observation, snapshot: u32) -> Self {
        Self::Replaced {
            result,
            snapshot: SnapshotId::new(snapshot),
            backup: None,
        }
    }

    pub fn deleted_for_tests(parent: Observation, snapshot: u32) -> Self {
        Self::Deleted {
            parent,
            snapshot: SnapshotId::new(snapshot),
        }
    }

    pub fn dir_created_for_tests(result: Observation) -> Self {
        Self::DirCreated { result }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::path::HomePath;
    use crate::ports::{EntryKind, FileId};

    #[test]
    fn done_builders_carry_observations_and_snapshots() {
        let at = HomePath::parse(".config/app").unwrap();
        let dir = Observation::present_for_tests(
            at.clone(),
            vec![],
            FileId::unix(1, 7),
            EntryKind::Directory,
        );
        assert!(
            matches!(Done::dir_created_for_tests(dir.clone()), Done::DirCreated { result } if result == dir)
        );

        let file = Observation::regular_for_tests(
            at.join("x").unwrap(),
            vec![FileId::unix(1, 7)],
            FileId::unix(1, 8),
            b"x",
            Some(0o644),
        );
        let Done::Replaced {
            snapshot, backup, ..
        } = Done::replaced_for_tests(file.clone(), 3)
        else {
            panic!("expected Replaced");
        };
        assert_eq!(snapshot.seq(), 3);
        assert!(backup.is_none());
        assert!(matches!(
            Done::deleted_for_tests(dir, 1),
            Done::Deleted { .. }
        ));
        assert!(matches!(
            Done::created_for_tests(file),
            Done::Created { .. }
        ));
    }
}
