//! Last, retryable phase of full removal. The caller must first confirm
//! recovery, service/process absence and a clean guard. No import path is read.
use nextfo_service::config_store::is_exit_blob_name;
use nextfo_service::{fs_trust, service_session::store_dir_name, StoreItem};
use std::{
    ffi::{c_void, OsString},
    fs::{self, File, OpenOptions},
    io,
    mem::size_of,
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::{LocalFree, ERROR_FILE_NOT_FOUND, HANDLE},
        Security::{
            Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
            GetAce, GetSecurityDescriptorControl, IsValidAcl, IsValidSid, IsWellKnownSid,
            WinBuiltinAdministratorsSid, WinLocalSystemSid, ACCESS_ALLOWED_ACE, ACE_HEADER,
            DACL_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION, PSID, SE_DACL_PROTECTED,
        },
        Storage::FileSystem::{
            FileDispositionInfo, GetFileInformationByHandle, SetFileInformationByHandle,
            BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY,
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, READ_CONTROL,
        },
    },
};

// Bind only the two shell/allocator functions absent from the service feature set.
#[link(name = "shell32")]
extern "system" {
    fn SHGetKnownFolderPath(id: *const GUID, flags: u32, token: HANDLE, path: *mut *mut u16)
        -> i32;
}
#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(ptr: *mut c_void);
}

fn program_data() -> Result<PathBuf, ()> {
    const PROGRAM_DATA: GUID = GUID::from_u128(0x62ab5d82_fdc1_4dc3_a9dd_070d1d495d97);
    const KF_FLAG_DONT_VERIFY: u32 = 0x4000;
    let mut p = null_mut();
    // SAFETY: the shell supplies a terminated string on success. Free any
    // allocation even when the call failed. Do not ask the shell to create it.
    unsafe {
        let hr = SHGetKnownFolderPath(&PROGRAM_DATA, KF_FLAG_DONT_VERIFY, null_mut(), &mut p);
        let data = (hr >= 0 && !p.is_null()).then(|| {
            let mut len = 0;
            while *p.add(len) != 0 {
                len += 1;
            }
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(p, len)))
        });
        CoTaskMemFree(p.cast());
        data.ok_or(())
    }
}

/// Why a service data directory was not accepted by [`private_to_service`].
/// Only codes, never paths or SIDs, so they may be written to a log.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Policy {
    /// Owner Administrators and a protected DACL that grants nothing but
    /// SYSTEM and Administrators.
    Private,
    /// Owner Administrators, but the DACL also lets someone else (for
    /// example `BUILTIN\Users`) create or delete entries in the tree.
    InheritedWrite,
    /// Anything else: foreign owner, NULL or unreadable DACL, reparse point.
    Other,
}

/// Whether one allow ACE grants a non-admin principal write access to this
/// object or, for a directory, to its children. `FILE_WRITE_ATTRIBUTES`
/// counts: a foreign principal that can set attributes can mark service
/// files read-only or hidden and block cleanup (I-23). Inheritance flags
/// decide where the grant lands: an inherit-only ACE does not apply to the
/// object itself, so on a file it grants nothing, while on a directory with
/// object/container inherit it hands write access to every child.
fn ace_grants_foreign_write(mask: u32, ace_flags: u8, dir: bool) -> bool {
    // Bits that let a principal change this tree, including delete and
    // ACL/owner changes; read-only grants (e.g. OWNER RIGHTS FR) are
    // harmless and must not reject a service-protected directory.
    const WRITE_BITS: u32 = 0x0000_0002 // FILE_WRITE_DATA / ADD_FILE
        | 0x0000_0004 // FILE_APPEND_DATA / ADD_SUBDIRECTORY
        | 0x0000_0010 // FILE_WRITE_EA
        | 0x0000_0040 // FILE_DELETE_CHILD
        | 0x0000_0100 // FILE_WRITE_ATTRIBUTES
        | 0x0001_0000 // DELETE
        | 0x0004_0000 // WRITE_DAC
        | 0x0008_0000 // WRITE_OWNER
        | 0x1000_0000 // GENERIC_ALL
        | 0x4000_0000; // GENERIC_WRITE
    const OBJECT_INHERIT: u8 = 0x01;
    const CONTAINER_INHERIT: u8 = 0x02;
    const INHERIT_ONLY: u8 = 0x08;
    if mask & WRITE_BITS == 0 {
        return false;
    }
    if ace_flags & INHERIT_ONLY == 0 {
        return true;
    }
    dir && ace_flags & (OBJECT_INHERIT | CONTAINER_INHERIT) != 0
}

/// Classifies the directory's security descriptor. `Private` is what the
/// uninstall preflight and cleanup accept; `InheritedWrite` is the shape a
/// directory created under `%ProgramData%` has before its policy is reset
/// (owner Administrators, DACL inherited from ProgramData, so every
/// authenticated user may create files in it).
fn classify_policy(file: &File) -> Policy {
    let mut owner = null_mut();
    let mut acl = null_mut();
    let mut sd = null_mut();
    // SAFETY: the file stays open. All returned pointers are borrowed from
    // the descriptor through the end of the checks, then released together.
    unsafe {
        let status = GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut sd,
        );
        let admin = |sid: PSID| {
            !sid.is_null()
                && IsValidSid(sid) != 0
                && (IsWellKnownSid(sid, WinLocalSystemSid) != 0
                    || IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0)
        };
        let mut control = 0u16;
        let mut revision = 0u32;
        let protected = status == 0
            && !sd.is_null()
            && GetSecurityDescriptorControl(sd, &mut control, &mut revision) != 0
            && (control & SE_DACL_PROTECTED) != 0;
        let mut foreign_write = false;
        let readable = status == 0 && admin(owner) && !acl.is_null() && IsValidAcl(acl) != 0;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: live handle and writable POD output buffer. An unreadable
        // attribute set is treated as a directory so inherit-only grants
        // stay foreign writes (fail closed).
        let dir = GetFileInformationByHandle(file.as_raw_handle(), &mut info) == 0
            || info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0;
        let private = readable
            && (0..(*acl).AceCount).all(|i| {
                let mut ace = null_mut();
                if GetAce(acl, u32::from(i), &mut ace) == 0 || ace.is_null() {
                    return false;
                }
                let header = &*ace.cast::<ACE_HEADER>();
                // ACCESS_ALLOWED_ACE_TYPE only. A valid simple allow ACE
                // carries an inline SID at SidStart.
                if header.AceType != 0
                    || usize::from(header.AceSize) < size_of::<ACCESS_ALLOWED_ACE>()
                {
                    return false;
                }
                let allowed = &*ace.cast::<ACCESS_ALLOWED_ACE>();
                // The inline SID of a simple allow ACE starts at SidStart.
                let sid = std::ptr::addr_of!(allowed.SidStart).cast::<c_void>() as PSID;
                if admin(sid) {
                    return true;
                }
                if ace_grants_foreign_write(allowed.Mask, header.AceFlags, dir) {
                    foreign_write = true;
                    return false;
                }
                true
            });
        if !sd.is_null() {
            LocalFree(sd);
        }
        // The protected bit is not required: only the effective grants
        // matter. A protected DACL with exactly these grants is what the
        // service itself installs.
        let _ = protected;
        if private {
            Policy::Private
        } else if readable && foreign_write {
            Policy::InheritedWrite
        } else {
            Policy::Other
        }
    }
}

