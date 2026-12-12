//! Open one existing child relative to a caller-held Windows directory handle.
//!
//! This is a filesystem component only. The root handle has unknown opening
//! provenance, and a successful child open establishes no trusted root, ACL,
//! journal, installer, or operation authority.

use std::ffi::OsStr;
use std::fs::File;
use std::marker::PhantomData;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{FromRawHandle, RawHandle};

use crate::windows_handle_facts::{observe_handle, HandleFacts, ObservationError};
#[cfg(test)]
use crate::windows_nt_request::{complete, AdmissionGate};
use crate::windows_nt_request::{
    issue_nt_create_file, AdmissionError, NtCreateParameters, NtCreateRequest, NATIVE_ADMISSION,
};
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_OPEN, FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT,
};
use windows_sys::Win32::Foundation::{
    INVALID_HANDLE_VALUE, STATUS_OBJECT_NAME_NOT_FOUND, STATUS_SHARING_VIOLATION, STATUS_SUCCESS,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, SYNCHRONIZE,
};

const MAX_COMPONENT_UTF16_UNITS: usize = 255;
// NtCreateFile's FILE_OPEN result in IO_STATUS_BLOCK.Information (winternl.h).
const IO_INFORMATION_FILE_OPENED: usize = 1;

/// Fixed errors; no path, raw NTSTATUS, identifier, or OS message is exposed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenChildError {
    Busy,
    PendingUnknown,
    InvalidComponent,
    RootNotDirectory,
    RootReparsePoint,
    UnsupportedObservation,
    OpenFailed,
    UnexpectedCompletion,
    ChildReparsePoint,
    UnexpectedChildKind,
}

/// The required type of the existing child.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExpectedChildKind {
    File,
    Directory,
}

/// A child handle opened from one caller-supplied directory handle.
///
/// The native handle is uniquely owned by this value. The lifetime tie keeps
/// the supplied root `File` borrowed while the child wrapper exists; it does
/// not prevent a caller from using unsafe/raw-handle APIs elsewhere.
pub struct RelativeChild<'root> {
    file: File,
    kind: ExpectedChildKind,
    _root_borrow: PhantomData<&'root File>,
}

impl RelativeChild<'_> {
    /// Borrow the owned child file handle for another relative component open.
    pub fn as_file(&self) -> &File {
        &self.file
    }

    /// The type checked on the same returned handle.
    pub fn kind(&self) -> ExpectedChildKind {
        self.kind
    }

    /// Re-observe the same owned child handle without reopening a pathname.
    pub fn observe(&self) -> Result<HandleFacts<'_>, OpenChildError> {
        let _admission = NATIVE_ADMISSION.try_enter().map_err(map_admission_error)?;
        observe_handle(&self.file).map_err(map_observation_error)
    }
}

/// Open one existing child relative to `root`.
///
/// Only a single validated component is accepted. `FILE_OPEN_REPARSE_POINT`
/// opens the final component itself; a reparse point or unexpected object type
/// is rejected using observations from that returned handle. The root's path
/// provenance remains unknown.
///
/// The returned child cannot outlive the borrowed root handle:
///
/// ```compile_fail
/// use nextfo_payload_manifest_contract::windows_relative_child::{
///     open_existing_child, ExpectedChildKind,
/// };
/// use std::ffi::OsStr;
/// use std::fs::File;
/// let root = File::open("caller-selected-directory").unwrap();
/// let child = open_existing_child(&root, OsStr::new("child"), ExpectedChildKind::File).unwrap();
/// drop(root);
/// let _ = child.kind();
/// ```
pub fn open_existing_child<'root>(
    root: &'root File,
    component: &OsStr,
    expected: ExpectedChildKind,
) -> Result<RelativeChild<'root>, OpenChildError> {
    open_existing_child_with_share(
        root,
        component,
        expected,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
    )
}

/// Internal variant for the protected-storage namespace, which pins only its
/// dedicated application directory handles against delete sharing. The
/// caller still owns all policy decisions and the supplied root's provenance
/// remains unknown.
pub(crate) fn open_existing_child_with_share<'root>(
    root: &'root File,
    component: &OsStr,
    expected: ExpectedChildKind,
    share_access: u32,
) -> Result<RelativeChild<'root>, OpenChildError> {
    let file = open_existing_file_with_access(
        root,
        component,
        expected,
        FILE_READ_ATTRIBUTES | SYNCHRONIZE,
        share_access,
        &[],
    )?;
    Ok(RelativeChild {
        file,
        kind: expected,
        _root_borrow: PhantomData,
    })
}

