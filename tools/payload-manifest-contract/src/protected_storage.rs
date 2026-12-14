//! Experimental, opt-in protected storage bootstrap for a future service.
//!
//! This source does not create a service, install a product, reconcile
//! external effects, or grant authority based on journal bytes. The public
//! constructor requires the current process token to be LocalSystem and the
//! current thread to have no impersonation token. It does not create a System
//! worker or change existing product/service wiring.

#[cfg(feature = "protected-image-staging")]
use std::cell::Cell;
use std::fs::File;
use std::marker::PhantomData;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
#[cfg(feature = "protected-image-staging")]
use std::os::windows::fs::FileExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, TryLockError};

#[cfg(feature = "protected-image-staging")]
use sha2::{Digest, Sha256};

#[cfg(feature = "protected-image-staging")]
use crate::journal::JournalEntry;
use crate::journal::{
    IntentReceipt, Journal, JournalError, JournalHistory, JournalScope, JournalSnapshot,
    ManifestAuthentication, Operation, OperationResult, RecoveryAction, RecoveryJournal,
    TransactionCloseOut,
};
use crate::windows_handle_facts::{observe_handle, HandleFacts};
use crate::windows_handle_security_facts::{
    observe_handle_security, AccessAceKind, DaclState, HandleSecurityFacts, SidBytes,
};
use crate::windows_nt_request::{
    issue_nt_create_file, AdmissionError, NtCreateParameters, NtCreateRequest, NATIVE_ADMISSION,
};
use crate::windows_relative_child::open_optional_existing_file_with_access;
use crate::windows_relative_child::{
    open_existing_file_with_access, ExpectedChildKind, OpenChildError,
};
use crate::Manifest;

use windows_sys::Wdk::Storage::FileSystem::{
    FILE_CREATE, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_SYNCHRONOUS_IO_NONALERT,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, INVALID_HANDLE_VALUE, OBJ_DONT_REPARSE,
    STATUS_OBJECT_NAME_COLLISION, STATUS_REPARSE_POINT_ENCOUNTERED, STATUS_SUCCESS,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, IsValidSid, IsWellKnownSid, TokenUser, WinLocalSystemSid,
    INHERIT_ONLY_ACE, TOKEN_QUERY,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileDispositionInfo, GetDriveTypeW, GetVolumeInformationByHandleW,
    SetFileInformationByHandle, FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_APPEND_DATA,
    FILE_ATTRIBUTE_DIRECTORY, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_READ_DATA,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FILE_WRITE_ATTRIBUTES,
    FILE_WRITE_DATA, OPEN_EXISTING, READ_CONTROL, SYNCHRONIZE,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::SystemServices::FILE_PERSISTENT_ACLS;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken,
};
#[cfg(feature = "protected-image-staging")]
use windows_sys::Win32::UI::Shell::FOLDERID_ProgramFiles;
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramData, SHGetKnownFolderPath};

const KNOWN_FOLDER_DONT_VERIFY: u32 = 0x0000_4000;
const DRIVE_FIXED: u32 = 3;

fn supports_drive_type(drive_type: u32) -> bool {
    drive_type == DRIVE_FIXED
}
const FILE_CREATED_INFO: usize = 2;
const MAX_KNOWN_FOLDER_UTF16: usize = 32_767;
const MAX_FS_NAME_UTF16: usize = 64;
#[cfg(feature = "protected-image-staging")]
const MAX_SERVICE_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
#[cfg(feature = "protected-image-staging")]
const IMAGE_COPY_CHUNK_BYTES: usize = 64 * 1024;
#[cfg(feature = "protected-image-staging")]
const STAGED_IMAGE_SHARE: u32 = FILE_SHARE_READ;
const FILE_DELETE: u32 = 0x0001_0000;
const FILE_DELETE_CHILD: u32 = 0x0000_0040;
const FILE_WRITE_DAC: u32 = 0x0004_0000;
const FILE_WRITE_OWNER: u32 = 0x0008_0000;
const FILE_WRITE_EA: u32 = 0x0000_0010;
const GENERIC_WRITE: u32 = 0x4000_0000;
const GENERIC_ALL: u32 = 0x1000_0000;
const FILE_ALL_ACCESS_MASK: u32 = 0x001f_01ff;
const DANGEROUS_NAMESPACE_WRITE: u32 = FILE_DELETE
    | FILE_DELETE_CHILD
    | FILE_WRITE_DAC
    | FILE_WRITE_OWNER
    | FILE_WRITE_EA
    | FILE_WRITE_ATTRIBUTES
    | GENERIC_WRITE
    | GENERIC_ALL;
const DANGEROUS_DIRECTORY_NAMESPACE_WRITE: u32 =
    DANGEROUS_NAMESPACE_WRITE | FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY;
const DANGEROUS_FILE_NAMESPACE_WRITE: u32 =
    DANGEROUS_NAMESPACE_WRITE | FILE_WRITE_DATA | FILE_APPEND_DATA;
const SYSTEM_SID: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
const ADMINISTRATORS_SID: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x20, 0x02, 0, 0];
const TRUSTED_INSTALLER_SID: &[u8] = &[
    1, 6, 0, 0, 0, 0, 0, 5, 80, 0, 0, 0, 0xB5, 0x89, 0xFB, 0x38, 0x19, 0x84, 0xC2, 0xCB, 0x5C,
    0x6C, 0x23, 0x6D, 0x57, 0x00, 0x77, 0x6E, 0xC0, 0x02, 0x64, 0x87,
];

/// Process-sticky unknown-mutation latch (I-16). A write whose outcome is
/// unknown may still land later, and every protected transaction shares
/// one namespace, so the latch deliberately bricks further protected
/// mutation in this process rather than narrowing to one journal. The
/// host contract is one process per transaction: after
/// `PendingUnknown`, the host must exit (or at least never start another
/// protected transaction in this process) and let a fresh process
/// reconcile from the journal. Retained state/request allocations on
/// that path are intentional: pending native requests may still write
/// through their pointers.
static PROTECTED_MUTATION_UNKNOWN: AtomicBool = AtomicBool::new(false);

/// Whether this process has latched an unknown protected mutation. Hosts
/// check this after any `PendingUnknown` refusal and exit instead of
/// retrying in-process (see the latch contract above).
pub fn protected_mutation_unknown() -> bool {
    PROTECTED_MUTATION_UNKNOWN.load(Ordering::SeqCst)
}

/// Fixed errors only; no path, SID, journal bytes, or OS text is exposed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtectedStorageError {
    ActorUnavailable,
    ActorRejected,
    UnsupportedAnchor,
    UnsupportedObservation,
    UnsafeNamespace,
    ExistingStateRequiresReview,
    CreationMayRemain(BootstrapFailure),
    Busy,
    PendingUnknown,
    Cancelled,
    Journal(JournalError),
    ManifestUnauthenticated,
}

/// The first fixed failure is preserved separately from the fact that an
/// earlier namespace creation may have left an object behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootstrapFailure {
    Cancelled,
    Busy,
    PendingUnknown,
    UnsupportedAnchor,
    UnsupportedObservation,
    UnsafeNamespace,
    ExistingStateRequiresReview,
    Journal(JournalError),
    Other,
}

fn bootstrap_failure(error: ProtectedStorageError) -> BootstrapFailure {
    match error {
        ProtectedStorageError::Cancelled => BootstrapFailure::Cancelled,
        ProtectedStorageError::Busy => BootstrapFailure::Busy,
        ProtectedStorageError::PendingUnknown => BootstrapFailure::PendingUnknown,
        ProtectedStorageError::UnsupportedAnchor => BootstrapFailure::UnsupportedAnchor,
        ProtectedStorageError::UnsupportedObservation => BootstrapFailure::UnsupportedObservation,
        ProtectedStorageError::UnsafeNamespace => BootstrapFailure::UnsafeNamespace,
        ProtectedStorageError::ExistingStateRequiresReview => {
            BootstrapFailure::ExistingStateRequiresReview
        }
        ProtectedStorageError::Journal(error) => BootstrapFailure::Journal(error),
        ProtectedStorageError::ActorUnavailable | ProtectedStorageError::ActorRejected => {
            BootstrapFailure::Other
        }
        ProtectedStorageError::CreationMayRemain(cause) => cause,
        ProtectedStorageError::ManifestUnauthenticated => BootstrapFailure::Other,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LeafDisposition {
    CreatedByThisCall,
    AlreadyExists,
}

/// Private, non-cloneable evidence that this call obtained the fixed leaf
/// with create-only semantics. It is not a general authority token.
struct FreshTransactionsLeaf(PhantomData<*mut ()>);

fn fresh_transactions_leaf(
    disposition: LeafDisposition,
) -> Result<FreshTransactionsLeaf, ProtectedStorageError> {
    match disposition {
        LeafDisposition::CreatedByThisCall => Ok(FreshTransactionsLeaf(PhantomData)),
        LeafDisposition::AlreadyExists => Err(ProtectedStorageError::ExistingStateRequiresReview),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActorObservation {
    LocalSystemWithoutThreadImpersonation,
    OtherOrUnknown,
}

fn with_system_actor<T>(
    actor: ActorObservation,
    operation: impl FnOnce() -> Result<T, ProtectedStorageError>,
) -> Result<T, ProtectedStorageError> {
    match actor {
        ActorObservation::LocalSystemWithoutThreadImpersonation => operation(),
        ActorObservation::OtherOrUnknown => Err(ProtectedStorageError::ActorRejected),
    }
}

fn require_current_system_actor() -> Result<ActorObservation, ProtectedStorageError> {
    unsafe {
        let mut thread_token: HANDLE = null_mut();
        if OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut thread_token) != 0 {
            if !thread_token.is_null() && thread_token != INVALID_HANDLE_VALUE {
                CloseHandle(thread_token);
            }
            return Ok(ActorObservation::OtherOrUnknown);
        }
        if GetLastError() != windows_sys::Win32::Foundation::ERROR_NO_TOKEN {
            return Err(ProtectedStorageError::ActorUnavailable);
        }

        let mut process_token: HANDLE = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut process_token) == 0
            || process_token.is_null()
            || process_token == INVALID_HANDLE_VALUE
        {
            return Err(ProtectedStorageError::ActorUnavailable);
        }
        let process_token = OwnedHandle(process_token);
        let mut required = 0u32;
        let first = GetTokenInformation(process_token.0, TokenUser, null_mut(), 0, &mut required);
        if first != 0 || required == 0 || required > 65_536 {
            return Err(ProtectedStorageError::ActorUnavailable);
        }
        let mut buffer = vec![0u64; (required as usize).div_ceil(std::mem::size_of::<u64>())];
        let mut returned = 0u32;
        if GetTokenInformation(
            process_token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            required,
            &mut returned,
        ) == 0
            || returned < std::mem::size_of::<windows_sys::Win32::Security::TOKEN_USER>() as u32
            || returned > required
        {
            return Err(ProtectedStorageError::ActorUnavailable);
        }
        let buffer_start = buffer.as_ptr() as usize;
        let buffer_end = buffer_start
            .checked_add(returned as usize)
            .ok_or(ProtectedStorageError::ActorUnavailable)?;
        let token_user = buffer
            .as_ptr()
            .cast::<windows_sys::Win32::Security::TOKEN_USER>();
        let sid = (*token_user).User.Sid;
        let sid_start = sid as usize;
        if sid.is_null() || sid_start < buffer_start || sid_start >= buffer_end {
            return Err(ProtectedStorageError::ActorUnavailable);
        }
        let sid_header_end = sid_start
            .checked_add(8)
            .ok_or(ProtectedStorageError::ActorUnavailable)?;
        if sid_header_end > buffer_end {
            return Err(ProtectedStorageError::ActorUnavailable);
        }
        let sid_bytes = std::slice::from_raw_parts(sid.cast::<u8>(), 8);
        let sid_length = 8usize
            .checked_add(usize::from(sid_bytes[1]) * 4)
            .ok_or(ProtectedStorageError::ActorUnavailable)?;
        if sid_bytes[0] != 1
            || sid_bytes[1] > 15
            || sid_length > 68
            || sid_start
                .checked_add(sid_length)
                .is_none_or(|end| end > buffer_end)
            || IsValidSid(sid.cast()) == 0
        {
            return Err(ProtectedStorageError::ActorUnavailable);
        }
        if IsWellKnownSid(sid, WinLocalSystemSid) == 0 {
            return Ok(ActorObservation::OtherOrUnknown);
        }
        Ok(ActorObservation::LocalSystemWithoutThreadImpersonation)
    }
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// Consume SHGetKnownFolderPath output using its documented rule that any
/// non-null result is released even when the API reports failure. Failure
/// output is never dereferenced; successful output is copied before release.
fn consume_known_folder_result<T, R>(
    succeeded: bool,
    allocation: *mut T,
    read_owned: impl FnOnce(*mut T) -> Result<R, ProtectedStorageError>,
    release: impl FnOnce(*mut T),
) -> Result<R, ProtectedStorageError> {
    if allocation.is_null() {
        return Err(ProtectedStorageError::UnsupportedAnchor);
    }
    if !succeeded {
        release(allocation);
        return Err(ProtectedStorageError::UnsupportedAnchor);
    }
    let result = read_owned(allocation);
    release(allocation);
    result
}

fn program_data_path(cancellation: &CancellationToken) -> Result<PathBuf, ProtectedStorageError> {
    cancellation.check()?;
    let mut raw = null_mut();
    let status = unsafe {
        SHGetKnownFolderPath(
            &FOLDERID_ProgramData,
            KNOWN_FOLDER_DONT_VERIFY,
            null_mut(),
            &mut raw,
        )
    };
    consume_known_folder_result(
        status >= 0,
        raw,
        |raw| {
            let mut units = Vec::new();
            for index in 0..MAX_KNOWN_FOLDER_UTF16 {
                // SAFETY: only successful API output reaches this closure;
                // the bounded scan copies while the API allocation is alive.
                let unit = unsafe { *raw.add(index) };
                if unit == 0 {
                    break;
                }
                units.push(unit);
            }
            if units.is_empty() || units.len() == MAX_KNOWN_FOLDER_UTF16 {
                return Err(ProtectedStorageError::UnsupportedAnchor);
            }
            validate_program_data_path(&units)?;
            Ok(PathBuf::from(std::ffi::OsString::from_wide(&units)))
        },
        |raw| unsafe { CoTaskMemFree(raw.cast()) },
    )
}

#[cfg(feature = "protected-image-staging")]
fn program_files_path(cancellation: &CancellationToken) -> Result<PathBuf, ProtectedStorageError> {
    cancellation.check()?;
    let mut raw = null_mut();
    let status = unsafe {
        SHGetKnownFolderPath(
            &FOLDERID_ProgramFiles,
            KNOWN_FOLDER_DONT_VERIFY,
            null_mut(),
            &mut raw,
        )
    };
    consume_known_folder_result(
        status >= 0,
        raw,
        |raw| {
            let mut units = Vec::new();
            for index in 0..MAX_KNOWN_FOLDER_UTF16 {
                // SAFETY: only successful API output reaches this closure;
                // the bounded scan copies while the API allocation is alive.
                let unit = unsafe { *raw.add(index) };
                if unit == 0 {
                    break;
                }
                units.push(unit);
            }
            if units.is_empty() || units.len() == MAX_KNOWN_FOLDER_UTF16 {
                return Err(ProtectedStorageError::UnsupportedAnchor);
            }
            validate_program_files_path(&units)?;
            Ok(PathBuf::from(std::ffi::OsString::from_wide(&units)))
        },
        |raw| unsafe { CoTaskMemFree(raw.cast()) },
    )
}

fn validate_program_data_path(units: &[u16]) -> Result<(), ProtectedStorageError> {
    if units.len() != 14
        || units[1] != b':' as u16
        || units[2] != b'\\' as u16
        || !matches!(units[0], 0x0041..=0x005a | 0x0061..=0x007a)
        || !units[3..]
            .iter()
            .zip("ProgramData".encode_utf16())
            .all(|(actual, expected)| ascii_lower(*actual) == ascii_lower(expected))
    {
        return Err(ProtectedStorageError::UnsupportedAnchor);
    }
    Ok(())
}

fn validate_program_files_path(units: &[u16]) -> Result<(), ProtectedStorageError> {
    if units.len() != 16
        || units[1] != b':' as u16
        || units[2] != b'\\' as u16
        || !matches!(units[0], 0x0041..=0x005a | 0x0061..=0x007a)
        || !units[3..]
            .iter()
            .zip("Program Files".encode_utf16())
            .all(|(actual, expected)| ascii_lower(*actual) == ascii_lower(expected))
    {
        return Err(ProtectedStorageError::UnsupportedAnchor);
    }
    Ok(())
}

fn ascii_lower(unit: u16) -> u16 {
    if (b'A' as u16..=b'Z' as u16).contains(&unit) {
        unit + (b'a' - b'A') as u16
    } else {
        unit
    }
}

fn validate_supported_known_folder_path(units: &[u16]) -> Result<(), ProtectedStorageError> {
    validate_program_data_path(units).or_else(|_| validate_program_files_path(units))
}

fn validate_fixed_ntfs_volume(
    path: &Path,
    handle: &File,
    cancellation: &CancellationToken,
) -> Result<(), ProtectedStorageError> {
    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    validate_supported_known_folder_path(&units)?;
    cancellation.check()?;
    let mut fs_name = vec![0u16; MAX_FS_NAME_UTF16];
    let mut flags = 0u32;
    let ok = unsafe {
        GetVolumeInformationByHandleW(
            handle.as_raw_handle() as HANDLE,
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            fs_name.as_mut_ptr(),
            fs_name.len() as u32,
        )
    };
    if ok == 0 || flags & FILE_PERSISTENT_ACLS == 0 {
        return Err(ProtectedStorageError::UnsupportedAnchor);
    }
    let actual = fs_name
        .iter()
        .take_while(|unit| **unit != 0)
        .map(|unit| {
            if (b'A' as u16..=b'Z' as u16).contains(unit) {
                *unit + (b'a' - b'A') as u16
            } else {
                *unit
            }
        })
        .collect::<Vec<_>>();
    if actual != "ntfs".encode_utf16().collect::<Vec<_>>() {
        return Err(ProtectedStorageError::UnsupportedAnchor);
    }
    Ok(())
}

fn open_volume_root(
    path: &Path,
    cancellation: &CancellationToken,
) -> Result<File, ProtectedStorageError> {
    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    validate_supported_known_folder_path(&units)?;
    let mut wide = vec![units[0], b':' as u16, b'\\' as u16, 0];
    cancellation.check()?;
    if !supports_drive_type(unsafe { GetDriveTypeW(wide.as_mut_ptr()) }) {
        return Err(ProtectedStorageError::UnsupportedAnchor);
    }
    cancellation.check()?;
    let raw = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if raw.is_null() || raw == INVALID_HANDLE_VALUE {
        return Err(ProtectedStorageError::UnsupportedAnchor);
    }
    // SAFETY: successful CreateFileW returned one uniquely owned handle.
    let file = unsafe { File::from_raw_handle(raw as RawHandle) };
    let _admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
    let facts = observe_handle(&file).map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    if facts.is_reparse_point() || !facts.is_directory() {
        return Err(ProtectedStorageError::UnsupportedAnchor);
    }
    validate_fixed_ntfs_volume(path, &file, cancellation)?;
    let security = observe_handle_security(&file)
        .map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    validate_namespace_security(&security, NamespaceRole::VolumeRoot)?;
    Ok(file)
}

fn open_program_data_relative(
    volume_root: &File,
    path: &Path,
    cancellation: &CancellationToken,
) -> Result<File, ProtectedStorageError> {
    validate_fixed_ntfs_volume(path, volume_root, cancellation)?;
    cancellation.check()?;
    let file = open_existing_file_with_access(
        volume_root,
        std::ffi::OsStr::new("ProgramData"),
        ExpectedChildKind::Directory,
        FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        &[],
    )
    .map_err(map_open_child)?;
    cancellation.check()?;
    let _admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
    let facts = observe_handle(&file).map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    validate_handle_facts(&facts, volume_root, true, None)?;
    let security = observe_handle_security(&file)
        .map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    validate_namespace_security(&security, NamespaceRole::ProgramData)?;
    Ok(file)
}

#[cfg(feature = "protected-image-staging")]
fn open_program_files_relative(
    volume_root: &File,
    path: &Path,
    retained_ancestry: &[File],
    cancellation: &CancellationToken,
) -> Result<File, ProtectedStorageError> {
    validate_fixed_ntfs_volume(path, volume_root, cancellation)?;
    cancellation.check()?;
    let file = pin_program_files_component(volume_root, retained_ancestry)?;
    cancellation.check()?;
    let _admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
    let facts = observe_handle(&file).map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    validate_handle_facts(&facts, volume_root, true, None)?;
    let security = observe_handle_security(&file)
        .map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    validate_namespace_security(&security, NamespaceRole::ProgramFiles)?;
    Ok(file)
}

#[cfg(feature = "protected-image-staging")]
fn pin_program_files_component(
    volume_root: &File,
    retained: &[File],
) -> Result<File, ProtectedStorageError> {
    open_existing_file_with_access(
        volume_root,
        std::ffi::OsStr::new("Program Files"),
        ExpectedChildKind::Directory,
        FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        retained,
    )
    .map_err(map_open_child)
}

#[cfg(feature = "protected-image-staging")]
fn open_checked_image_directory(
    parent: &File,
    component: &str,
    volume_reference: &File,
    retained_ancestry: &[File],
    share_access: u32,
) -> Result<File, ProtectedStorageError> {
    let file = open_existing_file_with_access(
        parent,
        std::ffi::OsStr::new(component),
        ExpectedChildKind::Directory,
        FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
        share_access,
        retained_ancestry,
    )
    .map_err(map_open_child)?;
    let _admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
    let facts = observe_handle(&file).map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    validate_handle_facts(&facts, volume_reference, true, None)?;
    let security = observe_handle_security(&file)
        .map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    validate_namespace_security(&security, NamespaceRole::ApplicationDirectory)?;
    Ok(file)
}

fn open_or_create_app_directory(
    parent: &File,
    name: &str,
    ancestors: &[File],
    volume_reference: &File,
    parent_descriptor: &[u8],
    cancellation: &CancellationToken,
) -> Result<(File, bool), ProtectedStorageError> {
    open_or_create_directory(
        parent,
        name,
        ancestors,
        volume_reference,
        parent_descriptor,
        NamespaceRole::ApplicationDirectory,
        cancellation,
    )
}

struct ProtectedContext {
    _volume_root: File,
    _program_data: File,
    _nextfo: File,
    _installer: File,
    _transactions: File,
    _fresh_leaf: FreshTransactionsLeaf,
    _lease: File,
}

/// Write-side operation order for the protected journal writer (I-12).
/// Mirrors the canonical recovery prefix: optional stage, barrier, stop,
/// switch, restore start mode, optional start request, health, commit.
/// An out-of-order intent is refused before any byte is written instead of
/// bricking the transaction leaf with an unrecoverable history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProtectedWritePhase {
    Empty,
    Pending(Operation),
    StageConfirmed,
    BarrierConfirmed,
    StopConfirmed,
    SwitchConfirmed,
    StartModeRestored,
    StartRequestConfirmed,
    HealthConfirmed,
    Committed,
    Held,
}

fn protected_write_permitted(phase: ProtectedWritePhase, operation: Operation) -> bool {
    use Operation as Op;
    use ProtectedWritePhase as Phase;
    matches!(
        (phase, operation),
        (Phase::Empty, Op::StageImage | Op::AcquireStartBarrier)
            | (Phase::StageConfirmed, Op::AcquireStartBarrier)
            | (Phase::BarrierConfirmed, Op::StopOldOwner)
            | (Phase::StopConfirmed, Op::SwitchImage)
            | (Phase::SwitchConfirmed, Op::RestoreStartMode)
            | (
                Phase::StartModeRestored,
                Op::RequestServiceStart | Op::CheckServiceHealth
            )
            | (Phase::StartRequestConfirmed, Op::CheckServiceHealth)
            | (Phase::HealthConfirmed, Op::CommitImage)
    )
}

fn protected_write_phase_after_confirmed(operation: Operation) -> ProtectedWritePhase {
    use Operation as Op;
    use ProtectedWritePhase as Phase;
    match operation {
        Op::StageImage => Phase::StageConfirmed,
        Op::AcquireStartBarrier => Phase::BarrierConfirmed,
        Op::StopOldOwner => Phase::StopConfirmed,
        Op::SwitchImage => Phase::SwitchConfirmed,
        Op::RestoreStartMode => Phase::StartModeRestored,
        Op::RequestServiceStart => Phase::StartRequestConfirmed,
        Op::CheckServiceHealth => Phase::HealthConfirmed,
        Op::CommitImage => Phase::Committed,
        Op::RestoreOldImagePreservingData => Phase::Held,
    }
}

struct ProtectedState {
    journal: Journal,
    phase: ProtectedWritePhase,
    _context: ProtectedContext,
}

#[cfg(feature = "protected-transaction-storage")]
struct ProtectedRecoveryState {
    journal: RecoveryJournal,
    _context: ExistingSystemJournalContext,
}

/// Live recovery-only writer opened from the existing fixed journal under an
/// exclusive protected namespace lease. It cannot create a new transaction
/// or produce ordinary operation receipts.
#[cfg(feature = "protected-transaction-storage")]
pub struct ProtectedRecoveryJournal {
    state: Rc<Mutex<ProtectedRecoveryState>>,
    cancellation: CancellationToken,
}

/// A live writer created only from a fresh transactions leaf and an exclusive
/// lease. It does not issue installer/service operations and has no raw-file
/// accessor. Dropping it releases this process's handles without claiming a
/// durable cleanup or external reconciliation result.
pub struct ProtectedJournal {
    state: Rc<Mutex<ProtectedState>>,
    cancellation: CancellationToken,
    #[cfg(feature = "protected-image-staging")]
    image_transition_claimed: Cell<bool>,
}

/// Fixed result for one copy-as-is service-image staging operation. The
/// generation is an opaque digest-derived component, not a signer or release
/// authorization.
#[cfg(feature = "protected-image-staging")]
pub struct StagedServiceImage<'journal> {
    files: StagedImageFiles,
    journal: &'journal ProtectedJournal,
}

/// Journal capability for one staged-image disable/stop transaction. It is
/// minted once per live writer and allows only the barrier and owner-stop
/// operations in that order. Dropping it never releases the writer's claim.
#[cfg(feature = "protected-image-staging")]
pub struct StagedImageTransitionJournal<'journal> {
    journal: &'journal ProtectedJournal,
    phase: StagedImageTransitionPhase,
}