/// How a directory's security descriptor would be classified once it has the
/// protected SYSTEM/Administrators DACL that [`reset_private`] applies: the
/// owner is left as it is, so a tree owned by the current (non-admin) user
/// stays `Policy::Other` and the uninstall preflight will keep refusing it.
/// The install-time repair uses this to decide whether rewriting the DACL
/// alone can produce a tree the uninstall action accepts.
fn private_once_reset(file: &File) -> bool {
    let mut owner = null_mut();
    let mut sd = null_mut();
    // SAFETY: the file stays open; the owner pointer is borrowed from the
    // descriptor until LocalFree below.
    let status = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut sd,
        )
    };
    let admin_owned = status == 0 && !sd.is_null() && owner_is_admin(owner);
    if !sd.is_null() {
        // SAFETY: release the descriptor returned by GetSecurityInfo.
        unsafe { LocalFree(sd) };
    }
    admin_owned
}

/// True for the exact service-private policy the uninstall action accepts:
/// owner Administrators, and every grant is SYSTEM or Administrators (read
/// only grants to other principals are harmless and do not reject).
fn private_to_service(file: &File) -> bool {
    classify_policy(file) == Policy::Private
}

/// Whether `token` (the current thread/process token) is elevated and a
/// member of Administrators, or is LocalSystem. `None` when the token cannot
/// be queried.
fn elevated_admin(token: HANDLE) -> Option<bool> {
    use windows_sys::Win32::Security::{
        CheckTokenMembership, CreateWellKnownSid, GetTokenInformation, TokenElevation, TokenUser,
        WinBuiltinAdministratorsSid, SECURITY_MAX_SID_SIZE, TOKEN_ELEVATION, TOKEN_USER,
    };
    let mut buf = [0u8; 256];
    let mut len = 0u32;
    // SAFETY: fixed buffer and length, as documented for GetTokenInformation.
    let mut ok = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut len,
        )
    };
    let mut big;
    let user = if ok != 0 {
        // SAFETY: on success the buffer starts with a TOKEN_USER; read unaligned.
        unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<TOKEN_USER>()) }
    } else if len as usize > buf.len() {
        big = vec![0u8; len as usize];
        // SAFETY: buffer sized by the previous call.
        ok = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                big.as_mut_ptr().cast(),
                big.len() as u32,
                &mut len,
            )
        };
        if ok == 0 {
            return None;
        }
        // SAFETY: on success the buffer starts with a TOKEN_USER; read unaligned.
        unsafe { std::ptr::read_unaligned(big.as_ptr().cast::<TOKEN_USER>()) }
    } else {
        return None;
    };
    // SAFETY: the SID points into a live buffer.
    let system = unsafe {
        IsValidSid(user.User.Sid) != 0 && IsWellKnownSid(user.User.Sid, WinLocalSystemSid) != 0
    };
    if system {
        return Some(true);
    }
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    // SAFETY: correctly sized output struct.
    let elevated = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        ) != 0
            && elevation.TokenIsElevated != 0
    };
    let mut sid = [0u8; SECURITY_MAX_SID_SIZE as usize];
    let mut sid_size = SECURITY_MAX_SID_SIZE;
    // SAFETY: buffer of SECURITY_MAX_SID_SIZE bytes.
    let well_known = unsafe {
        CreateWellKnownSid(
            WinBuiltinAdministratorsSid,
            null_mut(),
            sid.as_mut_ptr().cast(),
            &mut sid_size,
        )
    } != 0;
    let mut member = 0;
    // SAFETY: token handle is owned by the caller; valid SID buffer.
    let is_admin = well_known
        && unsafe { CheckTokenMembership(token, sid.as_mut_ptr().cast(), &mut member) } != 0
        && member != 0;
    Some(elevated && is_admin)
}

/// True when the current token is an elevated Administrators member or
/// LocalSystem. Only such a token may accept the service-private policy
/// below; a standard user's token is never allowed to treat an
/// Administrators-owned tree as its own.
pub(super) fn admin_token() -> bool {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Security::TOKEN_QUERY,
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let mut token = null_mut();
    // SAFETY: the current process token is opened for query; owned by this fn.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return false;
    }
    // SAFETY: token handle is owned by this fn.
    let verdict = elevated_admin(token);
    // SAFETY: token handle is owned by this fn.
    unsafe { CloseHandle(token) };
    verdict == Some(true)
}

/// True when the Administrators SID owns `owner`.
fn owner_is_admin(owner: PSID) -> bool {
    use windows_sys::Win32::Security::{
        CreateWellKnownSid, EqualSid, WinBuiltinAdministratorsSid, SECURITY_MAX_SID_SIZE,
    };
    if owner.is_null() || unsafe { IsValidSid(owner) } == 0 {
        return false;
    }
    let mut sid = [0u8; SECURITY_MAX_SID_SIZE as usize];
    let mut sid_size = SECURITY_MAX_SID_SIZE;
    let well_known = unsafe {
        CreateWellKnownSid(
            WinBuiltinAdministratorsSid,
            null_mut(),
            sid.as_mut_ptr().cast(),
            &mut sid_size,
        )
    } != 0;
    well_known && unsafe { EqualSid(owner, sid.as_mut_ptr().cast()) } != 0
}

