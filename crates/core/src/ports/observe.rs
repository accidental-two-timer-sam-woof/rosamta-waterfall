//! File identities, observations, and location keys (SDS §4.10, §6.2, §6.3).

use std::collections::BTreeMap;
use std::fmt;
use std::time::SystemTime;

use sha2::Digest;

use crate::path::HomePath;

/// A file identity that is valid within one run (ASM-04): `st_dev` plus
/// `st_ino` on Linux and macOS, the volume serial number plus the 128-bit
/// file ID on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId {
    device: u64,
    file: u128,
    persistent_volume: bool,
}

impl FileId {
    /// Built by the Linux and macOS adapters from `st_dev` and `st_ino`.
    pub const fn unix(dev: u64, ino: u64) -> Self {
        Self {
            device: dev,
            file: ino as u128,
            persistent_volume: false,
        }
    }

    /// Built by the Windows adapter from the volume serial number and the
    /// 128-bit file ID.
    pub const fn windows(volume_serial: u64, file_id: u128) -> Self {
        Self {
            device: volume_serial,
            file: file_id,
            persistent_volume: true,
        }
    }

    /// The part written to the state file (§5.10). Linux and macOS leave out
    /// `st_dev` (ASM-15).
    pub fn persistent(&self) -> PersistentId {
        PersistentId {
            volume: self.persistent_volume.then_some(self.device),
            file: self.file,
        }
    }

    /// Whether both files are on the same file system (§6.5).
    pub fn same_device(&self, other: &FileId) -> bool {
        self.device == other.device
    }
}

/// The identity stored in the state file and the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PersistentId {
    pub volume: Option<u64>,
    pub file: u128,
}

/// A SHA-256 digest.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sha256([u8; 32]);

impl Sha256 {
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The digest of `data`.
    pub fn digest(data: &[u8]) -> Self {
        Self(sha2::Sha256::digest(data).into())
    }

    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Lowercase hexadecimal, as in the state file (§5.10).
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{b:02x}")).collect()
    }
}

impl fmt::Debug for Sha256 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Sha256({})", self.to_hex())
    }
}

/// The version of a regular file. `mode` holds the actual permission bits
/// and has a value only on Linux and macOS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Version {
    pub sha256: Sha256,
    pub mode: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntryKind {
    Regular,
    Directory,
    Symlink,
    Other(OtherKind),
}

/// `ReparsePoint` is any reparse point other than `IO_REPARSE_TAG_SYMLINK`
/// (§6.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OtherKind {
    Fifo,
    Device,
    Socket,
    ReparsePoint,
}

/// An observation of one path (§6.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub at: HomePath,
    /// Each existing directory from home down to the parent.
    pub parents: Vec<FileId>,
    pub entry: EntryState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryState {
    /// The target does not exist. When `parents` is shorter than the path,
    /// a parent directory is missing too. `blocker` is a level before the
    /// first missing one that exists but is not a directory (nor a link).
    Missing {
        blocker: Option<(HomePath, EntryKind)>,
    },
    /// `version` is set only for regular files.
    Present {
        kind: EntryKind,
        id: FileId,
        version: Option<Version>,
    },
}

impl Observation {
    /// The expected observation of `name` inside `created`, a directory
    /// that this batch created (§4.10). Returns `None` when `created` is
    /// not an existing directory or `name` is not a valid component.
    pub fn under(created: &Observation, name: &str) -> Option<Observation> {
        let EntryState::Present {
            kind: EntryKind::Directory,
            id,
            ..
        } = created.entry
        else {
            return None;
        };
        let mut parents = created.parents.clone();
        parents.push(id);
        Some(Observation {
            at: created.at.join(name).ok()?,
            parents,
            entry: EntryState::Missing { blocker: None },
        })
    }

    /// The kind of the target, or `None` when it is missing.
    pub fn kind(&self) -> Option<EntryKind> {
        match self.entry {
            EntryState::Missing { .. } => None,
            EntryState::Present { kind, .. } => Some(kind),
        }
    }

    /// The identity of the target, or `None` when it is missing.
    pub fn id(&self) -> Option<FileId> {
        match self.entry {
            EntryState::Missing { .. } => None,
            EntryState::Present { id, .. } => Some(id),
        }
    }

    /// The version of a regular file.
    pub fn version(&self) -> Option<Version> {
        match self.entry {
            EntryState::Missing { .. } => None,
            EntryState::Present { version, .. } => version,
        }
    }
}

/// The result of [`FsObserve::inspect`](super::FsObserve::inspect).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInspection {
    pub observation: Observation,
    pub content: Option<Vec<u8>>,
}

/// Whether the content of a regular file is kept. With `Keep`, a file
/// larger than `max_bytes` fails with `FsErrorKind::TooLarge` and is not
/// read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content {
    Keep { max_bytes: u64 },
    Discard,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DirEntry {
    pub name: String,
    pub kind: EntryKind,
}

/// Every entry under a directory, without following links (§4.16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeListing {
    pub root: Observation,
    /// Keyed by the `/`-separated path relative to the root.
    pub entries: BTreeMap<String, TreeEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub kind: EntryKind,
    pub id: FileId,
    pub size: u64,
    pub modified: SystemTime,
    /// `st_ctime` on Linux and macOS, `ChangeTime` on Windows.
    pub changed: SystemTime,
}