#[cfg(feature = "protected-image-staging")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StagedImageTransitionPhase {
    Ready,
    Pending(Operation),
    BarrierConfirmed,
    StopConfirmed,
    SwitchConfirmed,
    StartModeRestored,
    StartRequestConfirmed,
    HealthConfirmed,
    Committed,
    Held,
}

/// Retained observation of the manifest-bound previously installed service
/// executable. The same live journal writer is held through the candidate
/// image and this old-image observation.
#[cfg(feature = "protected-image-staging")]
pub struct BoundOldServiceImage<'journal> {
    sha256: [u8; 32],
    length: u64,
    destination_path: String,
    _file: File,
    _generation: Option<File>,
    _images: Option<File>,
    _nextfo: File,
    _program_files: File,
    _volume_root: File,
    _lease: File,
    _program_files_path: PathBuf,
    _journal: &'journal ProtectedJournal,
}

/// Existing, manifest-bound old and candidate service images held beneath the
/// retained Program Files namespace during recovery. This does not prove any
/// process mapping or signing property.
#[cfg(feature = "protected-image-staging")]
pub struct RecoveryServiceImages {
    old: RecoveryImageFile,
    /// Absent only for a pre-switch history that never confirmed staging
    /// (legacy barrier-only journals, I-2): there is no candidate file to
    /// bind, and no recovery plan may select the new image from it.
    new: Option<RecoveryImageFile>,
    new_sha256: [u8; 32],
    new_length: u64,
    _volume_root: File,
    _program_files: File,
    _nextfo: File,
    _images: Option<File>,
    _lease: File,
    _program_files_path: PathBuf,
    cancellation: CancellationToken,
}

/// An owned existing recovery journal and its manifest-bound old/new image
/// observations. Keeping this value alive retains both the journal lease and
/// the file/namespace handles needed for reconciliation.
#[cfg(feature = "protected-image-staging")]
pub struct ProtectedRecoverySession {
    journal: ProtectedRecoveryJournal,
    images: RecoveryServiceImages,
}

#[cfg(feature = "protected-image-staging")]
impl ProtectedRecoverySession {
    pub fn history(&self) -> Result<JournalHistory, ProtectedStorageError> {
        self.journal.history()
    }

    pub fn images(&self) -> &RecoveryServiceImages {
        &self.images
    }

    pub fn begin(&self, action: RecoveryAction) -> Result<(), ProtectedStorageError> {
        self.journal.begin_recovery(action)
    }

    pub fn finish(
        &self,
        action: RecoveryAction,
        result: OperationResult,
    ) -> Result<(), ProtectedStorageError> {
        self.journal.finish_recovery(action, result)
    }

    pub fn cancellation_requested(&self) -> bool {
        self.journal.cancellation.is_cancelled()
    }
}

#[cfg(feature = "protected-image-staging")]
struct RecoveryImageFile {
    sha256: [u8; 32],
    length: u64,
    destination_path: String,
    file: File,
    _generation: Option<File>,
}

#[cfg(feature = "protected-image-staging")]
struct StagedImageFiles {
    generation: String,
    sha256: [u8; 32],
    length: u64,
    file_state: StagedImageFileState,
    _generation: File,
    _images: File,
    _nextfo: File,
    _program_files: File,
    _volume_root: File,
    _lease: File,
    _security: ImageStageSecurity,
    _program_files_path: PathBuf,
}

#[cfg(feature = "protected-image-staging")]
enum StagedImageFileState {
    Writer(File),
    Bridge(File),
    Strict(File),
}

#[cfg(feature = "protected-image-staging")]
impl StagedImageFileState {
    fn file(&self) -> &File {
        match self {
            Self::Writer(file) | Self::Bridge(file) | Self::Strict(file) => file,
        }
    }
}

#[cfg(feature = "protected-image-staging")]
impl<'journal> StagedServiceImage<'journal> {
    pub fn generation(&self) -> &str {
        &self.files.generation
    }

    pub fn sha256(&self) -> &[u8; 32] {
        &self.files.sha256
    }

    pub fn length(&self) -> u64 {
        self.files.length
    }

    pub fn cancellation_requested(&self) -> bool {
        self.journal.cancellation.is_cancelled()
    }

    /// Compare a native process-image name with the retained strict file's
    /// normalized NT name. The caller separately verifies the live peer,
    /// service instance, protected ancestry and candidate bytes.
    pub fn matches_process_native_image_name(&self, observed: &[u16]) -> bool {
        match &self.files.file_state {
            StagedImageFileState::Strict(file) => matches_file_native_name(file, observed),
            _ => false,
        }
    }

    /// Compare an SCM command snapshot to this manifest-derived candidate
    /// path. This only compares stored command text; it does not prove the
    /// bytes mapped by a future process.
    pub fn matches_registered_service_command(&self, observed: &[u16]) -> bool {
        let executable = self
            .files
            ._program_files_path
            .join("images")
            .join(&self.files.generation)
            .join("nextfo-cli.exe");
        let Some(expected) = serialize_service_command(executable.as_os_str()) else {
            return false;
        };
        expected == observed
    }

    /// Manifest-derived UTF-16 command for the fixed registered service.
    /// Callers must keep it private and use it only for same-handle SCM
    /// mutation/readback; it is not release or process-image evidence.
    pub fn registered_service_command(&self) -> Option<Vec<u16>> {
        let executable = self
            .files
            ._program_files_path
            .join("images")
            .join(&self.files.generation)
            .join("nextfo-cli.exe");
        serialize_service_command(executable.as_os_str())
    }

    /// Claims the writer's one-shot disable/stop phase. Repeated or competing
    /// staged candidates on this writer cannot mint another transaction. The
    /// claim remains consumed on every outcome, including refusal and unknown.
    pub fn claim_transition_journal(
        &self,
    ) -> Result<StagedImageTransitionJournal<'journal>, ProtectedStorageError> {
        self.journal.claim_image_transition_journal()
    }
}

#[cfg(feature = "protected-image-staging")]
impl StagedImageTransitionJournal<'_> {
    /// Orders the steps from disabling the old service through committing a
    /// healthy image. A service that starts automatically can be checked
    /// without recording a startup request.
    pub fn record_intent(
        &mut self,
        operation: Operation,
    ) -> Result<IntentReceipt, ProtectedStorageError> {
        let permitted = matches!(
            (self.phase, operation),
            (
                StagedImageTransitionPhase::Ready,
                Operation::AcquireStartBarrier
            ) | (
                StagedImageTransitionPhase::BarrierConfirmed,
                Operation::StopOldOwner
            ) | (
                StagedImageTransitionPhase::StopConfirmed,
                Operation::SwitchImage
            ) | (
                StagedImageTransitionPhase::SwitchConfirmed,
                Operation::RestoreStartMode
            ) | (
                StagedImageTransitionPhase::StartModeRestored,
                Operation::RequestServiceStart
            ) | (
                StagedImageTransitionPhase::StartModeRestored
                    | StagedImageTransitionPhase::StartRequestConfirmed,
                Operation::CheckServiceHealth
            ) | (
                StagedImageTransitionPhase::HealthConfirmed,
                Operation::CommitImage
            )
        );
        if !permitted {
            self.phase = StagedImageTransitionPhase::Held;
            return Err(ProtectedStorageError::Journal(
                JournalError::InvalidTransition,
            ));
        }
        match self.journal.record_intent_inner(operation, true) {
            Ok(receipt) => {
                self.phase = StagedImageTransitionPhase::Pending(operation);
                Ok(receipt)
            }
            Err(error) => {
                self.phase = StagedImageTransitionPhase::Held;
                Err(error)
            }
        }
    }

    pub fn record_result(
        &mut self,
        receipt: IntentReceipt,
        result: OperationResult,
    ) -> Result<(), ProtectedStorageError> {
        self.record_result_with_check(receipt, result, || false)
    }

    pub fn record_result_with_check(
        &mut self,
        receipt: IntentReceipt,
        result: OperationResult,
        should_abort: impl FnMut() -> bool,
    ) -> Result<(), ProtectedStorageError> {
        let StagedImageTransitionPhase::Pending(operation) = self.phase else {
            self.phase = StagedImageTransitionPhase::Held;
            return Err(ProtectedStorageError::Journal(
                JournalError::InvalidTransition,
            ));
        };
        match self
            .journal
            .record_result_inner(receipt, result, should_abort, true)
        {
            Ok(()) if result == OperationResult::Confirmed => {
                self.phase = match operation {
                    Operation::AcquireStartBarrier => StagedImageTransitionPhase::BarrierConfirmed,
                    Operation::StopOldOwner => StagedImageTransitionPhase::StopConfirmed,
                    Operation::SwitchImage => StagedImageTransitionPhase::SwitchConfirmed,
                    Operation::RestoreStartMode => StagedImageTransitionPhase::StartModeRestored,
                    Operation::RequestServiceStart => {
                        StagedImageTransitionPhase::StartRequestConfirmed
                    }
                    Operation::CheckServiceHealth => StagedImageTransitionPhase::HealthConfirmed,
                    Operation::CommitImage => StagedImageTransitionPhase::Committed,
                    _ => StagedImageTransitionPhase::Held,
                };
                if self.phase == StagedImageTransitionPhase::Held {
                    Err(ProtectedStorageError::Journal(
                        JournalError::InvalidTransition,
                    ))
                } else {
                    Ok(())
                }
            }
            Ok(()) => {
                self.phase = StagedImageTransitionPhase::Held;
                Err(ProtectedStorageError::PendingUnknown)
            }
            Err(error) => {
                self.phase = StagedImageTransitionPhase::Held;
                Err(error)
            }
        }
    }
}

#[cfg(feature = "protected-image-staging")]
impl BoundOldServiceImage<'_> {
    /// Observed old installed-file identity, derived from the same journal
    /// writer as the candidate image. This is not a process-mapped-image or
    /// signer observation.
    pub fn sha256(&self) -> &[u8; 32] {
        &self.sha256
    }

    pub fn length(&self) -> u64 {
        self.length
    }

    pub fn destination_path(&self) -> &str {
        &self.destination_path
    }

    /// Pure byte comparison against the pinned `windows-service` producer
    /// form. The input is not SCM evidence by itself; the installer-support
    /// adapter only calls this with a private snapshot from its retained
    /// service handle.
    pub fn matches_registered_service_command(&self, observed: &[u16]) -> bool {
        let relative = self.destination_path.replace('/', "\\");
        let executable = self._program_files_path.join("Nextfo").join(relative);
        let Some(expected) = serialize_service_command(executable.as_os_str()) else {
            return false;
        };
        observed == expected
    }
}

#[cfg(feature = "protected-image-staging")]
fn serialize_service_command(executable: &std::ffi::OsStr) -> Option<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;

    let path: Vec<u16> = executable.encode_wide().collect();
    if path.is_empty() || path.iter().any(|unit| *unit == 0 || *unit == b'"' as u16) {
        return None;
    }
    let quoted = path
        .iter()
        .any(|unit| matches!(*unit, 0x20 | 0x09 | 0x0a | 0x0b));
    let mut command = Vec::with_capacity(path.len() + 20);
    if quoted {
        command.push(b'"' as u16);
    }
    command.extend(path);
    if quoted {
        command.push(b'"' as u16);
    }
    command.extend(" service run".encode_utf16());
    command.push(0);
    Some(command)
}

/// Redacted stage failure. `MayRemain` means an image namespace/file may have
/// been created and is intentionally not cleaned up or treated as retryable.
#[cfg(feature = "protected-image-staging")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageImageFailure {
    pub kind: StageImageFailureKind,
    pub effect: StageImageEffect,
    pub journal: StageImageJournalStatus,
}

#[cfg(feature = "protected-image-staging")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageImageFailureKind {
    ActorUnavailable,
    ActorRejected,
    Cancelled,
    Busy,
    PendingUnknown,
    InvalidBinding,
    SourceMismatch,
    UnsupportedAnchor,
    UnsupportedObservation,
    UnsafeNamespace,
    AlreadyExists,
    IoFailure,
    Journal,
    ManifestUnauthenticated,
}

#[cfg(feature = "protected-image-staging")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageImageEffect {
    NoImageMutation,
    MayRemain,
}

#[cfg(feature = "protected-image-staging")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageImageJournalStatus {
    NotStarted,
    IntentRecorded,
    ResultRecorded,
    ResultUnknown,
}

/// Cancellation may be requested before or during bootstrap and journal
/// writes. It does not interrupt a synchronous native call already in flight.
#[derive(Clone, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExistingStateDisposition {
    ReconciliationRequired,
}

