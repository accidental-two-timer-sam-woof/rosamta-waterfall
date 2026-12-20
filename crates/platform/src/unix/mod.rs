//! The Linux and macOS filesystem adapter (SDS §3.3, §6).
//!
//! Every operation starts from the home directory handle opened at startup
//! and opens each directory with `openat(O_NOFOLLOW | O_DIRECTORY)`, so a
//! link among the parent directories is never followed (§6.1, ASM-05).

mod lock;
mod mutate;
mod read;
mod sys;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};

use rosamta_core::host::validate_unix_home_metadata;
use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    Content, DirEntry, EntryKind, EntryState, FileId, FileInspection, FsError, FsErrorKind,
    FsIdentity, FsObserve, InstanceToken, LocationKey, Observation, Prepared, StaleWhat, TreeEntry,
    TreeListing,
};
use rustix::fs::{Mode, OFlags};

use crate::host::{HomeInvalid, HomeReason};
use sys::{Chain, Child, Walk};

/// An observation, the content kept with it, and the held parents when
/// they all exist.
type Observed = (Observation, Option<Vec<u8>>, Option<Chain>);

/// The filesystem adapter for Linux and macOS. It implements every
/// filesystem port of `rosamta-core`.
#[derive(Debug)]
pub struct UnixFs {
    token: InstanceToken,
    home: OwnedFd,
    home_id: FileId,
    home_real: PathBuf,
    umask: u32,
}

impl UnixFs {
    /// Opens and holds `home`, then checks it (§6.1): an existing absolute
    /// directory, not the root, owned by the effective user, and not
    /// world-writable. `umask` is the process umask, read once at startup
    /// with [`crate::read_umask`]; new files get `0666` minus it (§6.4).
    pub fn open(home: &Path, umask: u32) -> Result<Self, HomeInvalid> {
        let invalid = |reason| HomeInvalid {
            home: home.to_path_buf(),
            reason,
        };
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        let fd = rustix::fs::openat(rustix::fs::CWD, home, flags, Mode::empty()).map_err(|e| {
            invalid(match e {
                rustix::io::Errno::NOENT => HomeReason::NotFound,
                rustix::io::Errno::NOTDIR => HomeReason::NotDirectory,
                e => HomeReason::Io(e.into()),
            })
        })?;
        let st = rustix::fs::fstat(&fd).map_err(|e| invalid(HomeReason::Io(e.into())))?;
        validate_unix_home_metadata(
            home,
            st.st_uid,
            rustix::process::geteuid().as_raw(),
            sys::mode_of(&st),
        )
        .map_err(|e| invalid(HomeReason::Rejected(e)))?;
        let home_real = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
        Ok(Self {
            token: InstanceToken::new(),
            home_id: sys::id_of(&st),
            home: fd,
            home_real,
            umask: umask & 0o777,
        })
    }

    /// The real path of home (`realpath`), recorded when it was opened.
    pub fn home_real(&self) -> &Path {
        &self.home_real
    }

