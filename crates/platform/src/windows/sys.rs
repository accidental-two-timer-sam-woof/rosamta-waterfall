//! Low-level Win32 helpers: extended paths, handles, identities, walks from
//! the home handle, reparse points, and hashing (SDS §6.1, §6.3, §7.3).

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read};
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, SystemTime};

use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    EntryKind, EntryState, FileId, FsError, FsErrorKind, OsErrorInfo, OtherKind, Sha256, StaleWhat,
    Version,
};
use sha2::Digest;
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_LINK_INFORMATION, FileLinkInformation, NtSetInformationFile,
};
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_CALL_NOT_IMPLEMENTED, ERROR_DISK_FULL,
    ERROR_FILE_EXISTS, ERROR_FILE_NOT_FOUND, ERROR_HANDLE_DISK_FULL, ERROR_INVALID_FUNCTION,
    ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, ERROR_NOT_SAME_DEVICE, ERROR_NOT_SUPPORTED,
    ERROR_PATH_NOT_FOUND, ERROR_SHARING_VIOLATION, ERROR_TOO_MANY_LINKS, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE, RtlNtStatusToDosError, WIN32_ERROR,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, DeleteFileW, FILE_ATTRIBUTE_DIRECTORY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_BASIC_INFO,
    FILE_CASE_SENSITIVE_INFO, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_LIST_DIRECTORY, FILE_NAME_NORMALIZED,
    FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_STANDARD_INFO, FileAttributeTagInfo, FileBasicInfo,
    FileCaseSensitiveInfo, FileDispositionInfo, FileIdInfo, FileRenameInfoEx, FileStandardInfo,
    FindClose, FindFirstFileW, FindNextFileW, FlushFileBuffers, GetFileInformationByHandle,
    GetFileInformationByHandleEx, GetFinalPathNameByHandleW, MOVEFILE_REPLACE_EXISTING,
    MOVEFILE_WRITE_THROUGH, MoveFileExW, OPEN_EXISTING, SetFileInformationByHandle,
    VOLUME_NAME_DOS, WIN32_FIND_DATAW,
};
use windows_sys::Win32::System::IO::{DeviceIoControl, IO_STATUS_BLOCK};

/// `FSCTL_GET_REPARSE_POINT` from `winioctl.h`.
const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;
/// `IO_REPARSE_TAG_SYMLINK` from `winnt.h`.
pub(super) const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
/// `IO_REPARSE_TAG_MOUNT_POINT` from `winnt.h`.
const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
/// `FILE_CS_FLAG_CASE_SENSITIVE_DIR` from `winnt.h`.
const FILE_CS_FLAG_CASE_SENSITIVE_DIR: u32 = 0x0000_0001;
/// `FILE_RENAME_FLAG_REPLACE_IF_EXISTS` from `winbase.h`.
pub(super) const FILE_RENAME_FLAG_REPLACE_IF_EXISTS: u32 = 0x0000_0001;
/// `FILE_RENAME_FLAG_POSIX_SEMANTICS` from `winbase.h`.
pub(super) const FILE_RENAME_FLAG_POSIX_SEMANTICS: u32 = 0x0000_0002;
/// `DELETE` standard access right from `winnt.h`.
pub(super) const DELETE_ACCESS: u32 = 0x0001_0000;
/// `READ_CONTROL` standard access right from `winnt.h`.
pub(super) const READ_CONTROL_ACCESS: u32 = 0x0002_0000;
/// `WRITE_DAC` standard access right from `winnt.h`.
pub(super) const WRITE_DAC_ACCESS: u32 = 0x0004_0000;
/// `SYNCHRONIZE` standard access right from `winnt.h`.
pub(super) const SYNCHRONIZE_ACCESS: u32 = 0x0010_0000;

/// 100-nanosecond intervals between 1601-01-01 and 1970-01-01 UTC.
const WINDOWS_EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;

/// The read buffer for hashing without keeping the content.
const CHUNK: usize = 64 * 1024;

/// Maximum size of a Windows reparse data buffer (16 KiB).
const MAX_REPARSE_BUFFER: usize = 16 * 1024;

pub(super) fn last_error() -> WIN32_ERROR {
    // SAFETY: `GetLastError` reads thread-local error state.
    unsafe { GetLastError() }
}