/// Whether the current elevated admin token may rewrite `root` (the Nextfo
/// root, opened without following links) and its known subdirectories.
/// Refused when the root is a link or device, or when its owner is not
/// Administrators and the token cannot read its security descriptor: a
/// SYSTEM-owned private tree (`logs` is created with owner SYSTEM) is then
/// not ours to rewrite. A standard user's token is never trusted.
fn admin_may_repair(root: &File, token: HANDLE) -> bool {
    use windows_sys::Win32::{
        Security::{GetKernelObjectSecurity, GetSecurityDescriptorOwner},
        Storage::FileSystem::{FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_DIRECTORY},
    };
    if elevated_admin(token) != Some(true) {
        return false;
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: live handle and writable POD output buffer.
    let ok = unsafe { GetFileInformationByHandle(root.as_raw_handle(), &mut info) };
    if ok == 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_DEVICE != 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0
    {
        return false;
    }
    let mut owner = null_mut();
    let mut sd = null_mut();
    // SAFETY: the file stays open; pointers are borrowed from the descriptor
    // until LocalFree below.
    let status = unsafe {
        GetSecurityInfo(
            root.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut sd,
        )
    };
    let mut admin_owned = None;
    if status == 0 && !sd.is_null() {
        let mut owner = null_mut();
        let mut defaulted = 0;
        // SAFETY: sd is a live descriptor from GetSecurityInfo.
        if unsafe { GetSecurityDescriptorOwner(sd, &mut owner, &mut defaulted) } != 0 {
            admin_owned = Some(owner_is_admin(owner));
        }
    }
    if !sd.is_null() {
        // SAFETY: release the descriptor.
        unsafe { LocalFree(sd) };
    }
    if status != 0 {
        // Could not read the descriptor at all. A token that cannot even
        // read the owner is not allowed to rewrite the tree, whatever the
        // error: access denial and the SYSTEM-only variants are the known
        // shapes, and any other failure leaves the owner unproven (I-24).
        return false;
    }
    if admin_owned != Some(false) {
        return true;
    }
    // The owner is someone else (typically SYSTEM). Only a descriptor the
    // elevated admin can still read may be rewritten; a SYSTEM-private
    // tree is not ours to touch.
    let mut needed = 0u32;
    // SAFETY: null buffer queries the required size; only the error is used.
    let query = unsafe {
        GetKernelObjectSecurity(
            root.as_raw_handle(),
            OWNER_SECURITY_INFORMATION,
            null_mut(),
            0,
            &mut needed,
        )
    };
    query != 0 || io::Error::last_os_error().raw_os_error() == Some(122) // ERROR_INSUFFICIENT_BUFFER
}

/// Whether the current token may trust a service-protected tree: only an
/// elevated administrator or LocalSystem. The elevated installer and the
/// service hold this; a standard user's token never does.
pub(super) fn trusted_policy() -> fn(&File) -> bool {
    if admin_token() {
        private_to_service
    } else {
        |_| false
    }
}

/// Fixed facts about the token running the install-time repair, for the
/// install log: `(system, elevated, admin, interactive)`. Never names, SIDs
/// or other data.
pub(super) fn token_facts_for_log() -> (bool, bool, bool, bool) {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Security::{
            CheckTokenMembership, CreateWellKnownSid, GetTokenInformation, TokenElevation,
            TokenUser, WinBuiltinAdministratorsSid, WinInteractiveSid, SECURITY_MAX_SID_SIZE,
            TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER,
        },
        System::Threading::{
            GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken,
        },
    };
    let mut token = null_mut();
    // SAFETY: query-only token for the current thread, falling back to the
    // process token; owned below.
    let opened = unsafe {
        OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) != 0
            || OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0
    };
    if !opened {
        return (false, false, false, false);
    }
    let mut buf = [0u8; 256];
    let mut len = 0u32;
    // SAFETY: fixed buffer and length, as documented for GetTokenInformation.
    let mut ok = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut len,
        )
    };
    let mut big = Vec::new();
    let mut system = false;
    if ok != 0 {
        // SAFETY: on success the buffer starts with a TOKEN_USER; read unaligned.
        let user = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast::<TOKEN_USER>()) };
        system = unsafe {
            IsValidSid(user.User.Sid) != 0 && IsWellKnownSid(user.User.Sid, WinLocalSystemSid) != 0
        };
    } else if len as usize > buf.len() {
        big = vec![0u8; len as usize];
        // SAFETY: buffer sized by the previous call.
        ok = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                big.as_mut_ptr().cast(),
                big.len() as u32,
                &mut len,
            )
        };
        if ok != 0 {
            // SAFETY: on success the buffer starts with a TOKEN_USER; read unaligned.
            let user = unsafe { std::ptr::read_unaligned(big.as_ptr().cast::<TOKEN_USER>()) };
            system = unsafe {
                IsValidSid(user.User.Sid) != 0
                    && IsWellKnownSid(user.User.Sid, WinLocalSystemSid) != 0
            };
        }
    }
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    // SAFETY: correctly sized output struct.
    let elevated = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        ) != 0
            && elevation.TokenIsElevated != 0
    };
    let member = |well_known: i32| -> bool {
        let mut sid = [0u8; SECURITY_MAX_SID_SIZE as usize];
        let mut sid_size = SECURITY_MAX_SID_SIZE;
        // SAFETY: buffer of SECURITY_MAX_SID_SIZE bytes.
        let built = unsafe {
            CreateWellKnownSid(
                well_known,
                null_mut(),
                sid.as_mut_ptr().cast(),
                &mut sid_size,
            )
        } != 0;
        let mut member = 0;
        // SAFETY: token handle is owned by this fn; valid SID buffer.
        built
            && unsafe { CheckTokenMembership(token, sid.as_mut_ptr().cast(), &mut member) } != 0
            && member != 0
    };
    let admin = member(WinBuiltinAdministratorsSid);
    let interactive = member(WinInteractiveSid);
    let _ = big;
    // SAFETY: token handle is owned by this fn.
    unsafe { CloseHandle(token) };
    (system, elevated, admin, interactive)
}

/// A tree that already has the service-private policy (accepted by the
/// uninstall action), or one whose only problem is a DACL inherited from
/// `%ProgramData%` (owner Administrators, some other principal may create or
/// delete entries). Anything else is refused.
fn repairable_policy(file: &File) -> bool {
    matches!(
        classify_policy(file),
        Policy::Private | Policy::InheritedWrite
    )
}