/// Internal owner-returning variant used by protected storage. The request
/// retains each ancestor handle across a pending result and asks for exactly
/// the caller's required access mask.
pub(crate) fn open_existing_file_with_access(
    root: &File,
    component: &OsStr,
    expected: ExpectedChildKind,
    desired_access: u32,
    share_access: u32,
    retained: &[File],
) -> Result<File, OpenChildError> {
    open_optional_existing_file_with_access(
        root,
        component,
        expected,
        desired_access,
        share_access,
        retained,
    )?
    .ok_or(OpenChildError::OpenFailed)
}

/// Only a native name-not-found response is represented by an absent child.
pub(crate) fn open_optional_existing_file_with_access(
    root: &File,
    component: &OsStr,
    expected: ExpectedChildKind,
    desired_access: u32,
    share_access: u32,
    retained: &[File],
) -> Result<Option<File>, OpenChildError> {
    let name = validate_component(component)?;
    let mut admission = NATIVE_ADMISSION.try_enter().map_err(map_admission_error)?;

    let root_facts = observe_handle(root).map_err(map_observation_error)?;
    validate_directory_root(&root_facts)?;

    // Duplicate the caller's already-open object, never reopen its pathname.
    // The duplicate is retained if the native request unexpectedly reports
    // pending, so the RootDirectory object cannot be dropped underneath it.
    let root_guard = root.try_clone().map_err(|_| OpenChildError::OpenFailed)?;
    let retained_handles = retained
        .iter()
        .map(|file| file.try_clone().map_err(|_| OpenChildError::OpenFailed))
        .collect::<Result<Vec<_>, _>>()?;
    let duplicate_facts = observe_handle(&root_guard).map_err(map_observation_error)?;
    validate_directory_root(&duplicate_facts)?;
    if !root_facts.same_open_object_as(&duplicate_facts) {
        return Err(OpenChildError::UnsupportedObservation);
    }

    let request = Box::new(NtCreateRequest::new(
        root_guard,
        retained_handles,
        name,
        None,
        0,
    ));
    issue_nt_create_file(
        request,
        &mut admission,
        NtCreateParameters {
            desired_access,
            file_attributes: 0,
            share_access,
            disposition: FILE_OPEN,
            create_options: FILE_OPEN_REPARSE_POINT | FILE_SYNCHRONOUS_IO_NONALERT,
        },
        OpenChildError::InvalidComponent,
        OpenChildError::PendingUnknown,
        |mut request, status| {
            if status == STATUS_SHARING_VIOLATION {
                return Err(OpenChildError::Busy);
            }
            if status == STATUS_OBJECT_NAME_NOT_FOUND {
                return Ok(None);
            }
            if status < 0 {
                return Err(OpenChildError::OpenFailed);
            }

            // A nonnegative terminal status may have produced a handle. Establish
            // unique Rust ownership before rejecting an unexpected completion.
            let raw_handle = request.take_output_handle();
            if raw_handle.is_null() || raw_handle == INVALID_HANDLE_VALUE {
                return Err(OpenChildError::UnexpectedCompletion);
            }
            // SAFETY: a nonnegative NtCreateFile completion supplied this uniquely
            // owned handle. It is immediately wrapped so every terminal path closes
            // it exactly once through File, never through a second raw-handle owner.
            let child_file = unsafe { File::from_raw_handle(raw_handle as RawHandle) };

            if status != STATUS_SUCCESS {
                drop(child_file);
                return Err(OpenChildError::UnexpectedCompletion);
            }
            let information = request.io_information();
            drop(request);

            if information != IO_INFORMATION_FILE_OPENED {
                drop(child_file);
                return Err(OpenChildError::UnexpectedCompletion);
            }

            // Admission remains held through every native metadata observation.
            let child_facts = observe_handle(&child_file).map_err(map_observation_error)?;
            if child_facts.is_reparse_point() {
                return Err(OpenChildError::ChildReparsePoint);
            }
            if child_facts.is_directory() != (expected == ExpectedChildKind::Directory) {
                return Err(OpenChildError::UnexpectedChildKind);
            }

            Ok(Some(child_file))
        },
    )
}

