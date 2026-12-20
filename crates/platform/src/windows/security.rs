//! Windows security helpers: home ownership & DACL checks (§6.1), private
//! directory DACLs (§6.4, §6.5), and copying explicit DACLs (ASM-19).

use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};

use rosamta_core::host::HomeError;
use rosamta_core::path::HomePath;
use rosamta_core::ports::FsError;
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HANDLE, HLOCAL, LocalFree, WIN32_ERROR};
use windows_sys::Win32::Security::Authorization::{
    EXPLICIT_ACCESS_W, GRANT_ACCESS, GetSecurityInfo, SE_FILE_OBJECT, SetEntriesInAclW,
    SetSecurityInfo, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACL, ACL_SIZE_INFORMATION, AclSizeInformation, CONTAINER_INHERIT_ACE,
    CreateWellKnownSid, DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetAclInformation,
    GetSecurityDescriptorControl, GetTokenInformation, INHERIT_ONLY_ACE, INHERITED_ACE,
    InitializeSecurityDescriptor, IsValidAcl, OBJECT_INHERIT_ACE, OWNER_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
    SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SECURITY_DESCRIPTOR_CONTROL,
    SetSecurityDescriptorControl, SetSecurityDescriptorDacl, TOKEN_OWNER, TOKEN_QUERY, TOKEN_USER,
    TokenOwner, TokenUser, UNPROTECTED_DACL_SECURITY_INFORMATION, WinBuiltinAdministratorsSid,
    WinBuiltinUsersSid, WinLocalSystemSid, WinWorldSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ALL_ACCESS, FILE_APPEND_DATA, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::sys;
use crate::host::HomeReason;

/// `SECURITY_DESCRIPTOR_REVISION` from `winnt.h`.
const SECURITY_DESCRIPTOR_REVISION: u32 = 1;
/// `ACCESS_ALLOWED_ACE_TYPE` from `winnt.h`.
const ACCESS_ALLOWED_ACE_TYPE: u32 = 0;
/// `GENERIC_ALL` from `winnt.h`.
const GENERIC_ALL: u32 = 0x1000_0000;
/// `GENERIC_WRITE` from `winnt.h`.
const GENERIC_WRITE: u32 = 0x4000_0000;
/// `WRITE_OWNER` from `winnt.h`.
const WRITE_OWNER: u32 = 0x0008_0000;

/// Access bits that allow modifying a directory or its security (§6.1).
const DIR_WRITE_MASK: u32 = FILE_WRITE_DATA
    | FILE_APPEND_DATA
    | FILE_WRITE_EA
    | FILE_WRITE_ATTRIBUTES
    | sys::DELETE_ACCESS
    | sys::WRITE_DAC_ACCESS
    | WRITE_OWNER
    | GENERIC_WRITE
    | GENERIC_ALL;

/// RAII guard for Win32 `LocalAlloc`-allocated buffers (`LocalFree`).
struct LocalMem(HLOCAL);

impl Drop for LocalMem {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by a Win32 API that documents
            // freeing with `LocalFree`.
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}

/// Opens the current process token with `TOKEN_QUERY`.
fn current_process_token() -> Result<OwnedHandle, WIN32_ERROR> {
    let mut raw: HANDLE = null_mut();
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle valid for this call.
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) };
    if ok == 0 {
        return Err(sys::last_error());
    }
    // SAFETY: `raw` is a newly opened token handle.
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

/// Queries a variable-sized `TOKEN_INFORMATION_CLASS` buffer.
fn token_info_buf(token: BorrowedHandle<'_>, class: i32) -> Result<Vec<u8>, WIN32_ERROR> {
    let mut needed: u32 = 0;
    // SAFETY: probing required buffer size.
    unsafe {
        GetTokenInformation(token.as_raw_handle(), class, null_mut(), 0, &mut needed);
    }
    if needed == 0 {
        return Err(sys::last_error());
    }
    let mut buf = vec![0u8; needed as usize];
    // SAFETY: `buf` has `needed` bytes.
    let ok = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            class,
            buf.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    };
    if ok == 0 {
        return Err(sys::last_error());
    }
    Ok(buf)
}