/// Step code for the first part of the tree that the install-time repair
/// cannot accept. Runs the same read-only layout scan and policy
/// classification as [`repair_root_policy_at`] but never rewrites anything,
/// so the install log can say which object (by step, never by name) is
/// refused.
pub(super) fn diagnose_root_policy() -> &'static str {
    let data = match program_data() {
        Ok(data) => data,
        Err(()) => return "programdata",
    };
    let root = data.join("Nextfo");
    let run = root.join("run");
    let _pins = match pin_ancestors(&data) {
        Ok(pins) => pins,
        Err(()) => return "ancestors",
    };
    let probe = |path: &Path| match policy_handle(path) {
        Ok(file) => Ok(Some(file)),
        Err(e) if absent(&e) => Ok(None),
        Err(_) => Err("open"),
    };
    let root_file = match probe(&root) {
        Ok(Some(file)) => file,
        Ok(None) => return "none",
        Err(step) => return step,
    };
    let run_file = match probe(&run) {
        Ok(Some(file)) => file,
        Ok(None) => return "run-missing",
        Err(step) => return step,
    };
    if check(&root_file, true).is_err() {
        return "root-check";
    }
    if check(&run_file, true).is_err() {
        return "run-check";
    }
    use std::os::windows::fs::MetadataExt;
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(_) => return "read-root",
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return "read-root";
        };
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return "unexpected-name";
        };
        let Ok(meta) = entry.metadata() else {
            return "meta";
        };
        let reparse = meta.file_attributes()
            & (windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
                | windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DEVICE)
            != 0;
        if !reparse && child(Kind::Product, name).is_some() {
            continue;
        }
        if !ordinary_name(Kind::Product, name) || !meta.is_file() {
            return if meta.is_dir() {
                "unexpected-dir"
            } else if reparse {
                "unexpected-reparse"
            } else {
                "unexpected-entry"
            };
        }
    }
    let root_policy = classify_policy(&root_file);
    if !matches!(root_policy, Policy::Private | Policy::InheritedWrite) {
        return "root-policy";
    }
    for name in ["run", "logs", "config"] {
        let path = root.join(name);
        let Ok(file) = open(&path, READ_CONTROL) else {
            continue;
        };
        if check(&file, true).is_err() {
            return "subdir-check";
        }
        let policy = classify_policy(&file);
        if !matches!(policy, Policy::Private | Policy::InheritedWrite) {
            return match name {
                "run" => "run-policy",
                "logs" => "logs-policy",
                _ => "config-policy",
            };
        }
    }
    "readback"
}

/// One line per directory directly under `%ProgramData%\Nextfo` that is not
/// part of the known layout (`run`, `logs`, `config`), as `name;owner;acl`
/// codes only. The install log uses this to name the shape of a refused
/// tree without revealing names, SIDs or paths.
pub(super) fn diagnose_root_entries() -> Vec<String> {
    match program_data() {
        Ok(data) => diagnose_root_entries_at(&data.join("Nextfo")),
        Err(()) => Vec::new(),
    }
}

/// [`diagnose_root_entries`] for a caller-supplied tree (tests only).
#[cfg(test)]
pub(super) fn diagnose_root_entries_for(root: &Path) -> Vec<String> {
    diagnose_root_entries_at(root)
}

fn diagnose_root_entries_at(root: &Path) -> Vec<String> {
    use std::os::windows::fs::MetadataExt;
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            out.push("non-utf8".to_string());
            continue;
        };
        if child(Kind::Product, name).is_some() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            out.push(format!("{name};meta"));
            continue;
        };
        if meta.is_file() {
            continue;
        }
        let acl = match open(&entry.path(), READ_CONTROL) {
            Ok(file) => match classify_policy(&file) {
                Policy::Private => "private",
                Policy::InheritedWrite => "inherited-write",
                Policy::Other => "other",
            },
            Err(_) => "unreadable",
        };
        let attrs = meta.file_attributes();
        let kind = if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            "reparse"
        } else if attrs & 0x40 != 0 {
            "device"
        } else {
            "dir"
        };
        out.push(format!("{name};{kind};{acl}"));
    }
    out
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Product,
    Logs,
    Config,
    Account,
    Run,
    Session,
    File,
}

