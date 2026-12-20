//! Operations that change files: `FsMutate` (SDS §4.10, §6.3–§6.5).
//!
//! Each bound operation checks its observation in `prepare`, walks and
//! checks again in `execute` right before the system call, and walks once
//! more in `confirm`. Replace and delete first move the old entry to the
//! journaled temporary name and check it there, so an entry swapped in at
//! the last moment is put back instead of being lost (A18, A19). The moved
//! entry stays under the temporary name until `confirm`, which can then
//! undo the operation through the held directories when the path no longer
//! leads to them (ASM-06).

use std::borrow::Cow;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::atomic::{AtomicU64, Ordering};

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    Applied, BindProof, CaptureInfo, EntryKind, EntryState, Executed, FileId, FsError, FsErrorKind,
    FsMutate, FsOp, HeldDir, NewMode, Observation, OpOutcome, PersistentId, Prepared, SecurityInfo,
    Sha256, Source, StagedTemp, StaleWhat, TreeListing, Version, WorkDir, is_temp_name,
};
use rustix::fs::{AtFlags, OFlags, RenameFlags, Stat};
use rustix::io::Errno;
use sha2::Digest;

use super::UnixFs;
use super::sys::{self, Chain, Child, Dir, Walk};

/// The sequence number of temporary names, shared by every adapter in the
/// process so that two adapters never hand out the same name.
static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

const COPY_CHUNK: usize = 64 * 1024;

#[cfg(test)]
thread_local! {
    /// Runs inside `execute`, after the last check and right before the
    /// exchange or move-away, where another program could still act.
    pub(super) static BEFORE_SWAP: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        std::cell::RefCell::new(None);
}

fn before_swap() {
    #[cfg(test)]
    BEFORE_SWAP.with(|hook| {
        if let Some(hook) = hook.borrow_mut().as_mut() {
            hook();
        }
    });
}

fn dup(fd: BorrowedFd<'_>, at: &HomePath) -> Result<OwnedFd, FsError> {
    fd.try_clone_to_owned().map_err(|e| sys::io_error(&e, at))
}

/// An entry at `name` in a held directory.
struct Slot {
    dir: OwnedFd,
    name: String,
}

impl Slot {
    fn new(dir: BorrowedFd<'_>, name: &str, at: &HomePath) -> Result<Self, FsError> {
        Ok(Self {
            dir: dup(dir, at)?,
            name: name.to_owned(),
        })
    }

    fn is(&self, id: FileId) -> bool {
        matches!(sys::lstat_at(self.dir.as_fd(), &self.name), Ok(Some(st)) if sys::id_of(&st) == id)
    }

    /// Unlinks the entry when it is still `id`. Never removes a directory
    /// unless `dir` is set, and then only an empty one.
    fn unlink_if(&self, id: FileId, dir: bool) -> bool {
        if !self.is(id) {
            return false;
        }
        let flags = if dir {
            AtFlags::REMOVEDIR
        } else {
            AtFlags::empty()
        };
        rustix::fs::unlinkat(self.dir.as_fd(), self.name.as_str(), flags).is_ok()
    }
}

/// How `confirm` undoes an operation through the held directories when the
/// path moved (§6.3 step 5).
enum Undo {
    /// The operation cannot be undone, for example a removed directory.
    Irreversible,
    /// Removes the entry the operation created.
    Unlink { slot: Slot, id: FileId, dir: bool },
    /// Exchanges `a` (now `a_id`) and `b` (now `b_id`) back, then removes
    /// `b` when `unlink_b` is set.
    Exchange {
        a: Slot,
        a_id: FileId,
        b: Slot,
        b_id: FileId,
        unlink_b: bool,
    },
    /// Renames `from` back to `to` without replacing anything.
    RenameBack { from: Slot, to: Slot, id: FileId },
    /// Restores the permission bits through the open file.
    Mode { fd: OwnedFd, mode: u32 },
}

impl Undo {
    fn run(&self) -> bool {
        match self {
            Self::Irreversible => false,
            Self::Unlink { slot, id, dir } => slot.unlink_if(*id, *dir),
            Self::Exchange {
                a,
                a_id,
                b,
                b_id,
                unlink_b,
            } => {
                if !a.is(*a_id) || !b.is(*b_id) {
                    return false;
                }
                let swapped = rustix::fs::renameat_with(
                    a.dir.as_fd(),
                    a.name.as_str(),
                    b.dir.as_fd(),
                    b.name.as_str(),
                    RenameFlags::EXCHANGE,
                )
                .is_ok();
                if swapped && *unlink_b {
                    b.unlink_if(*a_id, false);
                }
                swapped
            }
            Self::RenameBack { from, to, id } => {
                from.is(*id)
                    && rename_noreplace(from.dir.as_fd(), &from.name, to.dir.as_fd(), &to.name)
                        .is_ok()
            }
            Self::Mode { fd, mode } => rustix::fs::fchmod(fd, sys::mode(*mode)).is_ok(),
        }
    }
}

/// What the target must be after the operation.
enum After {
    Present {
        id: FileId,
        version: Option<Version>,
    },
    Missing,
}