/// Read-only summary of existing bytes. Its disposition is always HOLD; it
/// cannot be converted into a fresh writer or restored receipt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExistingJournalInspection {
    pub snapshot: JournalSnapshot,
    pub disposition: ExistingStateDisposition,
}

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Observe cancellation for the same token used to create a protected
    /// writer. This does not interrupt an already-entered synchronous call.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    fn check(&self) -> Result<(), ProtectedStorageError> {
        if self.cancelled.load(Ordering::SeqCst) {
            Err(ProtectedStorageError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Create the fixed current-machine journal only when this process is running
/// as LocalSystem without a thread impersonation token. Existing namespace or
/// transaction state is never repaired, truncated, or adopted as a writer.
pub fn create_fresh_system_journal(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    cancellation: CancellationToken,
    authentication: ManifestAuthentication,
) -> Result<ProtectedJournal, ProtectedStorageError> {
    // I-6 fail-closed gate: no transaction namespace is created for an
    // unauthenticated manifest.
    authentication
        .require()
        .map_err(|_| ProtectedStorageError::ManifestUnauthenticated)?;
    Journal::validate_protected_scope(manifest, &scope).map_err(ProtectedStorageError::Journal)?;
    cancellation.check()?;
    let actor = require_current_system_actor()?;
    with_system_actor(actor, || {
        create_fresh_after_actor(manifest, scope, cancellation)
    })
}

fn create_fresh_after_actor(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    cancellation: CancellationToken,
) -> Result<ProtectedJournal, ProtectedStorageError> {
    let mut namespace_created = false;
    apply_namespace_residual(
        create_fresh_after_actor_inner(manifest, scope, cancellation, &mut namespace_created),
        namespace_created,
    )
}

fn apply_namespace_residual<T>(
    result: Result<T, ProtectedStorageError>,
    namespace_created: bool,
) -> Result<T, ProtectedStorageError> {
    match result {
        Err(error) if namespace_created => Err(ProtectedStorageError::CreationMayRemain(
            bootstrap_failure(error),
        )),
        result => result,
    }
}

fn create_fresh_after_actor_inner(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    cancellation: CancellationToken,
    namespace_created: &mut bool,
) -> Result<ProtectedJournal, ProtectedStorageError> {
    cancellation.check()?;
    let anchor_path = program_data_path(&cancellation)?;
    cancellation.check()?;
    let volume_root = open_volume_root(&anchor_path, &cancellation)?;
    cancellation.check()?;
    let program_data = open_program_data_relative(&volume_root, &anchor_path, &cancellation)?;
    cancellation.check()?;
    // Dedicated application directories do not inherit broad ProgramData
    // ACEs; only the shared volume and ProgramData ancestors remain unprotected.
    let protected_descriptor = create_security_descriptor(true, &cancellation)?;

    let nextfo_ancestors = [volume_root.try_clone().map_err(map_io)?];
    let (nextfo, nextfo_created) = open_or_create_app_directory(
        &program_data,
        "Nextfo",
        &nextfo_ancestors,
        &program_data,
        &protected_descriptor,
        &cancellation,
    )?;
    *namespace_created |= nextfo_created;
    let installer_ancestors = [
        volume_root.try_clone().map_err(map_io)?,
        program_data.try_clone().map_err(map_io)?,
    ];
    let (installer, installer_created) = open_or_create_app_directory(
        &nextfo,
        "installer",
        &installer_ancestors,
        &program_data,
        &protected_descriptor,
        &cancellation,
    )?;
    *namespace_created |= installer_created;

    let leaf_ancestors = [
        volume_root.try_clone().map_err(map_io)?,
        program_data.try_clone().map_err(map_io)?,
        nextfo.try_clone().map_err(map_io)?,
    ];
    let leaf_create = create_relative(
        &installer,
        &leaf_ancestors,
        CreateSpec {
            component: "transactions",
            directory: true,
            desired_access: FILE_LIST_DIRECTORY
                | FILE_TRAVERSE
                | FILE_READ_ATTRIBUTES
                | READ_CONTROL
                | SYNCHRONIZE,
            share_access: FILE_SHARE_READ | FILE_SHARE_WRITE,
            security_descriptor: Some(&protected_descriptor),
            cancellation: &cancellation,
        },
    )?;
    let transactions = match leaf_create {
        CreateOutcome::Created(file) => {
            *namespace_created = true;
            file
        }
        CreateOutcome::AlreadyExists => {
            return match fresh_transactions_leaf(LeafDisposition::AlreadyExists) {
                Err(error) => Err(error),
                Ok(_) => unreachable!("existing leaf cannot produce a fresh receipt"),
            };
        }
        CreateOutcome::ReparseRefused => return Err(ProtectedStorageError::UnsafeNamespace),
    };
    {
        cancellation
            .check()
            .map_err(|error| ProtectedStorageError::CreationMayRemain(bootstrap_failure(error)))?;
        let _admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
        let facts = observe_handle(&transactions)
            .map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
        validate_handle_facts(&facts, &program_data, true, None)?;
        let security = observe_handle_security(&transactions)
            .map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
        validate_namespace_security(&security, NamespaceRole::TransactionsLeaf)?;
    }
    // Directory-entry durability (I-5): Windows offers no portable
    // fsync-directory contract for these read/traverse ancestor handles, so
    // entry durability rests on NTFS metadata journaling. The journal file
    // itself is append+sync+readback per frame and a torn partial tail is
    // truncated by the recovery writer; if a directory entry were lost
    // entirely, the leaf would be absent and any later fresh creation must
    // still be gated by live service/image verification by the host.
    let fresh_leaf = fresh_transactions_leaf(LeafDisposition::CreatedByThisCall)?;

    let file_ancestors = [
        volume_root.try_clone().map_err(map_io)?,
        program_data.try_clone().map_err(map_io)?,
        nextfo.try_clone().map_err(map_io)?,
        installer.try_clone().map_err(map_io)?,
    ];
    let lease = match create_relative(
        &transactions,
        &file_ancestors,
        CreateSpec {
            component: "transaction.lock",
            directory: false,
            desired_access: FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
            share_access: 0,
            security_descriptor: Some(&protected_descriptor),
            cancellation: &cancellation,
        },
    )? {
        CreateOutcome::Created(file) => {
            *namespace_created = true;
            file
        }
        CreateOutcome::AlreadyExists => {
            return Err(ProtectedStorageError::ExistingStateRequiresReview)
        }
        CreateOutcome::ReparseRefused => return Err(ProtectedStorageError::UnsafeNamespace),
    };
    cancellation
        .check()
        .map_err(|error| ProtectedStorageError::CreationMayRemain(bootstrap_failure(error)))?;
    validate_new_regular_file(&lease, &program_data, NamespaceRole::RegularFile)?;
    cancellation
        .check()
        .map_err(|error| ProtectedStorageError::CreationMayRemain(bootstrap_failure(error)))?;
    if lease.metadata().map_err(map_io)?.len() != 0 {
        return Err(ProtectedStorageError::ExistingStateRequiresReview);
    }

    let journal_file = match create_relative(
        &transactions,
        &[
            file_ancestors[0].try_clone().map_err(map_io)?,
            file_ancestors[1].try_clone().map_err(map_io)?,
            file_ancestors[2].try_clone().map_err(map_io)?,
            file_ancestors[3].try_clone().map_err(map_io)?,
            lease.try_clone().map_err(map_io)?,
        ],
        CreateSpec {
            component: "transaction.journal",
            directory: false,
            desired_access: FILE_READ_DATA
                | FILE_WRITE_DATA
                | FILE_APPEND_DATA
                | FILE_READ_ATTRIBUTES
                | READ_CONTROL
                | SYNCHRONIZE,
            share_access: FILE_SHARE_READ | FILE_SHARE_WRITE,
            security_descriptor: Some(&protected_descriptor),
            cancellation: &cancellation,
        },
    )? {
        CreateOutcome::Created(file) => {
            *namespace_created = true;
            file
        }
        CreateOutcome::AlreadyExists => {
            return Err(ProtectedStorageError::ExistingStateRequiresReview)
        }
        CreateOutcome::ReparseRefused => return Err(ProtectedStorageError::UnsafeNamespace),
    };
    cancellation
        .check()
        .map_err(|error| ProtectedStorageError::CreationMayRemain(bootstrap_failure(error)))?;
    validate_new_regular_file(&journal_file, &program_data, NamespaceRole::RegularFile)?;
    cancellation
        .check()
        .map_err(|error| ProtectedStorageError::CreationMayRemain(bootstrap_failure(error)))?;
    let journal = Journal::from_created_file(journal_file, manifest, scope)
        .map_err(ProtectedStorageError::Journal)?;
    cancellation
        .check()
        .map_err(|error| ProtectedStorageError::CreationMayRemain(bootstrap_failure(error)))?;

    Ok(ProtectedJournal {
        state: Rc::new(Mutex::new(ProtectedState {
            journal,
            phase: ProtectedWritePhase::Empty,
            _context: ProtectedContext {
                _volume_root: volume_root,
                _program_data: program_data,
                _nextfo: nextfo,
                _installer: installer,
                _transactions: transactions,
                _fresh_leaf: fresh_leaf,
                _lease: lease,
            },
        })),
        cancellation,
        #[cfg(feature = "protected-image-staging")]
        image_transition_claimed: Cell::new(false),
    })
}

/// Inspect existing state without creating or repairing anything. Even a
/// clean RecordedConfirmations snapshot never produces a writer or receipt.
pub fn inspect_existing_system_journal() -> Result<ExistingJournalInspection, ProtectedStorageError>
{
    let actor = require_current_system_actor()?;
    with_system_actor(actor, inspect_existing_after_actor)
}

fn inspect_existing_after_actor() -> Result<ExistingJournalInspection, ProtectedStorageError> {
    let cancellation = CancellationToken::new();
    let (journal_file, context) = open_existing_system_journal_files(
        &cancellation,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
    )?;
    let snapshot =
        Journal::inspect_readonly_file(journal_file).map_err(ProtectedStorageError::Journal)?;
    drop(context);
    Ok(ExistingJournalInspection {
        snapshot,
        disposition: ExistingStateDisposition::ReconciliationRequired,
    })
}

/// Close out a terminal transaction (I-1): delete the lease, journal, and
/// transactions leaf so a later upgrade can create a fresh transaction.
/// Deletion is refused unless the journal history is terminal
/// (`JournalHistory::close_out`); pending, failed, unknown, or
/// barrier-taken-but-unrecovered histories keep their recovery evidence.
/// The host must serialize installer actions and must already have verified
/// the terminal service state the journal records. Re-entrant after a
/// partial deletion: lease first, then journal, then the empty leaf; a
/// missing journal with a lease still present is refused for review, while
/// an empty leaf with neither file is cleaned up. Generation image
/// directories are not touched here.
pub fn close_out_system_transaction(
    cancellation: CancellationToken,
) -> Result<TransactionCloseOut, ProtectedStorageError> {
    let actor = require_current_system_actor()?;
    with_system_actor(actor, || close_out_after_actor(&cancellation))
}

fn delete_open_handle(file: &File) -> Result<(), ProtectedStorageError> {
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: `file` is a retained handle opened with DELETE access; the
    // disposition structure is valid for the synchronous call.
    let ok = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(ProtectedStorageError::UnsupportedObservation);
    }
    Ok(())
}

fn close_out_after_actor(
    cancellation: &CancellationToken,
) -> Result<TransactionCloseOut, ProtectedStorageError> {
    cancellation.check()?;
    let anchor_path = program_data_path(cancellation)?;
    let volume_root = open_volume_root(&anchor_path, cancellation)?;
    let program_data = open_program_data_relative(&volume_root, &anchor_path, cancellation)?;
    let nextfo = open_existing_directory(
        &program_data,
        std::ffi::OsStr::new("Nextfo"),
        std::slice::from_ref(&volume_root),
        &program_data,
        NamespaceRole::ApplicationDirectory,
        cancellation,
    )?;
    let installer = open_existing_directory(
        &nextfo,
        std::ffi::OsStr::new("installer"),
        &[
            volume_root.try_clone().map_err(map_io)?,
            program_data.try_clone().map_err(map_io)?,
        ],
        &program_data,
        NamespaceRole::ApplicationDirectory,
        cancellation,
    )?;
    let transactions = open_existing_directory_with_access(
        &installer,
        std::ffi::OsStr::new("transactions"),
        &[
            volume_root.try_clone().map_err(map_io)?,
            program_data.try_clone().map_err(map_io)?,
            nextfo.try_clone().map_err(map_io)?,
        ],
        &program_data,
        NamespaceRole::TransactionsLeaf,
        cancellation,
        FILE_DELETE,
    )?;
    let ancestry = [
        volume_root.try_clone().map_err(map_io)?,
        program_data.try_clone().map_err(map_io)?,
        nextfo.try_clone().map_err(map_io)?,
        installer.try_clone().map_err(map_io)?,
    ];
    let lease = open_optional_existing_file_with_access(
        &transactions,
        std::ffi::OsStr::new("transaction.lock"),
        ExpectedChildKind::File,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE | FILE_DELETE,
        0,
        &ancestry,
    )
    .map_err(map_open_child)?;
    if let Some(lease) = &lease {
        validate_existing_regular_file(lease, &program_data, NamespaceRole::RegularFile)?;
        if lease.metadata().map_err(map_io)?.len() != 0 {
            return Err(ProtectedStorageError::ExistingStateRequiresReview);
        }
    }
    let mut journal_ancestry = ancestry
        .iter()
        .map(|file| file.try_clone().map_err(map_io))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(lease) = &lease {
        journal_ancestry.push(lease.try_clone().map_err(map_io)?);
    }
    let journal_file = open_optional_existing_file_with_access(
        &transactions,
        std::ffi::OsStr::new("transaction.journal"),
        ExpectedChildKind::File,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE | FILE_DELETE,
        FILE_SHARE_READ,
        &journal_ancestry,
    )
    .map_err(map_open_child)?;

    let disposition = match journal_file {
        Some(journal_file) => {
            validate_existing_regular_file(
                &journal_file,
                &program_data,
                NamespaceRole::RegularFile,
            )?;
            let history =
                match Journal::history_readonly_file(journal_file.try_clone().map_err(map_io)?) {
                    Ok(history) => history,
                    Err(JournalError::EmptyJournal) => {
                        // No complete frame: no intent was ever durable.
                        return finish_close_out(
                            cancellation,
                            lease,
                            Some(journal_file),
                            transactions,
                            TransactionCloseOut::NoDurableIntent,
                        );
                    }
                    Err(error) => return Err(ProtectedStorageError::Journal(error)),
                };
            let Some(disposition) = history.close_out() else {
                return Err(ProtectedStorageError::ExistingStateRequiresReview);
            };
            return finish_close_out(
                cancellation,
                lease,
                Some(journal_file),
                transactions,
                disposition,
            );
        }
        None if lease.is_some() => {
            // Journal evidence is missing while the lease remains: review,
            // never guess that the transaction was terminal.
            return Err(ProtectedStorageError::ExistingStateRequiresReview);
        }
        None => TransactionCloseOut::NoDurableIntent,
    };
    finish_close_out(cancellation, lease, None, transactions, disposition)
}

fn finish_close_out(
    cancellation: &CancellationToken,
    lease: Option<File>,
    journal_file: Option<File>,
    transactions: File,
    disposition: TransactionCloseOut,
) -> Result<TransactionCloseOut, ProtectedStorageError> {
    cancellation.check()?;
    let _admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
    if PROTECTED_MUTATION_UNKNOWN.load(Ordering::SeqCst) {
        return Err(ProtectedStorageError::PendingUnknown);
    }
    // Lease first, then journal, then the empty leaf: every prefix of this
    // sequence is re-entrant through `close_out_system_transaction`.
    if let Some(lease) = lease {
        delete_open_handle(&lease)?;
        drop(lease);
    }
    if let Some(journal_file) = journal_file {
        delete_open_handle(&journal_file)?;
        drop(journal_file);
    }
    delete_open_handle(&transactions)?;
    drop(transactions);
    Ok(disposition)
}

/// Open the fixed existing journal for an authenticated LocalSystem recovery
/// session. This does not create or repair any object. The manifest binding,
/// caller scope, and full event stream are validated before a writable
/// recovery handle is returned. The caller must still verify actual service
/// and image state before choosing a recovery action.
#[cfg(feature = "protected-transaction-storage")]
pub fn open_existing_system_recovery(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    cancellation: CancellationToken,
) -> Result<ProtectedRecoveryJournal, ProtectedStorageError> {
    let actor = require_current_system_actor()?;
    with_system_actor(actor, || {
        cancellation.check()?;
        let (journal_file, context) = open_existing_system_journal_files(
            &cancellation,
            FILE_READ_DATA
                | FILE_WRITE_DATA
                | FILE_APPEND_DATA
                | FILE_READ_ATTRIBUTES
                | READ_CONTROL
                | SYNCHRONIZE,
        )?;
        cancellation.check()?;
        let journal = RecoveryJournal::from_existing_file(journal_file, manifest, scope)
            .map_err(ProtectedStorageError::Journal)?;
        cancellation.check()?;
        Ok(ProtectedRecoveryJournal {
            state: Rc::new(Mutex::new(ProtectedRecoveryState {
                journal,
                _context: context,
            })),
            cancellation,
        })
    })
}

#[cfg(feature = "protected-transaction-storage")]
impl ProtectedRecoveryJournal {
    pub fn history(&self) -> Result<JournalHistory, ProtectedStorageError> {
        self.cancellation.check()?;
        let state = self.state.try_lock().map_err(map_state_lock)?;
        Ok(state.journal.history())
    }

    pub fn begin_recovery(&self, action: RecoveryAction) -> Result<(), ProtectedStorageError> {
        self.recovery_write(|journal, should_abort| {
            journal.begin_recovery_with_check(action, should_abort)
        })
    }

    pub fn finish_recovery(
        &self,
        action: RecoveryAction,
        result: OperationResult,
    ) -> Result<(), ProtectedStorageError> {
        self.recovery_write(|journal, should_abort| {
            journal.finish_recovery_with_check(action, result, should_abort)
        })
    }

    pub fn cancel(&self) {
        self.cancellation.cancel();
    }

    fn recovery_write(
        &self,
        operation: impl FnOnce(
            &mut RecoveryJournal,
            &mut dyn FnMut() -> bool,
        ) -> Result<(), JournalError>,
    ) -> Result<(), ProtectedStorageError> {
        self.cancellation.check()?;
        let mut admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
        if PROTECTED_MUTATION_UNKNOWN.load(Ordering::SeqCst) {
            return Err(ProtectedStorageError::PendingUnknown);
        }
        let mut state = self.state.try_lock().map_err(map_state_lock)?;
        let cancellation = self.cancellation.clone();
        let mut should_abort = || cancellation.is_cancelled();
        let result = operation(&mut state.journal, &mut should_abort);
        map_recovery_write_result(result, &self.state, &mut admission)
    }

    #[cfg(feature = "protected-image-staging")]
    pub fn bind_service_images(
        &self,
        manifest: &Manifest,
        scope: JournalScope<'_>,
    ) -> Result<RecoveryServiceImages, ProtectedStorageError> {
        self.cancellation.check()?;
        let (old_binding, new_binding, volume_root, lease, unstaged_pre_switch) = {
            let state = self.state.try_lock().map_err(map_state_lock)?;
            // A history that never confirmed staging and never journaled a
            // switch (legacy barrier-only journals) has no candidate file;
            // binding must not brick pre-switch recovery on its absence.
            let entries = state.journal.history().entries;
            let unstaged_pre_switch = !entries.iter().any(|entry| {
                matches!(
                    entry,
                    JournalEntry::Intent {
                        operation: Operation::SwitchImage,
                        ..
                    } | JournalEntry::Result {
                        operation: Operation::StageImage,
                        result: OperationResult::Confirmed,
                        ..
                    }
                )
            });
            let old = state
                .journal
                .old_service_image_binding(manifest, &scope)
                .map_err(ProtectedStorageError::Journal)?;
            let new = state
                .journal
                .service_image_binding(manifest, &scope)
                .map_err(ProtectedStorageError::Journal)?;
            (
                old,
                new,
                state._context._volume_root.try_clone().map_err(map_io)?,
                state._context._lease.try_clone().map_err(map_io)?,
                unstaged_pre_switch,
            )
        };
        let program_files_path = program_files_path(&self.cancellation)?;
        let program_files = open_program_files_relative(
            &volume_root,
            &program_files_path,
            std::slice::from_ref(&volume_root),
            &self.cancellation,
        )?;
        let nextfo = open_checked_image_directory(
            &program_files,
            "Nextfo",
            &volume_root,
            &[volume_root.try_clone().map_err(map_io)?],
            FILE_SHARE_READ | FILE_SHARE_WRITE,
        )?;
        let images = match open_checked_image_directory(
            &nextfo,
            "images",
            &volume_root,
            &[
                volume_root.try_clone().map_err(map_io)?,
                program_files.try_clone().map_err(map_io)?,
                nextfo.try_clone().map_err(map_io)?,
            ],
            FILE_SHARE_READ | FILE_SHARE_WRITE,
        ) {
            Ok(images) => Some(images),
            Err(error) if unstaged_pre_switch => {
                let _ = error;
                None
            }
            Err(error) => return Err(error),
        };
        let namespace = RecoveryImageNamespace {
            volume_root: &volume_root,
            program_files: &program_files,
            nextfo: &nextfo,
            images: images.as_ref(),
            lease: &lease,
            cancellation: &self.cancellation,
        };
        let old = open_recovery_image_file(
            &old_binding.sha256,
            old_binding.length,
            &old_binding.destination_path,
            &namespace,
        )?;
        let new_path = format!("images/{}/nextfo-cli.exe", new_binding.generation);
        let new = match open_recovery_image_file(
            &new_binding.sha256,
            new_binding.length,
            &new_path,
            &namespace,
        ) {
            Ok(new) => Some(new),
            Err(error) if unstaged_pre_switch => {
                let _ = error;
                None
            }
            Err(error) => return Err(error),
        };
        let result = RecoveryServiceImages {
            old,
            new,
            new_sha256: new_binding.sha256,
            new_length: new_binding.length,
            _volume_root: volume_root,
            _program_files: program_files,
            _nextfo: nextfo,
            _images: images,
            _lease: lease,
            _program_files_path: program_files_path,
            cancellation: self.cancellation.clone(),
        };
        result.reverify()?;
        Ok(result)
    }
}

#[cfg(feature = "protected-image-staging")]
pub fn open_existing_system_recovery_session(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    cancellation: CancellationToken,
) -> Result<ProtectedRecoverySession, ProtectedStorageError> {
    let journal = open_existing_system_recovery(
        manifest,
        JournalScope {
            old_package: scope.old_package,
            new_package: scope.new_package,
            old_installed: scope.old_installed,
            new_installed: scope.new_installed,
            attempt: scope.attempt,
        },
        cancellation,
    )?;
    let images = journal.bind_service_images(manifest, scope)?;
    Ok(ProtectedRecoverySession { journal, images })
}

#[cfg(feature = "protected-image-staging")]
impl RecoveryServiceImages {
    pub fn old_sha256(&self) -> &[u8; 32] {
        &self.old.sha256
    }

    pub fn old_length(&self) -> u64 {
        self.old.length
    }

    pub fn new_sha256(&self) -> &[u8; 32] {
        &self.new_sha256
    }

    pub fn new_length(&self) -> u64 {
        self.new_length
    }

    pub fn matches_old_service_command(&self, observed: &[u16]) -> bool {
        self.old
            .matches_registered_command(&self._program_files_path, observed)
    }

    pub fn matches_new_service_command(&self, observed: &[u16]) -> bool {
        self.new
            .as_ref()
            .is_some_and(|new| new.matches_registered_command(&self._program_files_path, observed))
    }

    pub fn matches_new_process_native_image_name(&self, observed: &[u16]) -> bool {
        self.new
            .as_ref()
            .is_some_and(|new| matches_file_native_name(&new.file, observed))
    }

    pub fn matches_old_process_native_image_name(&self, observed: &[u16]) -> bool {
        matches_file_native_name(&self.old.file, observed)
    }

    pub fn old_registered_service_command(&self) -> Option<Vec<u16>> {
        registered_service_command(&self._program_files_path, &self.old.destination_path)
    }

    pub fn reverify(&self) -> Result<(), ProtectedStorageError> {
        self.cancellation.check()?;
        verify_recovery_image_file(&self.old, &self._volume_root, &self.cancellation)?;
        if let Some(new) = &self.new {
            verify_recovery_image_file(new, &self._volume_root, &self.cancellation)?;
        }
        Ok(())
    }
}

#[cfg(feature = "protected-image-staging")]
impl RecoveryImageFile {
    fn matches_registered_command(&self, program_files: &Path, observed: &[u16]) -> bool {
        registered_service_command(program_files, &self.destination_path)
            .is_some_and(|expected| expected == observed)
    }
}

#[cfg(feature = "protected-image-staging")]
fn registered_service_command(program_files: &Path, destination_path: &str) -> Option<Vec<u16>> {
    let relative = destination_path.replace('/', "\\");
    let executable = program_files.join("Nextfo").join(relative);
    serialize_service_command(executable.as_os_str())
}

#[cfg(feature = "protected-image-staging")]
struct RecoveryImageNamespace<'a> {
    volume_root: &'a File,
    program_files: &'a File,
    nextfo: &'a File,
    images: Option<&'a File>,
    lease: &'a File,
    cancellation: &'a CancellationToken,
}

#[cfg(feature = "protected-image-staging")]
fn open_recovery_image_file(
    sha256: &[u8; 32],
    length: u64,
    destination_path: &str,
    namespace: &RecoveryImageNamespace<'_>,
) -> Result<RecoveryImageFile, ProtectedStorageError> {
    namespace.cancellation.check()?;
    let (parent, component, generation) = if destination_path == "nextfo-cli.exe" {
        (namespace.nextfo, "nextfo-cli.exe", None)
    } else if let Some(generation) = destination_path
        .strip_prefix("images/")
        .and_then(|rest| rest.strip_suffix("/nextfo-cli.exe"))
    {
        if generation.len() != 64
            || !generation
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(ProtectedStorageError::UnsafeNamespace);
        }
        let images = namespace
            .images
            .ok_or(ProtectedStorageError::UnsafeNamespace)?;
        let retained = [
            namespace.volume_root.try_clone().map_err(map_io)?,
            namespace.program_files.try_clone().map_err(map_io)?,
            namespace.nextfo.try_clone().map_err(map_io)?,
            images.try_clone().map_err(map_io)?,
            namespace.lease.try_clone().map_err(map_io)?,
        ];
        let directory = open_checked_image_directory(
            images,
            generation,
            namespace.volume_root,
            &retained,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
        )?;
        (images, "nextfo-cli.exe", Some(directory))
    } else {
        return Err(ProtectedStorageError::UnsafeNamespace);
    };
    let mut retained = vec![
        namespace.volume_root.try_clone().map_err(map_io)?,
        namespace.program_files.try_clone().map_err(map_io)?,
        namespace.nextfo.try_clone().map_err(map_io)?,
        namespace.lease.try_clone().map_err(map_io)?,
    ];
    if let Some(images) = namespace.images {
        retained.push(images.try_clone().map_err(map_io)?);
    }
    let actual_parent = generation.as_ref().unwrap_or(parent);
    let file = open_existing_file_with_access(
        actual_parent,
        std::ffi::OsStr::new(component),
        ExpectedChildKind::File,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
        FILE_SHARE_READ,
        &retained,
    )
    .map_err(map_open_child)?;
    validate_existing_regular_file(&file, namespace.volume_root, NamespaceRole::RegularFile)?;
    if file.metadata().map_err(map_io)?.len() != length
        || hash_file_at_offsets(&file, length, namespace.cancellation)
            .map_err(|_| ProtectedStorageError::UnsupportedObservation)?
            != *sha256
    {
        return Err(ProtectedStorageError::ExistingStateRequiresReview);
    }
    Ok(RecoveryImageFile {
        sha256: *sha256,
        length,
        destination_path: destination_path.to_owned(),
        file,
        _generation: generation,
    })
}

#[cfg(feature = "protected-image-staging")]
fn verify_recovery_image_file(
    image: &RecoveryImageFile,
    volume_root: &File,
    cancellation: &CancellationToken,
) -> Result<(), ProtectedStorageError> {
    cancellation.check()?;
    validate_existing_regular_file(&image.file, volume_root, NamespaceRole::RegularFile)?;
    if image.file.metadata().map_err(map_io)?.len() != image.length
        || hash_file_at_offsets(&image.file, image.length, cancellation)
            .map_err(|_| ProtectedStorageError::UnsupportedObservation)?
            != image.sha256
    {
        return Err(ProtectedStorageError::ExistingStateRequiresReview);
    }
    Ok(())
}

#[cfg(feature = "protected-transaction-storage")]
struct ExistingSystemJournalContext {
    _volume_root: File,
    _program_data: File,
    _nextfo: File,
    _installer: File,
    _transactions: File,
    _lease: File,
}

#[cfg(feature = "protected-transaction-storage")]
fn open_existing_system_journal_files(
    cancellation: &CancellationToken,
    journal_access: u32,
) -> Result<(File, ExistingSystemJournalContext), ProtectedStorageError> {
    cancellation.check()?;
    let anchor_path = program_data_path(cancellation)?;
    let volume_root = open_volume_root(&anchor_path, cancellation)?;
    let program_data = open_program_data_relative(&volume_root, &anchor_path, cancellation)?;
    let nextfo = open_existing_directory(
        &program_data,
        std::ffi::OsStr::new("Nextfo"),
        std::slice::from_ref(&volume_root),
        &program_data,
        NamespaceRole::ApplicationDirectory,
        cancellation,
    )?;
    let installer = open_existing_directory(
        &nextfo,
        std::ffi::OsStr::new("installer"),
        &[
            volume_root.try_clone().map_err(map_io)?,
            program_data.try_clone().map_err(map_io)?,
        ],
        &program_data,
        NamespaceRole::ApplicationDirectory,
        cancellation,
    )?;
    let transactions = open_existing_directory(
        &installer,
        std::ffi::OsStr::new("transactions"),
        &[
            volume_root.try_clone().map_err(map_io)?,
            program_data.try_clone().map_err(map_io)?,
            nextfo.try_clone().map_err(map_io)?,
        ],
        &program_data,
        NamespaceRole::TransactionsLeaf,
        cancellation,
    )?;
    let ancestry = [
        volume_root.try_clone().map_err(map_io)?,
        program_data.try_clone().map_err(map_io)?,
        nextfo.try_clone().map_err(map_io)?,
        installer.try_clone().map_err(map_io)?,
    ];
    let lease = open_existing_file_with_access(
        &transactions,
        std::ffi::OsStr::new("transaction.lock"),
        ExpectedChildKind::File,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
        0,
        &ancestry,
    )
    .map_err(map_open_child)?;
    validate_existing_regular_file(&lease, &program_data, NamespaceRole::RegularFile)?;
    if lease.metadata().map_err(map_io)?.len() != 0 {
        return Err(ProtectedStorageError::ExistingStateRequiresReview);
    }
    let journal_file = open_existing_file_with_access(
        &transactions,
        std::ffi::OsStr::new("transaction.journal"),
        ExpectedChildKind::File,
        journal_access,
        FILE_SHARE_READ,
        &[
            ancestry[0].try_clone().map_err(map_io)?,
            ancestry[1].try_clone().map_err(map_io)?,
            ancestry[2].try_clone().map_err(map_io)?,
            ancestry[3].try_clone().map_err(map_io)?,
            lease.try_clone().map_err(map_io)?,
        ],
    )
    .map_err(map_open_child)?;
    validate_existing_regular_file(&journal_file, &program_data, NamespaceRole::RegularFile)?;
    Ok((
        journal_file,
        ExistingSystemJournalContext {
            _volume_root: volume_root,
            _program_data: program_data,
            _nextfo: nextfo,
            _installer: installer,
            _transactions: transactions,
            _lease: lease,
        },
    ))
}

impl ProtectedJournal {
    #[cfg(feature = "protected-image-staging")]
    fn claim_image_transition_journal(
        &self,
    ) -> Result<StagedImageTransitionJournal<'_>, ProtectedStorageError> {
        self.cancellation.check()?;
        let state = self.state.try_lock().map_err(map_state_lock)?;
        if !state.journal.eligible_for_image_transition() || self.image_transition_claimed.get() {
            return Err(ProtectedStorageError::ExistingStateRequiresReview);
        }
        self.image_transition_claimed.set(true);
        drop(state);
        Ok(StagedImageTransitionJournal {
            journal: self,
            phase: StagedImageTransitionPhase::Ready,
        })
    }

    /// Request cancellation for this writer. Cancellation does not interrupt a
    /// synchronous filesystem call; uncertain append outcomes remain held.
    pub fn cancel(&self) {
        self.cancellation.cancel();
    }

    pub fn record_intent(
        &self,
        operation: Operation,
    ) -> Result<IntentReceipt, ProtectedStorageError> {
        self.record_intent_inner(operation, false)
    }

    fn record_intent_inner(
        &self,
        operation: Operation,
        transition_capability: bool,
    ) -> Result<IntentReceipt, ProtectedStorageError> {
        #[cfg(feature = "protected-image-staging")]
        if self.image_transition_claimed.get() && !transition_capability {
            return Err(ProtectedStorageError::ExistingStateRequiresReview);
        }
        #[cfg(not(feature = "protected-image-staging"))]
        let _ = transition_capability;
        let mut admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
        if PROTECTED_MUTATION_UNKNOWN.load(Ordering::SeqCst) {
            return Err(ProtectedStorageError::PendingUnknown);
        }
        let mut state = self.state.try_lock().map_err(map_state_lock)?;
        if !protected_write_permitted(state.phase, operation) {
            // Refused before any write; the journal and leaf stay usable
            // for the correct next operation.
            return Err(ProtectedStorageError::Journal(
                JournalError::InvalidTransition,
            ));
        }
        let cancelled = self.cancellation.clone();
        let result = state.journal.record_intent_checked(operation, |_| {
            cancelled.check().map_err(|_| JournalError::Cancelled)
        });
        state.phase = match &result {
            Ok(_) => ProtectedWritePhase::Pending(operation),
            Err(_) => ProtectedWritePhase::Held,
        };
        map_write_result(result, &self.state, &mut admission)
    }

    pub fn record_result(
        &self,
        receipt: IntentReceipt,
        result: OperationResult,
    ) -> Result<(), ProtectedStorageError> {
        self.record_result_with_check(receipt, result, || false)
    }

    /// Persist a result only while the caller's additional monotonic/cancel
    /// condition remains valid at the journal write checkpoints. If it
    /// becomes invalid after append begins, this call returns an unknown
    /// outcome. The bytes may already contain a complete result; this does
    /// not predict what a later reader will observe.
    pub fn record_result_with_check(
        &self,
        receipt: IntentReceipt,
        result: OperationResult,
        should_abort: impl FnMut() -> bool,
    ) -> Result<(), ProtectedStorageError> {
        self.record_result_inner(receipt, result, should_abort, false)
    }

    fn record_result_inner(
        &self,
        receipt: IntentReceipt,
        result: OperationResult,
        mut should_abort: impl FnMut() -> bool,
        transition_capability: bool,
    ) -> Result<(), ProtectedStorageError> {
        #[cfg(feature = "protected-image-staging")]
        if self.image_transition_claimed.get() && !transition_capability {
            return Err(ProtectedStorageError::ExistingStateRequiresReview);
        }
        #[cfg(not(feature = "protected-image-staging"))]
        let _ = transition_capability;
        let mut admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
        if PROTECTED_MUTATION_UNKNOWN.load(Ordering::SeqCst) {
            return Err(ProtectedStorageError::PendingUnknown);
        }
        let mut state = self.state.try_lock().map_err(map_state_lock)?;
        let cancelled = self.cancellation.clone();
        let mut check = || {
            if cancelled.is_cancelled() || should_abort() {
                Err(JournalError::Cancelled)
            } else {
                Ok(())
            }
        };
        let write = state
            .journal
            .record_result_checked(receipt, result, |_| check());
        let write = match write {
            Ok(value) if check().is_ok() => Ok(value),
            Ok(_) => Err(JournalError::UnknownOutcome),
            Err(error) => Err(error),
        };
        state.phase = match (&write, state.phase) {
            (Ok(()), ProtectedWritePhase::Pending(operation))
                if result == OperationResult::Confirmed =>
            {
                protected_write_phase_after_confirmed(operation)
            }
            _ => ProtectedWritePhase::Held,
        };
        map_write_result(write, &self.state, &mut admission)
    }
}