fn account_item(name: &str) -> bool {
    if matches!(
        name,
        "subscription.transaction" | "subscription.transaction.next"
    ) {
        return true;
    }
    let temp = name
        .strip_prefix('.')
        .and_then(|s| s.strip_suffix(".tmp"))
        .and_then(|s| s.rsplit_once('.'));
    let known = |candidate: &str| {
        [
            StoreItem::Landing,
            StoreItem::SubscriptionUrl,
            StoreItem::SubscriptionCopy,
            StoreItem::ExitList,
        ]
        .into_iter()
        .any(|item| candidate == item.file_name())
            || is_exit_blob_name(candidate)
    };
    known(name)
        || temp.is_some_and(|(stem, token)| {
            known(stem)
                && token.len() == 16
                && token
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

fn account(name: &str) -> bool {
    if store_dir_name(name).is_none() {
        return false;
    }
    let mut fields = name[4..].split('-');
    let Some("5" | "12") = fields.next() else {
        return false;
    };
    (1..=15).contains(&fields.clone().count())
        && fields.all(|f| f.parse::<u32>().is_ok_and(|n| n.to_string() == f))
}

fn session(name: &str) -> bool {
    name.split_once('-').is_some_and(|(pid, nonce)| {
        pid.parse::<u32>()
            .is_ok_and(|n| n != 0 && n.to_string() == pid)
            && nonce.len() == 19
            && nonce.bytes().all(|b| b.is_ascii_digit())
            && !nonce.starts_with('0')
    })
}

// Only this exact layout is eligible for deletion. Directory traversal
// is bounded to three levels below Nextfo.
fn child(parent: Kind, name: &str) -> Option<Kind> {
    use Kind::*;
    match (parent, name) {
        (Product, "logs") => Some(Logs),
        (Product, "config") => Some(Config),
        (Product, "run") => Some(Run),
        (Product, "service.json") => Some(File),
        (Logs, "audit.log" | "audit.log.1" | "audit.log.2" | "audit.log.3" | "audit.log.4") => {
            Some(File)
        }
        (Config, sid) if account(sid) => Some(Account),
        (Account, item) if account_item(item) => Some(File),
        (Run, "first-hop-cache.txt" | "first-hop-cache.txt.tmp") => Some(File),
        (Run, dir) if session(dir) => Some(Session),
        (Session, "clash-rs.exe" | "config.yaml") => Some(File),
        _ => None,
    }
}

fn policy_handle(path: &Path) -> io::Result<File> {
    open(path, READ_CONTROL)
}

pub(super) fn open(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | access)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

fn safe(info: &BY_HANDLE_FILE_INFORMATION, dir: bool) -> bool {
    info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0
        && (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) == dir
        && (dir || info.nNumberOfLinks == 1)
        && (info.nFileIndexHigh != 0 || info.nFileIndexLow != 0)
}

pub(super) fn check(file: &File, dir: bool) -> Result<(), ()> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: live handle and writable POD output buffer.
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    (ok != 0 && safe(&info, dir)).then_some(()).ok_or(())
}

pub(super) fn absent(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Problem {
    Busy,
    Refused,
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};
        match error.raw_os_error().map(|code| code as u32) {
            Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION) => Self::Busy,
            _ => Self::Refused,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Completion {
    Removed,
    Preserved,
}

type Checked<T> = Result<T, Problem>;

fn retry_busy<T>(mut attempt: impl FnMut() -> Checked<T>) -> Checked<T> {
    // Each failed inventory drops all pins before the next complete scan.
    for delay in [50, 100, 200, 400] {
        match attempt() {
            Err(Problem::Busy) => std::thread::sleep(std::time::Duration::from_millis(delay)),
            other => return other,
        }
    }
    attempt()
}

fn reserved_recovery(name: &str) -> bool {
    // Also refuse ambiguous suffixes and DOS short-name lookalikes.
    let folded = name.to_uppercase().to_lowercase();
    folded.starts_with(nextfo_service::windows::session_host::SESSION_PENDING)
        || folded.split_once('.').is_some_and(|(stem, ext)| {
            // 8.3 names may shorten the prefix and include a hash.
            stem.starts_with("ne")
                && stem.len() <= 8
                && stem.contains('~')
                && matches!(ext, "pen" | "nex")
        })
}

fn ordinary_name(parent: Kind, name: &str) -> bool {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.contains('~')
        || reserved_recovery(name)
        || name.contains([':', '/', '\\', '<', '>', '"', '|', '?', '*'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    // Never resolve device names or case variants of a managed path.
    let upper = name.to_uppercase();
    let stem = upper.split('.').next().unwrap_or_default().trim_end();
    !matches!(stem, "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$")
        && !["COM", "LPT"].into_iter().any(|p| {
            stem.strip_prefix(p).is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
        && child(parent, &upper.to_lowercase()).is_none()
        && child(parent, &upper).is_none()
}

#[derive(Default)]
struct Plan {
    // Postorder. Kept files and their ancestors stay pinned through disposal.
    remove: Vec<(File, bool, PathBuf)>,
    keep: Vec<File>,
    _ancestors: Vec<File>,
}

// Return true when a descendant must survive. Never descend into an
// unrecognised directory or request data/delete access for an unknown file.
fn plan_owned(
    path: &Path,
    kind: Kind,
    trusted: fn(&File) -> bool,
    plan: &mut Plan,
) -> Checked<bool> {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_READONLY};
    let pin = match open(path, DELETE | READ_CONTROL) {
        Ok(file) => file,
        Err(e) if kind == Kind::Product && absent(&e) => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let dir = kind != Kind::File;
    check(&pin, dir).map_err(|_| Problem::Refused)?;
    if !trusted(&pin) || (!dir && pin.metadata()?.file_attributes() & FILE_ATTRIBUTE_READONLY != 0)
    {
        return Err(Problem::Refused);
    }
    let mut keep = false;
    if dir {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().ok_or(Problem::Refused)?;
            if let Some(next) = child(kind, name) {
                // Never short-circuit inspection of later siblings.
                keep |= plan_owned(&entry.path(), next, trusted, plan)?;
                continue;
            }
            let meta = entry.metadata()?;
            if !ordinary_name(kind, name)
                || !meta.is_file()
                || meta.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE)
                    != 0
            {
                return Err(Problem::Refused);
            }
            let retained = open(&entry.path(), READ_CONTROL)?;
            check(&retained, false).map_err(|_| Problem::Refused)?;
            if !trusted(&retained) {
                return Err(Problem::Refused);
            }
            plan.keep.push(retained);
            keep = true;
        }
    }
    if keep {
        plan.keep.push(pin);
    } else {
        plan.remove.push((pin, dir, path.to_owned()));
    }
    Ok(keep)
}

fn dispose(pin: File, dir: bool) -> Checked<()> {
    check(&pin, dir).map_err(|_| Problem::Refused)?;
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: delete the exact checked object while all ancestors are still
    // pinned. The filesystem also enforces emptiness for directories.
    let ok = unsafe {
        SetFileInformationByHandle(
            pin.as_raw_handle(),
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

pub(super) fn pin_ancestors(data: &Path) -> Result<Vec<File>, ()> {
    checked_ancestors(data).map_err(|_| ())
}

fn checked_ancestors(data: &Path) -> Checked<Vec<File>> {
    let text = data.to_str().ok_or(Problem::Refused)?;
    fs_trust::check_path_text(text).map_err(|_| Problem::Refused)?;
    let mut ancestors = Vec::new();
    for prefix in fs_trust::component_prefixes(text) {
        if prefix.ends_with(['.', ' ']) {
            return Err(Problem::Refused);
        }
        let pin = open(Path::new(&prefix), 0)?;
        check(&pin, true).map_err(|_| Problem::Refused)?;
        ancestors.push(pin);
    }
    Ok(ancestors)
}

// Exclusive creation is shared with WindowsHost. A live session, failed
// restoration or crash leaves the marker present. Never overwrite one.
// The MSI handle is delete-on-close, including on cancellation or process loss.
pub(super) fn fence() -> Result<Vec<File>, ()> {
    fence_at(&program_data()?, trusted_policy())
}
fn fence_at(data: &Path, trusted: fn(&File) -> bool) -> Result<Vec<File>, ()> {
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
    let mut pins = pin_ancestors(data)?;
    let root = data.join("Nextfo");
    let run = root.join("run");
    for p in [&root, &run] {
        let file = match open(p, READ_CONTROL) {
            Ok(f) => f,
            Err(e) if absent(&e) => return Ok(pins),
            Err(_) => return Err(()),
        };
        check(&file, true)?;
        if !trusted(&file) {
            return Err(());
        }
        pins.push(file);
    }
    // A staging record alone is still an unresolved network transaction.
    // Check aliases too before creating our own exclusive marker.
    for entry in fs::read_dir(&run).map_err(|_| ())? {
        let name = entry.map_err(|_| ())?.file_name();
        if reserved_recovery(name.to_str().ok_or(())?) {
            return Err(());
        }
    }
    let marker = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_DELETE_ON_CLOSE)
        .open(run.join(nextfo_service::windows::session_host::SESSION_PENDING))
        .map_err(|_| ())?;
    // Recheck staging without following links while the primary is fenced.
    // A sharing error, denial, directory or reparse point is not absence.
    let staged = format!(
        "{}.next",
        nextfo_service::windows::session_host::SESSION_PENDING
    );
    if !matches!(open(&run.join(staged), 0), Err(e) if absent(&e)) {
        return Err(());
    }
    pins.push(marker);
    Ok(pins)
}
fn inventory(data: &Path, trusted: fn(&File) -> bool) -> Checked<Plan> {
    retry_busy(|| {
        let mut plan = Plan {
            _ancestors: checked_ancestors(data)?,
            ..Plan::default()
        };
        plan_owned(&data.join("Nextfo"), Kind::Product, trusted, &mut plan)?;
        Ok(plan)
    })
}

fn clean_at(data: &Path, trusted: fn(&File) -> bool) -> Checked<Completion> {
    // Build a fresh plan even if preflight already succeeded. Once disposal
    // begins, a late error requires a new removal, never replay a partial plan.
    let plan = inventory(data, trusted)?;
    for (file, dir, path) in plan.remove {
        dispose(file, dir)?;
        // Disposition can succeed while another reader still holds a
        // delete-pending object. Verify each name while its parent is pinned,
        // including beneath a retained directory that will never be removed.
        require_absent(&path)?;
    }
    if !plan.keep.is_empty() {
        return Ok(Completion::Preserved);
    }
    require_absent(&data.join("Nextfo"))?;
    Ok(Completion::Removed)
}

fn require_absent(path: &Path) -> Checked<()> {
    match open(path, 0) {
        Err(e) if absent(&e) => Ok(()),
        Err(e) => Err(e.into()),
        Ok(_) => Err(Problem::Refused),
    }
}

pub(super) fn preflight() -> Checked<()> {
    inventory(
        &program_data().map_err(|_| Problem::Refused)?,
        trusted_policy(),
    )
    .map(drop)
}

pub(super) fn cleanup() -> Checked<Completion> {
    clean_at(
        &program_data().map_err(|_| Problem::Refused)?,
        trusted_policy(),
    )
}

/// Re-apply the service's own protected policy to `%ProgramData%\Nextfo` and
/// `%ProgramData%\Nextfo\run`. The install-time action runs under the install
/// user's token, which may not be able to open a SYSTEM-only tree, so the
/// uninstall preflight would refuse. Only the single known service root with
/// its run child and ordinary plain files is accepted; nothing else is
/// created, changed or traversed.
///
/// Returns `Ok(true)` when the tree was rewritten, `Ok(false)` when there is
/// no tree yet or it already has the exact service policy. On `Err` the
/// string is a short step code (never a path or SID) for the install log.
pub(super) fn repair_root_policy() -> Result<bool, &'static str> {
    let data = program_data().map_err(|_| "programdata")?;
    repair_root_policy_at(&data, repairable_policy)
}

fn repair_root_policy_at(data: &Path, repairable: fn(&File) -> bool) -> Result<bool, &'static str> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Security::TOKEN_QUERY,
        System::Threading::{
            GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken,
        },
    };
    let root = data.join("Nextfo");
    let run = root.join("run");
    let mut pins = pin_ancestors(data).map_err(|_| "ancestors")?;
    // The MSI engine runs deferred actions as LocalSystem; the admin check
    // below is about the interactive install user (or LocalSystem itself).
    let mut token = null_mut();
    // SAFETY: the current thread's token is opened for query, falling back
    // to the process token when the thread is impersonating nobody; owned below.
    let opened = unsafe {
        OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) != 0
            || OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0
    };
    if !opened {
        return Err("token");
    }
    // First try the current thread token, then the process token: the MSI
    // engine may run this action on a thread whose token differs from the
    // process it lives in.
    let mut primary = null_mut();
    let primary =
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut primary) } != 0 {
            Some(primary)
        } else {
            None
        };
    let may_repair = |root: &File| {
        admin_may_repair(root, token) || primary.is_some_and(|p| admin_may_repair(root, p))
    };
    // SAFETY: token handle is owned by this fn.
    let verdict = repair_inner(
        &root,
        &run,
        &mut pins,
        repairable,
        &may_repair,
        &private_once_reset,
    );
    // SAFETY: token handles are owned by this fn.
    unsafe { CloseHandle(token) };
    if let Some(primary) = primary {
        // SAFETY: process token opened above.
        unsafe { CloseHandle(primary) };
    }
    verdict
}

/// Upper bound on objects the install-time repair will inspect. The known
/// layout is three levels deep; anything larger is not a service tree.
const MAX_REPAIR_OBJECTS: usize = 4096;

/// One object whose DACL the repair will reset, collected read-only first so
/// a refusal anywhere leaves the whole tree untouched (I-22).
struct RepairTarget {
    /// The exact object that was classified, pinned open so the DACL reset
    /// acts on it by handle and cannot be redirected by swapping the path
    /// between collection and reset (I-24).
    file: File,
    dir: bool,
}

/// Reopen a repair target with the WRITE_DAC access the handle-based reset
/// needs, and re-verify it is the same kind of object that was classified.
/// The owner (Administrators, per `private_after_reset`) holds WRITE_DAC
/// implicitly; failure to open refuses the whole repair before any write.
fn open_for_reset(path: &Path, dir: bool) -> Result<File, &'static str> {
    use windows_sys::Win32::Storage::FileSystem::WRITE_DAC;
    let file = open(path, READ_CONTROL | WRITE_DAC).map_err(|_| "tree-open")?;
    check(&file, dir).map_err(|_| "tree-check")?;
    Ok(file)
}