/// What `execute` did, and what `confirm` needs to check and undo it.
struct Effect {
    at: HomePath,
    /// The parent chain the result must still be under.
    parents: Vec<FileId>,
    /// Another path whose parents must not have moved: the source of a
    /// snapshot or backup (§6.5 step 3).
    also: Option<(HomePath, Vec<FileId>)>,
    after: After,
    outcome: OpOutcome,
    undo: Undo,
    /// The old entry moved to a temporary name, removed once confirmed.
    displaced: Option<(Slot, FileId)>,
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
            displaced: None,
        }
    }

    fn clean_up(&self) {
        if let Some((slot, id)) = &self.displaced {
            slot.unlink_if(*id, false);
        }
    }
}

/// `renameat2(RENAME_NOREPLACE)` or `renameatx_np(RENAME_EXCL)` (ASM-16).
/// Where the file system lacks the flag (`EINVAL`, `ENOTSUP`), renames only
/// after checking that the destination is free; a move that is invalid for
/// another reason fails again in `renameat`.
fn rename_noreplace(
    from_dir: BorrowedFd<'_>,
    from: &str,
    to_dir: BorrowedFd<'_>,
    to: &str,
) -> Result<(), Errno> {
    match rustix::fs::renameat_with(from_dir, from, to_dir, to, RenameFlags::NOREPLACE) {
        Err(e) if sys::is_unsupported(e) => {
            if sys::lstat_at(to_dir, to)?.is_some() {
                return Err(Errno::EXIST);
            }
            rustix::fs::renameat(from_dir, from, to_dir, to)
        }
        other => other,
    }
}

/// Checks the entry at `name` against a kind, identity, and version
/// (§6.3 step 2), through the held directory.
fn verify(
    dir: BorrowedFd<'_>,
    name: &str,
    kind: EntryKind,
    id: FileId,
    version: Option<Version>,
    at: &HomePath,
) -> Result<Result<(), StaleWhat>, FsError> {
    let Some(st) = sys::lstat_at(dir, name).map_err(|e| sys::os_error(e, at))? else {
        return Ok(Err(StaleWhat::Identity));
    };
    if sys::kind_of(&st) != kind {
        return Ok(Err(StaleWhat::Kind));
    }
    if sys::id_of(&st) != id {
        return Ok(Err(StaleWhat::Identity));
    }
    if version.is_some() {
        let (state, _) = sys::entry_state(dir, name, at, None)?;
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
        Err(sys::os_error(Errno::XDEV, at))
    }
}

fn not_regular(kind: EntryKind, at: &HomePath) -> FsError {
    FsError::new(FsErrorKind::NotRegular(kind), at.clone())
}

fn present(st: Option<Stat>, at: &HomePath) -> Result<Stat, FsError> {
    st.ok_or_else(|| FsError::new(FsErrorKind::NotFound, at.clone()))
}

/// Writes `bytes` to a new `0600` temporary file, syncs it, then sets
/// `mode` (§6.4, ASM-03). Returns its identity and version.
fn write_temp(
    dir: BorrowedFd<'_>,
    name: &str,
    bytes: &[u8],
    mode: u32,
    at: &HomePath,
) -> Result<(FileId, Version), FsError> {
    let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let fd =
        rustix::fs::openat(dir, name, flags, sys::mode(0o600)).map_err(|e| sys::os_error(e, at))?;
    let mut file = File::from(fd);
    let written = (|| {
        file.write_all(bytes).map_err(|e| sys::io_error(&e, at))?;
        rustix::fs::fchmod(&file, sys::mode(mode)).map_err(|e| sys::os_error(e, at))?;
        file.sync_all().map_err(|e| sys::io_error(&e, at))?;
        let st = rustix::fs::fstat(&file).map_err(|e| sys::os_error(e, at))?;
        Ok((
            sys::id_of(&st),
            Version {
                sha256: Sha256::digest(bytes),
                mode: Some(sys::mode_of(&st)),
            },
        ))
    })();
    if written.is_err() {
        let _ = rustix::fs::unlinkat(dir, name, AtFlags::empty());
    }
    written
}

impl UnixFs {
    /// §6.3 steps 1 and 2: walks from home, checks every parent, and checks
    /// the target against `expect`. Returns the held parents and the
    /// target's `lstat`.
    fn check(&self, expect: &Observation) -> Result<(Chain, Option<Stat>), FsError> {
        let at = &expect.at;
        let chain = self.walk_expected(at, &expect.parents)?;
        let dir = chain.fd(self.home());
        let st = sys::lstat_at(dir, at.file_name()).map_err(|e| sys::os_error(e, at))?;
        match (&expect.entry, &st) {
            (EntryState::Missing { .. }, None) => {}
            (EntryState::Missing { .. }, Some(_)) => {
                return Err(sys::stale(StaleWhat::Occupied, at));
            }
            (EntryState::Present { .. }, None) => {
                return Err(sys::stale(StaleWhat::Identity, at));
            }
            (EntryState::Present { kind, id, version }, Some(_)) => {
                if let Err(what) = verify(dir, at.file_name(), *kind, *id, *version, at)? {
                    return Err(sys::stale(what, at));
                }
            }
        }
        Ok((chain, st))
    }

