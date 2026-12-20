//! Operations that change files: `FsMutate` (SDS §4.10, §6.3–§6.5).

use std::borrow::Cow;
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::{AsHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::sync::atomic::{AtomicU64, Ordering};

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    Applied, BindProof, CaptureInfo, EntryKind, EntryState, Executed, FileId, FsError, FsErrorKind,
    FsMutate, FsOp, HeldDir, NewMode, Observation, OpOutcome, PersistentId, Prepared, SecurityInfo,
    Sha256, Source, StagedTemp, StaleWhat, TreeListing, Version, WorkDir, is_temp_name,
};
use sha2::Digest;
use windows_sys::Win32::Foundation::ERROR_NOT_SAME_DEVICE;
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateDirectoryW, FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_WRITE,
    FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_ALWAYS, OPEN_EXISTING,
};

use super::WindowsFs;
use super::security;
use super::sys::{self, Chain, Child, Dir, EntryMeta, Walk};

/// Sequence number for temporary names, shared across all adapters in the
/// process.
static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

const COPY_CHUNK: usize = 64 * 1024;

/// How `confirm` undoes an operation when the path moved (§6.3 step 5).
/// On Windows, held directory handles without `FILE_SHARE_DELETE` prevent
/// parent renames (ASM-08), so undo is only a fallback safety net.
enum Undo {
    Irreversible,
    Delete {
        dir_path: PathBuf,
        name: String,
        id: FileId,
    },
}

impl Undo {
    fn run(&self) -> bool {
        match self {
            Self::Irreversible => false,
            Self::Delete { dir_path, name, id } => delete_if_id(dir_path, name, *id),
        }
    }
}

/// Deletes `name` in `dir_path` through `FileDispositionInfo` only if its
/// identity still equals `id`.
fn delete_if_id(dir_path: &Path, name: &str, id: FileId) -> bool {
    let path = sys::extended_child(dir_path, name);
    let Ok(handle) = sys::create_file_w(
        &path,
        sys::DELETE_ACCESS | FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        OPEN_EXISTING,
        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
        null(),
    ) else {
        return false;
    };
    if sys::file_id_of(handle.as_handle()).ok() != Some(id) {
        return false;
    }
    sys::set_delete_on_close(handle.as_handle()).is_ok()
}

/// What the target must be after the operation.
enum After {
    Present {
        id: FileId,
        version: Option<Version>,
    },
    Missing,
}

/// What `execute` did, and what `confirm` needs to check.
struct Effect {
    at: HomePath,
    parents: Vec<FileId>,
    also: Option<(HomePath, Vec<FileId>)>,
    after: After,
    outcome: OpOutcome,
    undo: Undo,
}

impl Effect {
    fn new(expect: &Observation, after: After, undo: Undo) -> Self {
        Self {
            at: expect.at.clone(),
            parents: expect.parents.clone(),
            also: None,
            after,
            outcome: OpOutcome::new(expect.clone()),
            undo,
        }
    }
}

/// Checks `name` in `dir_path` against kind, identity, and (for regular files)
/// version (§6.3 step 2).
fn verify(
    dir_path: &Path,
    name: &str,
    kind: EntryKind,
    id: FileId,
    version: Option<Version>,
    at: &HomePath,
) -> Result<Result<(), StaleWhat>, FsError> {
    let Some(meta) = sys::stat_at(dir_path, name).map_err(|e| sys::os_error(e, at))? else {
        return Ok(Err(StaleWhat::Identity));
    };
    if meta.kind != kind {
        return Ok(Err(StaleWhat::Kind));
    }
    if meta.id != id {
        return Ok(Err(StaleWhat::Identity));
    }
    if version.is_some() {
        let (state, _) = sys::entry_state(dir_path, name, at, None)?;
        match state {
            EntryState::Present {
                id: now,
                version: v,
                ..
            } if now == id && v == version => {}
            _ => return Ok(Err(StaleWhat::Version)),
        }
    }
    Ok(Ok(()))
}

fn same_dir(temp: &StagedTemp, at: &HomePath) -> Result<(), FsError> {
    if temp.at().parent() == at.parent() {
        Ok(())
    } else {
        Err(sys::os_error(ERROR_NOT_SAME_DEVICE, at))
    }
}

fn not_regular(kind: EntryKind, at: &HomePath) -> FsError {
    FsError::new(FsErrorKind::NotRegular(kind), at.clone())
}

fn present(meta: Option<EntryMeta>, at: &HomePath) -> Result<EntryMeta, FsError> {
    meta.ok_or_else(|| FsError::new(FsErrorKind::NotFound, at.clone()))
}

/// Creates a new temporary file (`CREATE_NEW`), optionally applies an explicit
/// DACL BEFORE writing content (§6.4, ASM-19), writes `bytes`, flushes it
/// (`FlushFileBuffers`), and returns the open `File` (with `DELETE` access for
/// `FileRenameInfoEx`), its `FileId`, and its `Version`.
fn write_temp(
    dir_path: &Path,
    name: &str,
    bytes: &[u8],
    dacl: Option<&[u8]>,
    at: &HomePath,
) -> Result<(File, FileId, Version), FsError> {
    let path = sys::extended_child(dir_path, name);
    let handle = sys::create_file_w(
        &path,
        FILE_GENERIC_WRITE | sys::DELETE_ACCESS | FILE_READ_ATTRIBUTES | sys::WRITE_DAC_ACCESS,
        FILE_SHARE_READ,
        CREATE_NEW,
        FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
        null(),
    )
    .map_err(|e| sys::os_error(e, at))?;
    let mut file = File::from(handle);
    let written = (|| {
        if let Some(dacl_bytes) = dacl
            && !dacl_bytes.is_empty()
        {
            security::apply_dacl(file.as_handle(), dacl_bytes, at)?;
        }
        file.write_all(bytes).map_err(|e| sys::io_error(&e, at))?;
        sys::flush_handle(file.as_handle()).map_err(|e| sys::os_error(e, at))?;
        let id = sys::file_id_of(file.as_handle()).map_err(|e| sys::os_error(e, at))?;
        Ok((
            id,
            Version {
                sha256: Sha256::digest(bytes),
                mode: None,
            },
        ))
    })();
    match written {
        Ok((id, version)) => Ok((file, id, version)),
        Err(e) => {
            let _ = sys::set_delete_on_close(file.as_handle());
            Err(e)
        }
    }
}