pub(super) fn os_info(code: WIN32_ERROR) -> OsErrorInfo {
    let raw = code as i32;
    OsErrorInfo {
        code: raw,
        message: io::Error::from_raw_os_error(raw).to_string(),
    }
}

pub(super) fn is_not_found(code: WIN32_ERROR) -> bool {
    code == ERROR_FILE_NOT_FOUND || code == ERROR_PATH_NOT_FOUND
}

pub(super) fn is_exists(code: WIN32_ERROR) -> bool {
    code == ERROR_ALREADY_EXISTS || code == ERROR_FILE_EXISTS
}

/// Whether the filesystem or OS does not support a Win32 info class or flag
/// such as `FileRenameInfoEx` (ASM-24).
pub(super) fn is_unsupported(code: WIN32_ERROR) -> bool {
    code == ERROR_INVALID_PARAMETER
        || code == ERROR_NOT_SUPPORTED
        || code == ERROR_INVALID_FUNCTION
        || code == ERROR_CALL_NOT_IMPLEMENTED
}

/// Whether a failed hard link can fall back to a copy (§6.5).
pub(super) fn can_copy_instead(code: WIN32_ERROR) -> bool {
    code == ERROR_NOT_SAME_DEVICE
        || code == ERROR_ACCESS_DENIED
        || code == ERROR_TOO_MANY_LINKS
        || is_unsupported(code)
}

/// Maps a Win32 error code. Only `ERROR_FILE_NOT_FOUND` and
/// `ERROR_PATH_NOT_FOUND` become `NotFound` (03 C4).
pub(super) fn os_error(code: WIN32_ERROR, at: &HomePath) -> FsError {
    let kind = if is_not_found(code) {
        FsErrorKind::NotFound
    } else if code == ERROR_ACCESS_DENIED || code == ERROR_SHARING_VIOLATION {
        FsErrorKind::PermissionDenied
    } else if code == ERROR_DISK_FULL || code == ERROR_HANDLE_DISK_FULL {
        FsErrorKind::NoSpace
    } else if code == ERROR_NOT_SAME_DEVICE {
        FsErrorKind::CrossDevice
    } else if is_exists(code) {
        FsErrorKind::AlreadyExists
    } else if is_unsupported(code) {
        FsErrorKind::Unsupported
    } else {
        FsErrorKind::Io
    };
    FsError::new(kind, at.clone()).with_os(os_info(code))
}

pub(super) fn io_error(error: &io::Error, at: &HomePath) -> FsError {
    match error.raw_os_error() {
        Some(code) => os_error(code as WIN32_ERROR, at),
        None => FsError::new(FsErrorKind::Io, at.clone()).with_os(OsErrorInfo {
            code: 0,
            message: error.to_string(),
        }),
    }
}

pub(super) fn stale(what: StaleWhat, at: &HomePath) -> FsError {
    FsError::new(FsErrorKind::Stale(what), at.clone())
}

/// Encodes an `OsStr` as a null-terminated UTF-16 vector for Win32 `*W` APIs.
pub(super) fn to_wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Encodes a `&str` as UTF-16 without a trailing NUL (for `FILE_RENAME_INFO` /
/// `FILE_LINK_INFORMATION` `FileName`).
pub(super) fn to_wide_no_nul(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().collect()
}

/// Strips the `\\?\` extended-length prefix for normal DOS paths (`\\?\C:\...`
/// -> `C:\...`). Leaves UNC extended paths (`\\?\UNC\...`) and other paths as
/// they are.
pub(super) fn strip_extended_prefix(path: &Path) -> PathBuf {
    let Some(s) = path.to_str() else {
        return path.to_path_buf();
    };
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        let mut chars = rest.chars();
        if matches!(
            (chars.next(), chars.next(), chars.next()),
            (Some(c), Some(':'), Some('\\')) if c.is_ascii_alphabetic()
        ) {
            return PathBuf::from(rest);
        }
    }
    path.to_path_buf()
}

/// Ensures a path has the `\\?\` extended-length prefix for Win32 calls (§6.1).
pub(super) fn extended_child(parent_extended: &Path, name: &str) -> PathBuf {
    parent_extended.join(name)
}