    /// The final permission bits of a new file (§6.4).
    fn new_mode(&self, mode: &NewMode, existing: Option<&Stat>) -> u32 {
        match mode {
            NewMode::Declared(mode) => *mode,
            // A link taken over gets the default mode, not the link's.
            NewMode::KeepExisting => existing
                .filter(|st| sys::kind_of(st) == EntryKind::Regular)
                .map_or_else(|| self.default_file_mode(), sys::mode_of),
            NewMode::Default => self.default_file_mode(),
            NewMode::Restore(security) => {
                security.mode().unwrap_or_else(|| self.default_file_mode())
            }
        }
    }

    /// The content to write. A snapshot is read through its own walk and
    /// checked against its SHA-256 while reading (§6.6).
    fn source_bytes<'s>(&self, source: &Source<'s>) -> Result<Cow<'s, [u8]>, FsError> {
        let copy = match source {
            Source::Bytes(bytes) => return Ok(Cow::Borrowed(bytes)),
            Source::Snapshot { copy } => *copy,
        };
        let at = &copy.at;
        let (chain, st) = self.check(copy)?;
        let st = present(st, at)?;
        if sys::kind_of(&st) != EntryKind::Regular {
            return Err(sys::stale(StaleWhat::Kind, at));
        }
        let fd = sys::open_file(chain.fd(self.home()), at.file_name())
            .map_err(|e| sys::os_error(e, at))?;
        let opened = rustix::fs::fstat(&fd).map_err(|e| sys::os_error(e, at))?;
        if sys::id_of(&opened) != sys::id_of(&st) {
            return Err(sys::stale(StaleWhat::Identity, at));
        }
        let mut file = File::from(fd);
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
        let mode = self.new_mode(mode, None);
        let dir = chain.fd(self.home());
        let (name, temp_name) = (at.file_name(), temp.at().file_name());
        let (id, version) = write_temp(dir, temp_name, &bytes, mode, at)?;
        // `linkat` never replaces an existing name (ASM-16).
        let linked = rustix::fs::linkat(dir, temp_name, dir, name, AtFlags::empty());
        let _ = rustix::fs::unlinkat(dir, temp_name, AtFlags::empty());
        linked.map_err(|e| sys::os_error(e, at))?;
        let _ = rustix::fs::fsync(dir);
        let undo = Undo::Unlink {
            slot: Slot::new(dir, name, at)?,
            id,
            dir: false,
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
        let (chain, st) = self.check(expect)?;
        let Some(st) = st else {
            return self.create_file(expect, content, mode, temp);
        };
        let (kind, old_id) = (sys::kind_of(&st), sys::id_of(&st));
        if !matches!(kind, EntryKind::Regular | EntryKind::Symlink) {
            return Err(not_regular(kind, at));
        }
        let bytes = self.source_bytes(content)?;
        let mode = self.new_mode(mode, Some(&st));
        let dir = chain.fd(self.home());
        let (name, temp_name) = (at.file_name(), temp.at().file_name());
        let (new_id, version) = write_temp(dir, temp_name, &bytes, mode, at)?;
        let unlink_temp = || {
            let _ = rustix::fs::unlinkat(dir, temp_name, AtFlags::empty());
        };

        before_swap();
        let undo = match rustix::fs::renameat_with(dir, temp_name, dir, name, RenameFlags::EXCHANGE)
        {
            // The old entry now has the temporary name: check it there.
            Ok(()) => match verify(dir, temp_name, kind, old_id, expect.version(), at)? {
                Ok(()) => Undo::Exchange {
                    a: Slot::new(dir, name, at)?,
                    a_id: new_id,
                    b: Slot::new(dir, temp_name, at)?,
                    b_id: old_id,
                    unlink_b: true,
                },
                Err(what) => {
                    let back =
                        rustix::fs::renameat_with(dir, temp_name, dir, name, RenameFlags::EXCHANGE);
                    return Err(match back {
                        Ok(()) => {
                            Slot::new(dir, temp_name, at)?.unlink_if(new_id, false);
                            sys::stale(what, at)
                        }
                        Err(_) => sys::stale(what, at).with_applied(Applied::Yes),
                    });
                }
            },
            Err(Errno::NOENT) => {
                unlink_temp();
                return Err(sys::stale(StaleWhat::Identity, at));
            }
            // No exchange on this file system: check once more and replace
            // by name (ASM-07, ASM-17).
            Err(e) if sys::is_unsupported(e) => {
                if let Err(what) = verify(dir, name, kind, old_id, expect.version(), at)? {
                    unlink_temp();
                    return Err(sys::stale(what, at));
                }
                if let Err(e) = rustix::fs::renameat(dir, temp_name, dir, name) {
                    unlink_temp();
                    return Err(sys::os_error(e, at));
                }
                Undo::Irreversible
            }
            Err(e) => {
                unlink_temp();
                return Err(sys::os_error(e, at));
            }
        };
        let _ = rustix::fs::fsync(dir);
        let displaced = match undo {
            Undo::Exchange { .. } => Some((Slot::new(dir, temp_name, at)?, old_id)),
            _ => None,
        };
        let after = After::Present {
            id: new_id,
            version: Some(version),
        };
        let mut effect = Effect::new(expect, after, undo);
        effect.outcome.written = Some(version);
        effect.displaced = displaced;
        Ok(effect)
    }

    fn delete_file(&self, expect: &Observation, temp: &StagedTemp) -> Result<Effect, FsError> {
        let at = &expect.at;
        same_dir(temp, at)?;
        let (chain, st) = self.check(expect)?;
        let st = present(st, at)?;
        let (kind, id) = (sys::kind_of(&st), sys::id_of(&st));
        if !matches!(kind, EntryKind::Regular | EntryKind::Symlink) {
            return Err(not_regular(kind, at));
        }
        let dir = chain.fd(self.home());
        let (name, temp_name) = (at.file_name(), temp.at().file_name());
        // Move it away first, then check what was moved (§6.3).
        before_swap();
        match rename_noreplace(dir, name, dir, temp_name) {
            Ok(()) => {}
            Err(Errno::NOENT) => return Err(sys::stale(StaleWhat::Identity, at)),
            Err(e) => return Err(sys::os_error(e, temp.at())),
        }
        if let Err(what) = verify(dir, temp_name, kind, id, expect.version(), at)? {
            return Err(match rename_noreplace(dir, temp_name, dir, name) {
                Ok(()) => sys::stale(what, at),
                // It stays under the temporary name; report where (ASM-16).
                Err(_) => sys::stale(what, temp.at()).with_applied(Applied::Yes),
            });
        }
        let _ = rustix::fs::fsync(dir);
        let undo = Undo::RenameBack {
            from: Slot::new(dir, temp_name, at)?,
            to: Slot::new(dir, name, at)?,
            id,
        };
        let mut effect = Effect::new(expect, After::Missing, undo);
        effect.displaced = Some((Slot::new(dir, temp_name, at)?, id));
        Ok(effect)
    }

    fn set_mode(&self, expect: &Observation, mode: u32) -> Result<Effect, FsError> {
        let at = &expect.at;
        let (chain, st) = self.check(expect)?;
        let st = present(st, at)?;
        let kind = sys::kind_of(&st);
        if !matches!(kind, EntryKind::Regular | EntryKind::Directory) {
            return Err(not_regular(kind, at));
        }
        let fd = sys::open_file(chain.fd(self.home()), at.file_name())
            .map_err(|e| sys::os_error(e, at))?;
        let opened = rustix::fs::fstat(&fd).map_err(|e| sys::os_error(e, at))?;
        if sys::kind_of(&opened) != kind || sys::id_of(&opened) != sys::id_of(&st) {
            return Err(sys::stale(StaleWhat::Identity, at));
        }
        let sha256 = if kind == EntryKind::Regular {
            let (version, _) = sys::version_of(dup(fd.as_fd(), at)?, &opened, None, at)?;
            if Some(version) != expect.version() {
                return Err(sys::stale(StaleWhat::Version, at));
            }
            Some(version.sha256)
        } else {
            None
        };
        let old = sys::mode_of(&opened);
        rustix::fs::fchmod(&fd, sys::mode(mode)).map_err(|e| sys::os_error(e, at))?;
        let after = After::Present {
            id: sys::id_of(&opened),
            version: sha256.map(|sha256| Version {
                sha256,
                mode: Some(mode & 0o7777),
            }),
        };
        Ok(Effect::new(expect, after, Undo::Mode { fd, mode: old }))
    }

    fn create_dir(&self, expect: &Observation, private: bool) -> Result<Effect, FsError> {
        let at = &expect.at;
        let (chain, st) = self.check(expect)?;
        if st.is_some() {
            return Err(FsError::new(FsErrorKind::AlreadyExists, at.clone()));
        }
        let dir = chain.fd(self.home());
        let name = at.file_name();
        let mode = if private { 0o700 } else { 0o777 };
        rustix::fs::mkdirat(dir, name, sys::mode(mode)).map_err(|e| sys::os_error(e, at))?;
        let Child::Dir(created) = sys::open_child_dir(dir, name, at, at)? else {
            return Err(sys::stale(StaleWhat::UnexpectedResult, at).with_applied(Applied::Yes));
        };
        if private {
            let _ = rustix::fs::fchmod(&created.fd, sys::mode(0o700));
        }
        let _ = rustix::fs::fsync(dir);
        let undo = Undo::Unlink {
            slot: Slot::new(dir, name, at)?,
            id: created.id,
            dir: true,
        };
        let after = After::Present {
            id: created.id,
            version: None,
        };
        Ok(Effect::new(expect, after, undo))
    }

    fn remove_dir(&self, expect: &Observation) -> Result<Effect, FsError> {
        let at = &expect.at;
        let (chain, st) = self.check(expect)?;
        let kind = sys::kind_of(&present(st, at)?);
        if kind != EntryKind::Directory {
            return Err(not_regular(kind, at));
        }
        let dir = chain.fd(self.home());
        rustix::fs::unlinkat(dir, at.file_name(), AtFlags::REMOVEDIR)
            .map_err(|e| sys::os_error(e, at))?;
        let _ = rustix::fs::fsync(dir);
        Ok(Effect::new(expect, After::Missing, Undo::Irreversible))
    }

    /// `Capture` and `Backup` (§6.5). `dest` holds the parents of `into`
    /// that `prepare` found.
    fn capture(
        &self,
        expect: &Observation,
        into: &HomePath,
        dest: &[FileId],
        how: Capture,
    ) -> Result<Effect, FsError> {
        let at = &expect.at;
        let dest_chain = self.walk_expected(into, dest)?;
        let ddir = dest_chain.fd(self.home());
        let dname = into.file_name();
        let (chain, st) = self.check(expect)?;
        let st = present(st, at)?;
        let kind = sys::kind_of(&st);
        if sys::lstat_at(ddir, dname)
            .map_err(|e| sys::os_error(e, into))?
            .is_some()
        {
            return Err(FsError::new(FsErrorKind::AlreadyExists, into.clone()));
        }
        let link = match (how, kind) {
            (_, EntryKind::Regular) => how == Capture::BackupLink,
            (Capture::BackupLink | Capture::BackupCopy, EntryKind::Symlink) => true,
            _ => return Err(not_regular(kind, at)),
        };
        let sdir = chain.fd(self.home());
        let mut effect = if link {
            match rustix::fs::linkat(sdir, at.file_name(), ddir, dname, AtFlags::empty()) {
                Ok(()) => self.linked(expect, &st, into, &dest_chain)?,
                // A hard link is not possible here: copy instead (§6.5).
                Err(e) if kind == EntryKind::Regular && can_copy_instead(e) => {
                    self.copied(expect, &st, sdir, into, &dest_chain, sys::mode_of(&st))?
                }
                Err(e) => return Err(sys::os_error(e, into)),
            }
        } else {
            let mode = match how {
                Capture::Snapshot => 0o600,
                _ => sys::mode_of(&st),
            };
            self.copied(expect, &st, sdir, into, &dest_chain, mode)?
        };
        let _ = rustix::fs::fsync(ddir);
        effect.also = Some((at.clone(), expect.parents.clone()));
        Ok(effect)
    }

    /// Checks a fresh hard link at `into` and builds its effect.
    fn linked(
        &self,
        expect: &Observation,
        st: &Stat,
        into: &HomePath,
        dest: &Chain,
    ) -> Result<Effect, FsError> {
        let ddir = dest.fd(self.home());
        let slot = Slot::new(ddir, into.file_name(), into)?;
        let (kind, id) = (sys::kind_of(st), sys::id_of(st));
        if let Err(what) = verify(ddir, into.file_name(), kind, id, expect.version(), into)? {
            slot.unlink_if(id, false);
            return Err(sys::stale(what, &expect.at));
        }
        let sha256 = match expect.version() {
            Some(version) => version.sha256,
            None => {
                let target = rustix::fs::readlinkat(ddir, into.file_name(), Vec::new())
                    .map_err(|e| sys::os_error(e, into))?;
                Sha256::digest(target.as_bytes())
            }
        };
        let copy = Observation {
            at: into.clone(),
            parents: dest.ids(),
            entry: EntryState::Present {
                kind,
                id,
                version: expect.version(),
            },
        };
        let info = CaptureInfo {
            copy: copy.clone(),
            sha256,
            security: SecurityInfo::unix_mode(sys::mode_of(st)),
            linked: true,
        };
        let after = After::Present {
            id,
            version: expect.version(),
        };
        let mut effect = Effect::new(
            &copy,
            after,
            Undo::Unlink {
                slot,
                id,
                dir: false,
            },
        );
        effect.outcome = OpOutcome::new(expect.clone());
        effect.outcome.captured = Some(info);
        Ok(effect)
    }

    /// Copies the regular file `expect` to the new name `into`, reading
    /// through one handle and hashing while copying (§6.5 steps 1 and 2).
    fn copied(
        &self,
        expect: &Observation,
        st: &Stat,
        sdir: BorrowedFd<'_>,
        into: &HomePath,
        dest: &Chain,
        mode: u32,
    ) -> Result<Effect, FsError> {
        let at = &expect.at;
        let src = sys::open_file(sdir, at.file_name()).map_err(|e| sys::os_error(e, at))?;
        let opened = rustix::fs::fstat(&src).map_err(|e| sys::os_error(e, at))?;
        if sys::kind_of(&opened) != EntryKind::Regular || sys::id_of(&opened) != sys::id_of(st) {
            return Err(sys::stale(StaleWhat::Identity, at));
        }
        let ddir = dest.fd(self.home());
        let dname = into.file_name();
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let fd = rustix::fs::openat(ddir, dname, flags, sys::mode(0o600))
            .map_err(|e| sys::os_error(e, into))?;
        let slot = Slot::new(ddir, dname, into)?;
        let mut out = File::from(fd);
        let copied = (|| {
            let mut src = File::from(src);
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
            // The bytes actually read must be the observed version (A16).
            let read = Version {
                sha256,
                mode: Some(sys::mode_of(&opened)),
            };
            if Some(read) != expect.version() {
                return Err(sys::stale(StaleWhat::Version, at));
            }
            rustix::fs::fchmod(&out, sys::mode(mode)).map_err(|e| sys::os_error(e, into))?;
            out.sync_all().map_err(|e| sys::io_error(&e, into))?;
            let st = rustix::fs::fstat(&out).map_err(|e| sys::os_error(e, into))?;
            Ok((sys::id_of(&st), sha256, sys::mode_of(&st)))
        })();
        let (id, sha256, written_mode) = match copied {
            Ok(done) => done,
            Err(e) => {
                let _ = rustix::fs::unlinkat(ddir, dname, AtFlags::empty());
                return Err(e);
            }
        };
        let version = Version {
            sha256,
            mode: Some(written_mode),
        };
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
            security: SecurityInfo::unix_mode(sys::mode_of(&opened)),
            linked: false,
        };
        let after = After::Present {
            id,
            version: Some(version),
        };
        let undo = Undo::Unlink {
            slot,
            id,
            dir: false,
        };
        let mut effect = Effect::new(&copy, after, undo);
        effect.outcome = OpOutcome::new(expect.clone());
        effect.outcome.captured = Some(info);
        Ok(effect)
    }

    /// Renames the backup of a link back over `expect` (§7.4 step 3).
    fn restore_link(&self, backup: &Observation, expect: &Observation) -> Result<Effect, FsError> {
        let at = &expect.at;
        let (chain, st) = self.check(expect)?;
        let (bchain, bst) = self.check(backup)?;
        let bid = sys::id_of(&present(bst, &backup.at)?);
        let dir = chain.fd(self.home());
        let bdir = bchain.fd(self.home());
        let (name, bname) = (at.file_name(), backup.at.file_name());
        let after = After::Present {
            id: bid,
            version: backup.version(),
        };
        let Some(st) = st else {
            rename_noreplace(bdir, bname, dir, name).map_err(|e| sys::os_error(e, at))?;
            let undo = Undo::RenameBack {
                from: Slot::new(dir, name, at)?,
                to: Slot::new(bdir, bname, at)?,
                id: bid,
            };
            return Ok(Effect::new(expect, after, undo));
        };
        let (kind, old_id) = (sys::kind_of(&st), sys::id_of(&st));
        let mut displaced = None;
        let undo = match rustix::fs::renameat_with(bdir, bname, dir, name, RenameFlags::EXCHANGE) {
            Ok(()) => match verify(bdir, bname, kind, old_id, expect.version(), at)? {
                Ok(()) => {
                    displaced = Some((Slot::new(bdir, bname, at)?, old_id));
                    Undo::Exchange {
                        a: Slot::new(dir, name, at)?,
                        a_id: bid,
                        b: Slot::new(bdir, bname, at)?,
                        b_id: old_id,
                        unlink_b: false,
                    }
                }
                Err(what) => {
                    let back =
                        rustix::fs::renameat_with(bdir, bname, dir, name, RenameFlags::EXCHANGE);
                    let applied = if back.is_ok() {
                        Applied::No
                    } else {
                        Applied::Yes
                    };
                    return Err(sys::stale(what, at).with_applied(applied));
                }
            },
            Err(e) if sys::is_unsupported(e) => {
                if let Err(what) = verify(dir, name, kind, old_id, expect.version(), at)? {
                    return Err(sys::stale(what, at));
                }
                rustix::fs::renameat(bdir, bname, dir, name).map_err(|e| sys::os_error(e, at))?;
                Undo::Irreversible
            }
            Err(e) => return Err(sys::os_error(e, at)),
        };
        let _ = rustix::fs::fsync(dir);
        let mut effect = Effect::new(expect, after, undo);
        effect.displaced = displaced;
        Ok(effect)
    }

    /// A rename that never replaces anything (§6.3, initialization).
    fn move_dir(&self, expect: &Observation, to: &Observation) -> Result<Effect, FsError> {
        let at = &expect.at;
        let (schain, st) = self.check(expect)?;
        let st = present(st, at)?;
        if sys::kind_of(&st) != EntryKind::Directory {
            return Err(not_regular(sys::kind_of(&st), at));
        }
        let (dchain, _) = self.check_free(to)?;
        let sdir = schain.fd(self.home());
        let ddir = dchain.fd(self.home());
        let (sname, dname) = (at.file_name(), to.at.file_name());
        match rustix::fs::renameat_with(sdir, sname, ddir, dname, RenameFlags::NOREPLACE) {
            Ok(()) => {}
            Err(e) if e == Errno::EXIST || e == Errno::NOTEMPTY => {
                return Err(FsError::new(FsErrorKind::AlreadyExists, to.at.clone()));
            }
            Err(e) => return Err(sys::os_error(e, &to.at)),
        }
        let _ = rustix::fs::fsync(sdir);
        let _ = rustix::fs::fsync(ddir);
        let id = sys::id_of(&st);
        let undo = Undo::RenameBack {
            from: Slot::new(ddir, dname, &to.at)?,
            to: Slot::new(sdir, sname, at)?,
            id,
        };
        let after = After::Present { id, version: None };
        Ok(Effect::new(to, after, undo))
    }

    /// Checks an observation of a name that must be free; an occupied name
    /// is `AlreadyExists`.
    fn check_free(&self, to: &Observation) -> Result<(Chain, Option<Stat>), FsError> {
        match self.check(to) {
            Err(FsError {
                kind: FsErrorKind::Stale(StaleWhat::Occupied),
                ..
            }) => Err(FsError::new(FsErrorKind::AlreadyExists, to.at.clone())),
            other => other,
        }
    }

    /// Deletes the entries of `listing` whose kind and identity still
    /// match, deepest first, then the root when it is empty (§4.10).
    fn remove_tree(&self, expect: &Observation, listing: &TreeListing) -> Result<Effect, FsError> {
        let at = &expect.at;
        let (chain, st) = self.check(expect)?;
        let st = present(st, at)?;
        if sys::kind_of(&st) != EntryKind::Directory {
            return Err(not_regular(sys::kind_of(&st), at));
        }
        let dir = chain.fd(self.home());
        let root = match sys::open_child_dir(dir, at.file_name(), at, at)? {
            Child::Dir(root) if root.id == sys::id_of(&st) => root,
            _ => return Err(sys::stale(StaleWhat::Identity, at)),
        };
        remove_listed(&root, "", listing, at)?;
        let mut kept = Vec::new();
        list_rel(&root, "", at, &mut kept)?;
        let after = if kept.is_empty() {
            let slot = Slot::new(dir, at.file_name(), at)?;
            if slot.unlink_if(root.id, true) {
                After::Missing
            } else {
                After::Present {
                    id: root.id,
                    version: None,
                }
            }
        } else {
            After::Present {
                id: root.id,
                version: None,
            }
        };
        let _ = rustix::fs::fsync(dir);
        let mut effect = Effect::new(expect, after, Undo::Irreversible);
        effect.outcome.kept = kept;
        Ok(effect)
    }
}