#[cfg(feature = "protected-image-staging")]
struct ImageStageRoots {
    volume_root: File,
    program_files: File,
    program_files_path: PathBuf,
    nextfo: File,
    images: Option<File>,
    lease: File,
    security: ImageStageSecurity,
}

#[cfg(feature = "protected-image-staging")]
enum ImageStageSecurity {
    Protected(Vec<u8>),
    #[cfg(test)]
    TemporaryOwner(SidBytes),
}

#[cfg(feature = "protected-image-staging")]
impl ImageStageSecurity {
    fn descriptor(&self) -> Option<&[u8]> {
        match self {
            Self::Protected(bytes) => Some(bytes),
            #[cfg(test)]
            Self::TemporaryOwner(_) => None,
        }
    }

    fn verify_child(
        &self,
        file: &File,
        volume: &File,
        directory: bool,
    ) -> Result<(), ProtectedStorageError> {
        let _admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
        let facts =
            observe_handle(file).map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
        validate_handle_facts(&facts, volume, directory, (!directory).then_some(1))?;
        let security = observe_handle_security(file)
            .map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
        match self {
            Self::Protected(_) => validate_namespace_security(
                &security,
                if directory {
                    NamespaceRole::ApplicationDirectory
                } else {
                    NamespaceRole::RegularFile
                },
            ),
            #[cfg(test)]
            Self::TemporaryOwner(owner) => {
                if security.owner() == Some(owner) {
                    Ok(())
                } else {
                    Err(ProtectedStorageError::UnsafeNamespace)
                }
            }
        }
    }
}

#[cfg(feature = "protected-image-staging")]
fn stage_failure_kind(
    kind: StageImageFailureKind,
    effect: StageImageEffect,
    journal: StageImageJournalStatus,
) -> StageImageFailure {
    StageImageFailure {
        kind,
        effect,
        journal,
    }
}

#[cfg(feature = "protected-image-staging")]
fn stage_journal_status(error: ProtectedStorageError) -> StageImageJournalStatus {
    if matches!(
        error,
        ProtectedStorageError::PendingUnknown
            | ProtectedStorageError::CreationMayRemain(BootstrapFailure::PendingUnknown)
    ) {
        StageImageJournalStatus::ResultUnknown
    } else {
        StageImageJournalStatus::IntentRecorded
    }
}

#[cfg(feature = "protected-image-staging")]
fn intent_failure_status(error: ProtectedStorageError) -> StageImageJournalStatus {
    if matches!(error, ProtectedStorageError::PendingUnknown) {
        StageImageJournalStatus::ResultUnknown
    } else {
        StageImageJournalStatus::NotStarted
    }
}

#[cfg(feature = "protected-image-staging")]
fn prepare_image_stage(
    journal: &ProtectedJournal,
    manifest: &Manifest,
    scope: JournalScope<'_>,
    source: &File,
) -> Result<(crate::journal::ServiceImageBinding, ImageStageRoots), StageImageFailureKind> {
    journal.cancellation.check().map_err(stage_storage_kind)?;
    let (binding, lease) = {
        let state = journal
            .state
            .try_lock()
            .map_err(|_| StageImageFailureKind::Busy)?;
        let binding = state
            .journal
            .service_image_binding(manifest, &scope)
            .map_err(|_| StageImageFailureKind::InvalidBinding)?;
        let lease = state
            ._context
            ._lease
            .try_clone()
            .map_err(|_| StageImageFailureKind::UnsupportedObservation)?;
        (binding, lease)
    };
    if journal.cancellation.is_cancelled() {
        return Err(StageImageFailureKind::Cancelled);
    }
    let source_facts =
        observe_handle(source).map_err(|_| StageImageFailureKind::UnsupportedObservation)?;
    if source_facts.is_directory() || source_facts.is_reparse_point() {
        return Err(StageImageFailureKind::SourceMismatch);
    }
    let source_length = source
        .metadata()
        .map_err(|_| StageImageFailureKind::IoFailure)?
        .len();
    if source_length != binding.length
        || hash_file_at_offsets(source, source_length, &journal.cancellation)? != binding.sha256
    {
        return Err(StageImageFailureKind::SourceMismatch);
    }

    let path = program_files_path(&journal.cancellation).map_err(stage_storage_kind)?;
    let volume_root = open_volume_root(&path, &journal.cancellation).map_err(stage_storage_kind)?;
    let program_files = open_program_files_relative(
        &volume_root,
        &path,
        &[lease
            .try_clone()
            .map_err(|_| StageImageFailureKind::UnsupportedObservation)?],
        &journal.cancellation,
    )
    .map_err(stage_storage_kind)?;
    let nextfo = open_checked_image_directory(
        &program_files,
        "Nextfo",
        &volume_root,
        &[
            volume_root
                .try_clone()
                .map_err(|_| StageImageFailureKind::UnsupportedObservation)?,
            lease
                .try_clone()
                .map_err(|_| StageImageFailureKind::UnsupportedObservation)?,
        ],
        FILE_SHARE_READ | FILE_SHARE_WRITE,
    )
    .map_err(stage_storage_kind)?;
    let ancestry = [
        volume_root
            .try_clone()
            .map_err(|_| StageImageFailureKind::UnsupportedObservation)?,
        program_files
            .try_clone()
            .map_err(|_| StageImageFailureKind::UnsupportedObservation)?,
        lease
            .try_clone()
            .map_err(|_| StageImageFailureKind::UnsupportedObservation)?,
    ];
    let images = match open_optional_existing_file_with_access(
        &nextfo,
        std::ffi::OsStr::new("images"),
        ExpectedChildKind::Directory,
        FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        &ancestry,
    ) {
        Ok(Some(images)) => {
            let facts = observe_handle(&images)
                .map_err(|_| StageImageFailureKind::UnsupportedObservation)?;
            validate_handle_facts(&facts, &volume_root, true, None).map_err(stage_storage_kind)?;
            let security = observe_handle_security(&images)
                .map_err(|_| StageImageFailureKind::UnsupportedObservation)?;
            validate_namespace_security(&security, NamespaceRole::ApplicationDirectory)
                .map_err(stage_storage_kind)?;
            let generation_ancestry = [
                volume_root
                    .try_clone()
                    .map_err(|_| StageImageFailureKind::UnsupportedObservation)?,
                program_files
                    .try_clone()
                    .map_err(|_| StageImageFailureKind::UnsupportedObservation)?,
                nextfo
                    .try_clone()
                    .map_err(|_| StageImageFailureKind::UnsupportedObservation)?,
                lease
                    .try_clone()
                    .map_err(|_| StageImageFailureKind::UnsupportedObservation)?,
            ];
            if open_optional_existing_file_with_access(
                &images,
                std::ffi::OsStr::new(&binding.generation),
                ExpectedChildKind::Directory,
                FILE_LIST_DIRECTORY
                    | FILE_TRAVERSE
                    | FILE_READ_ATTRIBUTES
                    | READ_CONTROL
                    | SYNCHRONIZE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                &generation_ancestry,
            )
            .map_err(map_stage_open_child)?
            .is_some()
            {
                return Err(StageImageFailureKind::AlreadyExists);
            }
            Some(images)
        }
        Ok(None) => None,
        Err(error) => return Err(map_stage_open_child(error)),
    };
    let descriptor =
        create_security_descriptor(true, &journal.cancellation).map_err(stage_storage_kind)?;
    Ok((
        binding,
        ImageStageRoots {
            volume_root,
            program_files,
            program_files_path: path,
            nextfo,
            images,
            lease,
            security: ImageStageSecurity::Protected(descriptor),
        },
    ))
}

#[cfg(feature = "protected-image-staging")]
trait StageJournalPort {
    type Receipt;

    fn is_cancelled(&self) -> bool;
    fn record_stage_intent(&mut self) -> Result<Self::Receipt, StageImageFailure>;
    fn record_stage_result(
        &mut self,
        receipt: Self::Receipt,
        result: OperationResult,
    ) -> Result<(), StageImageFailure>;
}

#[cfg(feature = "protected-image-staging")]
struct ProtectedStageJournal<'a>(&'a ProtectedJournal);

#[cfg(feature = "protected-image-staging")]
impl StageJournalPort for ProtectedStageJournal<'_> {
    type Receipt = IntentReceipt;

    fn is_cancelled(&self) -> bool {
        self.0.cancellation.is_cancelled()
    }

    fn record_stage_intent(&mut self) -> Result<Self::Receipt, StageImageFailure> {
        self.0
            .record_intent(Operation::StageImage)
            .map_err(|error| {
                stage_failure(
                    error,
                    StageImageEffect::NoImageMutation,
                    intent_failure_status(error),
                )
            })
    }

    fn record_stage_result(
        &mut self,
        receipt: Self::Receipt,
        result: OperationResult,
    ) -> Result<(), StageImageFailure> {
        self.0.record_result(receipt, result).map_err(|error| {
            stage_failure(
                error,
                StageImageEffect::MayRemain,
                StageImageJournalStatus::ResultUnknown,
            )
        })
    }
}

#[cfg(feature = "protected-image-staging")]
fn run_stage_flow<J, T>(
    journal: &mut J,
    effect: impl FnOnce() -> Result<T, StageImageFailure>,
) -> Result<T, StageImageFailure>
where
    J: StageJournalPort,
{
    if journal.is_cancelled() {
        return Err(stage_failure_kind(
            StageImageFailureKind::Cancelled,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        ));
    }
    let receipt = journal.record_stage_intent()?;
    if journal.is_cancelled() {
        let failure = stage_failure_kind(
            StageImageFailureKind::Cancelled,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::IntentRecorded,
        );
        return Err(
            match journal.record_stage_result(receipt, OperationResult::Failed) {
                Ok(()) => StageImageFailure {
                    journal: StageImageJournalStatus::ResultRecorded,
                    ..failure
                },
                Err(_) => StageImageFailure {
                    journal: StageImageJournalStatus::ResultUnknown,
                    ..failure
                },
            },
        );
    }
    match effect() {
        Ok(_value) if journal.is_cancelled() => {
            let failure = stage_failure_kind(
                StageImageFailureKind::Cancelled,
                StageImageEffect::MayRemain,
                StageImageJournalStatus::IntentRecorded,
            );
            Err(
                match journal.record_stage_result(receipt, OperationResult::Unknown) {
                    Ok(()) => StageImageFailure {
                        journal: StageImageJournalStatus::ResultRecorded,
                        ..failure
                    },
                    Err(_) => StageImageFailure {
                        journal: StageImageJournalStatus::ResultUnknown,
                        ..failure
                    },
                },
            )
        }
        Ok(value) => {
            journal.record_stage_result(receipt, OperationResult::Confirmed)?;
            Ok(value)
        }
        Err(failure) => {
            let result = if failure.effect == StageImageEffect::MayRemain {
                OperationResult::Unknown
            } else {
                OperationResult::Failed
            };
            Err(match journal.record_stage_result(receipt, result) {
                Ok(()) => StageImageFailure {
                    journal: StageImageJournalStatus::ResultRecorded,
                    ..failure
                },
                Err(_) => StageImageFailure {
                    journal: StageImageJournalStatus::ResultUnknown,
                    ..failure
                },
            })
        }
    }
}

/// Stage the manifest-bound service member under the fixed Program Files
/// application root. This performs no SCM operation. Caller source and created
/// destination file cursors are moved by Windows positional I/O.
#[cfg(feature = "protected-image-staging")]
pub fn stage_nextfo_service_image<'journal>(
    journal: &'journal ProtectedJournal,
    manifest: &Manifest,
    scope: JournalScope<'_>,
    source: &File,
    authentication: ManifestAuthentication,
) -> Result<StagedServiceImage<'journal>, StageImageFailure> {
    // I-6: staging is refused for an unauthenticated manifest even if a
    // journal somehow exists.
    if authentication.require().is_err() {
        return Err(stage_failure_kind(
            StageImageFailureKind::ManifestUnauthenticated,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        ));
    }
    match require_current_system_actor().map_err(|error| {
        stage_failure(
            error,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        )
    })? {
        ActorObservation::LocalSystemWithoutThreadImpersonation => {}
        ActorObservation::OtherOrUnknown => {
            return Err(stage_failure_kind(
                StageImageFailureKind::ActorRejected,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            ))
        }
    }
    let (binding, roots) =
        prepare_image_stage(journal, manifest, scope, source).map_err(|kind| {
            stage_failure_kind(
                kind,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            )
        })?;
    let mut journal_port = ProtectedStageJournal(journal);
    let files = run_stage_flow(&mut journal_port, || {
        stage_image_files(&binding, roots, source, &journal.cancellation)
    })?;
    Ok(StagedServiceImage { files, journal })
}

/// Recheck the same retained staged-file and ancestry handles against the
/// live manifest binding. This proves current byte identity for this owner;
/// it does not prove signature, source authorization, or permission to select
/// the image for service execution.
#[cfg(feature = "protected-image-staging")]
pub fn verify_staged_service_image(
    journal: &ProtectedJournal,
    manifest: &Manifest,
    scope: JournalScope<'_>,
    image: &StagedServiceImage<'_>,
) -> Result<(), StageImageFailure> {
    let refusal = |kind| {
        stage_failure_kind(
            kind,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        )
    };
    if !std::ptr::eq(journal, image.journal) {
        return Err(refusal(StageImageFailureKind::InvalidBinding));
    }
    let image = &image.files;
    match require_current_system_actor().map_err(|error| {
        stage_failure(
            error,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        )
    })? {
        ActorObservation::LocalSystemWithoutThreadImpersonation => {}
        ActorObservation::OtherOrUnknown => {
            return Err(refusal(StageImageFailureKind::ActorRejected))
        }
    }
    journal.cancellation.check().map_err(|error| {
        stage_failure(
            error,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        )
    })?;
    let binding = {
        let state = journal
            .state
            .try_lock()
            .map_err(|_| refusal(StageImageFailureKind::Busy))?;
        state
            .journal
            .service_image_binding(manifest, &scope)
            .map_err(|_| refusal(StageImageFailureKind::InvalidBinding))?
    };
    if binding.generation != image.generation
        || binding.sha256 != image.sha256
        || binding.length != image.length
    {
        return Err(refusal(StageImageFailureKind::InvalidBinding));
    }
    for (file, role, directory) in [
        (&image._volume_root, NamespaceRole::VolumeRoot, true),
        (&image._program_files, NamespaceRole::ProgramFiles, true),
        (&image._nextfo, NamespaceRole::ApplicationDirectory, true),
        (&image._images, NamespaceRole::ApplicationDirectory, true),
        (
            &image._generation,
            NamespaceRole::ApplicationDirectory,
            true,
        ),
        (image.file_state.file(), NamespaceRole::RegularFile, false),
    ] {
        let facts = observe_handle(file)
            .map_err(|_| refusal(StageImageFailureKind::UnsupportedObservation))?;
        validate_handle_facts(
            &facts,
            &image._volume_root,
            directory,
            if directory { None } else { Some(1) },
        )
        .map_err(|error| refusal(stage_storage_kind(error)))?;
        let security = observe_handle_security(file)
            .map_err(|_| refusal(StageImageFailureKind::UnsupportedObservation))?;
        validate_namespace_security(&security, role)
            .map_err(|error| refusal(stage_storage_kind(error)))?;
    }
    let file = image.file_state.file();
    if file
        .metadata()
        .map_err(|_| refusal(StageImageFailureKind::IoFailure))?
        .len()
        != binding.length
        || hash_file_at_offsets(file, binding.length, &journal.cancellation).map_err(refusal)?
            != binding.sha256
    {
        return Err(refusal(StageImageFailureKind::SourceMismatch));
    }
    Ok(())
}

/// Recheck a staged image using only the writer already retained by that
/// image. This intentionally does not expose the journal handle itself.
#[cfg(feature = "protected-image-staging")]
pub fn reverify_staged_service_image(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    image: &StagedServiceImage<'_>,
) -> Result<(), StageImageFailure> {
    verify_staged_service_image(image.journal, manifest, scope, image)
}

/// Convert the staging writer to a strict retained reader using overlapping
/// handles. Link count is rechecked at each observation boundary because
/// share mode does not prevent a new hard link from being added.
#[cfg(feature = "protected-image-staging")]
pub fn seal_staged_service_image_for_switch(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    image: &mut StagedServiceImage<'_>,
) -> Result<(), StageImageFailure> {
    let journal = image.journal;
    verify_staged_service_image(journal, manifest, clone_scope(&scope), image)?;
    handoff_staged_file_to_strict(&mut image.files, &journal.cancellation)?;
    verify_staged_service_image(journal, manifest, scope, image)
}

/// Compare two NT native image names. Windows paths are case-insensitive
/// but case-preserving, and the process image name and the retained file's
/// final path may differ in ASCII letter case for the same file (I-10).
/// Only ASCII letters fold; every other unit, including non-ASCII path
/// components, must match exactly, so the comparison never equates names
/// the filesystem could treat as distinct beyond ASCII case.
#[cfg(feature = "protected-image-staging")]
fn native_image_names_equal(file_name: &[u16], observed: &[u16]) -> bool {
    fn fold(unit: u16) -> u16 {
        if (b'A' as u16..=b'Z' as u16).contains(&unit) {
            unit + (b'a' - b'A') as u16
        } else {
            unit
        }
    }
    file_name.len() == observed.len()
        && file_name
            .iter()
            .zip(observed)
            .all(|(a, b)| fold(*a) == fold(*b))
}

#[cfg(feature = "protected-image-staging")]
fn matches_file_native_name(file: &File, observed: &[u16]) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, VOLUME_NAME_NT};

    if observed.is_empty() || observed.len() > MAX_KNOWN_FOLDER_UTF16 || observed.contains(&0) {
        return false;
    }
    let mut name = vec![0u16; observed.len() + 1];
    // SAFETY: the caller retains the file and the writable buffer spans the supplied capacity.
    let written = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle() as HANDLE,
            name.as_mut_ptr(),
            name.len() as u32,
            VOLUME_NAME_NT,
        )
    } as usize;
    written == observed.len()
        && native_image_names_equal(&name[..written], observed)
        && name[written] == 0
}

#[cfg(feature = "protected-image-staging")]
fn handoff_staged_file_to_strict(
    files: &mut StagedImageFiles,
    cancellation: &CancellationToken,
) -> Result<(), StageImageFailure> {
    let refusal = |kind| {
        stage_failure_kind(
            kind,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        )
    };
    let state = &mut files.file_state;
    let generation = &files._generation;
    let volume_root = &files._volume_root;
    let security = &files._security;
    let length = files.length;
    let sha256 = files.sha256;
    let program_files = &files._program_files;
    let nextfo = &files._nextfo;
    let images = &files._images;
    let lease = &files._lease;
    if matches!(state, StagedImageFileState::Strict(_)) {
        return Ok(());
    }
    cancellation.check().map_err(|error| {
        stage_failure(
            error,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        )
    })?;
    let StagedImageFileState::Writer(writer) = state else {
        return Err(refusal(StageImageFailureKind::UnsupportedObservation));
    };
    let writer_facts = observe_handle(writer)
        .map_err(|_| refusal(StageImageFailureKind::UnsupportedObservation))?;
    validate_handle_facts(&writer_facts, volume_root, false, Some(1))
        .map_err(|error| refusal(stage_storage_kind(error)))?;
    let retained = [
        volume_root.try_clone(),
        program_files.try_clone(),
        nextfo.try_clone(),
        images.try_clone(),
        generation.try_clone(),
        lease.try_clone(),
    ]
    .into_iter()
    .map(|result| result.map_err(|_| refusal(StageImageFailureKind::IoFailure)))
    .collect::<Result<Vec<_>, _>>()?;
    let bridge = open_existing_file_with_access(
        generation,
        std::ffi::OsStr::new("nextfo-cli.exe"),
        ExpectedChildKind::File,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        &retained,
    )
    .map_err(|_| refusal(StageImageFailureKind::UnsupportedObservation))?;
    security
        .verify_child(&bridge, volume_root, false)
        .map_err(|error| refusal(stage_storage_kind(error)))?;
    let bridge_facts = observe_handle(&bridge)
        .map_err(|_| refusal(StageImageFailureKind::UnsupportedObservation))?;
    validate_handle_facts(&bridge_facts, volume_root, false, Some(1))
        .map_err(|error| refusal(stage_storage_kind(error)))?;
    if !writer_facts.same_open_object_as(&bridge_facts) {
        return Err(refusal(StageImageFailureKind::InvalidBinding));
    }
    if bridge
        .metadata()
        .map_err(|_| refusal(StageImageFailureKind::IoFailure))?
        .len()
        != length
        || hash_file_at_offsets(&bridge, length, cancellation).map_err(refusal)? != sha256
    {
        return Err(refusal(StageImageFailureKind::SourceMismatch));
    }
    let previous = std::mem::replace(state, StagedImageFileState::Bridge(bridge));
    drop(previous);
    cancellation.check().map_err(|error| {
        stage_failure(
            error,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        )
    })?;
    let StagedImageFileState::Bridge(bridge) = state else {
        return Err(refusal(StageImageFailureKind::UnsupportedObservation));
    };
    let bridge_facts = observe_handle(bridge)
        .map_err(|_| refusal(StageImageFailureKind::UnsupportedObservation))?;
    validate_handle_facts(&bridge_facts, volume_root, false, Some(1))
        .map_err(|error| refusal(stage_storage_kind(error)))?;
    let strict = open_existing_file_with_access(
        generation,
        std::ffi::OsStr::new("nextfo-cli.exe"),
        ExpectedChildKind::File,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
        FILE_SHARE_READ,
        &retained,
    )
    .map_err(|_| refusal(StageImageFailureKind::UnsupportedObservation))?;
    security
        .verify_child(&strict, volume_root, false)
        .map_err(|error| refusal(stage_storage_kind(error)))?;
    let strict_facts = observe_handle(&strict)
        .map_err(|_| refusal(StageImageFailureKind::UnsupportedObservation))?;
    validate_handle_facts(&strict_facts, volume_root, false, Some(1))
        .map_err(|error| refusal(stage_storage_kind(error)))?;
    if !bridge_facts.same_open_object_as(&strict_facts) {
        return Err(refusal(StageImageFailureKind::InvalidBinding));
    }
    if strict
        .metadata()
        .map_err(|_| refusal(StageImageFailureKind::IoFailure))?
        .len()
        != length
        || hash_file_at_offsets(&strict, length, cancellation).map_err(refusal)? != sha256
    {
        return Err(refusal(StageImageFailureKind::SourceMismatch));
    }
    let previous = std::mem::replace(state, StagedImageFileState::Strict(strict));
    drop(previous);
    let strict = state.file();
    let facts = observe_handle(strict)
        .map_err(|_| refusal(StageImageFailureKind::UnsupportedObservation))?;
    validate_handle_facts(&facts, volume_root, false, Some(1))
        .map_err(|error| refusal(stage_storage_kind(error)))?;
    Ok(())
}