/// Opens a file or directory via `CreateFileW`, returning an `OwnedHandle`.
pub(super) fn create_file_w(
    path: &Path,
    access: u32,
    share: u32,
    disposition: u32,
    flags: u32,
    security: *const windows_sys::Win32::Security::SECURITY_ATTRIBUTES,
) -> Result<OwnedHandle, WIN32_ERROR> {
    let wide = to_wide(path.as_os_str());
    // SAFETY: `wide` is null-terminated; `security` is either null or valid
    // for the duration of the call.
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            access,
            share,
            security,
            disposition,
            flags,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return Err(last_error());
    }
    // SAFETY: `raw` is a valid newly opened Win32 handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

/// Queries the normalized DOS path of an open handle via
/// `GetFinalPathNameByHandleW` (returns a `\\?\...` path).
pub(super) fn final_path(handle: BorrowedHandle<'_>) -> Result<PathBuf, WIN32_ERROR> {
    let raw = handle.as_raw_handle();
    let flags = FILE_NAME_NORMALIZED | VOLUME_NAME_DOS;
    // SAFETY: first call with null buffer returns required length including NUL.
    let len = unsafe { GetFinalPathNameByHandleW(raw, null_mut(), 0, flags) };
    if len == 0 {
        return Err(last_error());
    }
    let mut buf = vec![0u16; len as usize];
    // SAFETY: `buf` has space for `len` u16 elements.
    let written = unsafe { GetFinalPathNameByHandleW(raw, buf.as_mut_ptr(), len, flags) };
    if written == 0 || written >= len {
        return Err(last_error());
    }
    buf.truncate(written as usize);
    Ok(PathBuf::from(OsString::from_wide(&buf)))
}

/// Queries `FILE_ATTRIBUTE_TAG_INFO` on an open handle.
pub(super) fn attribute_tag_info(
    handle: BorrowedHandle<'_>,
) -> Result<FILE_ATTRIBUTE_TAG_INFO, WIN32_ERROR> {
    let mut info: FILE_ATTRIBUTE_TAG_INFO = unsafe { zeroed() };
    // SAFETY: `handle` is open and `info` matches `FileAttributeTagInfo`.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle(),
            FileAttributeTagInfo,
            (&mut info as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    Ok(info)
}

/// Classifies an open handle (opened with `FILE_FLAG_OPEN_REPARSE_POINT`).
/// Only `IO_REPARSE_TAG_SYMLINK` counts as `EntryKind::Symlink`; every other
/// reparse point is `EntryKind::Other(OtherKind::ReparsePoint)` (§6.3, ASM-09).
pub(super) fn kind_of_tag(info: &FILE_ATTRIBUTE_TAG_INFO) -> EntryKind {
    if info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        if info.ReparseTag == IO_REPARSE_TAG_SYMLINK {
            EntryKind::Symlink
        } else {
            EntryKind::Other(OtherKind::ReparsePoint)
        }
    } else if info.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        EntryKind::Directory
    } else {
        EntryKind::Regular
    }
}

pub(super) fn kind_of(handle: BorrowedHandle<'_>) -> Result<EntryKind, WIN32_ERROR> {
    Ok(kind_of_tag(&attribute_tag_info(handle)?))
}

/// Queries the Windows file identity (`FILE_ID_INFO`: volume serial + 128-bit
/// file ID, ASM-04). Falls back to `BY_HANDLE_FILE_INFORMATION` on volumes
/// that do not support `FileIdInfo`.
pub(super) fn file_id_of(handle: BorrowedHandle<'_>) -> Result<FileId, WIN32_ERROR> {
    let mut info: FILE_ID_INFO = unsafe { zeroed() };
    // SAFETY: `handle` is open and `info` matches `FileIdInfo`.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle(),
            FileIdInfo,
            (&mut info as *mut FILE_ID_INFO).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok != 0 {
        let id128 = u128::from_le_bytes(info.FileId.Identifier);
        return Ok(FileId::windows(info.VolumeSerialNumber, id128));
    }
    let err = last_error();
    if !is_unsupported(err) {
        return Err(err);
    }
    let mut fallback: BY_HANDLE_FILE_INFORMATION = unsafe { zeroed() };
    // SAFETY: `handle` is open and `fallback` is valid.
    let ok = unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut fallback) };
    if ok == 0 {
        return Err(last_error());
    }
    let id128 = ((fallback.nFileIndexHigh as u128) << 32) | (fallback.nFileIndexLow as u128);
    Ok(FileId::windows(fallback.dwVolumeSerialNumber as u64, id128))
}