/// Walk exactly the objects the uninstall `plan_owned` trusted-checks:
/// the managed layout plus ordinary plain files at any level. Every object
/// must already be service-private, or be repairable by a DACL reset alone
/// (owner already acceptable); a read-only managed file is refused here
/// because the uninstall preflight refuses it too and no DACL reset fixes
/// that. Returns the reset list; writes nothing.
fn collect_repair_targets(
    path: &Path,
    kind: Kind,
    repairable: fn(&File) -> bool,
    private_after_reset: &dyn Fn(&File) -> bool,
    targets: &mut Vec<RepairTarget>,
    seen: &mut usize,
) -> Result<(), &'static str> {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_READONLY};
    *seen += 1;
    if *seen > MAX_REPAIR_OBJECTS {
        return Err("tree-too-large");
    }
    let dir = kind != Kind::File;
    let file = open(path, READ_CONTROL).map_err(|_| "tree-open")?;
    check(&file, dir).map_err(|_| "tree-check")?;
    if !dir
        && file.metadata().map_err(|_| "tree-meta")?.file_attributes() & FILE_ATTRIBUTE_READONLY
            != 0
    {
        return Err("tree-readonly");
    }
    if !private_to_service(&file) {
        if !repairable(&file) || !private_after_reset(&file) {
            return Err("tree-policy");
        }
        targets.push(RepairTarget {
            file: open_for_reset(path, dir)?,
            dir,
        });
    }
    if dir {
        for entry in fs::read_dir(path).map_err(|_| "tree-read")? {
            let entry = entry.map_err(|_| "tree-read")?;
            let name = entry.file_name();
            let name = name.to_str().ok_or("tree-name")?;
            if let Some(next) = child(kind, name) {
                collect_repair_targets(
                    &entry.path(),
                    next,
                    repairable,
                    private_after_reset,
                    targets,
                    seen,
                )?;
                continue;
            }
            // Ordinary plain files are preserved by uninstall but still
            // trusted-checked there, so they get the same repair rule.
            let meta = entry.metadata().map_err(|_| "tree-meta")?;
            if !ordinary_name(kind, name)
                || !meta.is_file()
                || meta.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE)
                    != 0
            {
                return Err("tree-unexpected");
            }
            *seen += 1;
            if *seen > MAX_REPAIR_OBJECTS {
                return Err("tree-too-large");
            }
            let retained = open(&entry.path(), READ_CONTROL).map_err(|_| "tree-open")?;
            check(&retained, false).map_err(|_| "tree-check")?;
            if !private_to_service(&retained) {
                if !repairable(&retained) || !private_after_reset(&retained) {
                    return Err("tree-policy");
                }
                targets.push(RepairTarget {
                    file: open_for_reset(&entry.path(), false)?,
                    dir: false,
                });
            }
        }
    }
    Ok(())
}