/// Open and verify the previously installed service image below the retained
/// application-root handles. The candidate image and old image are both
/// checked against this same live writer, attempt and manifest scope.
///
/// The result retains the old file and its namespace handles. It does not
/// prove that SCM points to it or that a running process mapped these bytes.
#[cfg(feature = "protected-image-staging")]
pub fn bind_old_service_image<'journal>(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    candidate: &StagedServiceImage<'journal>,
) -> Result<BoundOldServiceImage<'journal>, StageImageFailure> {
    let journal = candidate.journal;
    verify_staged_service_image(journal, manifest, clone_scope(&scope), candidate)?;
    journal.cancellation.check().map_err(|error| {
        stage_failure(
            error,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        )
    })?;
    let binding = {
        let state = journal.state.try_lock().map_err(|_| {
            stage_failure_kind(
                StageImageFailureKind::Busy,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            )
        })?;
        state
            .journal
            .old_service_image_binding(manifest, &scope)
            .map_err(|_| {
                stage_failure_kind(
                    StageImageFailureKind::InvalidBinding,
                    StageImageEffect::NoImageMutation,
                    StageImageJournalStatus::NotStarted,
                )
            })?
    };
    let (file, generation) =
        open_and_verify_old_image_file(&binding, &candidate.files, &journal.cancellation)?;
    journal.cancellation.check().map_err(|error| {
        stage_failure(
            error,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        )
    })?;

    Ok(BoundOldServiceImage {
        sha256: binding.sha256,
        length: binding.length,
        destination_path: binding.destination_path,
        _file: file,
        _generation: generation,
        _images: Some(candidate.files._images.try_clone())
            .transpose()
            .map_err(|_| {
                stage_failure_kind(
                    StageImageFailureKind::IoFailure,
                    StageImageEffect::NoImageMutation,
                    StageImageJournalStatus::NotStarted,
                )
            })?,
        _nextfo: candidate.files._nextfo.try_clone().map_err(|_| {
            stage_failure_kind(
                StageImageFailureKind::IoFailure,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            )
        })?,
        _program_files: candidate.files._program_files.try_clone().map_err(|_| {
            stage_failure_kind(
                StageImageFailureKind::IoFailure,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            )
        })?,
        _volume_root: candidate.files._volume_root.try_clone().map_err(|_| {
            stage_failure_kind(
                StageImageFailureKind::IoFailure,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            )
        })?,
        _lease: candidate.files._lease.try_clone().map_err(|_| {
            stage_failure_kind(
                StageImageFailureKind::IoFailure,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            )
        })?,
        _program_files_path: candidate.files._program_files_path.clone(),
        _journal: journal,
    })
}

#[cfg(feature = "protected-image-staging")]
fn open_and_verify_old_image_file(
    binding: &crate::journal::OldServiceImageBinding,
    files: &StagedImageFiles,
    cancellation: &CancellationToken,
) -> Result<(File, Option<File>), StageImageFailure> {
    use std::ffi::OsStr;

    cancellation.check().map_err(|error| {
        stage_failure(
            error,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        )
    })?;
    let (parent, component, generation_name) = if binding.destination_path == "nextfo-cli.exe" {
        (&files._nextfo, "nextfo-cli.exe", None)
    } else if let Some(generation) = binding
        .destination_path
        .strip_prefix("images/")
        .and_then(|rest| rest.strip_suffix("/nextfo-cli.exe"))
    {
        (&files._images, "nextfo-cli.exe", Some(generation))
    } else {
        return Err(stage_failure_kind(
            StageImageFailureKind::InvalidBinding,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        ));
    };

    let mut retained = vec![
        files._volume_root.try_clone(),
        files._program_files.try_clone(),
        files._nextfo.try_clone(),
        files._lease.try_clone(),
    ]
    .into_iter()
    .map(|handle| {
        handle.map_err(|_| {
            stage_failure_kind(
                StageImageFailureKind::IoFailure,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            )
        })
    })
    .collect::<Result<Vec<_>, _>>()?;
    retained.push(files._images.try_clone().map_err(|_| {
        stage_failure_kind(
            StageImageFailureKind::IoFailure,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        )
    })?);

    let generation = if let Some(generation_name) = generation_name {
        let images = &files._images;
        let directory = open_existing_file_with_access(
            images,
            OsStr::new(generation_name),
            ExpectedChildKind::Directory,
            FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            &retained,
        )
        .map_err(|_| {
            stage_failure_kind(
                StageImageFailureKind::UnsupportedObservation,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            )
        })?;
        files
            ._security
            .verify_child(&directory, &files._volume_root, true)
            .map_err(|error| {
                stage_failure(
                    error,
                    StageImageEffect::NoImageMutation,
                    StageImageJournalStatus::NotStarted,
                )
            })?;
        retained.push(directory.try_clone().map_err(|_| {
            stage_failure_kind(
                StageImageFailureKind::IoFailure,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            )
        })?);
        Some(directory)
    } else {
        None
    };
    let actual_parent = generation.as_ref().unwrap_or(parent);
    let file = open_existing_file_with_access(
        actual_parent,
        OsStr::new(component),
        ExpectedChildKind::File,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
        FILE_SHARE_READ,
        &retained,
    )
    .map_err(|_| {
        stage_failure_kind(
            StageImageFailureKind::UnsupportedObservation,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        )
    })?;
    files
        ._security
        .verify_child(&file, &files._volume_root, false)
        .map_err(|error| {
            stage_failure(
                error,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            )
        })?;
    let length = file
        .metadata()
        .map_err(|_| {
            stage_failure_kind(
                StageImageFailureKind::IoFailure,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            )
        })?
        .len();
    if length != binding.length
        || hash_file_at_offsets(&file, binding.length, cancellation).map_err(|kind| {
            stage_failure_kind(
                kind,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::NotStarted,
            )
        })? != binding.sha256
    {
        return Err(stage_failure_kind(
            StageImageFailureKind::SourceMismatch,
            StageImageEffect::NoImageMutation,
            StageImageJournalStatus::NotStarted,
        ));
    }
    Ok((file, generation))
}

#[cfg(feature = "protected-image-staging")]
fn clone_scope<'scope>(scope: &JournalScope<'scope>) -> JournalScope<'scope> {
    JournalScope {
        old_package: scope.old_package,
        new_package: scope.new_package,
        old_installed: scope.old_installed,
        new_installed: scope.new_installed,
        attempt: scope.attempt,
    }
}

#[cfg(feature = "protected-image-staging")]
fn stage_image_files(
    binding: &crate::journal::ServiceImageBinding,
    mut roots: ImageStageRoots,
    source: &File,
    cancellation: &CancellationToken,
) -> Result<StagedImageFiles, StageImageFailure> {
    let effect = &mut StageImageEffect::NoImageMutation;
    let result = (|| -> Result<(File, File), ProtectedStorageError> {
        cancellation.check()?;
        if roots.images.is_none() {
            match create_relative(
                &roots.nextfo,
                &[
                    roots.volume_root.try_clone().map_err(map_io)?,
                    roots.program_files.try_clone().map_err(map_io)?,
                    roots.lease.try_clone().map_err(map_io)?,
                ],
                CreateSpec {
                    component: "images",
                    directory: true,
                    desired_access: FILE_LIST_DIRECTORY
                        | FILE_TRAVERSE
                        | FILE_READ_ATTRIBUTES
                        | READ_CONTROL
                        | SYNCHRONIZE,
                    share_access: FILE_SHARE_READ | FILE_SHARE_WRITE,
                    security_descriptor: roots.security.descriptor(),
                    cancellation,
                },
            )? {
                CreateOutcome::Created(file) => {
                    *effect = StageImageEffect::MayRemain;
                    roots.images = Some(file);
                }
                CreateOutcome::AlreadyExists => {
                    return Err(ProtectedStorageError::ExistingStateRequiresReview)
                }
                CreateOutcome::ReparseRefused => {
                    return Err(ProtectedStorageError::UnsafeNamespace)
                }
            }
            let images = roots
                .images
                .as_ref()
                .expect("images directory was just created");
            roots
                .security
                .verify_child(images, &roots.volume_root, true)?;
        }
        cancellation.check()?;
        let images = roots.images.as_ref().expect("images directory is open");
        let generation_ancestry = [
            roots.volume_root.try_clone().map_err(map_io)?,
            roots.program_files.try_clone().map_err(map_io)?,
            roots.nextfo.try_clone().map_err(map_io)?,
            roots.lease.try_clone().map_err(map_io)?,
        ];
        let generation = match create_relative(
            images,
            &generation_ancestry,
            CreateSpec {
                component: &binding.generation,
                directory: true,
                desired_access: FILE_LIST_DIRECTORY
                    | FILE_TRAVERSE
                    | FILE_READ_ATTRIBUTES
                    | READ_CONTROL
                    | SYNCHRONIZE,
                share_access: FILE_SHARE_READ | FILE_SHARE_WRITE,
                security_descriptor: roots.security.descriptor(),
                cancellation,
            },
        )? {
            CreateOutcome::Created(file) => {
                *effect = StageImageEffect::MayRemain;
                file
            }
            CreateOutcome::AlreadyExists => {
                return Err(ProtectedStorageError::ExistingStateRequiresReview)
            }
            CreateOutcome::ReparseRefused => return Err(ProtectedStorageError::UnsafeNamespace),
        };
        roots
            .security
            .verify_child(&generation, &roots.volume_root, true)?;
        cancellation.check()?;
        let file_ancestry = [
            roots.volume_root.try_clone().map_err(map_io)?,
            roots.program_files.try_clone().map_err(map_io)?,
            roots.nextfo.try_clone().map_err(map_io)?,
            images.try_clone().map_err(map_io)?,
            roots.lease.try_clone().map_err(map_io)?,
        ];
        let file = match create_relative(
            &generation,
            &file_ancestry,
            CreateSpec {
                component: "nextfo-cli.exe",
                directory: false,
                desired_access: FILE_READ_DATA
                    | FILE_WRITE_DATA
                    | FILE_APPEND_DATA
                    | FILE_READ_ATTRIBUTES
                    | READ_CONTROL
                    | SYNCHRONIZE,
                share_access: STAGED_IMAGE_SHARE,
                security_descriptor: roots.security.descriptor(),
                cancellation,
            },
        )? {
            CreateOutcome::Created(file) => {
                *effect = StageImageEffect::MayRemain;
                file
            }
            CreateOutcome::AlreadyExists => {
                return Err(ProtectedStorageError::ExistingStateRequiresReview)
            }
            CreateOutcome::ReparseRefused => return Err(ProtectedStorageError::UnsafeNamespace),
        };
        roots
            .security
            .verify_child(&file, &roots.volume_root, false)?;
        Ok((generation, file))
    })();
    let (generation, file) = result.map_err(|error| {
        if matches!(
            error,
            ProtectedStorageError::PendingUnknown | ProtectedStorageError::CreationMayRemain(_)
        ) {
            *effect = StageImageEffect::MayRemain;
        }
        stage_failure(error, *effect, stage_journal_status(error))
    })?;
    copy_service_image_bytes(source, &file, binding.length, binding.sha256, cancellation).map_err(
        |kind| {
            stage_failure_kind(
                kind,
                StageImageEffect::MayRemain,
                StageImageJournalStatus::IntentRecorded,
            )
        },
    )?;
    let ImageStageRoots {
        volume_root,
        program_files,
        program_files_path,
        nextfo,
        images,
        lease: _lease,
        security,
    } = roots;
    let images = images.expect("images directory remains owned");
    Ok(StagedImageFiles {
        generation: binding.generation.clone(),
        sha256: binding.sha256,
        length: binding.length,
        file_state: StagedImageFileState::Writer(file),
        _generation: generation,
        _images: images,
        _nextfo: nextfo,
        _program_files: program_files,
        _volume_root: volume_root,
        _lease,
        _security: security,
        _program_files_path: program_files_path,
    })
}

fn map_write_result<T>(
    result: Result<T, JournalError>,
    state: &Rc<Mutex<ProtectedState>>,
    admission: &mut crate::windows_nt_request::Admission<'_>,
) -> Result<T, ProtectedStorageError> {
    match result {
        Ok(value) => Ok(value),
        Err(JournalError::UnknownOutcome) => {
            PROTECTED_MUTATION_UNKNOWN.store(true, Ordering::SeqCst);
            admission.mark_pending();
            let _retained_state = Box::into_raw(Box::new(Rc::clone(state)));
            Err(ProtectedStorageError::PendingUnknown)
        }
        Err(JournalError::Cancelled) => Err(ProtectedStorageError::Cancelled),
        Err(error) => Err(ProtectedStorageError::Journal(error)),
    }
}

#[cfg(feature = "protected-transaction-storage")]
fn map_recovery_write_result<T>(
    result: Result<T, JournalError>,
    state: &Rc<Mutex<ProtectedRecoveryState>>,
    admission: &mut crate::windows_nt_request::Admission<'_>,
) -> Result<T, ProtectedStorageError> {
    match result {
        Ok(value) => Ok(value),
        Err(JournalError::UnknownOutcome) => {
            PROTECTED_MUTATION_UNKNOWN.store(true, Ordering::SeqCst);
            admission.mark_pending();
            let _retained_state = Box::into_raw(Box::new(Rc::clone(state)));
            Err(ProtectedStorageError::PendingUnknown)
        }
        Err(JournalError::Cancelled) => Err(ProtectedStorageError::Cancelled),
        Err(error) => Err(ProtectedStorageError::Journal(error)),
    }
}

fn map_state_lock<T>(error: std::sync::TryLockError<T>) -> ProtectedStorageError {
    match error {
        TryLockError::WouldBlock | TryLockError::Poisoned(_) => ProtectedStorageError::Busy,
    }
}

fn map_io(_: std::io::Error) -> ProtectedStorageError {
    ProtectedStorageError::UnsupportedObservation
}

#[cfg(feature = "protected-image-staging")]
fn stage_failure(
    error: ProtectedStorageError,
    effect: StageImageEffect,
    journal: StageImageJournalStatus,
) -> StageImageFailure {
    stage_failure_kind(stage_storage_kind(error), effect, journal)
}

#[cfg(feature = "protected-image-staging")]
fn stage_storage_kind(error: ProtectedStorageError) -> StageImageFailureKind {
    match error {
        ProtectedStorageError::ActorUnavailable => StageImageFailureKind::ActorUnavailable,
        ProtectedStorageError::ActorRejected => StageImageFailureKind::ActorRejected,
        ProtectedStorageError::Cancelled => StageImageFailureKind::Cancelled,
        ProtectedStorageError::Busy => StageImageFailureKind::Busy,
        ProtectedStorageError::PendingUnknown
        | ProtectedStorageError::CreationMayRemain(BootstrapFailure::PendingUnknown) => {
            StageImageFailureKind::PendingUnknown
        }
        ProtectedStorageError::UnsupportedAnchor => StageImageFailureKind::UnsupportedAnchor,
        ProtectedStorageError::UnsupportedObservation => {
            StageImageFailureKind::UnsupportedObservation
        }
        ProtectedStorageError::UnsafeNamespace
        | ProtectedStorageError::CreationMayRemain(BootstrapFailure::UnsafeNamespace) => {
            StageImageFailureKind::UnsafeNamespace
        }
        ProtectedStorageError::ExistingStateRequiresReview => StageImageFailureKind::AlreadyExists,
        ProtectedStorageError::Journal(_) => StageImageFailureKind::Journal,
        ProtectedStorageError::CreationMayRemain(_) => StageImageFailureKind::IoFailure,
        ProtectedStorageError::ManifestUnauthenticated => {
            StageImageFailureKind::ManifestUnauthenticated
        }
    }
}

#[cfg(feature = "protected-image-staging")]
fn map_stage_open_child(error: OpenChildError) -> StageImageFailureKind {
    match error {
        OpenChildError::Busy => StageImageFailureKind::Busy,
        OpenChildError::PendingUnknown => StageImageFailureKind::PendingUnknown,
        OpenChildError::UnsupportedObservation => StageImageFailureKind::UnsupportedObservation,
        OpenChildError::OpenFailed => StageImageFailureKind::IoFailure,
        OpenChildError::InvalidComponent
        | OpenChildError::RootNotDirectory
        | OpenChildError::RootReparsePoint
        | OpenChildError::UnexpectedCompletion
        | OpenChildError::ChildReparsePoint
        | OpenChildError::UnexpectedChildKind => StageImageFailureKind::UnsafeNamespace,
    }
}

#[cfg(feature = "protected-image-staging")]
fn read_file_at(
    file: &File,
    mut offset: u64,
    buffer: &mut [u8],
) -> Result<(), StageImageFailureKind> {
    let mut filled = 0;
    while filled < buffer.len() {
        let count = file
            .seek_read(&mut buffer[filled..], offset)
            .map_err(|_| StageImageFailureKind::IoFailure)?;
        if count == 0 {
            return Err(StageImageFailureKind::SourceMismatch);
        }
        filled += count;
        offset = offset
            .checked_add(count as u64)
            .ok_or(StageImageFailureKind::IoFailure)?;
    }
    Ok(())
}

#[cfg(feature = "protected-image-staging")]
fn hash_file_at_offsets(
    file: &File,
    length: u64,
    cancellation: &CancellationToken,
) -> Result<[u8; 32], StageImageFailureKind> {
    if length == 0 || length > MAX_SERVICE_IMAGE_BYTES {
        return Err(StageImageFailureKind::SourceMismatch);
    }
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; IMAGE_COPY_CHUNK_BYTES];
    let mut offset = 0u64;
    while offset < length {
        cancellation
            .check()
            .map_err(|_| StageImageFailureKind::Cancelled)?;
        let take = usize::try_from((length - offset).min(buffer.len() as u64))
            .map_err(|_| StageImageFailureKind::IoFailure)?;
        read_file_at(file, offset, &mut buffer[..take])?;
        hasher.update(&buffer[..take]);
        offset = offset
            .checked_add(take as u64)
            .ok_or(StageImageFailureKind::IoFailure)?;
    }
    check_image_end(file, length)?;
    Ok(hasher.finalize().into())
}

/// Copy one already-open source file into an already-created empty destination
/// handle, checking both source and destination bytes against the journal-bound
/// identity. Windows `seek_read`/`seek_write` update the supplied handles'
/// file positions. A failure after writing begins leaves the destination for
/// explicit later reconciliation; this helper never truncates or cleans it.
#[cfg(feature = "protected-image-staging")]
pub(crate) fn copy_service_image_bytes(
    source: &File,
    destination: &File,
    expected_length: u64,
    expected_sha256: [u8; 32],
    cancellation: &CancellationToken,
) -> Result<(), StageImageFailureKind> {
    if expected_length == 0 || expected_length > MAX_SERVICE_IMAGE_BYTES {
        return Err(StageImageFailureKind::SourceMismatch);
    }
    cancellation
        .check()
        .map_err(|_| StageImageFailureKind::Cancelled)?;
    let source_length = source
        .metadata()
        .map_err(|_| StageImageFailureKind::IoFailure)?
        .len();
    if source_length != expected_length {
        return Err(StageImageFailureKind::SourceMismatch);
    }
    if destination
        .metadata()
        .map_err(|_| StageImageFailureKind::IoFailure)?
        .len()
        != 0
    {
        return Err(StageImageFailureKind::AlreadyExists);
    }

    copy_source_chunks(
        source,
        destination,
        expected_length,
        expected_sha256,
        || {
            cancellation
                .check()
                .map_err(|_| StageImageFailureKind::Cancelled)
        },
    )?;
    destination
        .sync_all()
        .map_err(|_| StageImageFailureKind::IoFailure)?;
    if destination
        .metadata()
        .map_err(|_| StageImageFailureKind::IoFailure)?
        .len()
        != expected_length
        || hash_file_at_offsets(destination, expected_length, cancellation)? != expected_sha256
    {
        return Err(StageImageFailureKind::SourceMismatch);
    }
    Ok(())
}

#[cfg(feature = "protected-image-staging")]
fn copy_source_chunks(
    source: &File,
    destination: &File,
    expected_length: u64,
    expected_sha256: [u8; 32],
    mut check_cancelled: impl FnMut() -> Result<(), StageImageFailureKind>,
) -> Result<(), StageImageFailureKind> {
    let mut source_hash = Sha256::new();
    let mut buffer = vec![0u8; IMAGE_COPY_CHUNK_BYTES];
    let mut offset = 0u64;
    while offset < expected_length {
        check_cancelled()?;
        let take = usize::try_from((expected_length - offset).min(buffer.len() as u64))
            .map_err(|_| StageImageFailureKind::IoFailure)?;
        read_file_at(source, offset, &mut buffer[..take])?;
        source_hash.update(&buffer[..take]);

        let mut written = 0usize;
        while written < take {
            check_cancelled()?;
            let count = destination
                .seek_write(&buffer[written..take], offset + written as u64)
                .map_err(|_| StageImageFailureKind::IoFailure)?;
            if count == 0 {
                return Err(StageImageFailureKind::IoFailure);
            }
            written += count;
        }
        offset = offset
            .checked_add(take as u64)
            .ok_or(StageImageFailureKind::IoFailure)?;
    }
    if <[u8; 32]>::from(source_hash.finalize()) != expected_sha256 {
        return Err(StageImageFailureKind::SourceMismatch);
    }
    check_image_end(source, expected_length)
}

#[cfg(feature = "protected-image-staging")]
fn check_image_end(file: &File, expected_length: u64) -> Result<(), StageImageFailureKind> {
    if file
        .metadata()
        .map_err(|_| StageImageFailureKind::IoFailure)?
        .len()
        != expected_length
    {
        return Err(StageImageFailureKind::SourceMismatch);
    }
    let mut extra = [0u8; 1];
    if file
        .seek_read(&mut extra, expected_length)
        .map_err(|_| StageImageFailureKind::IoFailure)?
        != 0
    {
        return Err(StageImageFailureKind::SourceMismatch);
    }
    Ok(())
}

fn validate_new_regular_file(
    file: &File,
    volume_reference: &File,
    role: NamespaceRole,
) -> Result<(), ProtectedStorageError> {
    let _admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
    let facts = observe_handle(file).map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    validate_handle_facts(&facts, volume_reference, false, Some(1))?;
    let security =
        observe_handle_security(file).map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    validate_namespace_security(&security, role)
}

fn validate_existing_regular_file(
    file: &File,
    volume_reference: &File,
    role: NamespaceRole,
) -> Result<(), ProtectedStorageError> {
    validate_new_regular_file(file, volume_reference, role)
}

fn trusted_sid(sid: &SidBytes) -> bool {
    matches!(
        sid.as_bytes(),
        SYSTEM_SID | ADMINISTRATORS_SID | TRUSTED_INSTALLER_SID
    )
}

#[derive(Clone, Copy)]
enum NamespaceRole {
    VolumeRoot,
    ProgramData,
    #[cfg(feature = "protected-image-staging")]
    ProgramFiles,
    ApplicationDirectory,
    TransactionsLeaf,
    RegularFile,
}

fn validate_namespace_security(
    facts: &HandleSecurityFacts<'_>,
    role: NamespaceRole,
) -> Result<(), ProtectedStorageError> {
    let owner = facts
        .owner()
        .ok_or(ProtectedStorageError::UnsafeNamespace)?;
    if !trusted_sid(owner) {
        return Err(ProtectedStorageError::UnsafeNamespace);
    }
    let dacl = facts.dacl();
    if matches!(dacl.state(), DaclState::Absent | DaclState::Null) {
        return Err(ProtectedStorageError::UnsafeNamespace);
    }
    if matches!(
        role,
        NamespaceRole::TransactionsLeaf | NamespaceRole::RegularFile
    ) && !facts.dacl_protected()
    {
        return Err(ProtectedStorageError::UnsafeNamespace);
    }
    let mut system_full_control = false;
    for ace in dacl.aces() {
        let trustee = ace.trustee();
        if ace.kind() == AccessAceKind::Allow
            && ace.flags() & (INHERIT_ONLY_ACE as u8) == 0
            && trustee.as_bytes() == SYSTEM_SID
            && (ace.mask() & GENERIC_ALL != 0
                || ace.mask() & FILE_ALL_ACCESS_MASK == FILE_ALL_ACCESS_MASK)
        {
            system_full_control = true;
        }
        let disallowed = match role {
            NamespaceRole::VolumeRoot | NamespaceRole::ProgramData => DANGEROUS_NAMESPACE_WRITE,
            #[cfg(feature = "protected-image-staging")]
            NamespaceRole::ProgramFiles => DANGEROUS_NAMESPACE_WRITE,
            NamespaceRole::ApplicationDirectory | NamespaceRole::TransactionsLeaf => {
                DANGEROUS_DIRECTORY_NAMESPACE_WRITE
            }
            NamespaceRole::RegularFile => DANGEROUS_FILE_NAMESPACE_WRITE,
        };
        if !trusted_sid(trustee)
            && ace.flags() & (INHERIT_ONLY_ACE as u8) == 0
            && ace.kind() == AccessAceKind::Allow
            && ace.mask() & disallowed != 0
        {
            return Err(ProtectedStorageError::UnsafeNamespace);
        }
    }
    if !system_full_control {
        return Err(ProtectedStorageError::UnsafeNamespace);
    }
    Ok(())
}

fn map_admission(error: AdmissionError) -> ProtectedStorageError {
    match error {
        AdmissionError::Busy => ProtectedStorageError::Busy,
        AdmissionError::PendingUnknown => ProtectedStorageError::PendingUnknown,
    }
}

#[derive(Debug)]
enum CreateOutcome {
    Created(File),
    AlreadyExists,
    ReparseRefused,
}

struct CreateSpec<'a> {
    component: &'a str,
    directory: bool,
    desired_access: u32,
    share_access: u32,
    security_descriptor: Option<&'a [u8]>,
    cancellation: &'a CancellationToken,
}