    fn home(&self) -> BorrowedFd<'_> {
        self.home.as_fd()
    }

    fn walk_parents(&self, at: &HomePath) -> Result<Walk, FsError> {
        sys::walk_parents(self.home(), at)
    }

    /// Observes `at`, keeping the content of a regular file with `keep`.
    /// Also returns the held parents when they all exist.
    fn observe(&self, at: &HomePath, keep: Option<u64>) -> Result<Observed, FsError> {
        match self.walk_parents(at)? {
            Walk::Partial { chain, blocker } => {
                let observation = Observation {
                    at: at.clone(),
                    parents: chain.ids(),
                    entry: EntryState::Missing { blocker },
                };
                Ok((observation, None, None))
            }
            Walk::Found(chain) => {
                let (entry, content) =
                    sys::entry_state(chain.fd(self.home()), at.file_name(), at, keep)?;
                let observation = Observation {
                    at: at.clone(),
                    parents: chain.ids(),
                    entry,
                };
                Ok((observation, content, Some(chain)))
            }
        }
    }

    /// §6.3 step 1: walks from home to the parent of `at` and checks each
    /// level against `expected`.
    fn walk_expected(&self, at: &HomePath, expected: &[FileId]) -> Result<Chain, FsError> {
        let chain = match self.walk_parents(at)? {
            Walk::Found(chain) => chain,
            Walk::Partial { chain, .. } => {
                return Err(sys::stale(
                    StaleWhat::Parent {
                        depth: chain.dirs.len(),
                    },
                    at,
                ));
            }
        };
        let actual = chain.ids();
        for depth in 0..actual.len().max(expected.len()) {
            if actual.get(depth) != expected.get(depth) {
                return Err(sys::stale(StaleWhat::Parent { depth }, at));
            }
        }
        Ok(chain)
    }

    /// Creates the missing directories of `at` with `mode`, never
    /// following links, and returns `at` itself (§5.1). Existing
    /// directories keep their permissions.
    fn make_dirs(&self, at: &HomePath, mode: u32) -> Result<sys::Dir, FsError> {
        let mut current: Option<sys::Dir> = None;
        for prefix in at.ancestors_and_self() {
            let parent = current.as_ref().map_or(self.home(), |dir| dir.fd.as_fd());
            let name = prefix.file_name();
            let next = match sys::open_child_dir(parent, name, &prefix, at)? {
                Child::Dir(dir) => dir,
                Child::NotDir(_) => {
                    return Err(FsError::new(FsErrorKind::AlreadyExists, prefix.clone()));
                }
                Child::Missing => {
                    match rustix::fs::mkdirat(parent, name, sys::mode(mode)) {
                        Ok(()) | Err(rustix::io::Errno::EXIST) => {}
                        Err(e) => return Err(sys::os_error(e, &prefix)),
                    }
                    match sys::open_child_dir(parent, name, &prefix, at)? {
                        Child::Dir(dir) => dir,
                        _ => {
                            return Err(FsError::new(FsErrorKind::AlreadyExists, prefix.clone()));
                        }
                    }
                }
            };
            current = Some(next);
        }
        current.ok_or_else(|| FsError::new(FsErrorKind::NotFound, at.clone()))
    }

    /// `0666` minus the umask (§6.4).
    fn default_file_mode(&self) -> u32 {
        0o666 & !self.umask
    }
}

impl FsIdentity for UnixFs {
    fn instance(&self) -> &InstanceToken {
        &self.token
    }
}

/// Whether names in the directory behind `fd` are case-sensitive (§6.8).
#[cfg(target_os = "linux")]
fn case_sensitive_fd(fd: BorrowedFd<'_>) -> bool {
    /// `FS_CASEFOLD_FL` from `linux/fs.h`.
    const FS_CASEFOLD_FL: u32 = 0x4000_0000;
    match rustix::fs::ioctl_getflags(fd) {
        Ok(flags) => flags.bits() & FS_CASEFOLD_FL == 0,
        // File systems without inode flags are case-sensitive.
        Err(_) => true,
    }
}

/// Whether names in the directory behind `fd` are case-sensitive (§6.8).
#[cfg(target_vendor = "apple")]
fn case_sensitive_fd(fd: BorrowedFd<'_>) -> bool {
    use std::os::fd::AsRawFd;
    // SAFETY: `fd` is an open descriptor for the duration of the call, and
    // `fpathconf` only queries it.
    let answer = unsafe { libc::fpathconf(fd.as_raw_fd(), libc::_PC_CASE_SENSITIVE) };
    // A failed query falls back to the APFS default: case-insensitive.
    answer > 0
}

/// Whether names in the directory behind `fd` are case-sensitive (§6.8).
#[cfg(not(any(target_os = "linux", target_vendor = "apple")))]
fn case_sensitive_fd(_fd: BorrowedFd<'_>) -> bool {
    true
}

impl FsObserve for UnixFs {
    fn inspect(&self, at: &HomePath, content: Content) -> Result<FileInspection, FsError> {
        let keep = match content {
            Content::Keep { max_bytes } => Some(max_bytes),
            Content::Discard => None,
        };
        let (observation, content, _) = self.observe(at, keep)?;
        Ok(FileInspection {
            observation,
            content,
        })
    }