fn repair_inner(
    root: &Path,
    run: &Path,
    pins: &mut Vec<File>,
    repairable: fn(&File) -> bool,
    may_repair: &dyn Fn(&File) -> bool,
    private_after_reset: &dyn Fn(&File) -> bool,
) -> Result<bool, &'static str> {
    // open adds FILE_READ_ATTRIBUTES. The pinned handles also need
    // READ_CONTROL for owner/DACL queries. Access denied is not absence.
    let probe = |path: &Path| -> Result<Option<File>, &'static str> {
        match policy_handle(path) {
            Ok(file) => Ok(Some(file)),
            Err(e) if absent(&e) => Ok(None),
            Err(_) => Err("open"),
        }
    };
    let root_file = probe(root)?;
    let Some(root_file) = root_file else {
        return Ok(false);
    };
    let run_file = probe(run)?;
    // A root without its run directory is not a complete service tree.
    let run_file = run_file.ok_or("run-missing")?;
    check(&root_file, true).map_err(|_| "root-check")?;
    check(&run_file, true).map_err(|_| "run-check")?;
    // An elevated admin (or LocalSystem) may inspect and rewrite the tree.
    // Anyone else is only allowed to proceed when the tree is already
    // readable with the exact service policy; the checks below then decide.
    if !may_repair(&root_file) && !private_to_service(&root_file) {
        return Err("not-admin");
    }
    // The reset below keeps the owner and only replaces the DACL. A tree
    // owned by a principal other than Administrators/SYSTEM (for example the
    // non-elevated user who ran a first install) is still refused by the
    // uninstall preflight afterwards, so rewriting it would change the tree
    // without producing a state that can be removed. Leave it untouched and
    // report the refusal before any write.
    if !private_to_service(&root_file) && !private_after_reset(&root_file) {
        return Err("root-policy");
    }
    // The known root may contain the service's own subdirectories and
    // ordinary plain files; anything else is not a tree this action may
    // touch. The subdirectories are only inspected by name and kind here —
    // their contents are the uninstall action's business, not the policy
    // repair's.
    use std::os::windows::fs::MetadataExt;
    for entry in fs::read_dir(root).map_err(|_| "read-root")? {
        let entry = entry.map_err(|_| "read-root")?;
        let name = entry.file_name();
        let name = name.to_str().ok_or("unexpected-name")?;
        let meta = entry.metadata().map_err(|_| "meta")?;
        let reparse = meta.file_attributes()
            & (windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
                | windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DEVICE)
            != 0;
        // A known service subdirectory (logs, config, run) is accepted.
        if !reparse && child(Kind::Product, name).is_some() {
            continue;
        }
        // Any other plain file with an ordinary name is ordinary service
        // content; the uninstall action preserves it. A directory with an
        // unknown name is not part of the known layout.
        if !ordinary_name(Kind::Product, name) || !meta.is_file() {
            return Err(if meta.is_dir() {
                "unexpected-dir"
            } else if reparse {
                "unexpected-reparse"
            } else {
                "unexpected-entry"
            });
        }
    }
    // I-22: repair every object the uninstall action trusted-checks, not
    // just the root and the run/logs/config directories. A file carrying
    // an inherited-write DACL used to pass install and then refuse every
    // uninstall. Collection is read-only: any refusal (unrepairable
    // policy, owner the reset cannot fix, read-only managed file, unknown
    // entry) leaves the tree untouched. `logs` may have been created with
    // owner SYSTEM by the service; that is not repairable, so it is only
    // accepted when it already is the exact private policy.
    let mut targets = Vec::new();
    let mut seen = 0usize;
    collect_repair_targets(
        root,
        Kind::Product,
        repairable,
        private_after_reset,
        &mut targets,
        &mut seen,
    )?;
    let changed = !targets.is_empty();
    for target in &targets {
        reset_private(&target.file, target.dir).map_err(|_| "reset-tree")?;
        check(&target.file, target.dir).map_err(|_| "recheck-tree")?;
        if !private_to_service(&target.file) {
            return Err("readback-tree");
        }
    }
    // Verify on disk with fresh handles: the uninstall preflight must accept
    // exactly this state.
    let root_check = open(root, READ_CONTROL).map_err(|_| "reopen-root")?;
    check(&root_check, true).map_err(|_| "recheck-root")?;
    if !private_to_service(&root_check) {
        return Err("readback-root");
    }
    let run_check = open(run, READ_CONTROL).map_err(|_| "reopen-run")?;
    check(&run_check, true).map_err(|_| "recheck-run")?;
    if !private_to_service(&run_check) {
        return Err("readback-run");
    }
    pins.clear();
    Ok(changed)
}