fn validate_directory_root(facts: &HandleFacts<'_>) -> Result<(), OpenChildError> {
    if facts.is_reparse_point() {
        return Err(OpenChildError::RootReparsePoint);
    }
    if !facts.is_directory() {
        return Err(OpenChildError::RootNotDirectory);
    }
    Ok(())
}

fn map_admission_error(error: AdmissionError) -> OpenChildError {
    match error {
        AdmissionError::Busy => OpenChildError::Busy,
        AdmissionError::PendingUnknown => OpenChildError::PendingUnknown,
    }
}

fn map_observation_error(error: ObservationError) -> OpenChildError {
    match error {
        ObservationError::QueryFailed
        | ObservationError::UnsupportedIdentity
        | ObservationError::UnsupportedHandleType => OpenChildError::UnsupportedObservation,
    }
}

fn validate_component(component: &OsStr) -> Result<Vec<u16>, OpenChildError> {
    let units: Vec<u16> = component.encode_wide().collect();
    if units.is_empty() || units.len() > MAX_COMPONENT_UTF16_UNITS {
        return Err(OpenChildError::InvalidComponent);
    }
    if units.iter().any(|unit| {
        *unit == 0
            || *unit < 0x20
            || matches!(
                *unit,
                0x0022 | 0x002a | 0x002f | 0x003a | 0x003c | 0x003e | 0x005c | 0x007c
            )
    }) || units
        .last()
        .is_some_and(|unit| matches!(*unit, 0x002e | 0x0020))
    {
        return Err(OpenChildError::InvalidComponent);
    }
    if units == [b'.' as u16] || units == [b'.' as u16, b'.' as u16] {
        return Err(OpenChildError::InvalidComponent);
    }
    if is_reserved_dos_device_name(&units) {
        return Err(OpenChildError::InvalidComponent);
    }
    Ok(units)
}