/// Holds an open existing target file or symlink during `ReplaceFile` or
/// `RestoreLink`, blocking writes (`FILE_SHARE_READ | FILE_SHARE_DELETE`)
/// while allowing `FILE_RENAME_FLAG_POSIX_SEMANTICS` (§6.3, ASM-24).
struct HeldTarget {
    _handle: OwnedHandle,
    explicit_dacl: Option<Vec<u8>>,
}

/// Opens an existing target (`Regular` or `Symlink`) with `share`, verifies
/// its kind, identity, and (for regular files) SHA-256 version, and optionally
/// reads its explicit DACL.
fn open_and_verify_target(
    dir_path: &Path,
    name: &str,
    meta: &EntryMeta,
    version: Option<Version>,
    share: u32,
    read_dacl: bool,
    at: &HomePath,
) -> Result<HeldTarget, FsError> {
    match meta.kind {
        EntryKind::Regular => {
            let handle = match sys::open_read_file(dir_path, name, share) {
                Ok(h) => h,
                Err(e) if sys::is_not_found(e) => return Err(sys::stale(StaleWhat::Identity, at)),
                Err(e) => return Err(sys::os_error(e, at)),
            };
            let opened_kind = sys::kind_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
            if opened_kind != EntryKind::Regular {
                return Err(sys::stale(StaleWhat::Kind, at));
            }
            let opened_id =
                sys::file_id_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
            if opened_id != meta.id {
                return Err(sys::stale(StaleWhat::Identity, at));
            }
            let explicit_dacl = if read_dacl {
                security::read_explicit_dacl(handle.as_handle(), at)?
            } else {
                None
            };
            let mut file = File::from(handle);
            let hashed = sys::hash_file(&mut file, None, at)?;
            let actual_version = Version {
                sha256: hashed.sha256,
                mode: None,
            };
            if version.is_some() && Some(actual_version) != version {
                return Err(sys::stale(StaleWhat::Version, at));
            }
            Ok(HeldTarget {
                _handle: OwnedHandle::from(file),
                explicit_dacl,
            })
        }
        EntryKind::Symlink => {
            let path = sys::extended_child(dir_path, name);
            let handle = match sys::create_file_w(
                &path,
                FILE_READ_ATTRIBUTES,
                share,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                null(),
            ) {
                Ok(h) => h,
                Err(e) if sys::is_not_found(e) => return Err(sys::stale(StaleWhat::Identity, at)),
                Err(e) => return Err(sys::os_error(e, at)),
            };
            let opened_kind = sys::kind_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
            if opened_kind != EntryKind::Symlink {
                return Err(sys::stale(StaleWhat::Kind, at));
            }
            let opened_id =
                sys::file_id_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
            if opened_id != meta.id {
                return Err(sys::stale(StaleWhat::Identity, at));
            }
            Ok(HeldTarget {
                _handle: handle,
                explicit_dacl: None,
            })
        }
        other => Err(not_regular(other, at)),
    }
}

impl WindowsFs {
    /// §6.3 steps 1 and 2: walks from home, checks every parent, and checks
    /// the target against `expect`.
    fn check(&self, expect: &Observation) -> Result<(Chain, Option<EntryMeta>), FsError> {
        let at = &expect.at;
        let chain = self.walk_expected(at, &expect.parents)?;
        let dir_path = chain.path(self.home_path());
        let meta = sys::stat_at(dir_path, at.file_name()).map_err(|e| sys::os_error(e, at))?;
        match (&expect.entry, &meta) {
            (EntryState::Missing { .. }, None) => {}
            (EntryState::Missing { .. }, Some(_)) => {
                return Err(sys::stale(StaleWhat::Occupied, at));
            }
            (EntryState::Present { .. }, None) => {
                return Err(sys::stale(StaleWhat::Identity, at));
            }
            (EntryState::Present { kind, id, version }, Some(_)) => {
                if let Err(what) = verify(dir_path, at.file_name(), *kind, *id, *version, at)? {
                    return Err(sys::stale(what, at));
                }
            }
        }
        Ok((chain, meta))
    }

