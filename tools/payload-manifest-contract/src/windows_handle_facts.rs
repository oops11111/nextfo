//! Bounded Windows observations from a caller-owned file handle.
//!
//! These observations do not establish how the caller opened the handle, nor
//! prove no-follow traversal, ownership, ACLs, a trusted root, or permission to
//! perform an operation. Two separate information queries are not one atomic
//! metadata snapshot. Identifiers are only for comparing open handles while
//! the underlying objects remain open; they are not permanent identities or
//! authentication.

use std::fs::File;
use std::marker::PhantomData;

/// Fixed error categories; no paths, IDs, or operating-system error text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObservationError {
    QueryFailed,
    UnsupportedIdentity,
    UnsupportedHandleType,
}

/// A file-object classification observed from the supplied handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObservedObjectKind {
    NonDirectoryFile,
    Directory,
}

/// Volume and file identity are retained privately and never formatted.
#[derive(Clone, Copy, PartialEq, Eq)]
struct HandleIdentity {
    volume_serial: u64,
    file_id: [u8; 16],
}

/// Owned metadata returned from two queries on the same borrowed handle.
///
/// This value is an observation only. It does not certify the path used to
/// obtain the handle or freeze mutable link-count/type metadata.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct HandleFacts<'file> {
    identity: HandleIdentity,
    kind: ObservedObjectKind,
    is_reparse_point: bool,
    link_count: u32,
    _file_borrow: PhantomData<&'file File>,
}

impl HandleFacts<'_> {
    /// Whether two observations report the same filesystem volume.
    #[cfg(all(windows, feature = "protected-transaction-storage"))]
    pub(crate) fn same_volume_as(&self, other: &Self) -> bool {
        self.identity.volume_serial == other.identity.volume_serial
    }

    /// Whether two observations identify the same volume/file pair.
    pub fn same_open_object_as(&self, other: &Self) -> bool {
        self.identity == other.identity
    }

    /// The handle reported a directory attribute.
    pub fn is_directory(&self) -> bool {
        self.kind == ObservedObjectKind::Directory
    }

    /// The handle reported the reparse-point attribute. This says nothing
    /// about whether the handle was opened with reparse processing disabled.
    pub fn is_reparse_point(&self) -> bool {
        self.is_reparse_point
    }

    /// Number of links reported for the opened object.
    pub fn link_count(&self) -> u32 {
        self.link_count
    }
}