/// Queries `FILE_BASIC_INFO` on an open handle.
pub(super) fn basic_info(handle: BorrowedHandle<'_>) -> Result<FILE_BASIC_INFO, WIN32_ERROR> {
    let mut info: FILE_BASIC_INFO = unsafe { zeroed() };
    // SAFETY: `handle` is open and `info` matches `FileBasicInfo`.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle(),
            FileBasicInfo,
            (&mut info as *mut FILE_BASIC_INFO).cast(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    Ok(info)
}

/// Queries `FILE_STANDARD_INFO` on an open handle.
pub(super) fn standard_info(handle: BorrowedHandle<'_>) -> Result<FILE_STANDARD_INFO, WIN32_ERROR> {
    let mut info: FILE_STANDARD_INFO = unsafe { zeroed() };
    // SAFETY: `handle` is open and `info` matches `FileStandardInfo`.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle.as_raw_handle(),
            FileStandardInfo,
            (&mut info as *mut FILE_STANDARD_INFO).cast(),
            size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(last_error());
    }
    Ok(info)
}

/// Converts a Windows FILETIME (100ns ticks since 1601-01-01) to `SystemTime`.
pub(super) fn filetime_to_system_time(ticks: i64) -> SystemTime {
    let diff = ticks.saturating_sub(WINDOWS_EPOCH_DIFF_100NS);
    if diff >= 0 {
        let d = diff as u64;
        let secs = d / 10_000_000;
        let nanos = ((d % 10_000_000) * 100) as u32;
        SystemTime::UNIX_EPOCH + Duration::new(secs, nanos)
    } else {
        let d = diff.unsigned_abs();
        let secs = d / 10_000_000;
        let nanos = ((d % 10_000_000) * 100) as u32;
        SystemTime::UNIX_EPOCH - Duration::new(secs, nanos)
    }
}

/// Whether names in `dir_handle` are case-sensitive (§6.8). Falls back to
/// `false` (the Windows default) when the query is not supported.
pub(super) fn case_sensitive_handle(dir_handle: BorrowedHandle<'_>) -> bool {
    let mut info: FILE_CASE_SENSITIVE_INFO = unsafe { zeroed() };
    // SAFETY: `dir_handle` is open and `info` matches `FileCaseSensitiveInfo`.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            dir_handle.as_raw_handle(),
            FileCaseSensitiveInfo,
            (&mut info as *mut FILE_CASE_SENSITIVE_INFO).cast(),
            size_of::<FILE_CASE_SENSITIVE_INFO>() as u32,
        )
    };
    ok != 0 && (info.Flags & FILE_CS_FLAG_CASE_SENSITIVE_DIR != 0)
}

