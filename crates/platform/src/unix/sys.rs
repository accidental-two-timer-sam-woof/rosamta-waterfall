//! Low-level helpers over rustix: errors, identities, walks from the home
//! handle, and hashing (SDS §6.1, §6.3).

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::{Duration, SystemTime};

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    EntryKind, EntryState, FileId, FsError, FsErrorKind, OsErrorInfo, OtherKind, Sha256, StaleWhat,
    Version,
};
use rustix::fs::{AtFlags, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;
use sha2::Digest;

/// Flags for every directory opened during a walk (ASM-05). `NONBLOCK`
/// keeps a FIFO swapped in for a directory from blocking the open.
const DIR_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC)
    .union(OFlags::NONBLOCK);

/// Flags for opening a regular file to read it (ASM-21).
const READ_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::CLOEXEC);

/// The read buffer for hashing without keeping the content.
const CHUNK: usize = 64 * 1024;

pub(super) fn os_info(errno: Errno) -> OsErrorInfo {
    OsErrorInfo {
        code: errno.raw_os_error(),
        message: io::Error::from(errno).to_string(),
    }
}

/// Maps an OS error. Only `ENOENT` becomes `NotFound` (03 C4).
pub(super) fn os_error(errno: Errno, at: &HomePath) -> FsError {
    let kind = if errno == Errno::NOENT {
        FsErrorKind::NotFound
    } else if errno == Errno::ACCESS || errno == Errno::PERM {
        FsErrorKind::PermissionDenied
    } else if errno == Errno::NOSPC || errno == Errno::DQUOT {
        FsErrorKind::NoSpace
    } else if errno == Errno::XDEV {
        FsErrorKind::CrossDevice
    } else if errno == Errno::EXIST {
        FsErrorKind::AlreadyExists
    } else if is_unsupported(errno) {
        FsErrorKind::Unsupported
    } else {
        FsErrorKind::Io
    };
    FsError::new(kind, at.clone()).with_os(os_info(errno))
}

pub(super) fn io_error(error: &io::Error, at: &HomePath) -> FsError {
    match error.raw_os_error() {
        Some(code) => os_error(Errno::from_raw_os_error(code), at),
        None => FsError::new(FsErrorKind::Io, at.clone()).with_os(OsErrorInfo {
            code: 0,
            message: error.to_string(),
        }),
    }
}

/// Whether the file system does not support a flag such as
/// `RENAME_EXCHANGE` (ASM-17).
pub(super) fn is_unsupported(errno: Errno) -> bool {
    errno == Errno::INVAL
        || errno == Errno::NOTSUP
        || errno == Errno::OPNOTSUPP
        || errno == Errno::NOSYS
}

pub(super) fn stale(what: StaleWhat, at: &HomePath) -> FsError {
    FsError::new(FsErrorKind::Stale(what), at.clone())
}

pub(super) fn kind_of(st: &Stat) -> EntryKind {
    match FileType::from_raw_mode(st.st_mode) {
        FileType::RegularFile => EntryKind::Regular,
        FileType::Directory => EntryKind::Directory,
        FileType::Symlink => EntryKind::Symlink,
        FileType::Fifo => EntryKind::Other(OtherKind::Fifo),
        FileType::Socket => EntryKind::Other(OtherKind::Socket),
        FileType::CharacterDevice | FileType::BlockDevice | FileType::Unknown => {
            EntryKind::Other(OtherKind::Device)
        }
    }
}

// The casts are no-ops on Linux but not on macOS (`st_dev` is `i32`,
// `st_mode` is `u16`).
#[allow(clippy::unnecessary_cast)]
pub(super) fn id_of(st: &Stat) -> FileId {
    FileId::unix(st.st_dev as u64, st.st_ino as u64)
}

#[allow(clippy::unnecessary_cast)]
pub(super) fn mode_of(st: &Stat) -> u32 {
    st.st_mode as u32 & 0o7777
}

#[allow(clippy::unnecessary_cast)]
pub(super) fn size_of_stat(st: &Stat) -> u64 {
    st.st_size.max(0) as u64
}

#[allow(clippy::unnecessary_cast)]
pub(super) fn modified(st: &Stat) -> SystemTime {
    to_time(st.st_mtime as i64, st.st_mtime_nsec as i64)
}

#[allow(clippy::unnecessary_cast)]
pub(super) fn changed(st: &Stat) -> SystemTime {
    to_time(st.st_ctime as i64, st.st_ctime_nsec as i64)
}

fn to_time(secs: i64, nanos: i64) -> SystemTime {
    let nanos = Duration::from_nanos(nanos.clamp(0, 999_999_999) as u64);
    if secs >= 0 {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs as u64) + nanos
    } else {
        SystemTime::UNIX_EPOCH - Duration::from_secs(secs.unsigned_abs()) + nanos
    }
}

pub(super) fn mode(bits: u32) -> Mode {
    Mode::from_raw_mode(bits as rustix::fs::RawMode)
}