/// Whether a failed hard link can fall back to a copy (§6.5).
fn can_copy_instead(errno: Errno) -> bool {
    errno == Errno::XDEV
        || errno == Errno::PERM
        || errno == Errno::MLINK
        || errno == Errno::ACCESS
        || sys::is_unsupported(errno)
}

fn remove_listed(
    dir: &Dir,
    prefix: &str,
    listing: &TreeListing,
    at: &HomePath,
) -> Result<(), FsError> {
    for name in sys::read_names(dir.fd.as_fd(), at)? {
        let rel = join_rel(prefix, &name);
        let Some(st) = sys::lstat_at(dir.fd.as_fd(), &name).map_err(|e| sys::os_error(e, at))?
        else {
            continue;
        };
        let (kind, id) = (sys::kind_of(&st), sys::id_of(&st));
        let listed = listing
            .entries
            .get(&rel)
            .is_some_and(|entry| entry.kind == kind && entry.id == id);
        if !listed {
            continue;
        }
        // Entries that cannot be removed are reported in `kept`.
        if kind == EntryKind::Directory {
            let child_at = at.join(&rel).unwrap_or_else(|_| at.clone());
            if let Child::Dir(child) = sys::open_child_dir(dir.fd.as_fd(), &name, &child_at, at)?
                && child.id == id
            {
                remove_listed(&child, &rel, listing, at)?;
                let _ = rustix::fs::unlinkat(dir.fd.as_fd(), name.as_str(), AtFlags::REMOVEDIR);
            }
        } else {
            let _ = rustix::fs::unlinkat(dir.fd.as_fd(), name.as_str(), AtFlags::empty());
        }
    }
    Ok(())
}