/// Reads the target of a symlink or junction reparse point via
/// `FSCTL_GET_REPARSE_POINT`. Returns `None` for other reparse points or on
/// failure.
pub(super) fn read_reparse_target(handle: BorrowedHandle<'_>) -> Option<String> {
    let mut buf = vec![0u8; MAX_REPARSE_BUFFER];
    let mut returned: u32 = 0;
    // SAFETY: `handle` is open and `buf` is writable for `MAX_REPARSE_BUFFER`.
    let ok = unsafe {
        DeviceIoControl(
            handle.as_raw_handle(),
            FSCTL_GET_REPARSE_POINT,
            null(),
            0,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut returned,
            null_mut(),
        )
    };
    if ok == 0 || (returned as usize) < 16 {
        return None;
    }
    let data = &buf[..returned as usize];
    let tag = u32::from_le_bytes(data[0..4].try_into().ok()?);
    let sub_off = u16::from_le_bytes(data[8..10].try_into().ok()?) as usize;
    let sub_len = u16::from_le_bytes(data[10..12].try_into().ok()?) as usize;
    let print_off = u16::from_le_bytes(data[12..14].try_into().ok()?) as usize;
    let print_len = u16::from_le_bytes(data[14..16].try_into().ok()?) as usize;
    let path_base = match tag {
        IO_REPARSE_TAG_SYMLINK => 20usize,
        IO_REPARSE_TAG_MOUNT_POINT => 16usize,
        _ => return None,
    };
    let (off, len, strip_nt_prefix) = if print_len > 0 {
        (print_off, print_len, false)
    } else if sub_len > 0 {
        (sub_off, sub_len, true)
    } else {
        return None;
    };
    let start = path_base.checked_add(off)?;
    let end = start.checked_add(len)?;
    if end > data.len() || len % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = data[start..end]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    let text = String::from_utf16_lossy(&units);
    if strip_nt_prefix {
        Some(text.strip_prefix(r"\??\").unwrap_or(&text).to_owned())
    } else {
        Some(text)
    }
}

/// Opens `name` inside `dir_path` with `FILE_READ_ATTRIBUTES` only, never
/// following reparse points. Returns `Ok(None)` when missing.
pub(super) fn open_meta(dir_path: &Path, name: &str) -> Result<Option<OwnedHandle>, WIN32_ERROR> {
    let path = extended_child(dir_path, name);
    match create_file_w(
        &path,
        FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        OPEN_EXISTING,
        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
        null(),
    ) {
        Ok(h) => Ok(Some(h)),
        Err(e) if is_not_found(e) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Metadata of one directory entry, obtained without following reparse points.
pub(super) struct EntryMeta {
    pub kind: EntryKind,
    pub id: FileId,
}

/// Queries the kind and identity of `name` in `dir_path` without following
/// reparse points. Returns `Ok(None)` when missing.
pub(super) fn stat_at(dir_path: &Path, name: &str) -> Result<Option<EntryMeta>, WIN32_ERROR> {
    let Some(h) = open_meta(dir_path, name)? else {
        return Ok(None);
    };
    let kind = kind_of(h.as_handle())?;
    let id = file_id_of(h.as_handle())?;
    Ok(Some(EntryMeta { kind, id }))
}

/// Reads the symlink target of `name` in `dir_path`, if it is a reparse point.
pub(super) fn read_link_at(dir_path: &Path, name: &str) -> Option<String> {
    let h = open_meta(dir_path, name).ok()??;
    read_reparse_target(h.as_handle())
}

/// Opens a regular file for reading without following reparse points.
pub(super) fn open_read_file(
    dir_path: &Path,
    name: &str,
    share: u32,
) -> Result<OwnedHandle, WIN32_ERROR> {
    let path = extended_child(dir_path, name);
    create_file_w(
        &path,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL_ACCESS,
        share,
        OPEN_EXISTING,
        FILE_FLAG_OPEN_REPARSE_POINT,
        null(),
    )
}

/// Marks an open handle (opened with `DELETE`) for deletion via
/// `SetFileInformationByHandle(FileDispositionInfo)` (ASM-10).
pub(super) fn set_delete_on_close(handle: BorrowedHandle<'_>) -> Result<(), WIN32_ERROR> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: `handle` is open and `info` matches `FileDispositionInfo`.
    let ok = unsafe {
        SetFileInformationByHandle(
            handle.as_raw_handle(),
            FileDispositionInfo,
            (&info as *const FILE_DISPOSITION_INFO).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if ok == 0 { Err(last_error()) } else { Ok(()) }
}

/// Renames `handle` (opened with `DELETE`) relative to `root_dir` using
/// `SetFileInformationByHandle(FileRenameInfoEx)` (ASM-24).
pub(super) fn rename_info_ex(
    handle: BorrowedHandle<'_>,
    root_dir: BorrowedHandle<'_>,
    new_name: &str,
    flags: u32,
) -> Result<(), WIN32_ERROR> {
    let wide = to_wide_no_nul(new_name);
    let name_bytes = wide.len() * size_of::<u16>();
    let total_bytes = size_of::<FILE_RENAME_INFO>() + name_bytes;
    let mut buf = vec![0u64; total_bytes.div_ceil(size_of::<u64>())];
    let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: `buf` is 8-byte aligned and large enough for `FILE_RENAME_INFO`
    // plus the UTF-16 `FileName` trailing array.
    unsafe {
        (*info).Anonymous.Flags = flags;
        (*info).RootDirectory = root_dir.as_raw_handle();
        (*info).FileNameLength = name_bytes as u32;
        std::ptr::copy_nonoverlapping(wide.as_ptr(), (*info).FileName.as_mut_ptr(), wide.len());
        let ok = SetFileInformationByHandle(
            handle.as_raw_handle(),
            FileRenameInfoEx,
            info.cast(),
            total_bytes as u32,
        );
        if ok == 0 { Err(last_error()) } else { Ok(()) }
    }
}

/// Creates a hard link to `handle` (file or symlink opened with
/// `FILE_FLAG_OPEN_REPARSE_POINT`) in `dest_dir` with `dest_name` via
/// `NtSetInformationFile(FileLinkInformation)` (ASM-11).
pub(super) fn create_hard_link(
    handle: BorrowedHandle<'_>,
    dest_dir: BorrowedHandle<'_>,
    dest_name: &str,
) -> Result<(), WIN32_ERROR> {
    let wide = to_wide_no_nul(dest_name);
    let name_bytes = wide.len() * size_of::<u16>();
    let total_bytes = size_of::<FILE_LINK_INFORMATION>() + name_bytes;
    let mut buf = vec![0u64; total_bytes.div_ceil(size_of::<u64>())];
    let info = buf.as_mut_ptr().cast::<FILE_LINK_INFORMATION>();
    let mut iosb: IO_STATUS_BLOCK = unsafe { zeroed() };
    // SAFETY: `buf` is 8-byte aligned and holds `FILE_LINK_INFORMATION` +
    // UTF-16 `FileName`; `handle` and `dest_dir` are valid open handles.
    let status = unsafe {
        (*info).Anonymous.ReplaceIfExists = false;
        (*info).RootDirectory = dest_dir.as_raw_handle();
        (*info).FileNameLength = name_bytes as u32;
        std::ptr::copy_nonoverlapping(wide.as_ptr(), (*info).FileName.as_mut_ptr(), wide.len());
        NtSetInformationFile(
            handle.as_raw_handle(),
            &mut iosb,
            info.cast(),
            total_bytes as u32,
            FileLinkInformation,
        )
    };
    if status >= 0 {
        Ok(())
    } else {
        // SAFETY: converts NTSTATUS to Win32 error code.
        Err(unsafe { RtlNtStatusToDosError(status) })
    }
}

/// Calls `MoveFileExW` on extended paths.
pub(super) fn move_file_ex(from: &Path, to: &Path, replace: bool) -> Result<(), WIN32_ERROR> {
    let from_w = to_wide(from.as_os_str());
    let to_w = to_wide(to.as_os_str());
    let mut flags = MOVEFILE_WRITE_THROUGH;
    if replace {
        flags |= MOVEFILE_REPLACE_EXISTING;
    }
    // SAFETY: both pointers are null-terminated UTF-16 strings.
    let ok = unsafe { MoveFileExW(from_w.as_ptr(), to_w.as_ptr(), flags) };
    if ok == 0 { Err(last_error()) } else { Ok(()) }
}

/// Calls `DeleteFileW` on an extended path (best-effort cleanup helper).
pub(super) fn delete_file_w(path: &Path) {
    let wide = to_wide(path.as_os_str());
    // SAFETY: `wide` is null-terminated.
    unsafe {
        DeleteFileW(wide.as_ptr());
    }
}

/// Flushes an open file handle to disk (`FlushFileBuffers`, §6.4).
pub(super) fn flush_handle(handle: BorrowedHandle<'_>) -> Result<(), WIN32_ERROR> {
    // SAFETY: `handle` is open.
    let ok = unsafe { FlushFileBuffers(handle.as_raw_handle()) };
    if ok == 0 { Err(last_error()) } else { Ok(()) }
}

/// A directory held open without `FILE_SHARE_DELETE` (ASM-08), with its
/// identity and verified `\\?\` final path.
#[derive(Debug)]
pub(super) struct Dir {
    pub handle: OwnedHandle,
    pub id: FileId,
    pub path: PathBuf,
}

/// What a walk found at one component.
pub(super) enum Child {
    Dir(Dir),
    Missing,
    /// It exists but is neither a directory nor a reparse point.
    NotDir(EntryKind),
}

/// Verifies that `child_final` is a direct child of `parent_final` whose name
/// matches `expected_name` (case-insensitively on Windows, §6.1, ASM-09).
fn verify_child_path(parent_final: &Path, expected_name: &str, child_final: &Path) -> bool {
    let Some(actual_parent) = child_final.parent() else {
        return false;
    };
    let Some(actual_name) = child_final.file_name().and_then(OsStr::to_str) else {
        return false;
    };
    let Some(ap) = actual_parent.to_str() else {
        return false;
    };
    let Some(pp) = parent_final.to_str() else {
        return false;
    };
    ap.to_lowercase() == pp.to_lowercase()
        && actual_name.to_lowercase() == expected_name.to_lowercase()
}

/// Opens `name` in `parent_path` as a directory without following reparse
/// points, holding `FILE_LIST_DIRECTORY` without `FILE_SHARE_DELETE` (ASM-08),
/// and verifies its final path (ASM-09).
pub(super) fn open_child_dir(
    parent_path: &Path,
    name: &str,
    component: &HomePath,
    at: &HomePath,
) -> Result<Child, FsError> {
    let candidate = extended_child(parent_path, name);
    let handle = match create_file_w(
        &candidate,
        FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        OPEN_EXISTING,
        FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
        null(),
    ) {
        Ok(h) => h,
        Err(e) if is_not_found(e) => return Ok(Child::Missing),
        Err(e) => return Err(os_error(e, at)),
    };
    let tag = attribute_tag_info(handle.as_handle()).map_err(|e| os_error(e, at))?;
    // Every reparse point in a path is rejected as a link (§6.1, ASM-09).
    if tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        let points_to = read_reparse_target(handle.as_handle());
        return Err(FsError::new(
            FsErrorKind::LinkInPath {
                component: component.clone(),
                points_to,
            },
            at.clone(),
        ));
    }
    if tag.FileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Ok(Child::NotDir(kind_of_tag(&tag)));
    }
    let resolved = final_path(handle.as_handle()).map_err(|e| os_error(e, at))?;
    if !verify_child_path(parent_path, name, &resolved) {
        return Err(stale(StaleWhat::PathMoved, at));
    }
    let id = file_id_of(handle.as_handle()).map_err(|e| os_error(e, at))?;
    Ok(Child::Dir(Dir {
        handle,
        id,
        path: resolved,
    }))
}

/// The directories from home down to the parent of a path, held open without
/// `FILE_SHARE_DELETE`. Home itself is not part of the chain.
#[derive(Debug, Default)]
pub(super) struct Chain {
    pub dirs: Vec<Dir>,
}

impl Chain {
    pub fn ids(&self) -> Vec<FileId> {
        self.dirs.iter().map(|dir| dir.id).collect()
    }

    /// The deepest directory handle, or `home` when the chain is empty.
    pub fn handle<'a>(&'a self, home: BorrowedHandle<'a>) -> BorrowedHandle<'a> {
        self.dirs.last().map_or(home, |dir| dir.handle.as_handle())
    }

    /// The deepest verified `\\?\` directory path, or `home_path` when empty.
    pub fn path<'a>(&'a self, home_path: &'a Path) -> &'a Path {
        self.dirs.last().map_or(home_path, |dir| dir.path.as_path())
    }
}

/// The result of walking the parents of a path.
pub(super) enum Walk {
    Found(Chain),
    Partial {
        chain: Chain,
        blocker: Option<(HomePath, EntryKind)>,
    },
}

/// Walks the parents of `at` from `home_path`, never following reparse points
/// (§6.1, ASM-08, ASM-09).
pub(super) fn walk_parents(home_path: &Path, at: &HomePath) -> Result<Walk, FsError> {
    let prefixes = at.ancestors_and_self();
    let mut chain = Chain::default();
    for prefix in &prefixes[..prefixes.len() - 1] {
        let parent_path = chain.path(home_path).to_path_buf();
        match open_child_dir(&parent_path, prefix.file_name(), prefix, at)? {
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
pub(super) fn walk_dir(home_path: &Path, at: &HomePath) -> Result<(Chain, Dir), FsError> {
    let Walk::Found(chain) = walk_parents(home_path, at)? else {
        return Err(FsError::new(FsErrorKind::NotFound, at.clone()));
    };
    let parent_path = chain.path(home_path);
    match open_child_dir(parent_path, at.file_name(), at, at)? {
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

/// Hashes a file from its current offset. With `keep`, the content is kept and
/// a file that grows past the limit fails with `TooLarge` after reading one
/// byte more than the limit.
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
pub(super) fn check_size(
    handle: BorrowedHandle<'_>,
    keep: Option<u64>,
    at: &HomePath,
) -> Result<(), FsError> {
    let Some(limit) = keep else {
        return Ok(());
    };
    let info = standard_info(handle).map_err(|e| os_error(e, at))?;
    let size = info.EndOfFile.max(0) as u64;
    if size > limit {
        return Err(FsError::new(
            FsErrorKind::TooLarge { limit, size },
            at.clone(),
        ));
    }
    Ok(())
}

/// Computes the version of an opened regular file (Windows has no mode bits,
/// so `Version::mode` is always `None`, §6.4).
pub(super) fn version_of(
    handle: OwnedHandle,
    keep: Option<u64>,
    at: &HomePath,
) -> Result<(Version, Option<Vec<u8>>), FsError> {
    check_size(handle.as_handle(), keep, at)?;
    let mut file = File::from(handle);
    let read = hash_file(&mut file, keep, at)?;
    let version = Version {
        sha256: read.sha256,
        mode: None,
    };
    Ok((version, read.content))
}

/// Observes `name` in `dir_path` without following reparse points. Only
/// regular files are opened for reading (§6.3, §6.8).
pub(super) fn entry_state(
    dir_path: &Path,
    name: &str,
    at: &HomePath,
    keep: Option<u64>,
) -> Result<(EntryState, Option<Vec<u8>>), FsError> {
    for _ in 0..3 {
        let Some(meta) = stat_at(dir_path, name).map_err(|e| os_error(e, at))? else {
            return Ok((EntryState::Missing { blocker: None }, None));
        };
        if meta.kind != EntryKind::Regular {
            return Ok((
                EntryState::Present {
                    kind: meta.kind,
                    id: meta.id,
                    version: None,
                },
                None,
            ));
        }
        let handle = match open_read_file(
            dir_path,
            name,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        ) {
            Ok(h) => h,
            Err(e) if is_not_found(e) => continue,
            Err(e) => return Err(os_error(e, at)),
        };
        let opened_kind = kind_of(handle.as_handle()).map_err(|e| os_error(e, at))?;
        let opened_id = file_id_of(handle.as_handle()).map_err(|e| os_error(e, at))?;
        if opened_kind != EntryKind::Regular || opened_id != meta.id {
            continue;
        }
        let (version, content) = version_of(handle, keep, at)?;
        return Ok((
            EntryState::Present {
                kind: EntryKind::Regular,
                id: opened_id,
                version: Some(version),
            },
            content,
        ));
    }
    Err(
        FsError::new(FsErrorKind::Io, at.clone()).with_os(OsErrorInfo {
            code: 0,
            message: "the file kept changing while it was observed".to_owned(),
        }),
    )
}

struct FindGuard(HANDLE);

impl Drop for FindGuard {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a valid search handle from `FindFirstFileW`.
        unsafe {
            FindClose(self.0);
        }
    }
}

/// Lists entry names in `dir_path`, excluding `.` and `..`, sorted.
pub(super) fn read_names(dir_path: &Path, at: &HomePath) -> Result<Vec<String>, FsError> {
    let pattern = extended_child(dir_path, "*");
    let wide = to_wide(pattern.as_os_str());
    let mut data: WIN32_FIND_DATAW = unsafe { zeroed() };
    // SAFETY: `wide` is null-terminated and `data` is valid.
    let raw = unsafe { FindFirstFileW(wide.as_ptr(), &mut data) };
    if raw == INVALID_HANDLE_VALUE {
        let err = last_error();
        if err == ERROR_FILE_NOT_FOUND || err == ERROR_NO_MORE_FILES {
            return Ok(Vec::new());
        }
        return Err(os_error(err, at));
    }
    let _guard = FindGuard(raw);
    let mut names = Vec::new();
    loop {
        let len = data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(data.cFileName.len());
        let name = String::from_utf16_lossy(&data.cFileName[..len]);
        if name != "." && name != ".." {
            names.push(name);
        }
        // SAFETY: `raw` is a valid search handle and `data` is valid.
        let ok = unsafe { FindNextFileW(raw, &mut data) };
        if ok == 0 {
            let err = last_error();
            if err == ERROR_NO_MORE_FILES {
                break;
            }
            return Err(os_error(err, at));
        }
    }
    names.sort();
    Ok(names)
}
