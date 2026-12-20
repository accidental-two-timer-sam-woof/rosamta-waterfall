//! The Windows filesystem adapter (SDS §3.3, §6).
//!
//! Every operation starts from the home directory handle opened at startup
//! (without `FILE_SHARE_DELETE`, ASM-08) and opens each directory with
//! `FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS`, rejecting any
//! reparse point in the path and verifying the final path (§6.1, ASM-09).

mod lock;
mod mutate;
mod read;
mod security;
mod sys;

use std::collections::BTreeMap;
use std::io;
use std::os::windows::io::{AsHandle, BorrowedHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null;

use rosamta_core::host::HomeError;
use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    Content, DirEntry, EntryKind, EntryState, FileId, FileInspection, FsError, FsErrorKind,
    FsIdentity, FsObserve, InstanceToken, LocationKey, Observation, Prepared, StaleWhat, TreeEntry,
    TreeListing,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

use crate::host::{HomeInvalid, HomeReason};
use sys::{Chain, Child, Walk};

/// An observation, the content kept with it, and the held parents when they
/// all exist.
type Observed = (Observation, Option<Vec<u8>>, Option<Chain>);

/// The filesystem adapter for Windows. It implements every filesystem port of
/// `rosamta-core`.
#[derive(Debug)]
pub struct WindowsFs {
    token: InstanceToken,
    home: OwnedHandle,
    home_id: FileId,
    /// The `\\?\` final path of home, used for all internal Win32 calls (§6.1).
    home_extended: PathBuf,
    /// The normalized DOS path of home (`C:\...`), exposed by [`home_real`].
    home_real: PathBuf,
}

impl WindowsFs {
    /// Opens and holds `home`, then checks it (§6.1): an existing absolute
    /// directory, not a root, owned by the current user, and whose DACL does
    /// not grant write access to `Everyone` or `Users`.
    ///
    /// The home handle is held with `FILE_LIST_DIRECTORY` and without
    /// `FILE_SHARE_DELETE` (ASM-08). `_umask` is ignored on Windows (§6.4).
    pub fn open(home: &Path, _umask: u32) -> Result<Self, HomeInvalid> {
        let invalid = |reason| HomeInvalid {
            home: home.to_path_buf(),
            reason,
        };
        if !home.is_absolute() || home.parent().is_none() {
            return Err(invalid(HomeReason::Rejected(HomeError::RootHome)));
        }
        // Home itself and its ancestors may contain links (§6.1), so do not
        // pass `FILE_FLAG_OPEN_REPARSE_POINT` here.
        let handle = sys::create_file_w(
            home,
            FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | sys::READ_CONTROL_ACCESS,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            null(),
        )
        .map_err(|e| {
            invalid(if sys::is_not_found(e) {
                HomeReason::NotFound
            } else {
                HomeReason::Io(io::Error::from_raw_os_error(e as i32))
            })
        })?;
        let basic = sys::basic_info(handle.as_handle())
            .map_err(|e| invalid(HomeReason::Io(io::Error::from_raw_os_error(e as i32))))?;
        if basic.FileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err(invalid(HomeReason::NotDirectory));
        }
        security::validate_home_security(handle.as_handle()).map_err(invalid)?;
        let home_extended = sys::final_path(handle.as_handle())
            .map_err(|e| invalid(HomeReason::Io(io::Error::from_raw_os_error(e as i32))))?;
        let home_real = sys::strip_extended_prefix(&home_extended);
        let home_id = sys::file_id_of(handle.as_handle())
            .map_err(|e| invalid(HomeReason::Io(io::Error::from_raw_os_error(e as i32))))?;
        Ok(Self {
            token: InstanceToken::new(),
            home: handle,
            home_id,
            home_extended,
            home_real,
        })
    }

    /// The real path of home (`GetFinalPathNameByHandleW` without `\\?\`),
    /// recorded when it was opened (§6.1).
    pub fn home_real(&self) -> &Path {
        &self.home_real
    }

    fn home(&self) -> BorrowedHandle<'_> {
        self.home.as_handle()
    }

    fn home_path(&self) -> &Path {
        &self.home_extended
    }

    fn walk_parents(&self, at: &HomePath) -> Result<Walk, FsError> {
        sys::walk_parents(self.home_path(), at)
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
                    sys::entry_state(chain.path(self.home_path()), at.file_name(), at, keep)?;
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

    /// Creates the missing directories of `at`, never following reparse
    /// points, and returns `at` itself (§5.1, §6.4). Existing directories keep
    /// their ACL.
    fn make_dirs(&self, at: &HomePath, private: bool) -> Result<sys::Dir, FsError> {
        let mut current: Option<sys::Dir> = None;
        for prefix in at.ancestors_and_self() {
            let parent_path = current
                .as_ref()
                .map_or(self.home_path(), |dir| dir.path.as_path())
                .to_path_buf();
            let name = prefix.file_name();
            let next = match sys::open_child_dir(&parent_path, name, &prefix, at)? {
                Child::Dir(dir) => dir,
                Child::NotDir(_) => {
                    return Err(FsError::new(FsErrorKind::AlreadyExists, prefix.clone()));
                }
                Child::Missing => {
                    let target = sys::extended_child(&parent_path, name);
                    let wide = sys::to_wide(target.as_os_str());
                    let priv_sec = if private {
                        Some(security::PrivateSecurity::new(&prefix)?)
                    } else {
                        None
                    };
                    let sa = priv_sec
                        .as_ref()
                        .map_or(null(), security::PrivateSecurity::as_ptr);
                    // SAFETY: `wide` is null-terminated and `sa` is null or valid.
                    let ok = unsafe { CreateDirectoryW(wide.as_ptr(), sa) };
                    if ok == 0 {
                        let err = sys::last_error();
                        if !sys::is_exists(err) {
                            return Err(sys::os_error(err, &prefix));
                        }
                    }
                    match sys::open_child_dir(&parent_path, name, &prefix, at)? {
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
}

impl FsIdentity for WindowsFs {
    fn instance(&self) -> &InstanceToken {
        &self.token
    }
}

impl FsObserve for WindowsFs {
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
        let (_, dir) = sys::walk_dir(self.home_path(), at)?;
        let mut entries = Vec::new();
        for name in sys::read_names(&dir.path, at)? {
            let Some(meta) = sys::stat_at(&dir.path, &name).map_err(|e| sys::os_error(e, at))?
            else {
                continue;
            };
            entries.push(DirEntry {
                name,
                kind: meta.kind,
            });
        }
        Ok(entries)
    }

    fn location_key(&self, at: &HomePath) -> Result<LocationKey, FsError> {
        let home = self.home();
        let home_path = self.home_path();
        let (existing, missing_from, deepest) = match self.walk_parents(at)? {
            Walk::Found(chain) => {
                let target = sys::stat_at(chain.path(home_path), at.file_name())
                    .map_err(|e| sys::os_error(e, at))?;
                let mut existing = chain.ids();
                if let Some(meta) = target {
                    existing.push(meta.id);
                    return Ok(LocationKey::new(existing, Vec::new()));
                }
                let deepest = sys::case_sensitive_handle(chain.handle(home));
                (existing, at.depth() - 1, deepest)
            }
            Walk::Partial { chain, .. } => {
                let deepest = sys::case_sensitive_handle(chain.handle(home));
                let existing = chain.ids();
                let from = existing.len();
                (existing, from, deepest)
            }
        };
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
        let (_, dir) = sys::walk_dir(self.home_path(), dir)?;
        Ok(sys::case_sensitive_handle(dir.handle.as_handle()))
    }

    fn list_tree(&self, at: &HomePath) -> Result<TreeListing, FsError> {
        let (root, _, _) = self.observe(at, None)?;
        let (_chain, dir) = sys::walk_dir(self.home_path(), at)?;
        if root.id() != Some(dir.id) {
            return Err(sys::stale(StaleWhat::PathMoved, at));
        }
        let mut entries = BTreeMap::new();
        collect_tree(&dir, "", at, &mut entries)?;
        // §6.3 step 4: the path still leads to the directory just listed.
        match sys::walk_dir(self.home_path(), at) {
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

/// Lists every entry under `dir` through held handles, never following reparse
/// points.
fn collect_tree(
    dir: &sys::Dir,
    prefix: &str,
    at: &HomePath,
    out: &mut BTreeMap<String, TreeEntry>,
) -> Result<(), FsError> {
    for name in sys::read_names(&dir.path, at)? {
        let rel = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let Some(handle) = sys::open_meta(&dir.path, &name).map_err(|e| sys::os_error(e, at))?
        else {
            continue;
        };
        let kind = sys::kind_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        let id = sys::file_id_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        let basic = sys::basic_info(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        let std_info = sys::standard_info(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        drop(handle);

        out.insert(
            rel.clone(),
            TreeEntry {
                kind,
                id,
                size: std_info.EndOfFile.max(0) as u64,
                modified: sys::filetime_to_system_time(basic.LastWriteTime),
                changed: sys::filetime_to_system_time(basic.ChangeTime),
            },
        );
        if kind == EntryKind::Directory {
            let child_at = at.join(&rel).unwrap_or_else(|_| at.clone());
            match sys::open_child_dir(&dir.path, &name, &child_at, at)? {
                Child::Dir(child) if child.id == id => {
                    collect_tree(&child, &rel, at, out)?;
                }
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