    fn list_dir(&self, at: &HomePath) -> Result<Vec<DirEntry>, FsError> {
        let (_, dir) = sys::walk_dir(self.home(), at)?;
        let mut entries = Vec::new();
        for name in sys::read_names(dir.fd.as_fd(), at)? {
            // An entry removed since the directory was read is left out.
            let Some(st) =
                sys::lstat_at(dir.fd.as_fd(), &name).map_err(|e| sys::os_error(e, at))?
            else {
                continue;
            };
            entries.push(DirEntry {
                name,
                kind: sys::kind_of(&st),
            });
        }
        Ok(entries)
    }

    fn location_key(&self, at: &HomePath) -> Result<LocationKey, FsError> {
        let home = self.home();
        let (existing, missing_from, deepest) = match self.walk_parents(at)? {
            Walk::Found(chain) => {
                let target = sys::lstat_at(chain.fd(home), at.file_name())
                    .map_err(|e| sys::os_error(e, at))?;
                let mut existing = chain.ids();
                if let Some(st) = target {
                    existing.push(sys::id_of(&st));
                    return Ok(LocationKey::new(existing, Vec::new()));
                }
                let deepest = case_sensitive_fd(chain.fd(home));
                (existing, at.depth() - 1, deepest)
            }
            Walk::Partial { chain, .. } => {
                let deepest = case_sensitive_fd(chain.fd(home));
                let existing = chain.ids();
                let from = existing.len();
                (existing, from, deepest)
            }
        };
        // New directories inherit the setting of the deepest existing one
        // (§6.2).
        let missing = at
            .components()
            .skip(missing_from)
            .map(|name| {
                if deepest {
                    name.to_owned()
                } else {
                    name.to_lowercase()
                }
            })
            .collect();
        Ok(LocationKey::new(existing, missing))
    }

    fn home_id(&self) -> Result<FileId, FsError> {
        Ok(self.home_id)
    }

    fn case_sensitive(&self, dir: &HomePath) -> Result<bool, FsError> {
        let (_, dir) = sys::walk_dir(self.home(), dir)?;
        Ok(case_sensitive_fd(dir.fd.as_fd()))
    }

    fn list_tree(&self, at: &HomePath) -> Result<TreeListing, FsError> {
        let (root, _, _) = self.observe(at, None)?;
        let (_chain, dir) = sys::walk_dir(self.home(), at)?;
        if root.id() != Some(dir.id) {
            return Err(sys::stale(StaleWhat::PathMoved, at));
        }
        let mut entries = BTreeMap::new();
        collect_tree(&dir, "", at, &mut entries)?;
        // §6.3 step 4: the path still leads to the directory just listed.
        match sys::walk_dir(self.home(), at) {
            Ok((_, again)) if again.id == dir.id => {}
            _ => return Err(sys::stale(StaleWhat::PathMoved, at)),
        }
        Ok(TreeListing { root, entries })
    }

    fn prepare_read<'a>(
        &'a self,
        at: &HomePath,
        max_bytes: u64,
    ) -> Result<Box<dyn Prepared<'a> + 'a>, FsError> {
        read::prepare(self, at, max_bytes)
    }
}

/// Lists every entry under `dir` through held handles, never following
/// links.
fn collect_tree(
    dir: &sys::Dir,
    prefix: &str,
    at: &HomePath,
    out: &mut BTreeMap<String, TreeEntry>,
) -> Result<(), FsError> {
    for name in sys::read_names(dir.fd.as_fd(), at)? {
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let Some(st) = sys::lstat_at(dir.fd.as_fd(), &name).map_err(|e| sys::os_error(e, at))?
        else {
            continue;
        };
        let kind = sys::kind_of(&st);
        out.insert(
            rel.clone(),
            TreeEntry {
                kind,
                id: sys::id_of(&st),
                size: sys::size_of_stat(&st),
                modified: sys::modified(&st),
                changed: sys::changed(&st),
            },
        );
        if kind == EntryKind::Directory {
            let child_at = at.join(&rel).unwrap_or_else(|_| at.clone());
            match sys::open_child_dir(dir.fd.as_fd(), &name, &child_at, at)? {
                Child::Dir(child) if child.id == sys::id_of(&st) => {
                    collect_tree(&child, &rel, at, out)?;
                }
                // Swapped while listing: the caller compares listings.
                _ => {
                    return Err(FsError::new(
                        FsErrorKind::Stale(StaleWhat::Identity),
                        child_at,
                    ));
                }
            }
        }
    }
    Ok(())
}