    /// Reads the bytes to write. A snapshot is verified against its SHA-256
    /// while reading (§6.6).
    fn source_bytes<'s>(&self, source: &Source<'s>) -> Result<Cow<'s, [u8]>, FsError> {
        let copy = match source {
            Source::Bytes(bytes) => return Ok(Cow::Borrowed(bytes)),
            Source::Snapshot { copy } => *copy,
        };
        let at = &copy.at;
        let (chain, meta) = self.check(copy)?;
        let meta = present(meta, at)?;
        if meta.kind != EntryKind::Regular {
            return Err(sys::stale(StaleWhat::Kind, at));
        }
        let dir_path = chain.path(self.home_path());
        let handle = sys::open_read_file(
            dir_path,
            at.file_name(),
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        )
        .map_err(|e| sys::os_error(e, at))?;
        let opened_id = sys::file_id_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        if opened_id != meta.id {
            return Err(sys::stale(StaleWhat::Identity, at));
        }
        let mut file = File::from(handle);
        let read = sys::hash_file(&mut file, Some(u64::MAX), at)?;
        if Some(read.sha256) != copy.version().map(|v| v.sha256) {
            return Err(sys::stale(StaleWhat::Version, at));
        }
        Ok(Cow::Owned(read.content.unwrap_or_default()))
    }

    fn create_file(
        &self,
        expect: &Observation,
        content: &Source<'_>,
        mode: &NewMode,
        temp: &StagedTemp,
    ) -> Result<Effect, FsError> {
        let at = &expect.at;
        same_dir(temp, at)?;
        let (chain, _) = self.check(expect)?;
        let bytes = self.source_bytes(content)?;
        let dacl = match mode {
            NewMode::Restore(security) => security.dacl(),
            NewMode::Declared(_) | NewMode::KeepExisting | NewMode::Default => None,
        };
        let dir_path = chain.path(self.home_path());
        let dir_handle = chain.handle(self.home());
        let (name, temp_name) = (at.file_name(), temp.at().file_name());
        let (temp_file, id, version) = write_temp(dir_path, temp_name, &bytes, dacl, at)?;

        // §6.3 table: `FileRenameInfoEx` without `REPLACE_IF_EXISTS` (ASM-24),
        // falling back to `MoveFileExW` without `REPLACE_EXISTING` (ASM-16).
        match sys::rename_info_ex(temp_file.as_handle(), dir_handle, name, 0) {
            Ok(()) => drop(temp_file),
            Err(e) if sys::is_exists(e) => {
                let _ = sys::set_delete_on_close(temp_file.as_handle());
                drop(temp_file);
                return Err(FsError::new(FsErrorKind::AlreadyExists, at.clone()));
            }
            Err(e) if sys::is_unsupported(e) => {
                drop(temp_file);
                let from = sys::extended_child(dir_path, temp_name);
                let to = sys::extended_child(dir_path, name);
                if let Err(e) = sys::move_file_ex(&from, &to, false) {
                    sys::delete_file_w(&from);
                    return Err(sys::os_error(e, at));
                }
            }
            Err(e) => {
                let _ = sys::set_delete_on_close(temp_file.as_handle());
                drop(temp_file);
                return Err(sys::os_error(e, at));
            }
        }

        let undo = Undo::Delete {
            dir_path: dir_path.to_path_buf(),
            name: name.to_owned(),
            id,
        };
        let after = After::Present {
            id,
            version: Some(version),
        };
        let mut effect = Effect::new(expect, after, undo);
        effect.outcome.written = Some(version);
        Ok(effect)
    }

    fn replace_file(
        &self,
        expect: &Observation,
        content: &Source<'_>,
        mode: &NewMode,
        temp: &StagedTemp,
    ) -> Result<Effect, FsError> {
        let at = &expect.at;
        same_dir(temp, at)?;
        let (chain, meta) = self.check(expect)?;
        let Some(meta) = meta else {
            return self.create_file(expect, content, mode, temp);
        };
        if !matches!(meta.kind, EntryKind::Regular | EntryKind::Symlink) {
            return Err(not_regular(meta.kind, at));
        }
        let bytes = self.source_bytes(content)?;
        let dir_path = chain.path(self.home_path());
        let dir_handle = chain.handle(self.home());
        let (name, temp_name) = (at.file_name(), temp.at().file_name());

        // §6.3 table: hold the target without `FILE_SHARE_WRITE` while
        // verifying its identity and version, and while replacing it via
        // `FileRenameInfoEx` (ASM-24).
        let read_dacl = matches!(mode, NewMode::KeepExisting) && meta.kind == EntryKind::Regular;
        let held_target = open_and_verify_target(
            dir_path,
            name,
            &meta,
            expect.version(),
            FILE_SHARE_READ | FILE_SHARE_DELETE,
            read_dacl,
            at,
        )?;
        let dacl_owned = match mode {
            NewMode::KeepExisting => held_target.explicit_dacl.as_deref(),
            NewMode::Restore(security) => security.dacl(),
            NewMode::Declared(_) | NewMode::Default => None,
        };

        let (temp_file, new_id, version) = write_temp(dir_path, temp_name, &bytes, dacl_owned, at)?;

        let flags = sys::FILE_RENAME_FLAG_REPLACE_IF_EXISTS | sys::FILE_RENAME_FLAG_POSIX_SEMANTICS;
        match sys::rename_info_ex(temp_file.as_handle(), dir_handle, name, flags) {
            Ok(()) => {
                drop(temp_file);
                drop(held_target);
            }
            // Volume does not support `FileRenameInfoEx` (FAT32, exFAT, etc.):
            // verify with `FILE_SHARE_READ` only, close, and `MoveFileExW`
            // (ASM-02, ASM-18, ASM-24).
            Err(e) if sys::is_unsupported(e) => {
                drop(temp_file);
                drop(held_target);
                let temp_path = sys::extended_child(dir_path, temp_name);
                let target_path = sys::extended_child(dir_path, name);
                let checked = open_and_verify_target(
                    dir_path,
                    name,
                    &meta,
                    expect.version(),
                    FILE_SHARE_READ,
                    false,
                    at,
                );
                let held = match checked {
                    Ok(h) => h,
                    Err(e) => {
                        sys::delete_file_w(&temp_path);
                        return Err(e);
                    }
                };
                drop(held);
                if let Err(e) = sys::move_file_ex(&temp_path, &target_path, true) {
                    sys::delete_file_w(&temp_path);
                    return Err(sys::os_error(e, at));
                }
            }
            Err(e) => {
                let _ = sys::set_delete_on_close(temp_file.as_handle());
                drop(temp_file);
                drop(held_target);
                return Err(sys::os_error(e, at));
            }
        }

        let after = After::Present {
            id: new_id,
            version: Some(version),
        };
        let mut effect = Effect::new(expect, after, Undo::Irreversible);
        effect.outcome.written = Some(version);
        Ok(effect)
    }

    fn delete_file(&self, expect: &Observation, temp: &StagedTemp) -> Result<Effect, FsError> {
        let at = &expect.at;
        same_dir(temp, at)?;
        let (chain, meta) = self.check(expect)?;
        let meta = present(meta, at)?;
        if !matches!(meta.kind, EntryKind::Regular | EntryKind::Symlink) {
            return Err(not_regular(meta.kind, at));
        }
        let dir_path = chain.path(self.home_path());
        let target_path = sys::extended_child(dir_path, at.file_name());
        let access = match meta.kind {
            EntryKind::Regular => sys::DELETE_ACCESS | FILE_READ_DATA | FILE_READ_ATTRIBUTES,
            _ => sys::DELETE_ACCESS | FILE_READ_ATTRIBUTES,
        };
        // §6.3 table: `DELETE | FILE_READ_DATA`, share `FILE_SHARE_READ` only,
        // verify identity & version, then `FileDispositionInfo` (ASM-10, ASM-18).
        let handle = match sys::create_file_w(
            &target_path,
            access,
            FILE_SHARE_READ,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null(),
        ) {
            Ok(h) => h,
            Err(e) if sys::is_not_found(e) => return Err(sys::stale(StaleWhat::Identity, at)),
            Err(e) => return Err(sys::os_error(e, at)),
        };
        let opened_kind = sys::kind_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        if opened_kind != meta.kind {
            return Err(sys::stale(StaleWhat::Kind, at));
        }
        let opened_id = sys::file_id_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        if opened_id != meta.id {
            return Err(sys::stale(StaleWhat::Identity, at));
        }
        let handle = if meta.kind == EntryKind::Regular {
            let mut file = File::from(handle);
            let hashed = sys::hash_file(&mut file, None, at)?;
            let actual_version = Version {
                sha256: hashed.sha256,
                mode: None,
            };
            if expect.version().is_some() && Some(actual_version) != expect.version() {
                return Err(sys::stale(StaleWhat::Version, at));
            }
            OwnedHandle::from(file)
        } else {
            handle
        };
        sys::set_delete_on_close(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        drop(handle);
        Ok(Effect::new(expect, After::Missing, Undo::Irreversible))
    }

    fn create_dir(&self, expect: &Observation, private: bool) -> Result<Effect, FsError> {
        let at = &expect.at;
        let (chain, meta) = self.check(expect)?;
        if meta.is_some() {
            return Err(FsError::new(FsErrorKind::AlreadyExists, at.clone()));
        }
        let dir_path = chain.path(self.home_path());
        let name = at.file_name();
        let target = sys::extended_child(dir_path, name);
        let wide = sys::to_wide(target.as_os_str());
        let priv_sec = if private {
            Some(security::PrivateSecurity::new(at)?)
        } else {
            None
        };
        let sa = priv_sec
            .as_ref()
            .map_or(null(), security::PrivateSecurity::as_ptr);
        // SAFETY: `wide` is null-terminated and `sa` is null or valid.
        let ok = unsafe { CreateDirectoryW(wide.as_ptr(), sa) };
        if ok == 0 {
            return Err(sys::os_error(sys::last_error(), at));
        }
        let Child::Dir(created) = sys::open_child_dir(dir_path, name, at, at)? else {
            return Err(sys::stale(StaleWhat::UnexpectedResult, at).with_applied(Applied::Yes));
        };
        let undo = Undo::Delete {
            dir_path: dir_path.to_path_buf(),
            name: name.to_owned(),
            id: created.id,
        };
        let after = After::Present {
            id: created.id,
            version: None,
        };
        Ok(Effect::new(expect, after, undo))
    }

    fn remove_dir(&self, expect: &Observation) -> Result<Effect, FsError> {
        let at = &expect.at;
        let (chain, meta) = self.check(expect)?;
        let meta = present(meta, at)?;
        if meta.kind != EntryKind::Directory {
            return Err(not_regular(meta.kind, at));
        }
        let dir_path = chain.path(self.home_path());
        let target = sys::extended_child(dir_path, at.file_name());
        let handle = match sys::create_file_w(
            &target,
            sys::DELETE_ACCESS | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null(),
        ) {
            Ok(h) => h,
            Err(e) if sys::is_not_found(e) => return Err(sys::stale(StaleWhat::Identity, at)),
            Err(e) => return Err(sys::os_error(e, at)),
        };
        let opened_kind = sys::kind_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        let opened_id = sys::file_id_of(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        if opened_kind != EntryKind::Directory || opened_id != meta.id {
            return Err(sys::stale(StaleWhat::Identity, at));
        }
        // §6.3 table: `FileDispositionInfo` fails with `ERROR_DIR_NOT_EMPTY`
        // when the directory is not empty.
        sys::set_delete_on_close(handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        drop(handle);
        Ok(Effect::new(expect, After::Missing, Undo::Irreversible))
    }

    /// `Capture` and `Backup` (§6.5, ASM-11).
    fn capture(
        &self,
        expect: &Observation,
        into: &HomePath,
        dest: &[FileId],
        how: Capture,
    ) -> Result<Effect, FsError> {
        let at = &expect.at;
        let dest_chain = self.walk_expected(into, dest)?;
        let ddir_path = dest_chain.path(self.home_path());
        let ddir_handle = dest_chain.handle(self.home());
        let dname = into.file_name();
        let (chain, meta) = self.check(expect)?;
        let meta = present(meta, at)?;
        if sys::stat_at(ddir_path, dname)
            .map_err(|e| sys::os_error(e, into))?
            .is_some()
        {
            return Err(FsError::new(FsErrorKind::AlreadyExists, into.clone()));
        }
        let link = match (how, meta.kind) {
            (_, EntryKind::Regular) => how == Capture::BackupLink,
            (Capture::BackupLink | Capture::BackupCopy, EntryKind::Symlink) => true,
            _ => return Err(not_regular(meta.kind, at)),
        };
        let sdir_path = chain.path(self.home_path());
        let mut effect = if link {
            let src_path = sys::extended_child(sdir_path, at.file_name());
            let src_handle = sys::create_file_w(
                &src_path,
                FILE_READ_ATTRIBUTES | sys::READ_CONTROL_ACCESS | sys::SYNCHRONIZE_ACCESS,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                null(),
            )
            .map_err(|e| sys::os_error(e, at))?;
            let opened_kind =
                sys::kind_of(src_handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
            let opened_id =
                sys::file_id_of(src_handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
            if opened_kind != meta.kind || opened_id != meta.id {
                return Err(sys::stale(StaleWhat::Identity, at));
            }
            let dacl = if meta.kind == EntryKind::Regular {
                security::read_explicit_dacl(src_handle.as_handle(), at)?
            } else {
                None
            };
            match sys::create_hard_link(src_handle.as_handle(), ddir_handle, dname) {
                Ok(()) => {
                    drop(src_handle);
                    self.linked(expect, &meta, dacl, into, &dest_chain)?
                }
                Err(e) if meta.kind == EntryKind::Regular && sys::can_copy_instead(e) => {
                    drop(src_handle);
                    self.copied(expect, &meta, sdir_path, into, &dest_chain, true)?
                }
                Err(e) => return Err(sys::os_error(e, into)),
            }
        } else {
            let preserve_dacl = how == Capture::BackupCopy;
            self.copied(expect, &meta, sdir_path, into, &dest_chain, preserve_dacl)?
        };
        effect.also = Some((at.clone(), expect.parents.clone()));
        Ok(effect)
    }

    /// Verifies a newly created hard link at `into` and builds its effect.
    fn linked(
        &self,
        expect: &Observation,
        meta: &EntryMeta,
        dacl: Option<Vec<u8>>,
        into: &HomePath,
        dest: &Chain,
    ) -> Result<Effect, FsError> {
        let ddir_path = dest.path(self.home_path());
        if let Err(what) = verify(
            ddir_path,
            into.file_name(),
            meta.kind,
            meta.id,
            expect.version(),
            into,
        )? {
            delete_if_id(ddir_path, into.file_name(), meta.id);
            return Err(sys::stale(what, &expect.at));
        }
        let sha256 = match expect.version() {
            Some(version) => version.sha256,
            None => {
                let target = sys::read_link_at(ddir_path, into.file_name()).unwrap_or_default();
                Sha256::digest(target.as_bytes())
            }
        };
        let copy = Observation {
            at: into.clone(),
            parents: dest.ids(),
            entry: EntryState::Present {
                kind: meta.kind,
                id: meta.id,
                version: expect.version(),
            },
        };
        let info = CaptureInfo {
            copy: copy.clone(),
            sha256,
            security: SecurityInfo::windows_dacl(dacl.unwrap_or_default()),
            linked: true,
        };
        let after = After::Present {
            id: meta.id,
            version: expect.version(),
        };
        let undo = Undo::Delete {
            dir_path: ddir_path.to_path_buf(),
            name: into.file_name().to_owned(),
            id: meta.id,
        };
        let mut effect = Effect::new(&copy, after, undo);
        effect.outcome = OpOutcome::new(expect.clone());
        effect.outcome.captured = Some(info);
        Ok(effect)
    }

    /// Copies the regular file `expect` to the new name `into`, reading
    /// through one handle and hashing while copying (§6.5 steps 1 and 2).
    fn copied(
        &self,
        expect: &Observation,
        meta: &EntryMeta,
        sdir_path: &Path,
        into: &HomePath,
        dest: &Chain,
        preserve_dacl: bool,
    ) -> Result<Effect, FsError> {
        let at = &expect.at;
        let src_handle = sys::open_read_file(
            sdir_path,
            at.file_name(),
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        )
        .map_err(|e| sys::os_error(e, at))?;
        let opened_kind = sys::kind_of(src_handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        let opened_id =
            sys::file_id_of(src_handle.as_handle()).map_err(|e| sys::os_error(e, at))?;
        if opened_kind != EntryKind::Regular || opened_id != meta.id {
            return Err(sys::stale(StaleWhat::Identity, at));
        }
        let dacl = security::read_explicit_dacl(src_handle.as_handle(), at)?;

        let ddir_path = dest.path(self.home_path());
        let dname = into.file_name();
        let dest_path = sys::extended_child(ddir_path, dname);
        let out_handle = sys::create_file_w(
            &dest_path,
            FILE_GENERIC_WRITE | sys::DELETE_ACCESS | FILE_READ_ATTRIBUTES | sys::WRITE_DAC_ACCESS,
            FILE_SHARE_READ,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            null(),
        )
        .map_err(|e| sys::os_error(e, into))?;
        let mut out = File::from(out_handle);
        let copied = (|| {
            if preserve_dacl
                && let Some(ref dacl_bytes) = dacl
                && !dacl_bytes.is_empty()
            {
                security::apply_dacl(out.as_handle(), dacl_bytes, into)?;
            }
            let mut src = File::from(src_handle);
            let mut hasher = sha2::Sha256::new();
            let mut buf = vec![0; COPY_CHUNK];
            loop {
                let n = match src.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(sys::io_error(&e, at)),
                };
                hasher.update(&buf[..n]);
                out.write_all(&buf[..n])
                    .map_err(|e| sys::io_error(&e, into))?;
            }
            let sha256 = Sha256::from_bytes(hasher.finalize().into());
            let read = Version { sha256, mode: None };
            if Some(read) != expect.version() {
                return Err(sys::stale(StaleWhat::Version, at));
            }
            sys::flush_handle(out.as_handle()).map_err(|e| sys::os_error(e, into))?;
            let id = sys::file_id_of(out.as_handle()).map_err(|e| sys::os_error(e, into))?;
            Ok((id, sha256))
        })();
        let (id, sha256) = match copied {
            Ok(done) => done,
            Err(e) => {
                let _ = sys::set_delete_on_close(out.as_handle());
                return Err(e);
            }
        };
        drop(out);
        let version = Version { sha256, mode: None };
        let copy = Observation {
            at: into.clone(),
            parents: dest.ids(),
            entry: EntryState::Present {
                kind: EntryKind::Regular,
                id,
                version: Some(version),
            },
        };
        let info = CaptureInfo {
            copy: copy.clone(),
            sha256,
            security: SecurityInfo::windows_dacl(dacl.unwrap_or_default()),
            linked: false,
        };
        let after = After::Present {
            id,
            version: Some(version),
        };
        let undo = Undo::Delete {
            dir_path: ddir_path.to_path_buf(),
            name: dname.to_owned(),
            id,
        };
        let mut effect = Effect::new(&copy, after, undo);
        effect.outcome = OpOutcome::new(expect.clone());
        effect.outcome.captured = Some(info);
        Ok(effect)
    }

    /// Renames the backup of a link back over `expect` (§7.4 step 3, ASM-12).
    fn restore_link(&self, backup: &Observation, expect: &Observation) -> Result<Effect, FsError> {
        let at = &expect.at;
        let (chain, meta) = self.check(expect)?;
        let (bchain, bmeta) = self.check(backup)?;
        let bmeta = present(bmeta, &backup.at)?;
        let dir_path = chain.path(self.home_path());
        let dir_handle = chain.handle(self.home());
        let bdir_path = bchain.path(self.home_path());
        let (name, bname) = (at.file_name(), backup.at.file_name());
        let backup_path = sys::extended_child(bdir_path, bname);
        let target_path = sys::extended_child(dir_path, name);

        let backup_handle = sys::create_file_w(
            &backup_path,
            sys::DELETE_ACCESS | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null(),
        )
        .map_err(|e| sys::os_error(e, &backup.at))?;
        let opened_bid =
            sys::file_id_of(backup_handle.as_handle()).map_err(|e| sys::os_error(e, &backup.at))?;
        if opened_bid != bmeta.id {
            return Err(sys::stale(StaleWhat::Identity, &backup.at));
        }

        let after = After::Present {
            id: bmeta.id,
            version: backup.version(),
        };

        let Some(meta) = meta else {
            match sys::rename_info_ex(backup_handle.as_handle(), dir_handle, name, 0) {
                Ok(()) => drop(backup_handle),
                Err(e) if sys::is_unsupported(e) => {
                    drop(backup_handle);
                    sys::move_file_ex(&backup_path, &target_path, false)
                        .map_err(|e| sys::os_error(e, at))?;
                }
                Err(e) => return Err(sys::os_error(e, at)),
            }
            return Ok(Effect::new(expect, after, Undo::Irreversible));
        };

        let held_target = open_and_verify_target(
            dir_path,
            name,
            &meta,
            expect.version(),
            FILE_SHARE_READ | FILE_SHARE_DELETE,
            false,
            at,
        )?;
        let flags = sys::FILE_RENAME_FLAG_REPLACE_IF_EXISTS | sys::FILE_RENAME_FLAG_POSIX_SEMANTICS;
        match sys::rename_info_ex(backup_handle.as_handle(), dir_handle, name, flags) {
            Ok(()) => {
                drop(backup_handle);
                drop(held_target);
            }
            Err(e) if sys::is_unsupported(e) => {
                drop(backup_handle);
                drop(held_target);
                let held = open_and_verify_target(
                    dir_path,
                    name,
                    &meta,
                    expect.version(),
                    FILE_SHARE_READ,
                    false,
                    at,
                )?;
                drop(held);
                sys::move_file_ex(&backup_path, &target_path, true)
                    .map_err(|e| sys::os_error(e, at))?;
            }
            Err(e) => return Err(sys::os_error(e, at)),
        }
        Ok(Effect::new(expect, after, Undo::Irreversible))
    }

    /// A rename that never replaces anything (§6.3, initialization, ASM-16).
    fn move_dir(&self, expect: &Observation, to: &Observation) -> Result<Effect, FsError> {
        let at = &expect.at;
        let (schain, meta) = self.check(expect)?;
        let meta = present(meta, at)?;
        if meta.kind != EntryKind::Directory {
            return Err(not_regular(meta.kind, at));
        }
        let (dchain, _) = self.check_free(to)?;
        let src = sys::extended_child(schain.path(self.home_path()), at.file_name());
        let dst = sys::extended_child(dchain.path(self.home_path()), to.at.file_name());
        match sys::move_file_ex(&src, &dst, false) {
            Ok(()) => {}
            Err(e) if sys::is_exists(e) => {
                return Err(FsError::new(FsErrorKind::AlreadyExists, to.at.clone()));
            }
            Err(e) => return Err(sys::os_error(e, &to.at)),
        }
        let after = After::Present {
            id: meta.id,
            version: None,
        };
        Ok(Effect::new(to, after, Undo::Irreversible))
    }

    fn check_free(&self, to: &Observation) -> Result<(Chain, Option<EntryMeta>), FsError> {
        match self.check(to) {
            Err(FsError {
                kind: FsErrorKind::Stale(StaleWhat::Occupied),
                ..
            }) => Err(FsError::new(FsErrorKind::AlreadyExists, to.at.clone())),
            other => other,
        }
    }

    /// Deletes the entries of `listing` whose kind and identity still match,
    /// deepest first, then the root when it is empty (§4.10).
    fn remove_tree(&self, expect: &Observation, listing: &TreeListing) -> Result<Effect, FsError> {
        let at = &expect.at;
        let (chain, meta) = self.check(expect)?;
        let meta = present(meta, at)?;
        if meta.kind != EntryKind::Directory {
            return Err(not_regular(meta.kind, at));
        }
        let dir_path = chain.path(self.home_path());
        let root = match sys::open_child_dir(dir_path, at.file_name(), at, at)? {
            Child::Dir(root) if root.id == meta.id => root,
            _ => return Err(sys::stale(StaleWhat::Identity, at)),
        };
        remove_listed(&root, "", listing, at)?;
        let mut kept = Vec::new();
        list_rel(&root, "", at, &mut kept)?;
        let root_id = root.id;
        // Drop `root` before deleting it, because `root` was opened without
        // `FILE_SHARE_DELETE`.
        drop(root);
        let after = if kept.is_empty() {
            if delete_if_id(dir_path, at.file_name(), root_id) {
                After::Missing
            } else {
                After::Present {
                    id: root_id,
                    version: None,
                }
            }
        } else {
            After::Present {
                id: root_id,
                version: None,
            }
        };
        let mut effect = Effect::new(expect, after, Undo::Irreversible);
        effect.outcome.kept = kept;
        Ok(effect)
    }

    fn temp_anchor(&self) -> HomePath {
        HomePath::parse("_").unwrap_or_else(|_| unreachable!("a valid component"))
    }
}

fn remove_listed(
    dir: &Dir,
    prefix: &str,
    listing: &TreeListing,
    at: &HomePath,
) -> Result<(), FsError> {
    for name in sys::read_names(&dir.path, at)? {
        let rel = join_rel(prefix, &name);
        let Some(meta) = sys::stat_at(&dir.path, &name).map_err(|e| sys::os_error(e, at))? else {
            continue;
        };
        let listed = listing
            .entries
            .get(&rel)
            .is_some_and(|entry| entry.kind == meta.kind && entry.id == meta.id);
        if !listed {
            continue;
        }
        if meta.kind == EntryKind::Directory {
            let child_at = at.join(&rel).unwrap_or_else(|_| at.clone());
            if let Child::Dir(child) = sys::open_child_dir(&dir.path, &name, &child_at, at)?
                && child.id == meta.id
            {
                remove_listed(&child, &rel, listing, at)?;
                drop(child);
                let _ = delete_if_id(&dir.path, &name, meta.id);
            }
        } else {
            let _ = delete_if_id(&dir.path, &name, meta.id);
        }
    }
    Ok(())
}

fn list_rel(dir: &Dir, prefix: &str, at: &HomePath, out: &mut Vec<String>) -> Result<(), FsError> {
    for name in sys::read_names(&dir.path, at)? {
        let rel = join_rel(prefix, &name);
        let child_at = at.join(&rel).unwrap_or_else(|_| at.clone());
        if let Ok(Child::Dir(child)) = sys::open_child_dir(&dir.path, &name, &child_at, at) {
            out.push(rel.clone());
            list_rel(&child, &rel, at, out)?;
        } else {
            out.push(rel);
        }
    }
    Ok(())
}

fn join_rel(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_owned()
    } else {
        format!("{prefix}/{name}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Capture {
    Snapshot,
    BackupCopy,
    BackupLink,
}

struct Pending<'a> {
    fs: &'a WindowsFs,
    op: FsOp<'a>,
    dest: Vec<FileId>,
    _held: Vec<Chain>,
}

struct Done<'a> {
    fs: &'a WindowsFs,
    effect: Effect,
}

impl<'a> Prepared<'a> for Pending<'a> {
    fn execute(self: Box<Self>) -> Result<Box<dyn Executed + 'a>, FsError> {
        let fs = self.fs;
        let effect = match self.op {
            FsOp::CreateFile {
                expect,
                content,
                mode,
                temp,
            } => fs.create_file(expect, &content, &mode, temp)?,
            FsOp::ReplaceFile {
                expect,
                content,
                mode,
                temp,
            } => fs.replace_file(expect, &content, &mode, temp)?,
            FsOp::DeleteFile { expect, temp } => fs.delete_file(expect, temp)?,
            FsOp::SetMode { expect, .. } => {
                return Err(FsError::new(FsErrorKind::Unsupported, expect.at.clone()));
            }
            FsOp::CreateDir { expect, private } => fs.create_dir(expect, private)?,
            FsOp::RemoveDir { expect } => fs.remove_dir(expect)?,
            FsOp::Capture { expect, into } => {
                fs.capture(expect, into, &self.dest, Capture::Snapshot)?
            }
            FsOp::Backup { expect, into, copy } => {
                let how = if copy {
                    Capture::BackupCopy
                } else {
                    Capture::BackupLink
                };
                fs.capture(expect, into, &self.dest, how)?
            }
            FsOp::RestoreLink { backup, expect } => fs.restore_link(backup, expect)?,
            FsOp::MoveDir { expect, to } => fs.move_dir(expect, to)?,
            FsOp::RemoveTree { expect, listing } => fs.remove_tree(expect, listing)?,
        };
        Ok(Box::new(Done { fs, effect }))
    }
}

impl Executed for Done<'_> {
    fn confirm(self: Box<Self>) -> Result<OpOutcome, FsError> {
        let Done { fs, effect } = *self;
        let held = |now: &Observation| {
            now.parents.len() >= effect.parents.len()
                && now.parents[..effect.parents.len()] == effect.parents[..]
        };
        let now = match fs.observe(&effect.at, None) {
            Ok((now, _, _)) if held(&now) => Some(now),
            _ => None,
        };
        let also_moved = effect
            .also
            .as_ref()
            .is_some_and(|(at, parents)| fs.walk_expected(at, parents).is_err());
        let Some(now) = now.filter(|_| !also_moved) else {
            let applied = match effect.undo {
                Undo::Irreversible => Applied::Yes,
                ref undo if undo.run() => Applied::Undone,
                _ => Applied::Yes,
            };
            return Err(sys::stale(StaleWhat::PathMoved, &effect.at).with_applied(applied));
        };
        let ok = match &effect.after {
            After::Present { id, version } => {
                now.id() == Some(*id) && (version.is_none() || now.version() == *version)
            }
            After::Missing => now.kind().is_none(),
        };
        if !ok {
            return Err(
                sys::stale(StaleWhat::UnexpectedResult, &effect.at).with_applied(Applied::Yes)
            );
        }
        let mut outcome = effect.outcome;
        outcome.result = now;
        Ok(outcome)
    }
}