fn create_relative(
    parent: &File,
    retained_ancestry: &[File],
    spec: CreateSpec<'_>,
) -> Result<CreateOutcome, ProtectedStorageError> {
    let CreateSpec {
        component,
        directory,
        desired_access,
        share_access,
        security_descriptor,
        cancellation,
    } = spec;
    cancellation.check()?;
    let mut admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
    let root_guard = parent
        .try_clone()
        .map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    let retained_handles = retained_ancestry
        .iter()
        .map(|file| {
            file.try_clone()
                .map_err(|_| ProtectedStorageError::UnsupportedObservation)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let name: Vec<u16> = component.encode_utf16().collect();
    if name.is_empty() || name.len() > 255 || name.contains(&0) {
        return Err(ProtectedStorageError::UnsupportedAnchor);
    }
    let request = Box::new(NtCreateRequest::new(
        root_guard,
        retained_handles,
        name,
        security_descriptor,
        OBJ_DONT_REPARSE,
    ));
    cancellation.check()?;
    issue_nt_create_file(
        request,
        &mut admission,
        NtCreateParameters {
            desired_access,
            file_attributes: if directory {
                FILE_ATTRIBUTE_DIRECTORY
            } else {
                0
            },
            share_access,
            disposition: FILE_CREATE,
            create_options: (if directory {
                FILE_DIRECTORY_FILE
            } else {
                FILE_NON_DIRECTORY_FILE
            }) | FILE_SYNCHRONOUS_IO_NONALERT,
        },
        ProtectedStorageError::UnsupportedAnchor,
        ProtectedStorageError::CreationMayRemain(BootstrapFailure::PendingUnknown),
        |mut request, status| {
            if status == STATUS_OBJECT_NAME_COLLISION {
                return Ok(CreateOutcome::AlreadyExists);
            }
            if status == STATUS_REPARSE_POINT_ENCOUNTERED {
                return Ok(CreateOutcome::ReparseRefused);
            }
            if status < 0 {
                return Err(ProtectedStorageError::UnsupportedAnchor);
            }
            let information = request.io_information();
            let raw = request.take_output_handle();
            if raw.is_null() || raw == INVALID_HANDLE_VALUE {
                return Err(ProtectedStorageError::CreationMayRemain(
                    BootstrapFailure::UnsupportedObservation,
                ));
            }
            // SAFETY: successful NtCreateFile returned this uniquely owned
            // handle. Wrap before checking completion details so every path
            // has exactly one Rust owner.
            let file = unsafe { File::from_raw_handle(raw as RawHandle) };
            drop(request);
            if status != STATUS_SUCCESS || information != FILE_CREATED_INFO {
                drop(file);
                return Err(ProtectedStorageError::CreationMayRemain(
                    BootstrapFailure::UnsupportedObservation,
                ));
            }
            Ok(CreateOutcome::Created(file))
        },
    )
}

fn open_existing_directory(
    parent: &File,
    component: &std::ffi::OsStr,
    retained_ancestry: &[File],
    volume_reference: &File,
    role: NamespaceRole,
    cancellation: &CancellationToken,
) -> Result<File, ProtectedStorageError> {
    open_existing_directory_with_access(
        parent,
        component,
        retained_ancestry,
        volume_reference,
        role,
        cancellation,
        0,
    )
}

fn open_existing_directory_with_access(
    parent: &File,
    component: &std::ffi::OsStr,
    retained_ancestry: &[File],
    volume_reference: &File,
    role: NamespaceRole,
    cancellation: &CancellationToken,
    extra_access: u32,
) -> Result<File, ProtectedStorageError> {
    cancellation.check()?;
    let file = open_existing_file_with_access(
        parent,
        component,
        ExpectedChildKind::Directory,
        FILE_LIST_DIRECTORY
            | FILE_TRAVERSE
            | FILE_READ_ATTRIBUTES
            | READ_CONTROL
            | SYNCHRONIZE
            | extra_access,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
        retained_ancestry,
    )
    .map_err(map_open_child)?;
    cancellation.check()?;
    let _admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
    let facts = observe_handle(&file).map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    validate_handle_facts(&facts, volume_reference, true, None)?;
    let security = observe_handle_security(&file)
        .map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    validate_namespace_security(&security, role)?;
    for ancestor in retained_ancestry {
        let ancestor_facts =
            observe_handle(ancestor).map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
        if !facts.same_volume_as(&ancestor_facts) {
            return Err(ProtectedStorageError::UnsupportedObservation);
        }
    }
    Ok(file)
}

fn open_or_create_directory(
    parent: &File,
    component: &str,
    retained_ancestry: &[File],
    volume_reference: &File,
    descriptor: &[u8],
    role: NamespaceRole,
    cancellation: &CancellationToken,
) -> Result<(File, bool), ProtectedStorageError> {
    let created = create_relative(
        parent,
        retained_ancestry,
        CreateSpec {
            component,
            directory: true,
            desired_access: FILE_LIST_DIRECTORY
                | FILE_TRAVERSE
                | FILE_READ_ATTRIBUTES
                | READ_CONTROL
                | SYNCHRONIZE,
            share_access: FILE_SHARE_READ | FILE_SHARE_WRITE,
            security_descriptor: Some(descriptor),
            cancellation,
        },
    )?;
    let (file, created_here) = match created {
        CreateOutcome::Created(file) => (file, true),
        CreateOutcome::AlreadyExists => {
            return open_existing_directory(
                parent,
                std::ffi::OsStr::new(component),
                retained_ancestry,
                volume_reference,
                role,
                cancellation,
            )
            .map(|file| (file, false));
        }
        CreateOutcome::ReparseRefused => return Err(ProtectedStorageError::UnsafeNamespace),
    };
    let verified = (|| {
        cancellation.check()?;
        let _admission = NATIVE_ADMISSION
            .try_enter()
            .map_err(map_admission)
            .map_err(|error| ProtectedStorageError::CreationMayRemain(bootstrap_failure(error)))?;
        let facts = observe_handle(&file)
            .map_err(|_| ProtectedStorageError::UnsupportedObservation)
            .map_err(|error| ProtectedStorageError::CreationMayRemain(bootstrap_failure(error)))?;
        validate_handle_facts(&facts, volume_reference, true, None)
            .map_err(|error| ProtectedStorageError::CreationMayRemain(bootstrap_failure(error)))?;
        let security = observe_handle_security(&file)
            .map_err(|_| ProtectedStorageError::UnsupportedObservation)
            .map_err(|error| ProtectedStorageError::CreationMayRemain(bootstrap_failure(error)))?;
        validate_namespace_security(&security, role)
            .map_err(|error| ProtectedStorageError::CreationMayRemain(bootstrap_failure(error)))
    })();
    verified?;
    Ok((file, created_here))
}

fn map_open_child(error: OpenChildError) -> ProtectedStorageError {
    match error {
        OpenChildError::Busy => ProtectedStorageError::Busy,
        OpenChildError::PendingUnknown => ProtectedStorageError::PendingUnknown,
        OpenChildError::OpenFailed => ProtectedStorageError::ExistingStateRequiresReview,
        _ => ProtectedStorageError::UnsafeNamespace,
    }
}

fn validate_handle_facts(
    facts: &HandleFacts<'_>,
    volume_reference: &File,
    expect_directory: bool,
    expected_links: Option<u32>,
) -> Result<(), ProtectedStorageError> {
    if facts.is_reparse_point() || facts.is_directory() != expect_directory {
        return Err(ProtectedStorageError::UnsafeNamespace);
    }
    let reference = observe_handle(volume_reference)
        .map_err(|_| ProtectedStorageError::UnsupportedObservation)?;
    if !facts.same_volume_as(&reference)
        || expected_links.is_some_and(|links| facts.link_count() != links)
    {
        return Err(ProtectedStorageError::UnsafeNamespace);
    }
    Ok(())
}

fn create_security_descriptor(
    protected: bool,
    cancellation: &CancellationToken,
) -> Result<Vec<u8>, ProtectedStorageError> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::{
        GetSecurityDescriptorControl, GetSecurityDescriptorLength, IsValidSecurityDescriptor,
        SE_DACL_PROTECTED, SE_SELF_RELATIVE,
    };

    let mut sddl: Vec<u16> = format!(
        "O:SYG:SYD:{}(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464)",
        if protected { "P" } else { "" }
    )
    .encode_utf16()
    .collect();
    sddl.push(0);
    cancellation.check()?;
    let mut descriptor = null_mut();
    let converted = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        )
    };
    if converted == 0 || descriptor.is_null() {
        return Err(ProtectedStorageError::UnsafeNamespace);
    }
    let valid = unsafe { IsValidSecurityDescriptor(descriptor) != 0 };
    if !valid {
        let _ = unsafe { LocalFree(descriptor.cast()) };
        return Err(ProtectedStorageError::UnsafeNamespace);
    }
    let mut control = 0u16;
    let mut revision = 0u32;
    if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0
        || control & SE_SELF_RELATIVE == 0
        || (protected && control & SE_DACL_PROTECTED == 0)
    {
        let _ = unsafe { LocalFree(descriptor.cast()) };
        return Err(ProtectedStorageError::UnsafeNamespace);
    }
    let length = unsafe { GetSecurityDescriptorLength(descriptor) } as usize;
    if length == 0 || length > 65_536 {
        let _ = unsafe { LocalFree(descriptor.cast()) };
        return Err(ProtectedStorageError::UnsafeNamespace);
    }
    let bytes = unsafe { std::slice::from_raw_parts(descriptor.cast::<u8>(), length) }.to_vec();
    let released = unsafe { LocalFree(descriptor.cast()).is_null() };
    if !released {
        // The API did not confirm release. Deliberately do not retry or claim
        // that the allocation was reclaimed.
        return Err(ProtectedStorageError::UnsupportedObservation);
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows_nt_request::{NATIVE_ADMISSION, NATIVE_TEST_LOCK};
    use std::cell::Cell;
    use std::fs;
    use std::io::Write;
    use std::sync::atomic::AtomicU64;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateSymbolicLinkW, SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE,
        SYMBOLIC_LINK_FLAG_DIRECTORY,
    };

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn stage_existing_open_failures_are_not_misreported_as_collisions() {
        assert_eq!(
            map_stage_open_child(OpenChildError::OpenFailed),
            StageImageFailureKind::IoFailure
        );
        assert_eq!(
            map_stage_open_child(OpenChildError::Busy),
            StageImageFailureKind::Busy
        );
        assert_eq!(
            map_stage_open_child(OpenChildError::PendingUnknown),
            StageImageFailureKind::PendingUnknown
        );
        assert_eq!(
            map_stage_open_child(OpenChildError::ChildReparsePoint),
            StageImageFailureKind::UnsafeNamespace
        );
    }

    static NEXT_SANDBOX: AtomicU64 = AtomicU64::new(0);

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn image_copy_checks_bytes_across_chunk_boundaries_and_requires_readback() {
        use std::io::{Seek, SeekFrom};

        // Independent SHA-256 vector for two complete 64 KiB chunks and one byte.
        const DIGEST: [u8; 32] = [
            0x5f, 0xf9, 0x07, 0x1a, 0xb8, 0xd4, 0x36, 0xf7, 0x08, 0x77, 0x95, 0x3e, 0x8d, 0x2c,
            0x6c, 0x6a, 0x73, 0xd1, 0x62, 0xd9, 0x61, 0xe0, 0x44, 0x53, 0x88, 0xc9, 0x29, 0x66,
            0xd0, 0x67, 0x73, 0xd3,
        ];
        let original: Vec<u8> = (0..131_073).map(|i| ((i * 17 + 11) % 251) as u8).collect();
        let mut changed = original.clone();
        *changed.last_mut().unwrap() ^= 0x80;
        let mut extended = original.clone();
        extended.push(0);
        let mismatch = Err(StageImageFailureKind::SourceMismatch);
        for (bytes, can_read_back, expected) in [
            (&original[..], true, Ok(())),
            (&changed, true, mismatch),
            (&original[..original.len() - 1], true, mismatch),
            (&extended, true, mismatch),
            (&original, false, Err(StageImageFailureKind::IoFailure)),
        ] {
            let mut sandbox = OwnedSandbox::new();
            let source_path = sandbox.path("member.bin");
            let dest_path = sandbox.path("staged.bin");
            fs::write(&source_path, bytes).unwrap();
            sandbox.remember_file(source_path.clone());
            let mut source = File::open(source_path).unwrap();
            source.seek(SeekFrom::Start(173)).unwrap();
            let dest = fs::OpenOptions::new()
                .read(can_read_back)
                .write(true)
                .create_new(true)
                .open(&dest_path)
                .unwrap();
            sandbox.remember_file(dest_path.clone());
            let result = copy_service_image_bytes(
                &source,
                &dest,
                original.len() as u64,
                DIGEST,
                &CancellationToken::default(),
            );
            assert_eq!(result, expected);
            if expected.is_ok() {
                drop(dest);
                assert_eq!(fs::read(dest_path).unwrap(), original);
            }
        }
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn production_stage_flow_orders_intent_effect_and_result_fail_closed() {
        struct FakeJournal {
            events: std::rc::Rc<std::cell::RefCell<Vec<&'static str>>>,
            cancelled: bool,
            cancel_after_intent: bool,
            fail_intent: bool,
            fail_result: bool,
            results: Vec<OperationResult>,
        }

        impl StageJournalPort for FakeJournal {
            type Receipt = ();

            fn is_cancelled(&self) -> bool {
                self.cancelled
            }

            fn record_stage_intent(&mut self) -> Result<Self::Receipt, StageImageFailure> {
                self.events.borrow_mut().push("intent");
                if self.fail_intent {
                    return Err(stage_failure_kind(
                        StageImageFailureKind::Journal,
                        StageImageEffect::NoImageMutation,
                        StageImageJournalStatus::NotStarted,
                    ));
                }
                self.cancelled |= self.cancel_after_intent;
                Ok(())
            }

            fn record_stage_result(
                &mut self,
                _: Self::Receipt,
                result: OperationResult,
            ) -> Result<(), StageImageFailure> {
                self.events.borrow_mut().push("result");
                self.results.push(result);
                if self.fail_result {
                    return Err(stage_failure_kind(
                        StageImageFailureKind::Journal,
                        StageImageEffect::MayRemain,
                        StageImageJournalStatus::ResultUnknown,
                    ));
                }
                Ok(())
            }
        }

        let fresh = || FakeJournal {
            events: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
            cancelled: false,
            cancel_after_intent: false,
            fail_intent: false,
            fail_result: false,
            results: Vec::new(),
        };

        let mut before = fresh();
        before.cancelled = true;
        let effect_calls = Cell::new(0);
        assert_eq!(
            run_stage_flow(&mut before, || {
                effect_calls.set(effect_calls.get() + 1);
                Ok(())
            })
            .unwrap_err()
            .journal,
            StageImageJournalStatus::NotStarted
        );
        assert!(before.events.borrow().is_empty());
        assert_eq!(effect_calls.get(), 0);

        let mut intent_failure = fresh();
        intent_failure.fail_intent = true;
        let error = run_stage_flow(&mut intent_failure, || {
            effect_calls.set(effect_calls.get() + 1);
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.journal, StageImageJournalStatus::NotStarted);
        assert_eq!(*intent_failure.events.borrow(), ["intent"]);
        assert_eq!(effect_calls.get(), 0);

        let mut cancelled_after_intent = fresh();
        cancelled_after_intent.cancel_after_intent = true;
        let error = run_stage_flow(&mut cancelled_after_intent, || {
            effect_calls.set(effect_calls.get() + 1);
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.kind, StageImageFailureKind::Cancelled);
        assert_eq!(error.journal, StageImageJournalStatus::ResultRecorded);
        assert_eq!(
            *cancelled_after_intent.events.borrow(),
            ["intent", "result"]
        );
        assert_eq!(cancelled_after_intent.results, [OperationResult::Failed]);
        assert_eq!(effect_calls.get(), 0);

        let mut successful = fresh();
        let successful_events = successful.events.clone();
        assert_eq!(
            run_stage_flow(&mut successful, || {
                effect_calls.set(effect_calls.get() + 1);
                successful_events.borrow_mut().push("effect");
                Ok(7)
            }),
            Ok(7)
        );
        assert_eq!(*successful.events.borrow(), ["intent", "effect", "result"]);
        assert_eq!(successful.results, [OperationResult::Confirmed]);

        let mut known_failure = fresh();
        let known_events = known_failure.events.clone();
        let error = run_stage_flow(&mut known_failure, || -> Result<(), StageImageFailure> {
            known_events.borrow_mut().push("effect");
            Err(stage_failure_kind(
                StageImageFailureKind::IoFailure,
                StageImageEffect::NoImageMutation,
                StageImageJournalStatus::IntentRecorded,
            ))
        })
        .unwrap_err();
        assert_eq!(error.kind, StageImageFailureKind::IoFailure);
        assert_eq!(error.journal, StageImageJournalStatus::ResultRecorded);
        assert_eq!(known_failure.results, [OperationResult::Failed]);

        let mut uncertain_failure = fresh();
        let uncertain_events = uncertain_failure.events.clone();
        let error = run_stage_flow(
            &mut uncertain_failure,
            || -> Result<(), StageImageFailure> {
                uncertain_events.borrow_mut().push("effect");
                Err(stage_failure_kind(
                    StageImageFailureKind::IoFailure,
                    StageImageEffect::MayRemain,
                    StageImageJournalStatus::IntentRecorded,
                ))
            },
        )
        .unwrap_err();
        assert_eq!(error.journal, StageImageJournalStatus::ResultRecorded);
        assert_eq!(uncertain_failure.results, [OperationResult::Unknown]);

        let mut result_failure = fresh();
        result_failure.fail_result = true;
        let result_events = result_failure.events.clone();
        let error = run_stage_flow(&mut result_failure, || -> Result<(), StageImageFailure> {
            result_events.borrow_mut().push("effect");
            Err(stage_failure_kind(
                StageImageFailureKind::SourceMismatch,
                StageImageEffect::MayRemain,
                StageImageJournalStatus::IntentRecorded,
            ))
        })
        .unwrap_err();
        assert_eq!(error.kind, StageImageFailureKind::SourceMismatch);
        assert_eq!(error.journal, StageImageJournalStatus::ResultUnknown);
        assert_eq!(result_failure.results, [OperationResult::Unknown]);
        assert_eq!(effect_calls.get(), 1);
    }

    #[cfg(feature = "protected-image-staging")]
    struct TempJournal(Journal);
    #[cfg(feature = "protected-image-staging")]
    impl StageJournalPort for TempJournal {
        type Receipt = IntentReceipt;

        fn is_cancelled(&self) -> bool {
            false
        }

        fn record_stage_intent(&mut self) -> Result<Self::Receipt, StageImageFailure> {
            Ok(self
                .0
                .record_intent(Operation::StageImage)
                .expect("fresh stage intent"))
        }

        fn record_stage_result(
            &mut self,
            receipt: Self::Receipt,
            result: OperationResult,
        ) -> Result<(), StageImageFailure> {
            self.0.record_result(receipt, result).map_err(|error| {
                stage_failure(
                    ProtectedStorageError::Journal(error),
                    StageImageEffect::MayRemain,
                    StageImageJournalStatus::ResultUnknown,
                )
            })
        }
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn switch_intent_requires_a_confirmed_stop_and_cannot_be_repeated() {
        use crate::journal::tests::{scope, scoped_manifest};
        use crate::journal::{AttemptId, RecoveryStatus};

        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        for (stop_result, expected) in [
            (None, (4, RecoveryStatus::RecordedConfirmations)),
            (Some(false), (5, RecoveryStatus::PendingIntent)),
            (Some(true), (8, RecoveryStatus::RecordedConfirmations)),
        ] {
            let mut sandbox = OwnedSandbox::new();
            let writer = protected_writer_for_test(
                &mut sandbox,
                "switch",
                &scoped_manifest(),
                scope(AttemptId::new([85; 16]).unwrap()),
            );
            let stage = writer.record_intent(Operation::StageImage).unwrap();
            writer
                .record_result(stage, OperationResult::Confirmed)
                .unwrap();
            {
                let mut transition = writer.claim_image_transition_journal().unwrap();
                let barrier = transition
                    .record_intent(Operation::AcquireStartBarrier)
                    .unwrap();
                transition
                    .record_result(barrier, OperationResult::Confirmed)
                    .unwrap();
                if let Some(confirmed) = stop_result {
                    let stop = transition.record_intent(Operation::StopOldOwner).unwrap();
                    if confirmed {
                        transition
                            .record_result(stop, OperationResult::Confirmed)
                            .unwrap();
                        let switch = transition.record_intent(Operation::SwitchImage).unwrap();
                        transition
                            .record_result(switch, OperationResult::Confirmed)
                            .unwrap();
                    }
                }
                assert_eq!(
                    transition.record_intent(Operation::SwitchImage).err(),
                    Some(ProtectedStorageError::Journal(
                        JournalError::InvalidTransition
                    ))
                );
            }
            drop(writer);
            let snapshot = Journal::inspect(sandbox.path("switch.journal")).unwrap();
            assert_eq!((snapshot.record_count, snapshot.recovery), expected);
        }
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn protected_writer_refuses_out_of_order_intent_without_writing() {
        use crate::journal::tests::{scope, scoped_manifest};
        use crate::journal::AttemptId;

        // Pure order table: canonical sequence permitted, skips/repeats not.
        use Operation as Op;
        use ProtectedWritePhase as Phase;
        assert!(protected_write_permitted(Phase::Empty, Op::StageImage));
        assert!(protected_write_permitted(
            Phase::Empty,
            Op::AcquireStartBarrier
        ));
        assert!(!protected_write_permitted(Phase::Empty, Op::SwitchImage));
        assert!(!protected_write_permitted(
            Phase::StageConfirmed,
            Op::StopOldOwner
        ));
        assert!(!protected_write_permitted(Phase::Committed, Op::StageImage));
        assert!(!protected_write_permitted(
            Phase::Held,
            Op::AcquireStartBarrier
        ));
        assert_eq!(
            protected_write_phase_after_confirmed(Op::CommitImage),
            Phase::Committed
        );

        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let mut sandbox = OwnedSandbox::new();
        let writer = protected_writer_for_test(
            &mut sandbox,
            "order",
            &scoped_manifest(),
            scope(AttemptId::new([86; 16]).unwrap()),
        );
        // Out of order first: refused, nothing written, writer still usable.
        assert_eq!(
            writer.record_intent(Op::SwitchImage).err(),
            Some(ProtectedStorageError::Journal(
                JournalError::InvalidTransition
            ))
        );
        let stage = writer.record_intent(Op::StageImage).unwrap();
        writer
            .record_result(stage, OperationResult::Confirmed)
            .unwrap();
        assert_eq!(
            writer.record_intent(Op::StopOldOwner).err(),
            Some(ProtectedStorageError::Journal(
                JournalError::InvalidTransition
            ))
        );
        let barrier = writer.record_intent(Op::AcquireStartBarrier).unwrap();
        writer
            .record_result(barrier, OperationResult::Confirmed)
            .unwrap();
        drop(writer);
        let snapshot = Journal::inspect(sandbox.path("order.journal")).unwrap();
        assert_eq!(snapshot.record_count, 4);
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn restore_start_mode_requires_confirmed_switch_and_is_one_shot() {
        use crate::journal::tests::{scope, scoped_manifest};
        use crate::journal::{AttemptId, RecoveryStatus};

        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        for (switch_started, switch_result, records, recovery) in [
            (false, None, 6, RecoveryStatus::RecordedConfirmations),
            (true, None, 7, RecoveryStatus::PendingIntent),
            (
                true,
                Some(OperationResult::Confirmed),
                10,
                RecoveryStatus::RecordedConfirmations,
            ),
        ] {
            let mut sandbox = OwnedSandbox::new();
            let writer = protected_writer_for_test(
                &mut sandbox,
                "restore",
                &scoped_manifest(),
                scope(AttemptId::new([86; 16]).unwrap()),
            );
            let stage = writer.record_intent(Operation::StageImage).unwrap();
            writer
                .record_result(stage, OperationResult::Confirmed)
                .unwrap();
            {
                let mut transition = writer.claim_image_transition_journal().unwrap();
                for operation in [Operation::AcquireStartBarrier, Operation::StopOldOwner] {
                    let receipt = transition.record_intent(operation).unwrap();
                    transition
                        .record_result(receipt, OperationResult::Confirmed)
                        .unwrap();
                }
                if switch_started {
                    let switch = transition.record_intent(Operation::SwitchImage).unwrap();
                    if let Some(result) = switch_result {
                        transition.record_result(switch, result).unwrap();
                        let restore = transition
                            .record_intent(Operation::RestoreStartMode)
                            .unwrap();
                        transition
                            .record_result(restore, OperationResult::Confirmed)
                            .unwrap();
                    }
                }
                assert_eq!(
                    transition.record_intent(Operation::RestoreStartMode).err(),
                    Some(ProtectedStorageError::Journal(
                        JournalError::InvalidTransition
                    ))
                );
            }
            drop(writer);
            let snapshot = Journal::inspect(sandbox.path("restore.journal")).unwrap();
            assert_eq!(
                (snapshot.record_count, snapshot.recovery),
                (records, recovery)
            );
        }
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn start_request_is_admitted_only_after_restore_confirmation() {
        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let steps = [
            Operation::AcquireStartBarrier,
            Operation::StopOldOwner,
            Operation::SwitchImage,
            Operation::RestoreStartMode,
            Operation::RequestServiceStart,
        ];
        check_transition_prefixes(&steps, Operation::RequestServiceStart, &[8]);
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn health_can_follow_restore_or_confirmed_start_but_never_a_pending_request() {
        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let restored = [
            Operation::AcquireStartBarrier,
            Operation::StopOldOwner,
            Operation::SwitchImage,
            Operation::RestoreStartMode,
        ];
        for with_request in [false, true] {
            let mut steps = restored.to_vec();
            let mut allowed = vec![8];
            if with_request {
                steps.push(Operation::RequestServiceStart);
                allowed.push(10);
            }
            steps.push(Operation::CheckServiceHealth);
            check_transition_prefixes(&steps, Operation::CheckServiceHealth, &allowed);
        }
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn commit_is_allowed_once_after_health_on_either_start_path() {
        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        for with_request in [false, true] {
            let mut steps = vec![
                Operation::AcquireStartBarrier,
                Operation::StopOldOwner,
                Operation::SwitchImage,
                Operation::RestoreStartMode,
            ];
            if with_request {
                steps.push(Operation::RequestServiceStart);
            }
            steps.push(Operation::CheckServiceHealth);
            let health_confirmed = steps.len() * 2;
            steps.push(Operation::CommitImage);
            check_transition_prefixes(&steps, Operation::CommitImage, &[health_confirmed]);
        }
    }

    #[cfg(feature = "protected-image-staging")]
    fn check_transition_prefixes(steps: &[Operation], next: Operation, allowed: &[usize]) {
        use crate::journal::tests::{scope, scoped_manifest};
        use crate::journal::{AttemptId, RecoveryStatus};
        // Each cut is a durable prefix, including a pending intent for every step.
        for cut in 0..=steps.len() * 2 {
            let mut sandbox = OwnedSandbox::new();
            let writer = protected_writer_for_test(
                &mut sandbox,
                "start",
                &scoped_manifest(),
                scope(AttemptId::new([87; 16]).unwrap()),
            );
            let stage = writer.record_intent(Operation::StageImage).unwrap();
            writer
                .record_result(stage, OperationResult::Confirmed)
                .unwrap();
            let mut records = 2 + cut;
            {
                let mut transition = writer.claim_image_transition_journal().unwrap();
                for (index, &operation) in steps.iter().enumerate() {
                    if index * 2 == cut {
                        break;
                    }
                    let receipt = transition.record_intent(operation).unwrap();
                    if index * 2 + 1 == cut {
                        break;
                    }
                    transition
                        .record_result(receipt, OperationResult::Confirmed)
                        .unwrap();
                }
                let request = transition.record_intent(next);
                if allowed.contains(&cut) {
                    transition
                        .record_result(request.unwrap(), OperationResult::Confirmed)
                        .unwrap();
                    records += 2;
                } else {
                    assert_eq!(
                        request.err(),
                        Some(ProtectedStorageError::Journal(
                            JournalError::InvalidTransition
                        )),
                        "cut {cut}"
                    );
                }
            }
            drop(writer);
            let snapshot = Journal::inspect(sandbox.path("start.journal")).unwrap();
            assert_eq!(snapshot.record_count, records as u64);
            let expected = if cut % 2 == 0 {
                RecoveryStatus::RecordedConfirmations
            } else {
                RecoveryStatus::PendingIntent
            };
            assert_eq!(snapshot.recovery, expected);
        }
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn image_transition_claim_is_stage_scoped_ordered_and_one_shot() {
        use crate::journal::tests::{scope, scoped_manifest};
        use crate::journal::{AttemptId, RecoveryStatus};

        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let mut sandbox = OwnedSandbox::new();
        let manifest = scoped_manifest();
        let attempt = |value| {
            let mut bytes = [0; 16];
            bytes[15] = value;
            AttemptId::new(bytes).unwrap()
        };

        // A live writer with no confirmed StageImage prefix cannot claim the
        // transition. After a valid prefix, a single capability is minted.
        let writer =
            protected_writer_for_test(&mut sandbox, "one-shot", &manifest, scope(attempt(91)));
        assert_eq!(
            writer.claim_image_transition_journal().err(),
            Some(ProtectedStorageError::ExistingStateRequiresReview)
        );
        let stage = writer.record_intent(Operation::StageImage).unwrap();
        writer
            .record_result(stage, OperationResult::Confirmed)
            .unwrap();
        {
            let mut transition = writer.claim_image_transition_journal().unwrap();
            assert_eq!(
                writer.claim_image_transition_journal().err(),
                Some(ProtectedStorageError::ExistingStateRequiresReview)
            );
            assert_eq!(
                writer.record_intent(Operation::AcquireStartBarrier).err(),
                Some(ProtectedStorageError::ExistingStateRequiresReview)
            );
            assert_eq!(
                transition.record_intent(Operation::StopOldOwner).err(),
                Some(ProtectedStorageError::Journal(
                    JournalError::InvalidTransition
                ))
            );
        }
        assert_eq!(
            writer.claim_image_transition_journal().err(),
            Some(ProtectedStorageError::ExistingStateRequiresReview)
        );
        drop(writer);
        let snapshot = Journal::inspect(sandbox.path("one-shot.journal")).unwrap();
        assert_eq!(snapshot.record_count, 2);
        assert_eq!(snapshot.recovery, RecoveryStatus::RecordedConfirmations);

        // The capability permits exactly the ordered barrier/stop pair and
        // remains one-shot after it is dropped or reaches completion.
        let completed =
            protected_writer_for_test(&mut sandbox, "completed", &manifest, scope(attempt(92)));
        let stage = completed.record_intent(Operation::StageImage).unwrap();
        completed
            .record_result(stage, OperationResult::Confirmed)
            .unwrap();
        {
            let mut transition = completed.claim_image_transition_journal().unwrap();
            let barrier = transition
                .record_intent(Operation::AcquireStartBarrier)
                .unwrap();
            transition
                .record_result(barrier, OperationResult::Confirmed)
                .unwrap();
            let stop = transition.record_intent(Operation::StopOldOwner).unwrap();
            transition
                .record_result(stop, OperationResult::Confirmed)
                .unwrap();
        }
        assert_eq!(
            completed.record_intent(Operation::SwitchImage).err(),
            Some(ProtectedStorageError::ExistingStateRequiresReview)
        );
        drop(completed);
        let snapshot = Journal::inspect(sandbox.path("completed.journal")).unwrap();
        assert_eq!(snapshot.record_count, 6);
        assert_eq!(snapshot.recovery, RecoveryStatus::RecordedConfirmations);

        // A generic writer that already wrote the same confirmed operations
        // is not upgraded into the exclusive capability after the fact.
        let prewritten =
            protected_writer_for_test(&mut sandbox, "prewritten", &manifest, scope(attempt(93)));
        for operation in [
            Operation::StageImage,
            Operation::AcquireStartBarrier,
            Operation::StopOldOwner,
        ] {
            let receipt = prewritten.record_intent(operation).unwrap();
            prewritten
                .record_result(receipt, OperationResult::Confirmed)
                .unwrap();
        }
        assert_eq!(
            prewritten.claim_image_transition_journal().err(),
            Some(ProtectedStorageError::ExistingStateRequiresReview)
        );
        drop(prewritten);
        let snapshot = Journal::inspect(sandbox.path("prewritten.journal")).unwrap();
        assert_eq!(snapshot.record_count, 6);
        assert_eq!(snapshot.recovery, RecoveryStatus::RecordedConfirmations);
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn image_copy_rejects_a_source_append_after_the_first_chunk() {
        use crate::journal::tests::{scope, scoped_manifest};
        use crate::journal::{AttemptId, RecoveryStatus};

        let mut sandbox = OwnedSandbox::new();
        let source_path = sandbox.path("growing-member");
        let destination_path = sandbox.path("staged-prefix");
        let bytes = vec![0x56; IMAGE_COPY_CHUNK_BYTES + 1];
        let mut attempt = [0; 16];
        attempt[15] = 77;
        let attempt = AttemptId::new(attempt).unwrap();
        let mut manifest = scoped_manifest();
        for record in &mut manifest.records {
            if record.id == "new-installed" || record.id == "new-package" {
                let crate::ByteClaim::Observed(identity) = &mut record.bytes else {
                    panic!("expected fixture bytes");
                };
                identity.sha256 = format!("{:x}", Sha256::digest(&bytes));
                identity.length = bytes.len() as u64;
            }
            if record.id == "new-installed" {
                let dest = record.destination.as_mut().unwrap();
                dest.root = crate::RootClaim::ApprovedSymbol("ProgramFilesNextfo".into());
                dest.path = "images/677779434d6b9734e7e7dfa61c8b1272608cba26d19db4e9af6e238082afdad1/nextfo-cli.exe".into();
            }
        }
        let log = sandbox.path("journal");
        let mut writer = TempJournal(Journal::create(&log, &manifest, scope(attempt)).unwrap());
        sandbox.remember_file(log.clone());
        let binding = writer
            .0
            .service_image_binding(&manifest, &scope(attempt))
            .unwrap();
        fs::write(&source_path, &bytes).unwrap();
        sandbox.remember_file(source_path.clone());
        let source = File::open(&source_path).unwrap();
        let mut appender = fs::OpenOptions::new()
            .append(true)
            .open(&source_path)
            .unwrap();
        let mut appended = false;
        let result = run_stage_flow(&mut writer, || {
            let destination = fs::OpenOptions::new()
                .create_new(true)
                .read(true)
                .write(true)
                .open(&destination_path)
                .unwrap();
            sandbox.remember_file(destination_path.clone());
            copy_source_chunks(
                &source,
                &destination,
                binding.length,
                binding.sha256,
                || {
                    if !appended
                        && destination.metadata().unwrap().len() == IMAGE_COPY_CHUNK_BYTES as u64
                    {
                        appender.write_all(b"!").unwrap();
                        appended = true;
                    }
                    Ok(())
                },
            )
            .map_err(|kind| {
                stage_failure_kind(
                    kind,
                    StageImageEffect::MayRemain,
                    StageImageJournalStatus::IntentRecorded,
                )
            })
        });
        assert!(appended);
        let failure = result.unwrap_err();
        assert_eq!(failure.kind, StageImageFailureKind::SourceMismatch);
        assert_eq!(failure.effect, StageImageEffect::MayRemain);
        assert_eq!(
            writer.0.record_intent(Operation::SwitchImage).err(),
            Some(JournalError::UnknownOutcome)
        );
        drop(writer);
        let snapshot = Journal::inspect(log).unwrap();
        assert_eq!(snapshot.record_count, 2);
        assert_eq!(snapshot.recovery, RecoveryStatus::Held);
        assert_eq!(source.metadata().unwrap().len(), bytes.len() as u64 + 1);
        assert_eq!(fs::read(destination_path).unwrap(), bytes);
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn old_image_open_checks_installed_bytes_and_single_link_identity() {
        use crate::journal::tests::{scope, scoped_manifest};
        use crate::journal::AttemptId;

        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let mut sandbox = OwnedSandbox::new();
        let app = sandbox.create_dir("Nextfo");
        let images = app.join("images");
        sandbox.remember_dir(images.clone());
        fs::create_dir(&images).unwrap();
        let generation_name = "c".repeat(64);
        let generation_path = images.join(&generation_name);
        sandbox.remember_dir(generation_path.clone());
        fs::create_dir(&generation_path).unwrap();
        let member_path = generation_path.join("nextfo-cli.exe");
        sandbox.remember_file(member_path.clone());
        let data = b"previous expanded service image";
        fs::write(&member_path, data).unwrap();

        let mut manifest = scoped_manifest();
        for record in &mut manifest.records {
            if record.id == "old-package" || record.id == "old-installed" {
                let crate::ByteClaim::Observed(identity) = &mut record.bytes else {
                    panic!("expected observed old service image")
                };
                identity.object_id = "old-expanded-exe".into();
                identity.sha256 = format!("{:x}", Sha256::digest(data));
                identity.length = data.len() as u64;
            }
            if record.id == "old-installed" {
                let destination = record.destination.as_mut().unwrap();
                destination.root = crate::RootClaim::ApprovedSymbol("ProgramFilesNextfo".into());
                destination.path = format!("images/{generation_name}/nextfo-cli.exe");
            }
        }
        assert_eq!(
            crate::validate(&manifest).verdict,
            crate::Verdict::ContractConsistent
        );
        let mut attempt_bytes = [0; 16];
        attempt_bytes[15] = 78;
        let attempt = AttemptId::new(attempt_bytes).unwrap();
        let log = sandbox.path("old-image-journal");
        sandbox.remember_file(log.clone());
        let journal = Journal::create(&log, &manifest, scope(attempt)).unwrap();
        let binding = journal
            .old_service_image_binding(&manifest, &scope(attempt))
            .unwrap();

        let file = File::open(&member_path).unwrap();
        let owner = observe_handle_security(&file)
            .unwrap()
            .owner()
            .unwrap()
            .clone();
        let lease_path = sandbox.path("lease");
        sandbox.remember_file(lease_path.clone());
        fs::write(&lease_path, []).unwrap();
        let files = StagedImageFiles {
            generation: "candidate-generation".into(),
            sha256: [0xe; 32],
            length: 1,
            file_state: StagedImageFileState::Writer(file),
            _generation: open_owned_directory(&generation_path),
            _images: open_owned_directory(&images),
            _nextfo: open_owned_directory(&app),
            _program_files: open_owned_directory(&sandbox.root),
            _volume_root: open_owned_directory(&sandbox.root),
            _lease: File::open(&lease_path).unwrap(),
            _security: ImageStageSecurity::TemporaryOwner(owner),
            _program_files_path: sandbox.root.clone(),
        };
        let cancellation = CancellationToken::default();
        let (observed, generation) =
            open_and_verify_old_image_file(&binding, &files, &cancellation).unwrap();
        assert_eq!(observed.metadata().unwrap().len(), data.len() as u64);
        assert!(generation.is_some());
        drop(observed);

        // Equal-length content substitution is independently rejected.
        let mut wrong_bytes = data.to_vec();
        wrong_bytes[0] ^= 1;
        fs::write(&member_path, &wrong_bytes).unwrap();
        let error = open_and_verify_old_image_file(&binding, &files, &cancellation).unwrap_err();
        assert_eq!(error.kind, StageImageFailureKind::SourceMismatch);
        fs::write(&member_path, data).unwrap();

        // A second name for the same object changes its link-count facts;
        // the old-image binding refuses that observed two-link file.
        let linked_path = sandbox.path("old-image-hardlink");
        sandbox.remember_file(linked_path.clone());
        fs::hard_link(&member_path, &linked_path).unwrap();
        let error = open_and_verify_old_image_file(&binding, &files, &cancellation).unwrap_err();
        assert_eq!(error.kind, StageImageFailureKind::UnsafeNamespace);
        fs::remove_file(&linked_path).unwrap();
        drop(journal);
        assert_eq!(fs::metadata(log).unwrap().len(), 0);

        // The legacy top-level location is separately accepted when that is
        // the current manifest destination and the retained bytes match.
        let legacy_path = app.join("nextfo-cli.exe");
        sandbox.remember_file(legacy_path.clone());
        fs::write(&legacy_path, data).unwrap();
        let legacy_destination = manifest
            .records
            .iter_mut()
            .find(|record| record.id == "old-installed")
            .unwrap()
            .destination
            .as_mut()
            .unwrap();
        legacy_destination.path = "nextfo-cli.exe".into();
        let legacy_log = sandbox.path("legacy-image-journal");
        sandbox.remember_file(legacy_log.clone());
        let legacy_journal = Journal::create(&legacy_log, &manifest, scope(attempt)).unwrap();
        let legacy_binding = legacy_journal
            .old_service_image_binding(&manifest, &scope(attempt))
            .unwrap();
        let (legacy, generation) =
            open_and_verify_old_image_file(&legacy_binding, &files, &cancellation).unwrap();
        assert_eq!(legacy.metadata().unwrap().len(), data.len() as u64);
        assert!(generation.is_none());
        drop(legacy);
        drop(legacy_journal);
        assert_eq!(fs::metadata(legacy_log).unwrap().len(), 0);
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn service_command_serialization_matches_pinned_service_info_vectors() {
        use std::ffi::OsStr;

        for (executable, expected) in [
            (
                r"C:\Program Files\Nextfo\nextfo-cli.exe",
                r#""C:\Program Files\Nextfo\nextfo-cli.exe" service run"#,
            ),
            (
                r"C:\Apps\Nextfo\nextfo-cli.exe",
                r"C:\Apps\Nextfo\nextfo-cli.exe service run",
            ),
            (
                r"C:\Program Files\应用 Nextfo\nextfo-cli.exe",
                r#""C:\Program Files\应用 Nextfo\nextfo-cli.exe" service run"#,
            ),
        ] {
            let actual: Vec<u16> = expected.encode_utf16().chain(std::iter::once(0)).collect();
            assert_eq!(
                serialize_service_command(OsStr::new(executable)),
                Some(actual.clone())
            );
            let mut with_extra_argument = actual.clone();
            with_extra_argument.pop();
            with_extra_argument.extend(" extra".encode_utf16());
            with_extra_argument.push(0);
            assert_ne!(
                serialize_service_command(OsStr::new(executable)),
                Some(with_extra_argument)
            );
        }
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn recovery_commands_are_derived_from_program_files_not_program_data() {
        let generation = "a".repeat(64);
        let destination = format!("images/{generation}/nextfo-cli.exe");
        let expected: Vec<u16> =
            format!(r#""C:\Program Files\Nextfo\images\{generation}\nextfo-cli.exe" service run"#)
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
        let program_files = Path::new(r"C:\Program Files");
        let program_data = Path::new(r"C:\ProgramData");

        assert_eq!(
            registered_service_command(program_files, &destination),
            Some(expected.clone())
        );
        assert_ne!(
            registered_service_command(program_data, &destination),
            Some(expected)
        );
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn two_staged_generations_survive_a_create_only_collision() {
        use crate::journal::tests::{scope, scoped_manifest};
        use crate::journal::{AttemptId, RecoveryStatus};

        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let mut sandbox = OwnedSandbox::new();
        let app = sandbox.create_dir("Nextfo");
        let images = app.join("images");
        sandbox.remember_dir(images.clone());
        let lease = sandbox.path("lease");
        fs::write(&lease, []).unwrap();
        sandbox.remember_file(lease.clone());
        let cancel = CancellationToken::default();
        let mut members = Vec::new();
        for (index, id, data) in [
            (0, 61, &b"generation A"[..]),
            (1, 62, &b"generation B"[..]),
            (2, 61, &b"generation A"[..]),
        ] {
            let mut attempt_bytes = [0; 16];
            attempt_bytes[15] = id;
            let attempt = AttemptId::new(attempt_bytes).unwrap();
            let hash = Sha256::digest(data);
            let mut generation_hash = Sha256::new();
            generation_hash.update(b"nextfo-service-image-generation-v1\0");
            generation_hash.update(attempt_bytes);
            generation_hash.update(hash);
            generation_hash.update((data.len() as u64).to_le_bytes());
            let generation = format!("{:x}", generation_hash.finalize());
            let mut manifest = scoped_manifest();
            for record in &mut manifest.records {
                if record.id == "new-installed" || record.id == "new-package" {
                    let crate::ByteClaim::Observed(identity) = &mut record.bytes else {
                        panic!("missing test member")
                    };
                    identity.sha256 = format!("{hash:x}");
                    identity.length = data.len() as u64;
                }
                if record.id == "new-installed" {
                    let dest = record.destination.as_mut().unwrap();
                    dest.root = crate::RootClaim::ApprovedSymbol("ProgramFilesNextfo".into());
                    dest.path = format!("images/{generation}/nextfo-cli.exe");
                }
            }
            let log = sandbox.path(&format!("journal-{index}"));
            let mut writer = TempJournal(Journal::create(&log, &manifest, scope(attempt)).unwrap());
            sandbox.remember_file(log.clone());
            let binding = writer
                .0
                .service_image_binding(&manifest, &scope(attempt))
                .unwrap();
            let source_path = sandbox.path(&format!("source-{index}"));
            fs::write(&source_path, data).unwrap();
            sandbox.remember_file(source_path.clone());
            let source = File::open(source_path).unwrap();
            let nextfo = open_owned_directory(&app);
            let owner = observe_handle_security(&source)
                .unwrap()
                .owner()
                .unwrap()
                .clone();
            let roots = ImageStageRoots {
                volume_root: open_owned_directory(&sandbox.root),
                program_files: open_owned_directory(&sandbox.root),
                program_files_path: sandbox.root.clone(),
                nextfo,
                images: (index != 0).then(|| open_owned_directory(&images)),
                lease: File::open(&lease).unwrap(),
                security: ImageStageSecurity::TemporaryOwner(owner),
            };
            let result = run_stage_flow(&mut writer, || {
                stage_image_files(&binding, roots, &source, &cancel)
            });
            drop(writer);
            let snapshot = Journal::inspect(&log).unwrap();
            assert_eq!(snapshot.record_count, 2);
            if index < 2 {
                let staged = result.unwrap();
                assert_eq!(staged.generation, generation);
                let directory = images.join(&generation);
                let member = directory.join("nextfo-cli.exe");
                sandbox.remember_dir(directory);
                sandbox.remember_file(member.clone());
                members.push((member, data));
                assert_eq!(snapshot.recovery, RecoveryStatus::RecordedConfirmations);
            } else {
                let failure = result.err().expect("existing generation must be refused");
                assert_eq!(failure.kind, StageImageFailureKind::AlreadyExists);
                assert_eq!(failure.effect, StageImageEffect::NoImageMutation);
                assert_eq!(snapshot.recovery, RecoveryStatus::Held);
            }
            for (member, expected) in &members {
                assert_eq!(fs::read(member).unwrap(), *expected);
            }
        }
        assert_eq!(fs::read_dir(images).unwrap().count(), 2);
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn retained_image_handle_allows_read_and_denies_write_and_delete_access() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;

        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let mut sandbox = OwnedSandbox::new();
        let parent = open_owned_directory(&sandbox.root);
        let token = CancellationToken::default();
        let created = create_relative(
            &parent,
            &[],
            CreateSpec {
                component: "member.bin",
                directory: false,
                desired_access: FILE_READ_DATA
                    | FILE_WRITE_DATA
                    | FILE_READ_ATTRIBUTES
                    | SYNCHRONIZE,
                share_access: STAGED_IMAGE_SHARE,
                security_descriptor: None,
                cancellation: &token,
            },
        )
        .unwrap();
        let CreateOutcome::Created(mut retained) = created else {
            panic!("expected a fresh fixture");
        };
        let path = sandbox.path("member.bin");
        sandbox.remember_file(path.clone());
        retained.write_all(b"verified fixture").unwrap();
        retained.sync_all().unwrap();
        for access in [FILE_WRITE_DATA, FILE_DELETE] {
            let error = fs::OpenOptions::new()
                .access_mode(access)
                .open(&path)
                .unwrap_err();
            assert_eq!(error.raw_os_error(), Some(ERROR_SHARING_VIOLATION as i32));
        }
        assert_eq!(fs::read(&path).unwrap(), b"verified fixture");
        drop(retained);
        for access in [FILE_WRITE_DATA, FILE_DELETE] {
            fs::OpenOptions::new()
                .access_mode(access)
                .open(&path)
                .unwrap();
        }
        assert_eq!(fs::read(path).unwrap(), b"verified fixture");
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn image_copy_preserves_existing_and_cancelled_destinations() {
        let mut sandbox = OwnedSandbox::new();
        let source_path = sandbox.path("source");
        let data = b"synthetic member bytes";
        fs::write(&source_path, data).unwrap();
        sandbox.remember_file(source_path.clone());
        let source = File::open(source_path).unwrap();
        for (name, initial, cancel) in [
            ("occupied", b"previous generation".as_slice(), false),
            ("cancelled", b"".as_slice(), true),
        ] {
            let path = sandbox.path(name);
            let mut dest = fs::OpenOptions::new()
                .create_new(true)
                .read(true)
                .write(true)
                .open(&path)
                .unwrap();
            sandbox.remember_file(path.clone());
            dest.write_all(initial).unwrap();
            let token = CancellationToken::default();
            if cancel {
                token.cancel();
            }
            let expected = if cancel {
                StageImageFailureKind::Cancelled
            } else {
                StageImageFailureKind::AlreadyExists
            };
            assert_eq!(
                copy_service_image_bytes(
                    &source,
                    &dest,
                    data.len() as u64,
                    Sha256::digest(data).into(),
                    &token,
                ),
                Err(expected)
            );
            drop(dest);
            assert_eq!(fs::read(path).unwrap(), initial);
        }
    }

    struct OwnedSandbox {
        root: PathBuf,
        files: Vec<PathBuf>,
        directories: Vec<PathBuf>,
    }

    impl OwnedSandbox {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock after epoch")
                .as_nanos();
            let suffix = NEXT_SANDBOX.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "nextfo-protected-storage-{}-{stamp}-{suffix}",
                std::process::id()
            ));
            fs::create_dir(&root).expect("create owned test sandbox");
            Self {
                root,
                files: Vec::new(),
                directories: Vec::new(),
            }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.root.join(name)
        }

        fn create_dir(&mut self, name: &str) -> PathBuf {
            let path = self.path(name);
            fs::create_dir(&path).expect("create owned sandbox directory");
            self.directories.push(path.clone());
            path
        }

        fn remember_file(&mut self, path: PathBuf) {
            self.files.push(path);
        }

        fn remember_dir(&mut self, path: PathBuf) {
            self.directories.push(path);
        }
    }

    #[cfg(feature = "protected-image-staging")]
    fn protected_writer_for_test(
        sandbox: &mut OwnedSandbox,
        name: &str,
        manifest: &Manifest,
        scope: JournalScope<'_>,
    ) -> ProtectedJournal {
        let journal_path = sandbox.path(&format!("{name}.journal"));
        let journal = Journal::create(&journal_path, manifest, scope).unwrap();
        sandbox.remember_file(journal_path);
        let lease_path = sandbox.path(&format!("{name}.lease"));
        fs::write(&lease_path, []).unwrap();
        sandbox.remember_file(lease_path.clone());
        ProtectedJournal {
            state: Rc::new(Mutex::new(ProtectedState {
                journal,
                phase: ProtectedWritePhase::Empty,
                _context: ProtectedContext {
                    _volume_root: open_owned_directory(&sandbox.root),
                    _program_data: open_owned_directory(&sandbox.root),
                    _nextfo: open_owned_directory(&sandbox.root),
                    _installer: open_owned_directory(&sandbox.root),
                    _transactions: open_owned_directory(&sandbox.root),
                    _fresh_leaf: fresh_transactions_leaf(LeafDisposition::CreatedByThisCall)
                        .unwrap(),
                    _lease: File::open(lease_path).unwrap(),
                },
            })),
            cancellation: CancellationToken::default(),
            image_transition_claimed: Cell::new(false),
        }
    }

    impl Drop for OwnedSandbox {
        fn drop(&mut self) {
            if !NATIVE_ADMISSION.safe_for_fixture_cleanup() {
                return;
            }
            for path in self.files.drain(..) {
                if let Err(error) = fs::remove_file(path) {
                    if error.kind() != std::io::ErrorKind::NotFound && !std::thread::panicking() {
                        panic!("remove owned sandbox file");
                    }
                }
            }
            for path in self.directories.drain(..).rev() {
                if let Err(error) = fs::remove_dir(path) {
                    if error.kind() != std::io::ErrorKind::NotFound && !std::thread::panicking() {
                        panic!("remove owned sandbox directory");
                    }
                }
            }
            if let Err(error) = fs::remove_dir(&self.root) {
                if error.kind() != std::io::ErrorKind::NotFound && !std::thread::panicking() {
                    panic!("remove owned sandbox root");
                }
            }
        }
    }

    fn open_owned_directory(path: &std::path::Path) -> File {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);
        let raw = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                null_mut(),
            )
        };
        assert!(!raw.is_null() && raw != INVALID_HANDLE_VALUE);
        // SAFETY: CreateFileW returned one uniquely owned handle for this
        // test-owned directory and the handle is immediately wrapped.
        unsafe { File::from_raw_handle(raw as RawHandle) }
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn pinned_program_files_component_blocks_rename_until_release() {
        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let mut sandbox = OwnedSandbox::new();
        let directory = sandbox.create_dir("Program Files");
        let renamed = sandbox.path("renamed");
        let root = open_owned_directory(&sandbox.root);
        let pin = pin_program_files_component(&root, &[]).unwrap();
        assert_eq!(
            fs::rename(&directory, &renamed).unwrap_err().raw_os_error(),
            Some(32)
        );
        drop(pin);
        fs::rename(&directory, &renamed).unwrap();
        fs::rename(renamed, directory).unwrap();
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn native_process_name_compares_only_with_the_exact_retained_file_name() {
        use windows_sys::Win32::System::Threading::{
            QueryFullProcessImageNameW, PROCESS_NAME_NATIVE,
        };
        let mut observed = vec![0u16; MAX_KNOWN_FOLDER_UTF16 + 1];
        let mut length = observed.len() as u32;
        // SAFETY: query only this test process using its valid pseudo-handle and a bounded buffer.
        assert_ne!(
            unsafe {
                QueryFullProcessImageNameW(
                    GetCurrentProcess(),
                    PROCESS_NAME_NATIVE,
                    observed.as_mut_ptr(),
                    &mut length,
                )
            },
            0
        );
        observed.truncate(length as usize);
        let file = File::open(std::env::current_exe().unwrap()).unwrap();
        assert!(matches_file_native_name(&file, &observed));
        assert!(!matches_file_native_name(
            &file,
            &observed[..observed.len() - 1]
        ));
        observed.push(0);
        assert!(!matches_file_native_name(&file, &observed));
        observed.pop();
        *observed.last_mut().unwrap() ^= 1;
        assert!(!matches_file_native_name(&file, &observed));
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn native_image_names_fold_ascii_case_only() {
        let name: Vec<u16> =
            r"\Device\HarddiskVolume3\Program Files\Nextfo\images\abc\nextfo-cli.exe"
                .encode_utf16()
                .collect();
        let mut upper = name.clone();
        for unit in &mut upper {
            if (b'a' as u16..=b'z' as u16).contains(unit) {
                *unit -= (b'a' - b'A') as u16;
            }
        }
        assert!(native_image_names_equal(&name, &upper));
        assert!(native_image_names_equal(&name, &name));
        // A different volume digit or file name still refuses.
        let mut other = name.clone();
        let digit = other.iter().position(|unit| *unit == b'3' as u16).unwrap();
        other[digit] = b'4' as u16;
        assert!(!native_image_names_equal(&name, &other));
        // Non-ASCII units never fold: distinct code points stay distinct.
        assert!(!native_image_names_equal(&[0x00c4], &[0x00e4]));
        assert!(!native_image_names_equal(&name, &name[..name.len() - 1]));
    }

    #[cfg(feature = "protected-image-staging")]
    #[test]
    fn staged_file_handoff_checks_overlapping_identity_and_mutable_link_count() {
        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        check_staged_file_handoff(true);
        check_staged_file_handoff(false);
    }

    #[cfg(feature = "protected-image-staging")]
    fn check_staged_file_handoff(keep_writer_open: bool) {
        use std::os::windows::fs::OpenOptionsExt;

        let mut sandbox = OwnedSandbox::new();
        let images_path = sandbox.create_dir("images");
        let generation_path = images_path.join("generation-a");
        fs::create_dir(&generation_path).unwrap();
        sandbox.remember_dir(generation_path.clone());
        let member_path = generation_path.join("nextfo-cli.exe");
        let bytes = b"strict staged image bytes";
        fs::write(&member_path, bytes).unwrap();
        sandbox.remember_file(member_path.clone());
        let writer = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(FILE_SHARE_READ)
            .open(&member_path)
            .unwrap();
        let competing_writer = keep_writer_open.then(|| writer.try_clone().unwrap());
        let owner = observe_handle_security(&writer)
            .unwrap()
            .owner()
            .unwrap()
            .clone();
        let lease_path = sandbox.path("lease");
        fs::write(&lease_path, []).unwrap();
        sandbox.remember_file(lease_path.clone());
        let root = open_owned_directory(&sandbox.root);
        let images = open_owned_directory(&images_path);
        let generation = open_owned_directory(&generation_path);
        let mut files = StagedImageFiles {
            generation: "generation-a".into(),
            sha256: Sha256::digest(bytes).into(),
            length: bytes.len() as u64,
            file_state: StagedImageFileState::Writer(writer),
            _generation: generation,
            _images: images,
            _nextfo: open_owned_directory(&sandbox.root),
            _program_files: open_owned_directory(&sandbox.root),
            _volume_root: root,
            _lease: File::open(lease_path).unwrap(),
            _security: ImageStageSecurity::TemporaryOwner(owner),
            _program_files_path: sandbox.root.clone(),
        };
        let handoff = handoff_staged_file_to_strict(&mut files, &CancellationToken::default());
        if let Some(competing_writer) = competing_writer {
            assert_eq!(
                handoff.unwrap_err().kind,
                StageImageFailureKind::UnsupportedObservation
            );
            let StagedImageFileState::Bridge(bridge) = &files.file_state else {
                panic!("failed strict open must retain the bridge reader");
            };
            assert!(observe_handle(&competing_writer)
                .unwrap()
                .same_open_object_as(&observe_handle(bridge).unwrap()));
            drop(competing_writer);
            assert!(
                handoff_staged_file_to_strict(&mut files, &CancellationToken::default()).is_err()
            );
            assert!(matches!(files.file_state, StagedImageFileState::Bridge(_)));
            return;
        }
        handoff.unwrap();
        let StagedImageFileState::Strict(strict) = &files.file_state else {
            panic!("successful handoff must retain strict reader");
        };
        assert_eq!(fs::read(&member_path).unwrap(), bytes);

        let write_error = fs::OpenOptions::new()
            .write(true)
            .open(&member_path)
            .unwrap_err();
        assert_eq!(write_error.raw_os_error(), Some(32));
        let delete_error = fs::remove_file(&member_path).unwrap_err();
        assert_eq!(delete_error.raw_os_error(), Some(32));

        let equal_copy_path = sandbox.path("equal-copy.exe");
        fs::write(&equal_copy_path, bytes).unwrap();
        sandbox.remember_file(equal_copy_path.clone());
        let equal_copy = File::open(&equal_copy_path).unwrap();
        let strict_facts = observe_handle(strict).unwrap();
        let equal_facts = observe_handle(&equal_copy).unwrap();
        assert!(!strict_facts.same_open_object_as(&equal_facts));
        let replace_error = fs::rename(&equal_copy_path, &member_path).unwrap_err();
        assert!(matches!(replace_error.raw_os_error(), Some(5 | 32)));
        let current = File::open(&member_path).unwrap();
        assert!(strict_facts.same_open_object_as(&observe_handle(&current).unwrap()));

        let alias_path = sandbox.path("strict-alias.exe");
        fs::hard_link(&member_path, &alias_path).expect("owned temp volume supports hard links");
        sandbox.remember_file(alias_path);
        let linked_facts = observe_handle(strict).unwrap();
        assert_eq!(linked_facts.link_count(), 2);
        assert_eq!(
            validate_handle_facts(&linked_facts, &files._volume_root, false, Some(1)),
            Err(ProtectedStorageError::UnsafeNamespace)
        );
        drop(equal_copy);
        drop(files);
    }

    #[test]
    fn actor_gate_rejects_before_running_bootstrap() {
        let calls = Cell::new(0);
        let rejected = with_system_actor(ActorObservation::OtherOrUnknown, || {
            calls.set(calls.get() + 1);
            Ok(())
        });
        assert_eq!(rejected, Err(ProtectedStorageError::ActorRejected));
        assert_eq!(calls.get(), 0);

        let allowed = with_system_actor(
            ActorObservation::LocalSystemWithoutThreadImpersonation,
            || {
                calls.set(calls.get() + 1);
                Ok(())
            },
        );
        assert_eq!(allowed, Ok(()));
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn known_folder_allocation_is_released_without_reading_failure_output() {
        let reads = Cell::new(0usize);
        let releases = Cell::new(0usize);
        let failed_output = Box::into_raw(Box::new([65u16, 0]));
        let failed = consume_known_folder_result(
            false,
            failed_output,
            |_| {
                reads.set(reads.get() + 1);
                Ok(())
            },
            |pointer| {
                // SAFETY: this fake owns exactly the Box allocation passed
                // into the shared production ownership seam.
                unsafe { drop(Box::from_raw(pointer)) };
                releases.set(releases.get() + 1);
            },
        );
        assert_eq!(failed, Err(ProtectedStorageError::UnsupportedAnchor));
        assert_eq!(reads.get(), 0);
        assert_eq!(releases.get(), 1);

        let null_result = consume_known_folder_result::<u16, ()>(
            false,
            std::ptr::null_mut(),
            |_| {
                reads.set(reads.get() + 1);
                Ok(())
            },
            |_| releases.set(releases.get() + 1),
        );
        assert_eq!(null_result, Err(ProtectedStorageError::UnsupportedAnchor));
        assert_eq!(reads.get(), 0);
        assert_eq!(releases.get(), 1);

        let successful_output = Box::into_raw(Box::new([66u16, 67, 0]));
        let copied = consume_known_folder_result(
            true,
            successful_output,
            |pointer| {
                reads.set(reads.get() + 1);
                // SAFETY: the test allocation remains alive until the shared
                // seam invokes its release callback after this owned copy.
                let slice = unsafe { std::slice::from_raw_parts(pointer.cast::<u16>(), 3) };
                Ok(slice.to_vec())
            },
            |pointer| {
                // SAFETY: this fake owns exactly the Box allocation passed
                // into the shared production ownership seam.
                unsafe { drop(Box::from_raw(pointer)) };
                releases.set(releases.get() + 1);
            },
        )
        .unwrap();
        assert_eq!(copied, [66, 67, 0]);
        assert_eq!(reads.get(), 1);
        assert_eq!(releases.get(), 2);
    }

    #[test]
    fn existing_transactions_leaf_never_mints_fresh_writer_evidence() {
        assert!(fresh_transactions_leaf(LeafDisposition::CreatedByThisCall).is_ok());
        assert_eq!(
            fresh_transactions_leaf(LeafDisposition::AlreadyExists).err(),
            Some(ProtectedStorageError::ExistingStateRequiresReview)
        );
    }

    #[test]
    fn residual_creation_is_not_reported_as_clean_rejection() {
        assert_eq!(
            apply_namespace_residual::<()>(Err(ProtectedStorageError::Cancelled), true),
            Err(ProtectedStorageError::CreationMayRemain(
                BootstrapFailure::Cancelled
            ))
        );
        assert_eq!(
            apply_namespace_residual::<()>(Err(ProtectedStorageError::Cancelled), false),
            Err(ProtectedStorageError::Cancelled)
        );
        assert_eq!(
            apply_namespace_residual::<()>(Err(ProtectedStorageError::PendingUnknown), true),
            Err(ProtectedStorageError::CreationMayRemain(
                BootstrapFailure::PendingUnknown
            ))
        );
    }

    #[test]
    fn cancellation_token_is_checked_before_bootstrap_steps() {
        let token = CancellationToken::new();
        assert!(!token.is_cancelled());
        assert_eq!(token.check(), Ok(()));
        token.cancel();
        assert!(token.is_cancelled());
        assert_eq!(token.check(), Err(ProtectedStorageError::Cancelled));
    }

    #[test]
    fn anchor_profile_rejects_unsupported_paths_and_drive_types() {
        assert!(
            validate_program_data_path(&"C:\\ProgramData".encode_utf16().collect::<Vec<_>>())
                .is_ok()
        );
        // I-7: known-folder casing is not guaranteed; compare like
        // Program Files already does.
        assert!(
            validate_program_data_path(&"c:\\programdata".encode_utf16().collect::<Vec<_>>())
                .is_ok()
        );
        for path in [
            "\\\\server\\share\\ProgramData",
            "C:\\Windows",
            "C:\\ProgramData\\",
        ] {
            assert!(validate_program_data_path(&path.encode_utf16().collect::<Vec<_>>()).is_err());
        }
        assert!(supports_drive_type(DRIVE_FIXED));
        for other in [0, 1, 2, 4, 5, 6] {
            assert!(!supports_drive_type(other));
        }
    }

    fn security_facts(
        owner: Vec<u8>,
        state: DaclState,
        protected: bool,
        aces: Vec<(AccessAceKind, u8, u32, Vec<u8>)>,
    ) -> HandleSecurityFacts<'static> {
        HandleSecurityFacts::synthetic_for_policy_test(Some(owner), state, protected, aces)
    }

    #[test]
    fn namespace_policy_preserves_programdata_child_adds_but_rejects_replacement() {
        let everyone = vec![1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        let base = vec![(AccessAceKind::Allow, 0, GENERIC_ALL, SYSTEM_SID.to_vec())];
        let allow_add = security_facts(
            SYSTEM_SID.to_vec(),
            DaclState::Populated,
            false,
            [
                base.clone(),
                vec![(
                    AccessAceKind::Allow,
                    0,
                    FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY,
                    everyone.clone(),
                )],
            ]
            .concat(),
        );
        assert!(validate_namespace_security(&allow_add, NamespaceRole::ProgramData).is_ok());

        let deny_only = security_facts(
            SYSTEM_SID.to_vec(),
            DaclState::Populated,
            false,
            [
                base.clone(),
                vec![(AccessAceKind::Deny, 0, GENERIC_ALL, everyone.clone())],
            ]
            .concat(),
        );
        assert!(validate_namespace_security(&deny_only, NamespaceRole::ProgramData).is_ok());

        let deny_replacement = security_facts(
            SYSTEM_SID.to_vec(),
            DaclState::Populated,
            false,
            [
                base.clone(),
                vec![(
                    AccessAceKind::Allow,
                    0,
                    FILE_ADD_SUBDIRECTORY | FILE_DELETE_CHILD,
                    everyone.clone(),
                )],
            ]
            .concat(),
        );
        assert_eq!(
            validate_namespace_security(&deny_replacement, NamespaceRole::ProgramData),
            Err(ProtectedStorageError::UnsafeNamespace)
        );

        let deny_does_not_cancel_allow = security_facts(
            SYSTEM_SID.to_vec(),
            DaclState::Populated,
            false,
            [
                base.clone(),
                vec![
                    (AccessAceKind::Deny, 0, FILE_DELETE, everyone.clone()),
                    (AccessAceKind::Allow, 0, FILE_DELETE, everyone.clone()),
                ],
            ]
            .concat(),
        );
        assert_eq!(
            validate_namespace_security(&deny_does_not_cancel_allow, NamespaceRole::ProgramData),
            Err(ProtectedStorageError::UnsafeNamespace)
        );

        let app_directory_add = security_facts(
            SYSTEM_SID.to_vec(),
            DaclState::Populated,
            true,
            [
                base,
                vec![(AccessAceKind::Allow, 0, FILE_ADD_SUBDIRECTORY, everyone)],
            ]
            .concat(),
        );
        assert_eq!(
            validate_namespace_security(&app_directory_add, NamespaceRole::ApplicationDirectory),
            Err(ProtectedStorageError::UnsafeNamespace)
        );
    }

    #[test]
    fn inherited_only_system_ace_does_not_satisfy_self_access() {
        let facts = security_facts(
            SYSTEM_SID.to_vec(),
            DaclState::Populated,
            true,
            vec![(
                AccessAceKind::Allow,
                INHERIT_ONLY_ACE as u8,
                GENERIC_ALL,
                SYSTEM_SID.to_vec(),
            )],
        );
        assert_eq!(
            validate_namespace_security(&facts, NamespaceRole::TransactionsLeaf),
            Err(ProtectedStorageError::UnsafeNamespace)
        );
    }

    #[test]
    fn trusted_sid_constants_have_expected_bounded_shapes() {
        fn subauthorities(sid: &[u8]) -> Vec<u32> {
            sid[8..]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| u32::from_le_bytes(*bytes))
                .collect()
        }

        assert_eq!(SYSTEM_SID.len(), 12);
        assert_eq!(ADMINISTRATORS_SID.len(), 16);
        assert_eq!(TRUSTED_INSTALLER_SID.len(), 32);
        assert_eq!(SYSTEM_SID[1], 1);
        assert_eq!(ADMINISTRATORS_SID[1], 2);
        assert_eq!(TRUSTED_INSTALLER_SID[1], 6);
        assert_eq!(subauthorities(SYSTEM_SID), [18]);
        assert_eq!(subauthorities(ADMINISTRATORS_SID), [32, 544]);
        assert_eq!(
            subauthorities(TRUSTED_INSTALLER_SID),
            [
                80,
                956_008_885,
                3_418_522_649,
                1_831_038_044,
                1_853_292_631,
                2_271_478_464,
            ]
        );
        let system = security_facts(SYSTEM_SID.to_vec(), DaclState::Empty, false, vec![]);
        let admins = security_facts(ADMINISTRATORS_SID.to_vec(), DaclState::Empty, false, vec![]);
        let ti = security_facts(
            TRUSTED_INSTALLER_SID.to_vec(),
            DaclState::Empty,
            false,
            vec![],
        );
        assert!(trusted_sid(system.owner().unwrap()));
        assert!(trusted_sid(admins.owner().unwrap()));
        assert!(trusted_sid(ti.owner().unwrap()));
        let mut truncated = TRUSTED_INSTALLER_SID.to_vec();
        truncated.pop();
        let truncated_facts = security_facts(truncated, DaclState::Empty, false, vec![]);
        assert!(!trusted_sid(truncated_facts.owner().unwrap()));
    }

    #[test]
    fn create_only_directory_rejects_collisions_and_directory_reparse_points() {
        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let mut sandbox = OwnedSandbox::new();
        let parent_path = sandbox.root.clone();
        let parent = open_owned_directory(&parent_path);
        let cancellation = CancellationToken::new();
        let access =
            FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE;
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;

        let created = create_relative(
            &parent,
            &[],
            CreateSpec {
                component: "fresh-dir",
                directory: true,
                desired_access: access,
                share_access: share,
                security_descriptor: None,
                cancellation: &cancellation,
            },
        );
        let created = match created {
            Ok(created) => created,
            Err(error) => {
                // A pending/unknown create must not trigger fixture cleanup or
                // any later filesystem observation.
                std::mem::forget(parent);
                std::mem::forget(sandbox);
                panic!("fresh directory creation returned an unexpected error: {error:?}");
            }
        };
        let created = match created {
            CreateOutcome::Created(file) => file,
            CreateOutcome::AlreadyExists | CreateOutcome::ReparseRefused => {
                panic!("new component was unexpectedly refused")
            }
        };
        sandbox.directories.push(sandbox.path("fresh-dir"));
        let facts = observe_handle(&created).unwrap();
        assert!(facts.is_directory());
        assert!(!facts.is_reparse_point());
        drop(created);

        let collision = create_relative(
            &parent,
            &[],
            CreateSpec {
                component: "fresh-dir",
                directory: true,
                desired_access: access,
                share_access: share,
                security_descriptor: None,
                cancellation: &cancellation,
            },
        );
        match collision {
            Ok(CreateOutcome::AlreadyExists) => {}
            other => {
                std::mem::forget(parent);
                std::mem::forget(sandbox);
                panic!("duplicate create was not a documented collision: {other:?}");
            }
        }

        let target = sandbox.create_dir("target-dir");
        let sentinel = target.join("sentinel.bin");
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&sentinel)
            .expect("create target sentinel");
        file.write_all(b"target stays unchanged").unwrap();
        drop(file);
        sandbox.remember_file(sentinel.clone());

        let link = sandbox.path("directory-link");
        let mut link_wide: Vec<u16> = link.as_os_str().encode_wide().collect();
        link_wide.push(0);
        let mut target_wide: Vec<u16> = target.as_os_str().encode_wide().collect();
        target_wide.push(0);
        let linked = unsafe {
            CreateSymbolicLinkW(
                link_wide.as_ptr(),
                target_wide.as_ptr(),
                SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE | SYMBOLIC_LINK_FLAG_DIRECTORY,
            )
        };
        assert!(linked, "BLOCKED: owned-temp directory symlink unavailable");
        sandbox.remember_dir(link);

        let result = create_relative(
            &parent,
            &[],
            CreateSpec {
                component: "directory-link",
                directory: true,
                desired_access: access,
                share_access: share,
                security_descriptor: None,
                cancellation: &cancellation,
            },
        );
        match result {
            Ok(CreateOutcome::AlreadyExists | CreateOutcome::ReparseRefused) => {}
            other => {
                // Do not inspect the target or clean up if the create result
                // leaves any possibility of an unobserved native effect.
                std::mem::forget(parent);
                std::mem::forget(sandbox);
                panic!("directory symlink was not explicitly refused: {other:?}");
            }
        }
        assert_eq!(fs::read(sentinel).unwrap(), b"target stays unchanged");

        drop(parent);
    }
}