/// Every relative path under `dir`.
fn list_rel(dir: &Dir, prefix: &str, at: &HomePath, out: &mut Vec<String>) -> Result<(), FsError> {
    for name in sys::read_names(dir.fd.as_fd(), at)? {
        let rel = join_rel(prefix, &name);
        let child_at = at.join(&rel).unwrap_or_else(|_| at.clone());
        if let Ok(Child::Dir(child)) = sys::open_child_dir(dir.fd.as_fd(), &name, &child_at, at) {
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

/// How `capture` copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Capture {
    /// A rollback snapshot: always a `0600` copy (§6.5).
    Snapshot,
    /// A takeover backup that copies, keeping the permission bits.
    BackupCopy,
    /// A takeover backup that tries a hard link first.
    BackupLink,
}

/// A bound operation between `prepare` and `execute`.
struct Pending<'a> {
    fs: &'a UnixFs,
    op: FsOp<'a>,
    /// The parents of a capture or backup destination found by `prepare`.
    dest: Vec<FileId>,
    _held: Vec<Chain>,
}

struct Done<'a> {
    fs: &'a UnixFs,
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
            FsOp::SetMode { expect, mode } => fs.set_mode(expect, mode)?,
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
    /// Steps 4 and 5: walks from home again. When the path no longer leads
    /// to the held directories, undoes the operation through them; when
    /// the target is not the expected result, leaves it alone.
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
        effect.clean_up();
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

/// A directory held from home down by `hold_dir`.
struct Held<'a> {
    fs: &'a UnixFs,
    at: HomePath,
    _parents: Chain,
    dir: Dir,
}