impl TreeListing {
    /// The relative paths that differ: present on one side only, or with a
    /// different kind, identity, size, or either time.
    pub fn differences(&self, other: &TreeListing) -> Vec<String> {
        let mut out: Vec<String> = self
            .entries
            .iter()
            .filter(|(path, entry)| other.entries.get(*path) != Some(entry))
            .map(|(path, _)| path.clone())
            .collect();
        out.extend(
            other
                .entries
                .keys()
                .filter(|path| !self.entries.contains_key(*path))
                .cloned(),
        );
        out.sort();
        out
    }
}

/// A file that a management or initialization command created, modified,
/// or removed (§4.8, §4.16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub at: HomePath,
    pub kind: ChangeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Created,
    Modified,
    Removed,
}

/// A location key (§6.2): the identities of the existing part of a path,
/// from home down, followed by the names of the missing part.
///
/// Whether names are lowercased is decided when the key is built, from
/// whether each directory is case-sensitive.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LocationKey {
    existing: Vec<FileId>,
    missing: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    Same,
    /// `self` contains `other`.
    Ancestor,
    /// `other` contains `self`.
    Descendant,
    Unrelated,
}

impl LocationKey {
    /// Built by the adapters: `existing` holds the identity of each existing
    /// component below home, `missing` the names after the deepest one.
    pub fn new(existing: Vec<FileId>, missing: Vec<String>) -> Self {
        Self { existing, missing }
    }

    /// Compares the two keys part by part, identities first and then
    /// names. Keys are the same when every part is equal; one key is the
    /// ancestor of another when its parts are a proper prefix of the
    /// other's. An existing component and a missing one never match.
    pub fn relation(&self, other: &LocationKey) -> Relation {
        let mine = self.parts();
        let theirs = other.parts();
        if !mine.zip(theirs).all(|(a, b)| a == b) {
            return Relation::Unrelated;
        }
        let (mine_len, theirs_len) = (self.len(), other.len());
        match mine_len.cmp(&theirs_len) {
            std::cmp::Ordering::Equal => Relation::Same,
            std::cmp::Ordering::Less => Relation::Ancestor,
            std::cmp::Ordering::Greater => Relation::Descendant,
        }
    }

    fn parts(&self) -> impl Iterator<Item = KeyPart<'_>> {
        let ids = self.existing.iter().map(KeyPart::Id);
        let names = self.missing.iter().map(|n| KeyPart::Name(n));
        ids.chain(names)
    }

    fn len(&self) -> usize {
        self.existing.len() + self.missing.len()
    }
}

/// One component of a [`LocationKey`].
#[derive(PartialEq, Eq)]
enum KeyPart<'a> {
    Id(&'a FileId),
    Name(&'a str),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u64) -> FileId {
        FileId::unix(1, n)
    }

    fn key(existing: &[u64], missing: &[&str]) -> LocationKey {
        LocationKey::new(
            existing.iter().map(|n| id(*n)).collect(),
            missing.iter().map(|s| (*s).to_owned()).collect(),
        )
    }

    #[test]
    fn location_relations_compare_identities_then_names() {
        let cases = [
            // Same: all identities, all names, or a mix.
            (key(&[1, 2], &[]), key(&[1, 2], &[]), Relation::Same),
            (
                key(&[1], &["a", "b"]),
                key(&[1], &["a", "b"]),
                Relation::Same,
            ),
            // Ancestor and descendant, through identities and through names.
            (key(&[1], &[]), key(&[1, 2], &[]), Relation::Ancestor),
            (key(&[1, 2], &[]), key(&[1], &[]), Relation::Descendant),
            (key(&[1, 2], &[]), key(&[1, 2], &["a"]), Relation::Ancestor),
            (
                key(&[1, 2], &["a", "b"]),
                key(&[1, 2], &["a"]),
                Relation::Descendant,
            ),
            (
                key(&[1], &["a"]),
                key(&[1], &["a", "b"]),
                Relation::Ancestor,
            ),
            // Different identities or names.
            (key(&[1, 2], &[]), key(&[1, 3], &[]), Relation::Unrelated),
            (key(&[1], &["a"]), key(&[1], &["b"]), Relation::Unrelated),
            (key(&[1], &["a"]), key(&[1], &["A"]), Relation::Unrelated),
            (key(&[1, 2], &[]), key(&[1], &["x"]), Relation::Unrelated),
            (
                key(&[1], &["x", "y"]),
                key(&[1, 5], &["y"]),
                Relation::Unrelated,
            ),
            // The first component differs.
            (key(&[1], &[]), key(&[2], &["a"]), Relation::Unrelated),
        ];
        for (a, b, want) in cases {
            assert_eq!(a.relation(&b), want, "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn identities_on_different_devices_differ() {
        let a = LocationKey::new(vec![FileId::unix(1, 7)], vec![]);
        let b = LocationKey::new(vec![FileId::unix(2, 7)], vec![]);
        assert_eq!(a.relation(&b), Relation::Unrelated);
    }

    #[test]
    fn relation_is_symmetric_in_direction() {
        let parent = key(&[1, 2], &["a"]);
        let child = key(&[1, 2], &["a", "b"]);
        assert_eq!(parent.relation(&child), Relation::Ancestor);
        assert_eq!(child.relation(&parent), Relation::Descendant);
    }
}