/// Creates a well-known SID in an owned byte buffer.
fn well_known_sid(sid_type: i32) -> Result<Vec<u8>, WIN32_ERROR> {
    // SECURITY_MAX_SID_SIZE = 68.
    let mut buf = vec![0u8; 68];
    let mut size = buf.len() as u32;
    // SAFETY: `buf` is writable for `size` bytes.
    let ok =
        unsafe { CreateWellKnownSid(sid_type, null_mut(), buf.as_mut_ptr().cast(), &mut size) };
    if ok == 0 {
        return Err(sys::last_error());
    }
    buf.truncate(size as usize);
    Ok(buf)
}

/// Checks Windows home security (§6.1): owned by the current user (or the
/// process token's default owner when running elevated as Administrators), and
/// its DACL does not grant write access to `Everyone` or `Users`.
pub(super) fn validate_home_security(handle: BorrowedHandle<'_>) -> Result<(), HomeReason> {
    let io_err = |code: WIN32_ERROR| HomeReason::Io(io::Error::from_raw_os_error(code as i32));

    let token = current_process_token().map_err(io_err)?;
    let user_buf = token_info_buf(token.as_handle(), TokenUser).map_err(io_err)?;
    // SAFETY: `user_buf` holds a `TOKEN_USER` structure from `GetTokenInformation`.
    let user_sid: PSID = unsafe { (*(user_buf.as_ptr().cast::<TOKEN_USER>())).User.Sid };
    let owner_buf = token_info_buf(token.as_handle(), TokenOwner).ok();
    let token_owner_sid: Option<PSID> = owner_buf.as_ref().map(|b| {
        // SAFETY: `b` holds a `TOKEN_OWNER` structure.
        unsafe { (*(b.as_ptr().cast::<TOKEN_OWNER>())).Owner }
    });

    let mut owner_sid: PSID = null_mut();
    let mut dacl: *mut ACL = null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `handle` was opened with `READ_CONTROL`; `sd` is freed by `_sd_guard`.
    let err = unsafe {
        GetSecurityInfo(
            handle.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner_sid,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut sd,
        )
    };
    let _sd_guard = LocalMem(sd);
    if err != ERROR_SUCCESS {
        return Err(io_err(err));
    }

    // Owner check: must match current user (or token default owner when elevated).
    let owned_by_user = !owner_sid.is_null() && unsafe { EqualSid(owner_sid, user_sid) != 0 };
    let owned_by_token_owner = !owner_sid.is_null()
        && token_owner_sid.is_some_and(|sid| unsafe { EqualSid(owner_sid, sid) != 0 });
    if !owned_by_user && !owned_by_token_owner {
        return Err(HomeReason::Rejected(HomeError::OwnerMismatch));
    }

    // A null DACL grants everyone full control.
    if dacl.is_null() {
        return Err(HomeReason::Rejected(HomeError::WorldWritable));
    }

    let everyone = well_known_sid(WinWorldSid).map_err(io_err)?;
    let users = well_known_sid(WinBuiltinUsersSid).map_err(io_err)?;
    let everyone_sid: PSID = everyone.as_ptr() as PSID;
    let users_sid: PSID = users.as_ptr() as PSID;

    let mut size_info: ACL_SIZE_INFORMATION = unsafe { zeroed() };
    // SAFETY: `dacl` is a valid non-null ACL inside `sd`.
    let ok = unsafe {
        GetAclInformation(
            dacl,
            (&mut size_info as *mut ACL_SIZE_INFORMATION).cast(),
            size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    };
    if ok == 0 {
        return Err(io_err(sys::last_error()));
    }

    for i in 0..size_info.AceCount {
        let mut ace_ptr: *mut core::ffi::c_void = null_mut();
        // SAFETY: `i < size_info.AceCount`.
        if unsafe { GetAce(dacl, i, &mut ace_ptr) } == 0 || ace_ptr.is_null() {
            continue;
        }
        // SAFETY: every ACE starts with `ACE_HEADER`.
        let header = unsafe { &*(ace_ptr.cast::<windows_sys::Win32::Security::ACE_HEADER>()) };
        if header.AceType as u32 != ACCESS_ALLOWED_ACE_TYPE {
            continue;
        }
        if (header.AceFlags as u32) & INHERIT_ONLY_ACE != 0 {
            continue;
        }
        // SAFETY: `AceType == ACCESS_ALLOWED_ACE_TYPE`.
        let allowed = unsafe { &*(ace_ptr.cast::<ACCESS_ALLOWED_ACE>()) };
        if allowed.Mask & DIR_WRITE_MASK == 0 {
            continue;
        }
        let sid: PSID = (&allowed.SidStart as *const u32) as PSID;
        // SAFETY: `sid`, `everyone_sid`, and `users_sid` are valid SIDs.
        let is_broad = unsafe { EqualSid(sid, everyone_sid) != 0 || EqualSid(sid, users_sid) != 0 };
        if is_broad {
            return Err(HomeReason::Rejected(HomeError::WorldWritable));
        }
    }

    Ok(())
}

/// Reads the DACL of `handle` when it is protected (`SE_DACL_PROTECTED`) or
/// contains at least one non-inherited (explicit) ACE (§6.4, ASM-19).
///
/// Returns `Ok(None)` when the DACL consists solely of inherited ACEs and is
/// not protected (so a new file in the same directory inherits the exact same
/// ACL automatically).
pub(super) fn read_explicit_dacl(
    handle: BorrowedHandle<'_>,
    at: &HomePath,
) -> Result<Option<Vec<u8>>, FsError> {
    let mut dacl: *mut ACL = null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `handle` was opened with `READ_CONTROL`.
    let err = unsafe {
        GetSecurityInfo(
            handle.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut sd,
        )
    };
    let _sd_guard = LocalMem(sd);
    if err != ERROR_SUCCESS {
        return Err(sys::os_error(err, at));
    }
    if dacl.is_null() {
        return Ok(None);
    }

    let mut control: SECURITY_DESCRIPTOR_CONTROL = 0;
    let mut revision: u32 = 0;
    // SAFETY: `sd` is valid.
    let ok = unsafe { GetSecurityDescriptorControl(sd, &mut control, &mut revision) };
    if ok == 0 {
        return Err(sys::os_error(sys::last_error(), at));
    }
    let protected = control & SE_DACL_PROTECTED != 0;

    let mut size_info: ACL_SIZE_INFORMATION = unsafe { zeroed() };
    // SAFETY: `dacl` is valid.
    let ok = unsafe {
        GetAclInformation(
            dacl,
            (&mut size_info as *mut ACL_SIZE_INFORMATION).cast(),
            size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    };
    if ok == 0 {
        return Err(sys::os_error(sys::last_error(), at));
    }

    let mut has_explicit = false;
    for i in 0..size_info.AceCount {
        let mut ace_ptr: *mut core::ffi::c_void = null_mut();
        // SAFETY: `i < size_info.AceCount`.
        if unsafe { GetAce(dacl, i, &mut ace_ptr) } != 0 && !ace_ptr.is_null() {
            let header = unsafe { &*(ace_ptr.cast::<windows_sys::Win32::Security::ACE_HEADER>()) };
            if (header.AceFlags as u32) & INHERITED_ACE == 0 {
                has_explicit = true;
                break;
            }
        }
    }

    if !protected && !has_explicit {
        return Ok(None);
    }

    // SAFETY: `dacl` points to a valid `ACL` of `AclSize` bytes inside `sd`.
    let acl_size = unsafe { (*dacl).AclSize as usize };
    let acl_bytes = unsafe { std::slice::from_raw_parts(dacl.cast::<u8>(), acl_size) };
    let mut encoded = Vec::with_capacity(1 + acl_size);
    encoded.push(u8::from(protected));
    encoded.extend_from_slice(acl_bytes);
    Ok(Some(encoded))
}

/// Applies a DACL previously encoded by [`read_explicit_dacl`] to `handle`
/// (which must be opened with `WRITE_DAC`, §6.4, ASM-19).
pub(super) fn apply_dacl(
    handle: BorrowedHandle<'_>,
    encoded: &[u8],
    at: &HomePath,
) -> Result<(), FsError> {
    if encoded.len() <= 1 {
        return Ok(());
    }
    let protected = encoded[0] != 0;
    let raw_acl = &encoded[1..];
    // Re-align the ACL bytes to 4-byte alignment as required by Win32.
    let mut aligned = vec![0u32; raw_acl.len().div_ceil(size_of::<u32>())];
    // SAFETY: `aligned` has at least `raw_acl.len()` bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(
            raw_acl.as_ptr(),
            aligned.as_mut_ptr().cast::<u8>(),
            raw_acl.len(),
        );
    }
    let acl_ptr = aligned.as_ptr().cast::<ACL>();
    // SAFETY: `acl_ptr` is aligned and points to the copied ACL bytes.
    if unsafe { IsValidAcl(acl_ptr) } == 0 {
        return Err(sys::os_error(
            windows_sys::Win32::Foundation::ERROR_INVALID_PARAMETER,
            at,
        ));
    }
    let info = DACL_SECURITY_INFORMATION
        | if protected {
            PROTECTED_DACL_SECURITY_INFORMATION
        } else {
            UNPROTECTED_DACL_SECURITY_INFORMATION
        };
    // SAFETY: `handle` has `WRITE_DAC` and `acl_ptr` is valid for this call.
    let err = unsafe {
        SetSecurityInfo(
            handle.as_raw_handle(),
            SE_FILE_OBJECT,
            info,
            null_mut(),
            null_mut(),
            acl_ptr,
            null_mut(),
        )
    };
    if err != ERROR_SUCCESS {
        return Err(sys::os_error(err, at));
    }
    Ok(())
}