/// Owner Administrators + protected DACL, the same template the service
/// startup applies to its data tree. The install action runs under the
/// installing user's token, which may own the directories but not be a
/// member of Administrators, so the owner is left unchanged.
fn reset_private(file: &File, dir: bool) -> io::Result<()> {
    use windows_sys::Win32::Security::Authorization::{SetSecurityInfo, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    };
    let sddl = if dir {
        "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"
    } else {
        "D:P(A;;FA;;;SY)(A;;FA;;;BA)"
    };
    let w: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
    let mut sd = null_mut();
    // SAFETY: conversion allocates a descriptor released by LocalFree below.
    let ok = unsafe {
        windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW(
            w.as_ptr(),
            1,
            &mut sd,
            null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut present = 0;
    let mut defaulted = 0;
    let mut acl: *mut ACL = null_mut();
    // SAFETY: descriptor created above.
    let got = unsafe {
        windows_sys::Win32::Security::GetSecurityDescriptorDacl(
            sd,
            &mut present,
            &mut acl,
            &mut defaulted,
        )
    };
    if got == 0 || present == 0 || acl.is_null() {
        // SAFETY: release the converted descriptor.
        unsafe { windows_sys::Win32::Foundation::LocalFree(sd) };
        return Err(io::Error::other("converted DACL missing"));
    }
    // SAFETY: the pinned handle is the classified object and was opened
    // with WRITE_DAC; ACL from the live descriptor; owner unchanged.
    let rc = unsafe {
        SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            acl,
            null_mut(),
        )
    };
    // SAFETY: release the converted descriptor.
    unsafe { windows_sys::Win32::Foundation::LocalFree(sd) };
    if rc != 0 {
        return Err(io::Error::from_raw_os_error(rc as i32));
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    include!("cleanup_tests.rs");

    pub(crate) fn temp(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nextfo-cleanup-{}-{label}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn stale_session_blocks_uninstall_and_fence_blocks_reconnect_until_drop() {
        let base = temp("fence");
        let run = base.join("Nextfo/run");
        fs::create_dir_all(&run).unwrap();
        let marker = run.join(nextfo_service::windows::session_host::SESSION_PENDING);
        fs::write(&marker, b"pending").unwrap();
        assert!(fence_at(&base, |_| true).is_err());
        assert_eq!(fs::read(&marker).unwrap(), b"pending");
        fs::remove_file(&marker).unwrap();
        assert!(fence_at(&base, |_| false).is_err());
        let pins = fence_at(&base, |_| true).unwrap();
        assert!(File::create_new(&marker).is_err());
        assert!(fence_at(&base, |_| true).is_err());
        drop(pins);
        assert!(!marker.exists());
        clean_at(&base, |_| true).unwrap();
        fs::remove_dir(&base).unwrap();
    }
    #[test]
    fn only_exact_names_in_their_own_directory() {
        for (parent, name) in [
            (Kind::Logs, "audit.log.5"),
            (Kind::Run, "1-2"),
            (Kind::Run, "config.yaml"),
            (Kind::Config, "S-1-5--10"),
            (Kind::Config, "S-1-5-21-1."),
            (Kind::Account, ".landing.yaml.X.tmp"),
            (Kind::Account, "source.yaml"),
            (Kind::Product, "service.json:stream"),
            (Kind::Session, "wintun.dll"),
        ] {
            assert_eq!(child(parent, name), None);
        }
    }

    #[test]
    fn exit_credentials_and_only_their_exact_temp_names_are_accounted() {
        assert!(account_item("exit-e1.yaml"));
        assert!(account_item("exit-e42.yaml"));
        assert!(account_item(".exit-e42.yaml.abcdef0123456789.tmp"));
        assert!(!account_item("exit-e01.yaml"));
        assert!(!account_item("exit-e42.yml"));
        assert!(!account_item(".exit-e42.yaml.abcdef012345678g.tmp"));
        assert!(!account_item(".exit-e42.yaml.abcdef01234567890.tmp"));
    }

    #[test]
    fn reparse_points_of_either_kind_are_refused() {
        for attrs in [0, FILE_ATTRIBUTE_DIRECTORY] {
            let mut info = BY_HANDLE_FILE_INFORMATION {
                dwFileAttributes: attrs,
                nFileIndexLow: 1,
                nNumberOfLinks: 1,
                ..Default::default()
            };
            assert!(safe(&info, attrs != 0));
            info.dwFileAttributes |= FILE_ATTRIBUTE_REPARSE_POINT;
            assert!(!safe(&info, attrs != 0));
        }
    }

    #[test]
    fn synthetic_multiple_accounts_and_retry_leave_original_intact() {
        let base = temp("accounts");
        let root = base.join("Nextfo");
        let source = base.join("landing.yaml");
        fs::write(&source, b"original").unwrap();
        for name in [
            "service.json",
            "logs/audit.log.4",
            "run/first-hop-cache.txt.tmp",
            "run/1234-1700000000000000000/config.yaml",
            "config/S-1-5-21-1-2-3-1001/landing.yaml",
            "config/S-1-5-21-1-2-3-1002/subscription.url",
            "config/S-1-5-21-1-2-3-1002/.subscription.yaml.123456781234abcd.tmp",
            "config/S-1-5-21-1-2-3-1002/subscription.transaction.next",
        ] {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::copy(&source, path).unwrap();
        }
        // Fixtures use normal temp permissions, substituting only the ACL verdict.
        assert!(clean_at(&base, |_| false).is_err());
        assert!(root.join("service.json").exists());
        clean_at(&base, |_| true).unwrap();
        clean_at(&base, |_| true).unwrap();
        assert!(!root.exists());
        assert_eq!(fs::read(&source).unwrap(), b"original");
        fs::remove_file(source).unwrap();
        fs::remove_dir(base).unwrap();
    }

    #[test]
    fn synthetic_hardlinks_unknown_files_and_busy_objects_remain_retryable() {
        let base = temp("retry");
        let root = base.join("Nextfo");
        fs::create_dir_all(root.join("logs")).unwrap();
        let source = base.join("source");
        let linked = root.join("service.json");
        let busy = root.join("logs/audit.log");
        let other = root.join("other");
        let managed = root.join("logs/audit.log.1");
        for path in [&source, &busy, &other, &managed] {
            fs::write(path, b"data").unwrap();
        }
        fs::hard_link(&source, &linked).unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&busy)
            .unwrap();
        assert!(clean_at(&base, |_| true).is_err());
        drop(lock);
        assert_eq!(
            fs::read(&managed).unwrap(),
            b"data",
            "refused tree must stay intact"
        );
        assert!(busy.exists() && linked.exists() && other.exists());
        fs::remove_file(linked).unwrap();
        fs::remove_file(other).unwrap();
        clean_at(&base, |_| true).unwrap();
        assert!(!managed.exists());
        assert_eq!(fs::read(&source).unwrap(), b"data");
        fs::remove_file(source).unwrap();
        fs::remove_dir(base).unwrap();
    }
}
