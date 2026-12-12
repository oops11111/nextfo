//! Experimental, opt-in protected storage bootstrap for a future service.
//!
//! This source does not create a service, install a product, reconcile
//! external effects, or grant authority based on journal bytes. The public
//! constructor requires the current process token to be LocalSystem and the
//! current thread to have no impersonation token. It does not create a System
//! worker or change existing product/service wiring.

use std::fs::File;
use std::marker::PhantomData;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::os::windows::io::{FromRawHandle, RawHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, TryLockError};

use crate::journal::{
    IntentReceipt, Journal, JournalError, JournalScope, JournalSnapshot, Operation, OperationResult,
};
use crate::windows_handle_facts::{observe_handle, HandleFacts};
use crate::windows_handle_security_facts::{
    observe_handle_security, AccessAceKind, DaclState, HandleSecurityFacts, SidBytes,
};
use crate::windows_nt_request::{
    issue_nt_create_file, AdmissionError, NtCreateParameters, NtCreateRequest, NATIVE_ADMISSION,
};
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
    CreateFileW, GetDriveTypeW, GetVolumeInformationByHandleW, FILE_ADD_FILE,
    FILE_ADD_SUBDIRECTORY, FILE_APPEND_DATA, FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_READ_DATA,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, FILE_WRITE_ATTRIBUTES,
    FILE_WRITE_DATA, OPEN_EXISTING, READ_CONTROL, SYNCHRONIZE,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::SystemServices::FILE_PERSISTENT_ACLS;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken,
};
use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramData, SHGetKnownFolderPath};

const KNOWN_FOLDER_DONT_VERIFY: u32 = 0x0000_4000;
const DRIVE_FIXED: u32 = 3;

fn supports_drive_type(drive_type: u32) -> bool {
    drive_type == DRIVE_FIXED
}
const FILE_CREATED_INFO: usize = 2;
const MAX_KNOWN_FOLDER_UTF16: usize = 32_767;
const MAX_FS_NAME_UTF16: usize = 64;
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

static PROTECTED_MUTATION_UNKNOWN: AtomicBool = AtomicBool::new(false);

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

fn validate_program_data_path(units: &[u16]) -> Result<(), ProtectedStorageError> {
    if units.len() != 14
        || units[1] != b':' as u16
        || units[2] != b'\\' as u16
        || !matches!(units[0], 0x0041..=0x005a | 0x0061..=0x007a)
        || !units[3..].iter().copied().eq("ProgramData".encode_utf16())
    {
        return Err(ProtectedStorageError::UnsupportedAnchor);
    }
    Ok(())
}

fn validate_fixed_ntfs_volume(
    path: &Path,
    handle: &File,
    cancellation: &CancellationToken,
) -> Result<(), ProtectedStorageError> {
    let units: Vec<u16> = path.as_os_str().encode_wide().collect();
    validate_program_data_path(&units)?;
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
    validate_program_data_path(&units)?;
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

struct ProtectedState {
    journal: Journal,
    _context: ProtectedContext,
}

/// A live writer created only from a fresh transactions leaf and an exclusive
/// lease. It does not issue installer/service operations and has no raw-file
/// accessor. Dropping it releases this process's handles without claiming a
/// durable cleanup or external reconciliation result.
pub struct ProtectedJournal {
    state: Rc<Mutex<ProtectedState>>,
    cancellation: CancellationToken,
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
) -> Result<ProtectedJournal, ProtectedStorageError> {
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
    let anchor_path = program_data_path(&cancellation)?;
    let volume_root = open_volume_root(&anchor_path, &cancellation)?;
    let program_data = open_program_data_relative(&volume_root, &anchor_path, &cancellation)?;
    let nextfo = open_existing_directory(
        &program_data,
        std::ffi::OsStr::new("Nextfo"),
        std::slice::from_ref(&volume_root),
        &program_data,
        NamespaceRole::ApplicationDirectory,
        &cancellation,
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
        &cancellation,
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
        &cancellation,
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
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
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
    let snapshot =
        Journal::inspect_readonly_file(journal_file).map_err(ProtectedStorageError::Journal)?;
    Ok(ExistingJournalInspection {
        snapshot,
        disposition: ExistingStateDisposition::ReconciliationRequired,
    })
}

impl ProtectedJournal {
    /// Request cancellation for this writer. Cancellation does not interrupt a
    /// synchronous filesystem call; uncertain append outcomes remain held.
    pub fn cancel(&self) {
        self.cancellation.cancel();
    }

    pub fn record_intent(
        &self,
        operation: Operation,
    ) -> Result<IntentReceipt, ProtectedStorageError> {
        let mut admission = NATIVE_ADMISSION.try_enter().map_err(map_admission)?;
        if PROTECTED_MUTATION_UNKNOWN.load(Ordering::SeqCst) {
            return Err(ProtectedStorageError::PendingUnknown);
        }
        let mut state = self.state.try_lock().map_err(map_state_lock)?;
        let cancelled = self.cancellation.clone();
        let result = state.journal.record_intent_checked(operation, |_| {
            cancelled.check().map_err(|_| JournalError::Cancelled)
        });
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
        mut should_abort: impl FnMut() -> bool,
    ) -> Result<(), ProtectedStorageError> {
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
        map_write_result(write, &self.state, &mut admission)
    }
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

fn map_state_lock<T>(error: std::sync::TryLockError<T>) -> ProtectedStorageError {
    match error {
        TryLockError::WouldBlock | TryLockError::Poisoned(_) => ProtectedStorageError::Busy,
    }
}

fn map_io(_: std::io::Error) -> ProtectedStorageError {
    ProtectedStorageError::UnsupportedObservation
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
    cancellation.check()?;
    let file = open_existing_file_with_access(
        parent,
        component,
        ExpectedChildKind::Directory,
        FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES | READ_CONTROL | SYNCHRONIZE,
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

    static NEXT_SANDBOX: AtomicU64 = AtomicU64::new(0);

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