/// A directory held from home down by `hold_dir` (every level held without
/// `FILE_SHARE_DELETE`, ASM-08).
struct Held<'a> {
    fs: &'a WindowsFs,
    at: HomePath,
    _parents: Chain,
    dir: Dir,
    /// Real path without `\\?\` for `git.exe` (`Command::current_dir`).
    work_path: PathBuf,
}

impl HeldDir for Held<'_> {
    fn at(&self) -> &HomePath {
        &self.at
    }

    fn work_dir(&self) -> WorkDir<'_> {
        WorkDir::Path(&self.work_path)
    }

    fn recheck(&self) -> Result<(), FsError> {
        match sys::walk_dir(self.fs.home_path(), &self.at) {
            Ok((_, dir)) if dir.id == self.dir.id => Ok(()),
            _ => Err(sys::stale(StaleWhat::PathMoved, &self.at)),
        }
    }
}

impl FsMutate for WindowsFs {
    fn ensure_private_dir(&self, _proof: &BindProof<'_>, at: &HomePath) -> Result<(), FsError> {
        self.make_dirs(at, true).map(drop)
    }

    fn hold_dir<'a>(
        &'a self,
        _proof: &BindProof<'_>,
        expect: &Observation,
    ) -> Result<Box<dyn HeldDir + 'a>, FsError> {
        let at = &expect.at;
        let (chain, meta) = self.check(expect)?;
        let meta = present(meta, at)?;
        if meta.kind != EntryKind::Directory {
            return Err(not_regular(meta.kind, at));
        }
        let dir = match sys::open_child_dir(chain.path(self.home_path()), at.file_name(), at, at)? {
            Child::Dir(dir) if dir.id == meta.id => dir,
            _ => return Err(sys::stale(StaleWhat::Identity, at)),
        };
        let work_path = sys::strip_extended_prefix(&dir.path);
        Ok(Box::new(Held {
            fs: self,
            at: at.clone(),
            _parents: chain,
            dir,
            work_path,
        }))
    }

    fn append_line(
        &self,
        _proof: &BindProof<'_>,
        file: &HomePath,
        line: &str,
    ) -> Result<(), FsError> {
        let Walk::Found(chain) = self.walk_parents(file)? else {
            return Err(FsError::new(FsErrorKind::NotFound, file.clone()));
        };
        let target = sys::extended_child(chain.path(self.home_path()), file.file_name());
        let handle = sys::create_file_w(
            &target,
            FILE_APPEND_DATA | FILE_READ_ATTRIBUTES | sys::SYNCHRONIZE_ACCESS,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            OPEN_ALWAYS,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null(),
        )
        .map_err(|e| sys::os_error(e, file))?;
        let kind = sys::kind_of(handle.as_handle()).map_err(|e| sys::os_error(e, file))?;
        if kind != EntryKind::Regular {
            return Err(not_regular(kind, file));
        }
        let mut out = File::from(handle);
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        out.write_all(&bytes).map_err(|e| sys::io_error(&e, file))?;
        sys::flush_handle(out.as_handle()).map_err(|e| sys::os_error(e, file))
    }

    fn prepare<'a>(
        &'a self,
        _proof: &'a BindProof<'_>,
        op: FsOp<'a>,
    ) -> Result<Box<dyn Prepared<'a> + 'a>, FsError> {
        let mut held = Vec::new();
        let mut dest = Vec::new();
        match &op {
            FsOp::CreateFile { expect, temp, .. } | FsOp::DeleteFile { expect, temp } => {
                same_dir(temp, &expect.at)?;
                held.push(self.check(expect)?.0);
            }
            FsOp::ReplaceFile { expect, temp, .. } => {
                same_dir(temp, &expect.at)?;
                let (chain, meta) = self.check(expect)?;
                if let Some(kind) = meta.as_ref().map(|m| m.kind)
                    && !matches!(kind, EntryKind::Regular | EntryKind::Symlink)
                {
                    return Err(not_regular(kind, &expect.at));
                }
                held.push(chain);
            }
            FsOp::SetMode { expect, .. } => {
                return Err(FsError::new(FsErrorKind::Unsupported, expect.at.clone()));
            }
            FsOp::CreateDir { expect, .. }
            | FsOp::RemoveDir { expect }
            | FsOp::RemoveTree { expect, .. } => held.push(self.check(expect)?.0),
            FsOp::RestoreLink { backup, expect } => {
                held.push(self.check(backup)?.0);
                held.push(self.check(expect)?.0);
            }
            FsOp::MoveDir { expect, to } => {
                held.push(self.check(expect)?.0);
                held.push(self.check_free(to)?.0);
            }
            FsOp::Capture { expect, into } | FsOp::Backup { expect, into, .. } => {
                held.push(self.check(expect)?.0);
                let chain = match self.walk_parents(into)? {
                    Walk::Found(chain) => chain,
                    Walk::Partial { chain, .. } => {
                        return Err(sys::stale(
                            StaleWhat::Parent {
                                depth: chain.dirs.len(),
                            },
                            into,
                        ));
                    }
                };
                if sys::stat_at(chain.path(self.home_path()), into.file_name())
                    .map_err(|e| sys::os_error(e, into))?
                    .is_some()
                {
                    return Err(FsError::new(FsErrorKind::AlreadyExists, (*into).clone()));
                }
                dest = chain.ids();
                held.push(chain);
            }
        }
        Ok(Box::new(Pending {
            fs: self,
            op,
            dest,
            _held: held,
        }))
    }

    fn raw_temp_name(&self, _proof: &BindProof<'_>, at: &HomePath) -> HomePath {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let name = format!(".{}.rosamta-tmp.{pid}.{seq}", at.file_name());
        let joined = match at.parent() {
            Some(parent) => parent.join(&name),
            None => HomePath::parse(&name),
        };
        joined.unwrap_or_else(|_| at.clone())
    }

    fn remove_temp(
        &self,
        _proof: &BindProof<'_>,
        parent: Option<&HomePath>,
        dir_id: &PersistentId,
        name: &str,
    ) -> Result<(), FsError> {
        let joined = match parent {
            Some(parent) => parent.join(name),
            None => HomePath::parse(name),
        };
        let at = match joined {
            Ok(at) if is_temp_name(name) && !name.contains('/') => at,
            _ => {
                let at = parent.cloned().unwrap_or_else(|| {
                    HomePath::parse(&name.replace('/', "_")).unwrap_or_else(|_| self.temp_anchor())
                });
                return Err(FsError::new(FsErrorKind::NotTempName, at));
            }
        };
        // Step 1: a missing parent or ancestor means the file is gone too.
        let dir = match parent {
            None => None,
            Some(parent) => match sys::walk_dir(self.home_path(), parent) {
                Ok((_, dir)) => Some(dir),
                Err(FsError {
                    kind: FsErrorKind::NotFound,
                    ..
                }) => {
                    return match self.walk_parents(parent)? {
                        Walk::Partial {
                            blocker: Some((blocker, kind)),
                            ..
                        } => Err(not_regular(kind, &blocker)),
                        _ => Ok(()),
                    };
                }
                Err(e) => return Err(e),
            },
        };
        let (dir_path, id) = match &dir {
            Some(dir) => (dir.path.as_path(), dir.id),
            None => (self.home_path(), self.home_id),
        };
        if id.persistent() != *dir_id {
            let depth = parent.map_or(0, HomePath::depth);
            return Err(sys::stale(
                StaleWhat::Parent { depth },
                parent.unwrap_or(&at),
            ));
        }
        // Steps 3 to 5 (§4.10): open with `DELETE`, `FILE_FLAG_OPEN_REPARSE_POINT`,
        // share `FILE_SHARE_READ` only; verify regular file; set `FileDispositionInfo`.
        let target = sys::extended_child(dir_path, name);
        let handle = match sys::create_file_w(
            &target,
            sys::DELETE_ACCESS | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null(),
        ) {
            Ok(h) => h,
            Err(e) if sys::is_not_found(e) => return Ok(()),
            Err(e) => return Err(sys::os_error(e, &at)),
        };
        let kind = sys::kind_of(handle.as_handle()).map_err(|e| sys::os_error(e, &at))?;
        if kind != EntryKind::Regular {
            return Err(not_regular(kind, &at));
        }
        match sys::set_delete_on_close(handle.as_handle()) {
            Ok(()) => Ok(()),
            Err(e) if sys::is_not_found(e) => Ok(()),
            Err(e) => Err(sys::os_error(e, &at)),
        }
    }
}