fn is_reserved_dos_device_name(units: &[u16]) -> bool {
    let stem = units
        .iter()
        .position(|unit| *unit == b'.' as u16)
        .map_or(units, |index| &units[..index]);
    let mut ascii = Vec::with_capacity(stem.len());
    for unit in stem {
        if *unit > 0x7f {
            return false;
        }
        ascii.push((*unit as u8).to_ascii_uppercase());
    }
    matches!(
        ascii.as_slice(),
        b"CON" | b"PRN" | b"AUX" | b"NUL" | b"CONIN$" | b"CONOUT$"
    ) || (ascii.len() == 4
        && (ascii[..3] == *b"COM" || ascii[..3] == *b"LPT")
        && matches!(ascii[3], b'1'..=b'9'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows_nt_request::{NATIVE_ADMISSION, NATIVE_TEST_LOCK};
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};
    use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, STATUS_PENDING};
    #[cfg(feature = "protected-transaction-storage")]
    use windows_sys::Win32::Storage::FileSystem::FILE_READ_DATA;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TRAVERSE, OPEN_EXISTING,
        SYNCHRONIZE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateSymbolicLinkW, SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE,
        SYMBOLIC_LINK_FLAG_DIRECTORY,
    };

    static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

    struct TestDir {
        path: std::path::PathBuf,
        files: Vec<std::path::PathBuf>,
        dirs: Vec<std::path::PathBuf>,
    }

    impl TestDir {
        fn new() -> Self {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock after epoch")
                .as_nanos();
            let suffix = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nextfo-relative-child-{}-{stamp}-{suffix}",
                std::process::id()
            ));
            fs::create_dir(&path).expect("create unique owned temp directory");
            Self {
                path,
                files: Vec::new(),
                dirs: Vec::new(),
            }
        }

        fn path(&self, name: &str) -> std::path::PathBuf {
            self.path.join(name)
        }

        fn create_dir(&mut self, name: &str) -> std::path::PathBuf {
            let path = self.path(name);
            fs::create_dir(&path).expect("create owned child directory");
            self.dirs.push(path.clone());
            path
        }

        fn create_file(&mut self, name: &str, contents: &[u8]) -> std::path::PathBuf {
            let path = self.path(name);
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .expect("create owned child file exclusively");
            self.files.push(path.clone());
            file.write_all(contents).expect("write owned child file");
            path
        }

        fn remember_file(&mut self, path: std::path::PathBuf) {
            self.files.push(path);
        }

        fn remember_dir(&mut self, path: std::path::PathBuf) {
            self.dirs.push(path);
        }

        fn rename_dir(&mut self, from: &std::path::Path, to: std::path::PathBuf) {
            assert!(from.starts_with(&self.path) && to.starts_with(&self.path));
            fs::rename(from, &to).expect("rename owned test directory");
            for tracked in self.files.iter_mut().chain(self.dirs.iter_mut()) {
                if let Ok(relative) = tracked.strip_prefix(from) {
                    *tracked = to.join(relative);
                }
            }
            assert!(self.dirs.iter().any(|path| path == &to));
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            if !NATIVE_ADMISSION.safe_for_fixture_cleanup() {
                return;
            }
            for file in self.files.drain(..) {
                if let Err(error) = fs::remove_file(file) {
                    if error.kind() != std::io::ErrorKind::NotFound && !std::thread::panicking() {
                        panic!("remove owned temporary file");
                    }
                }
            }
            for dir in self.dirs.drain(..).rev() {
                if let Err(error) = fs::remove_dir(dir) {
                    if error.kind() != std::io::ErrorKind::NotFound && !std::thread::panicking() {
                        panic!("remove owned temporary directory");
                    }
                }
            }
            if let Err(error) = fs::remove_dir(&self.path) {
                if error.kind() != std::io::ErrorKind::NotFound && !std::thread::panicking() {
                    panic!("remove owned fixture root");
                }
            }
        }
    }

    fn open_directory(path: &std::path::Path) -> File {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);
        // SAFETY: the path is an owned temporary directory and the UTF-16
        // buffer is terminated for this synchronous open.
        let handle = unsafe {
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
        assert_ne!(handle, INVALID_HANDLE_VALUE, "open owned temp directory");
        // SAFETY: CreateFileW returned a uniquely owned handle.
        unsafe { File::from_raw_handle(handle as RawHandle) }
    }

    #[test]
    fn component_validation_rejects_path_and_device_spellings() {
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "C:child",
            "x:y",
            "\\\\?\\C:",
            "NUL",
            "con.txt",
            "LPT9.log",
            "trailing.",
            "trailing ",
        ] {
            assert_eq!(
                validate_component(OsStr::new(bad)),
                Err(OpenChildError::InvalidComponent)
            );
        }
        let overlong = "a".repeat(MAX_COMPONENT_UTF16_UNITS + 1);
        assert_eq!(
            validate_component(OsStr::new(&overlong)),
            Err(OpenChildError::InvalidComponent)
        );
        assert!(validate_component(OsStr::new("child-λ.txt")).is_ok());
    }

    struct DropProbe(Arc<AtomicUsize>);

    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn fake_pending_retains_request_and_stickily_refuses_later_native_work() {
        let gate = AdmissionGate::new();
        let calls = AtomicUsize::new(0);
        let drops = Arc::new(AtomicUsize::new(0));

        let mut admission = gate.try_enter().unwrap();
        calls.fetch_add(1, Ordering::SeqCst); // fake native request dispatch
        let terminal_calls = AtomicUsize::new(0);
        let result = complete(
            STATUS_PENDING,
            Box::new(DropProbe(Arc::clone(&drops))),
            &mut admission,
            AdmissionError::PendingUnknown,
            |_, _| {
                terminal_calls.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        );

        assert_eq!(result, Err(AdmissionError::PendingUnknown));
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        assert_eq!(terminal_calls.load(Ordering::SeqCst), 0);
        drop(admission);
        assert_eq!(gate.try_enter().err(), Some(AdmissionError::PendingUnknown));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn fake_busy_admission_refuses_before_dispatch() {
        let gate = AdmissionGate::new();
        let first = gate.try_enter().unwrap();
        assert_eq!(gate.try_enter().err(), Some(AdmissionError::Busy));
        drop(first);
        assert!(gate.try_enter().is_ok());
    }

    #[test]
    fn ordinary_preflight_error_releases_admission_but_pending_does_not() {
        let gate = AdmissionGate::new();
        {
            let _admission = gate.try_enter().unwrap();
            // Models an ordinary root observation/clone error via `?`.
        }
        assert!(gate.try_enter().is_ok());

        let terminal_gate = AdmissionGate::new();
        let mut admission = terminal_gate.try_enter().unwrap();
        let terminal_result = complete(0, Box::new(()), &mut admission, (), |_, _| {
            assert_eq!(terminal_gate.try_enter().err(), Some(AdmissionError::Busy));
            Ok(())
        });
        assert_eq!(terminal_result, Ok(()));
        drop(admission);
        assert!(terminal_gate.try_enter().is_ok());

        let pending_gate = AdmissionGate::new();
        let mut admission = pending_gate.try_enter().unwrap();
        assert_eq!(
            complete(
                STATUS_PENDING,
                Box::new(()),
                &mut admission,
                AdmissionError::PendingUnknown,
                |_, _| Ok(())
            ),
            Err(AdmissionError::PendingUnknown)
        );
        drop(admission);
        assert_eq!(
            pending_gate.try_enter().err(),
            Some(AdmissionError::PendingUnknown)
        );
    }

    #[test]
    fn relative_open_handles_expected_kind_and_missing_without_creation() {
        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let mut dir = TestDir::new();
        let root_path = dir.create_dir("root");
        let non_directory_path =
            dir.create_file("not-a-directory.bin", b"root rejection is read-only");
        dir.create_file("root\\leaf.bin", b"owned relative-open test");
        dir.create_dir("root\\subdir");
        let root = open_directory(&root_path);
        let non_directory = File::open(&non_directory_path).unwrap();
        assert_eq!(
            open_existing_child(
                &non_directory,
                OsStr::new("leaf.bin"),
                ExpectedChildKind::File
            )
            .err(),
            Some(OpenChildError::RootNotDirectory)
        );

        let first =
            open_existing_child(&root, OsStr::new("leaf.bin"), ExpectedChildKind::File).unwrap();
        let second =
            open_existing_child(&root, OsStr::new("leaf.bin"), ExpectedChildKind::File).unwrap();
        let first_facts = first.observe().unwrap();
        let second_facts = second.observe().unwrap();
        assert!(first_facts.same_open_object_as(&second_facts));

        let subdir =
            open_existing_child(&root, OsStr::new("subdir"), ExpectedChildKind::Directory).unwrap();
        assert!(subdir.observe().unwrap().is_directory());

        assert_eq!(
            open_existing_child(&root, OsStr::new("subdir"), ExpectedChildKind::File).err(),
            Some(OpenChildError::UnexpectedChildKind)
        );
        assert_eq!(
            open_existing_child(&root, OsStr::new("missing"), ExpectedChildKind::File).err(),
            Some(OpenChildError::OpenFailed)
        );
        let optional_file = |name: &str| {
            open_optional_existing_file_with_access(
                &root,
                OsStr::new(name),
                ExpectedChildKind::File,
                FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                &[],
            )
        };
        assert!(optional_file("missing").unwrap().is_none());
        let existing = optional_file("leaf.bin").unwrap().unwrap();
        assert!(observe_handle(&existing)
            .unwrap()
            .same_open_object_as(&first_facts));
        assert_eq!(
            optional_file("subdir").unwrap_err(),
            OpenChildError::UnexpectedChildKind
        );
        assert!(!dir.path("root\\missing").exists());
        assert_eq!(
            fs::read(dir.path("root\\leaf.bin")).unwrap(),
            b"owned relative-open test"
        );
        assert_eq!(
            fs::read(&non_directory_path).unwrap(),
            b"root rejection is read-only"
        );
        drop((first, second, subdir));
        drop(non_directory);
        drop(root);
    }

    #[cfg(feature = "protected-transaction-storage")]
    #[test]
    fn exclusive_child_open_reports_busy_and_releases_for_retry() {
        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let mut dir = TestDir::new();
        let root_path = dir.create_dir("root");
        dir.create_file("root\\transaction.lock", b"");
        let root = open_directory(&root_path);

        let lease = open_existing_file_with_access(
            &root,
            OsStr::new("transaction.lock"),
            ExpectedChildKind::File,
            FILE_READ_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            0,
            &[],
        )
        .unwrap();
        assert_eq!(
            open_existing_file_with_access(
                &root,
                OsStr::new("transaction.lock"),
                ExpectedChildKind::File,
                FILE_READ_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                0,
                &[],
            )
            .err(),
            Some(OpenChildError::Busy)
        );
        drop(lease);

        let reopened = open_existing_file_with_access(
            &root,
            OsStr::new("transaction.lock"),
            ExpectedChildKind::File,
            FILE_READ_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            0,
            &[],
        )
        .unwrap();
        drop(reopened);
        assert_eq!(fs::read(dir.path("root\\transaction.lock")).unwrap(), b"");
        drop(root);
    }

    #[test]
    fn held_root_handle_survives_rename_and_path_replacement() {
        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let mut dir = TestDir::new();
        let root_path = dir.create_dir("root");
        let original_child_path = root_path.join("child.bin");
        let mut child = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&original_child_path)
            .unwrap();
        child.write_all(b"original child").unwrap();
        drop(child);
        dir.remember_file(original_child_path.clone());
        let replacement_path = dir.create_dir("replacement");
        let replacement_child = replacement_path.join("child.bin");
        let mut replacement = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&replacement_child)
            .unwrap();
        replacement.write_all(b"replacement child").unwrap();
        drop(replacement);
        dir.remember_file(replacement_child);

        let root = open_directory(&root_path);
        let moved_root = dir.path("root-moved");
        dir.rename_dir(&root_path, moved_root);
        dir.rename_dir(&replacement_path, root_path.clone());

        let from_held_root =
            open_existing_child(&root, OsStr::new("child.bin"), ExpectedChildKind::File).unwrap();
        let from_moved_path = File::open(dir.path("root-moved").join("child.bin")).unwrap();
        let from_replacement_path = File::open(root_path.join("child.bin")).unwrap();
        let held_facts = from_held_root.observe().unwrap();
        let original_facts = observe_handle(&from_moved_path).unwrap();
        let replacement_facts = observe_handle(&from_replacement_path).unwrap();
        assert!(original_facts.same_open_object_as(&held_facts));
        assert!(!held_facts.same_open_object_as(&replacement_facts));
        drop((from_held_root, from_moved_path, from_replacement_path));
        drop(root);
    }

    #[test]
    fn temporary_symlink_is_opened_as_reparse_and_refused() {
        let _serial = NATIVE_TEST_LOCK.lock().unwrap();
        let mut dir = TestDir::new();
        let root_path = dir.create_dir("root");
        let target = dir.path("target.bin");
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .unwrap();
        file.write_all(b"symlink target remains untouched").unwrap();
        drop(file);
        dir.remember_file(target.clone());

        let link = root_path.join("link.bin");
        let mut link_wide: Vec<u16> = link.as_os_str().encode_wide().collect();
        link_wide.push(0);
        let mut target_wide: Vec<u16> = target.as_os_str().encode_wide().collect();
        target_wide.push(0);
        // This uses only the test-owned temporary directory and asks Windows
        // for unprivileged symlink creation. Failure is a blocked fixture, not
        // a skipped pass or a reason to change system settings.
        let result = unsafe {
            CreateSymbolicLinkW(
                link_wide.as_ptr(),
                target_wide.as_ptr(),
                SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE,
            )
        };
        assert!(
            result,
            "BLOCKED: unprivileged owned-temp symlink unavailable"
        );
        dir.remember_file(link.clone());

        let root = open_directory(&root_path);
        assert_eq!(
            open_existing_child(&root, OsStr::new("link.bin"), ExpectedChildKind::File).err(),
            Some(OpenChildError::ChildReparsePoint)
        );

        let target_dir = dir.create_dir("directory-target");
        let directory_link = root_path.join("directory-link");
        let mut directory_link_wide: Vec<u16> = directory_link.as_os_str().encode_wide().collect();
        directory_link_wide.push(0);
        let mut target_dir_wide: Vec<u16> = target_dir.as_os_str().encode_wide().collect();
        target_dir_wide.push(0);
        let directory_result = unsafe {
            CreateSymbolicLinkW(
                directory_link_wide.as_ptr(),
                target_dir_wide.as_ptr(),
                SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE | SYMBOLIC_LINK_FLAG_DIRECTORY,
            )
        };
        assert!(
            directory_result,
            "BLOCKED: owned-temp directory symlink unavailable"
        );
        dir.remember_dir(directory_link);
        assert_eq!(
            open_existing_child(
                &root,
                OsStr::new("directory-link"),
                ExpectedChildKind::Directory
            )
            .err(),
            Some(OpenChildError::ChildReparsePoint)
        );
        drop(root);
    }
}