/// Observe identity, type, reparse attribute, and link count from one borrowed
/// file handle. The returned facts cannot outlive that handle borrow. The
/// function does not read or modify file contents, change the cursor, close, or
/// reopen the supplied handle.
///
/// ```compile_fail
/// use std::fs::File;
/// use nextfo_payload_manifest_contract::windows_handle_facts::observe_handle;
/// let file = File::open("caller-selected-path").unwrap();
/// let facts = observe_handle(&file).unwrap();
/// drop(file);
/// let _ = facts.link_count();
/// ```
pub fn observe_handle<'file>(file: &'file File) -> Result<HandleFacts<'file>, ObservationError> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FileIdInfo, GetFileInformationByHandle, GetFileInformationByHandleEx, GetFileType,
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_ID_INFO, FILE_TYPE_DISK,
    };

    let handle = file.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
    // SAFETY: `file` owns a live Windows handle for this call, and GetFileType
    // does not retain or close the borrowed handle.
    if unsafe { GetFileType(handle) } != FILE_TYPE_DISK {
        return Err(ObservationError::UnsupportedHandleType);
    }

    let mut basic = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `file` owns a live Windows handle and `basic` is a properly
    // aligned writable output structure for this synchronous query.
    if unsafe { GetFileInformationByHandle(handle, &mut basic) } == 0 {
        return Err(ObservationError::QueryFailed);
    }

    let mut identity = FILE_ID_INFO::default();
    // SAFETY: `file` owns a live Windows handle; `identity` is a properly
    // aligned output structure and its exact size is supplied.
    if unsafe {
        GetFileInformationByHandleEx(
            handle,
            FileIdInfo,
            (&mut identity as *mut FILE_ID_INFO).cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        )
    } == 0
    {
        return Err(ObservationError::QueryFailed);
    }
    if identity.FileId.Identifier == [0; 16] {
        return Err(ObservationError::UnsupportedIdentity);
    }

    let kind = if basic.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        ObservedObjectKind::Directory
    } else {
        ObservedObjectKind::NonDirectoryFile
    };
    Ok(HandleFacts {
        identity: HandleIdentity {
            volume_serial: identity.VolumeSerialNumber,
            file_id: identity.FileId.Identifier,
        },
        kind,
        is_reparse_point: basic.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0,
        link_count: basic.nNumberOfLinks,
        _file_borrow: PhantomData,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File, OpenOptions};
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

    struct TestDir {
        path: PathBuf,
        files: Vec<PathBuf>,
    }

    impl TestDir {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock after epoch")
                .as_nanos();
            let serial = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "nextfo-handle-facts-{}-{nonce}-{serial}",
                std::process::id()
            ));
            fs::create_dir(&path).expect("create unique owned temp directory");
            Self {
                path,
                files: Vec::new(),
            }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.path.join(name)
        }

        fn create_file(&mut self, name: &str, contents: &[u8]) -> PathBuf {
            let path = self.path(name);
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .expect("create owned temp file exclusively");
            self.files.push(path.clone());
            file.write_all(contents).expect("write owned temp file");
            path
        }

        fn remember_created_file(&mut self, path: PathBuf) {
            self.files.push(path);
        }

        fn rename_owned_file(&mut self, from: &PathBuf, to: PathBuf) {
            let tracked = self
                .files
                .iter_mut()
                .find(|path| *path == from)
                .expect("renamed file belongs to this test directory");
            fs::rename(from, &to).expect("rename owned temp file");
            *tracked = to;
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            // Remove only files created/linked by this helper, then its exact
            // directory. During unwinding, avoid turning a test failure into
            // a second panic; successful tests still surface cleanup errors.
            for path in self.files.drain(..) {
                if let Err(error) = fs::remove_file(path) {
                    if error.kind() != std::io::ErrorKind::NotFound && !std::thread::panicking() {
                        panic!("remove owned temp file");
                    }
                }
            }
            if let Err(error) = fs::remove_dir(&self.path) {
                if error.kind() != std::io::ErrorKind::NotFound && !std::thread::panicking() {
                    panic!("remove owned temp directory");
                }
            }
        }
    }

    #[test]
    fn observes_file_without_changing_bytes_or_cursor() {
        let mut dir = TestDir::new();
        let path = dir.create_file("payload.bin", b"handle facts stay observational");

        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        file.seek(SeekFrom::Start(7)).unwrap();
        let position_before = file.stream_position().unwrap();
        let (is_directory, is_reparse_point, link_count, same_handle_stable) = {
            let facts = observe_handle(&file).expect("supported file identity query");
            let repeated = observe_handle(&file).unwrap();
            (
                facts.is_directory(),
                facts.is_reparse_point(),
                facts.link_count(),
                facts.same_open_object_as(&repeated),
            )
        };
        let position_after = file.stream_position().unwrap();
        assert_eq!(position_after, position_before);
        assert!(!is_directory);
        assert!(!is_reparse_point);
        assert_eq!(link_count, 1);
        assert!(same_handle_stable);

        file.seek(SeekFrom::Start(0)).unwrap();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"handle facts stay observational");
        drop(file);
    }

    #[test]
    fn open_handles_keep_identity_across_rename_and_distinguish_other_file() {
        let mut dir = TestDir::new();
        let original = dir.path("original.bin");
        let renamed = dir.path("renamed.bin");
        let other = dir.path("other.bin");
        dir.create_file("original.bin", b"same object");
        dir.create_file("other.bin", b"different object");
        let first = File::open(&original).unwrap();
        let second = File::open(&original).unwrap();
        let distinct = File::open(&other).unwrap();
        let first_before = observe_handle(&first).unwrap();
        let second_before = observe_handle(&second).unwrap();
        let distinct_facts = observe_handle(&distinct).unwrap();
        assert!(first_before.same_open_object_as(&second_before));
        assert!(!first_before.same_open_object_as(&distinct_facts));

        dir.rename_owned_file(&original, renamed.clone());
        let first_after = observe_handle(&first).unwrap();
        assert!(first_before.same_open_object_as(&first_after));
        assert!(second_before.same_open_object_as(&first_after));

        drop((first, second, distinct));
    }

    #[test]
    fn hard_link_count_tracks_owned_link_add_and_remove() {
        let mut dir = TestDir::new();
        let original = dir.path("original.bin");
        let linked = dir.path("linked.bin");
        dir.create_file("original.bin", b"one file, two names");
        let file = File::open(&original).unwrap();
        let before = observe_handle(&file).unwrap();
        assert_eq!(before.link_count(), 1);

        fs::hard_link(&original, &linked).unwrap();
        dir.remember_created_file(linked.clone());
        let linked_handle = File::open(&linked).unwrap();
        let linked_facts = observe_handle(&linked_handle).unwrap();
        assert!(before.same_open_object_as(&linked_facts));
        assert_eq!(linked_facts.link_count(), 2);
        drop(linked_handle);

        fs::remove_file(&linked).unwrap();
        let after = observe_handle(&file).unwrap();
        assert!(before.same_open_object_as(&after));
        assert_eq!(after.link_count(), 1);
        drop(file);
    }
}