/// Owns the backing buffers for a private directory `SECURITY_ATTRIBUTES`
/// (§6.4, §6.5): protected (non-inheriting) DACL granting full control to the
/// current user, `SYSTEM`, and `Administrators`, inherited by children.
pub(super) struct PrivateSecurity {
    _dacl: LocalMem,
    sd: Box<SECURITY_DESCRIPTOR>,
    sa: SECURITY_ATTRIBUTES,
}

impl PrivateSecurity {
    pub(super) fn new(at: &HomePath) -> Result<Self, FsError> {
        let map_err = |e| sys::os_error(e, at);
        let token = current_process_token().map_err(map_err)?;
        let user_buf = token_info_buf(token.as_handle(), TokenUser).map_err(map_err)?;
        // SAFETY: `user_buf` holds `TOKEN_USER`.
        let user_sid: PSID = unsafe { (*(user_buf.as_ptr().cast::<TOKEN_USER>())).User.Sid };
        let system = well_known_sid(WinLocalSystemSid).map_err(map_err)?;
        let admins = well_known_sid(WinBuiltinAdministratorsSid).map_err(map_err)?;

        let make_entry = |sid: PSID| -> EXPLICIT_ACCESS_W {
            let mut ea: EXPLICIT_ACCESS_W = unsafe { zeroed() };
            ea.grfAccessPermissions = FILE_ALL_ACCESS;
            ea.grfAccessMode = GRANT_ACCESS;
            ea.grfInheritance = OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE;
            ea.Trustee = TRUSTEE_W {
                pMultipleTrustee: null_mut(),
                MultipleTrusteeOperation: 0,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_UNKNOWN,
                ptstrName: sid.cast(),
            };
            ea
        };

        let entries = [
            make_entry(user_sid),
            make_entry(system.as_ptr() as PSID),
            make_entry(admins.as_ptr() as PSID),
        ];

        let mut dacl: *mut ACL = null_mut();
        // SAFETY: `entries` and their SIDs live for the duration of this call;
        // `dacl` is freed by `LocalMem`.
        let err =
            unsafe { SetEntriesInAclW(entries.len() as u32, entries.as_ptr(), null(), &mut dacl) };
        if err != ERROR_SUCCESS {
            return Err(map_err(err));
        }
        let dacl_guard = LocalMem(dacl.cast());

        let mut sd = Box::new(unsafe { zeroed::<SECURITY_DESCRIPTOR>() });
        let sd_ptr: PSECURITY_DESCRIPTOR = (&mut *sd as *mut SECURITY_DESCRIPTOR).cast();
        // SAFETY: initializing an absolute security descriptor in `sd`.
        if unsafe { InitializeSecurityDescriptor(sd_ptr, SECURITY_DESCRIPTOR_REVISION) } == 0 {
            return Err(map_err(sys::last_error()));
        }
        if unsafe { SetSecurityDescriptorDacl(sd_ptr, 1, dacl, 0) } == 0 {
            return Err(map_err(sys::last_error()));
        }
        if unsafe { SetSecurityDescriptorControl(sd_ptr, SE_DACL_PROTECTED, SE_DACL_PROTECTED) }
            == 0
        {
            return Err(map_err(sys::last_error()));
        }

        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd_ptr,
            bInheritHandle: 0,
        };
        Ok(Self {
            _dacl: dacl_guard,
            sd,
            sa,
        })
    }

    pub(super) fn as_ptr(&self) -> *const SECURITY_ATTRIBUTES {
        // Keep `self.sd` referenced so `sa.lpSecurityDescriptor` remains valid.
        let _ = &self.sd;
        &self.sa
    }
}