impl HeldDir for Held<'_> {
    fn at(&self) -> &HomePath {
        &self.at
    }

    fn work_dir(&self) -> WorkDir<'_> {
        WorkDir::Fd(self.dir.fd.as_fd())
    }

    fn recheck(&self) -> Result<(), FsError> {
        match sys::walk_dir(self.fs.home(), &self.at) {
            Ok((_, dir)) if dir.id == self.dir.id => Ok(()),
            _ => Err(sys::stale(StaleWhat::PathMoved, &self.at)),
        }
    }
}

impl FsMutate for UnixFs {
    fn ensure_private_dir(&self, _proof: &BindProof<'_>, at: &HomePath) -> Result<(), FsError> {
        self.make_dirs(at, 0o700).map(drop)
    }

    fn hold_dir<'a>(
        &'a self,
        _proof: &BindProof<'_>,
        expect: &Observation,
    ) -> Result<Box<dyn HeldDir + 'a>, FsError> {
        let at = &expect.at;
        let (chain, st) = self.check(expect)?;
        let st = present(st, at)?;
        if sys::kind_of(&st) != EntryKind::Directory {
            return Err(not_regular(sys::kind_of(&st), at));
        }
        let dir = match sys::open_child_dir(chain.fd(self.home()), at.file_name(), at, at)? {
            Child::Dir(dir) if dir.id == sys::id_of(&st) => dir,
            _ => return Err(sys::stale(StaleWhat::Identity, at)),
        };
        Ok(Box::new(Held {
            fs: self,
            at: at.clone(),
            _parents: chain,
            dir,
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
        let flags = OFlags::WRONLY
            | OFlags::APPEND
            | OFlags::CREATE
            | OFlags::NOFOLLOW
            | OFlags::NONBLOCK
            | OFlags::CLOEXEC;
        let fd = match rustix::fs::openat(
            chain.fd(self.home()),
            file.file_name(),
            flags,
            sys::mode(0o600),
        ) {
            Ok(fd) => fd,
            Err(Errno::LOOP) => return Err(not_regular(EntryKind::Symlink, file)),
            Err(e) => return Err(sys::os_error(e, file)),
        };
        let st = rustix::fs::fstat(&fd).map_err(|e| sys::os_error(e, file))?;
        if sys::kind_of(&st) != EntryKind::Regular {
            return Err(not_regular(sys::kind_of(&st), file));
        }
        let mut file_handle = File::from(fd);
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        file_handle
            .write_all(&bytes)
            .and_then(|()| file_handle.sync_data())
            .map_err(|e| sys::io_error(&e, file))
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
                let (chain, st) = self.check(expect)?;
                if let Some(kind) = st.as_ref().map(sys::kind_of)
                    && !matches!(kind, EntryKind::Regular | EntryKind::Symlink)
                {
                    return Err(not_regular(kind, &expect.at));
                }
                held.push(chain);
            }
            FsOp::SetMode { expect, .. }
            | FsOp::CreateDir { expect, .. }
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
                if sys::lstat_at(chain.fd(self.home()), into.file_name())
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
        let pid = rustix::process::getpid().as_raw_nonzero();
        let name = format!(".{}.rosamta-tmp.{pid}.{seq}", at.file_name());
        let joined = match at.parent() {
            Some(parent) => parent.join(&name),
            None => HomePath::parse(&name),
        };
        // A valid component with a prefix and suffix stays valid.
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
            Some(parent) => match sys::walk_dir(self.home(), parent) {
                Ok((_, dir)) => Some(dir),
                Err(FsError {
                    kind: FsErrorKind::NotFound,
                    ..
                }) => {
                    // `walk_dir` also reports a parent blocked by a file as
                    // missing; only a real `ENOENT` counts (03 C4).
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
        let (fd, id) = match &dir {
            Some(dir) => (dir.fd.as_fd(), dir.id),
            None => (self.home(), self.home_id),
        };
        if id.persistent() != *dir_id {
            let depth = parent.map_or(0, HomePath::depth);
            return Err(sys::stale(
                StaleWhat::Parent { depth },
                parent.unwrap_or(&at),
            ));
        }
        // Steps 3 to 5.
        match sys::lstat_at(fd, name).map_err(|e| sys::os_error(e, &at))? {
            None => Ok(()),
            Some(st) if sys::kind_of(&st) == EntryKind::Regular => {
                match rustix::fs::unlinkat(fd, name, AtFlags::empty()) {
                    Ok(()) | Err(Errno::NOENT) => Ok(()),
                    Err(e) => Err(sys::os_error(e, &at)),
                }
            }
            Some(st) => Err(not_regular(sys::kind_of(&st), &at)),
        }
    }
}

impl UnixFs {
    /// A path to report an unusable temporary name directly in home.
    fn temp_anchor(&self) -> HomePath {
        HomePath::parse("_").unwrap_or_else(|_| unreachable!("a valid component"))
    }
}