/// `fstatat(dir, name, AT_SYMLINK_NOFOLLOW)`; `None` when it is missing.
pub(super) fn lstat_at(dir: BorrowedFd<'_>, name: &str) -> Result<Option<Stat>, Errno> {
    match rustix::fs::statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(st) => Ok(Some(st)),
        Err(Errno::NOENT) => Ok(None),
        Err(e) => Err(e),
    }
}

pub(super) fn read_link(dir: BorrowedFd<'_>, name: &str) -> Option<String> {
    rustix::fs::readlinkat(dir, name, Vec::new())
        .ok()
        .map(|target| target.to_string_lossy().into_owned())
}

/// Opens a regular file for reading without following a link.
pub(super) fn open_file(dir: BorrowedFd<'_>, name: &str) -> Result<OwnedFd, Errno> {
    rustix::fs::openat(dir, name, READ_FLAGS, Mode::empty())
}

/// A directory held open, with its identity.
#[derive(Debug)]
pub(super) struct Dir {
    pub fd: OwnedFd,
    pub id: FileId,
}

/// What a walk found at one component.
pub(super) enum Child {
    Dir(Dir),
    Missing,
    /// It exists but is neither a directory nor a link.
    NotDir(EntryKind),
}

/// Opens `name` in `parent` as a directory without following links.
/// `component` is the path of `name`, `at` the path being walked.
pub(super) fn open_child_dir(
    parent: BorrowedFd<'_>,
    name: &str,
    component: &HomePath,
    at: &HomePath,
) -> Result<Child, FsError> {
    match rustix::fs::openat(parent, name, DIR_FLAGS, Mode::empty()) {
        Ok(fd) => {
            let st = rustix::fs::fstat(&fd).map_err(|e| os_error(e, at))?;
            Ok(Child::Dir(Dir { id: id_of(&st), fd }))
        }
        Err(Errno::NOENT) => Ok(Child::Missing),
        Err(errno) if errno == Errno::LOOP || errno == Errno::NOTDIR => {
            match lstat_at(parent, name).map_err(|e| os_error(e, at))? {
                None => Ok(Child::Missing),
                Some(st) => match kind_of(&st) {
                    EntryKind::Symlink => Err(FsError::new(
                        FsErrorKind::LinkInPath {
                            component: component.clone(),
                            points_to: read_link(parent, name),
                        },
                        at.clone(),
                    )),
                    // Swapped for a directory while it was being opened.
                    EntryKind::Directory => Err(os_error(errno, at)),
                    kind => Ok(Child::NotDir(kind)),
                },
            }
        }
        Err(errno) => Err(os_error(errno, at)),
    }
}

/// The directories from home down to the parent of a path, held open.
/// Home itself is not part of the chain.
#[derive(Debug, Default)]
pub(super) struct Chain {
    pub dirs: Vec<Dir>,
}

impl Chain {
    pub fn ids(&self) -> Vec<FileId> {
        self.dirs.iter().map(|dir| dir.id).collect()
    }

    /// The deepest directory, or `home` when the chain is empty.
    pub fn fd<'a>(&'a self, home: BorrowedFd<'a>) -> BorrowedFd<'a> {
        self.dirs.last().map_or(home, |dir| dir.fd.as_fd())
    }
}

/// The result of walking the parents of a path.
pub(super) enum Walk {
    /// Every parent exists.
    Found(Chain),
    /// A parent is missing, or exists but is not a directory.
    Partial {
        chain: Chain,
        blocker: Option<(HomePath, EntryKind)>,
    },
}

/// Walks the parents of `at` from `home`, never following links (§6.1).
pub(super) fn walk_parents(home: BorrowedFd<'_>, at: &HomePath) -> Result<Walk, FsError> {
    let prefixes = at.ancestors_and_self();
    let mut chain = Chain::default();
    for prefix in &prefixes[..prefixes.len() - 1] {
        let parent = chain.fd(home);
        match open_child_dir(parent, prefix.file_name(), prefix, at)? {
            Child::Dir(dir) => chain.dirs.push(dir),
            Child::Missing => {
                return Ok(Walk::Partial {
                    chain,
                    blocker: None,
                });
            }
            Child::NotDir(kind) => {
                return Ok(Walk::Partial {
                    chain,
                    blocker: Some((prefix.clone(), kind)),
                });
            }
        }
    }
    Ok(Walk::Found(chain))
}

/// Walks every component of `at`, which must be a directory.
pub(super) fn walk_dir(home: BorrowedFd<'_>, at: &HomePath) -> Result<(Chain, Dir), FsError> {
    let Walk::Found(chain) = walk_parents(home, at)? else {
        return Err(FsError::new(FsErrorKind::NotFound, at.clone()));
    };
    match open_child_dir(chain.fd(home), at.file_name(), at, at)? {
        Child::Dir(dir) => Ok((chain, dir)),
        Child::Missing => Err(FsError::new(FsErrorKind::NotFound, at.clone())),
        Child::NotDir(kind) => Err(FsError::new(FsErrorKind::NotRegular(kind), at.clone())),
    }
}

/// What reading a regular file produced.
pub(super) struct Hashed {
    pub sha256: Sha256,
    pub content: Option<Vec<u8>>,
}

/// Hashes a file from its current offset. With `keep`, the content is
/// kept and a file that grows past the limit fails with `TooLarge` after
/// reading one byte more than the limit.
pub(super) fn hash_file(
    file: &mut File,
    keep: Option<u64>,
    at: &HomePath,
) -> Result<Hashed, FsError> {
    match keep {
        Some(limit) => {
            let mut bytes = Vec::new();
            file.by_ref()
                .take(limit.saturating_add(1))
                .read_to_end(&mut bytes)
                .map_err(|e| io_error(&e, at))?;
            let size = bytes.len() as u64;
            if size > limit {
                return Err(FsError::new(
                    FsErrorKind::TooLarge { limit, size },
                    at.clone(),
                ));
            }
            Ok(Hashed {
                sha256: Sha256::digest(&bytes),
                content: Some(bytes),
            })
        }
        None => {
            let mut hasher = sha2::Sha256::new();
            let mut buf = vec![0; CHUNK];
            loop {
                let n = match file.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => n,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    Err(e) => return Err(io_error(&e, at)),
                };
                hasher.update(&buf[..n]);
            }
            Ok(Hashed {
                sha256: Sha256::from_bytes(hasher.finalize().into()),
                content: None,
            })
        }
    }
}

/// Fails with `TooLarge` when the opened file is larger than `keep`.
pub(super) fn check_size(st: &Stat, keep: Option<u64>, at: &HomePath) -> Result<(), FsError> {
    let size = size_of_stat(st);
    match keep {
        Some(limit) if size > limit => Err(FsError::new(
            FsErrorKind::TooLarge { limit, size },
            at.clone(),
        )),
        _ => Ok(()),
    }
}

/// The version of an opened regular file: hashes it from the start.
pub(super) fn version_of(
    fd: OwnedFd,
    st: &Stat,
    keep: Option<u64>,
    at: &HomePath,
) -> Result<(Version, Option<Vec<u8>>), FsError> {
    check_size(st, keep, at)?;
    let mut file = File::from(fd);
    let read = hash_file(&mut file, keep, at)?;
    let version = Version {
        sha256: read.sha256,
        mode: Some(mode_of(st)),
    };
    Ok((version, read.content))
}

/// Observes `name` in `dir` without following links. A regular file is
/// opened with `O_NOFOLLOW | O_NONBLOCK` and checked through its handle
/// before it is read (§6.3, ASM-21); other kinds are never opened.
pub(super) fn entry_state(
    dir: BorrowedFd<'_>,
    name: &str,
    at: &HomePath,
    keep: Option<u64>,
) -> Result<(EntryState, Option<Vec<u8>>), FsError> {
    // A file swapped while it is opened is observed again.
    for _ in 0..3 {
        let Some(st) = lstat_at(dir, name).map_err(|e| os_error(e, at))? else {
            return Ok((EntryState::Missing { blocker: None }, None));
        };
        let kind = kind_of(&st);
        if kind != EntryKind::Regular {
            let state = EntryState::Present {
                kind,
                id: id_of(&st),
                version: None,
            };
            return Ok((state, None));
        }
        let fd = match open_file(dir, name) {
            Ok(fd) => fd,
            Err(e) if e == Errno::NOENT || e == Errno::LOOP => continue,
            Err(e) => return Err(os_error(e, at)),
        };
        let opened = rustix::fs::fstat(&fd).map_err(|e| os_error(e, at))?;
        if kind_of(&opened) != EntryKind::Regular || id_of(&opened) != id_of(&st) {
            continue;
        }
        let (version, content) = version_of(fd, &opened, keep, at)?;
        let state = EntryState::Present {
            kind,
            id: id_of(&opened),
            version: Some(version),
        };
        return Ok((state, content));
    }
    Err(
        FsError::new(FsErrorKind::Io, at.clone()).with_os(OsErrorInfo {
            code: 0,
            message: "the file kept changing while it was observed".to_owned(),
        }),
    )
}

/// The names in a directory, without `.` and `..`. A name that is not
/// UTF-8 is converted lossily; callers check identities before acting on
/// an entry.
pub(super) fn read_names(dir: BorrowedFd<'_>, at: &HomePath) -> Result<Vec<String>, FsError> {
    let entries = rustix::fs::Dir::read_from(dir).map_err(|e| os_error(e, at))?;
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| os_error(e, at))?;
        let name = entry.file_name().to_bytes();
        if name == b"." || name == b".." {
            continue;
        }
        names.push(String::from_utf8_lossy(name).into_owned());
    }
    names.sort();
    Ok(names)
}
