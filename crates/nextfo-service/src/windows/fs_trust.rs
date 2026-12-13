//! Windows glue for [`crate::fs_trust`]: collects owner / DACL / reparse
//! facts through handles opened with `FILE_FLAG_OPEN_REPARSE_POINT` (links
//! are inspected, never followed), and reads a client file from the same
//! handle it checked, so the file cannot be swapped between check and read.

use std::fs::File;
use std::io::{self, Read};
use std::os::windows::io::FromRawHandle;
use std::path::Path;

use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    GetAce, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, INHERIT_ONLY_ACE,
    OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING, READ_CONTROL,
};

use super::pipe::sid_string;
use crate::audit::{FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT};
use crate::fs_trust::{
    check_admin_dir, check_admin_file, check_clash_bin, check_client_file, check_path_text,
    component_prefixes, parse_registered, pin_trusted_binary, BinRefusal, FileRefusal, ObjectFacts,
    PinOps, TrustRoots, PIN_SHARE_MODE,
};

/// ACE types that grant access (plain and callback). Object ACE types do not
/// occur on files; they are treated as granting too, which can only refuse
/// more.
const ALLOW_TYPES: [u8; 4] = [0x00, 0x05, 0x09, 0x0b];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: we own the handle.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

impl Handle {
    fn into_file(self) -> File {
        let h = self.0;
        std::mem::forget(self);
        // SAFETY: ownership of the valid handle moves into the File.
        unsafe { File::from_raw_handle(h as _) }
    }
}

fn open_no_follow(path: &str, access: u32) -> io::Result<Handle> {
    let w = wide(path);
    // SAFETY: NUL-terminated path; no security attributes or template.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(Handle(h))
}

struct LocalSd(PSECURITY_DESCRIPTOR);

impl Drop for LocalSd {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by GetSecurityInfo.
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}

/// Owner, DACL and attribute facts for an open handle.
fn handle_facts(h: &Handle) -> io::Result<ObjectFacts> {
    // SAFETY: zeroed POD out-parameter.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: valid handle and out-pointer.
    if unsafe { GetFileInformationByHandle(h.0, &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut owner: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: valid handle; the returned pointers point into `sd`, freed by LocalSd.
    let rc = unsafe {
        GetSecurityInfo(
            h.0,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    let sd = LocalSd(sd);
    if rc != 0 {
        return Err(io::Error::from_raw_os_error(rc as i32));
    }
    let owner_sid = if owner.is_null() {
        String::new()
    } else {
        sid_string(owner)?
    };
    let mut allow_aces = Vec::new();
    let null_dacl = dacl.is_null();
    if !null_dacl {
        // SAFETY: `dacl` points to a valid ACL inside `sd`.
        let count = unsafe { (*dacl).AceCount };
        for i in 0..u32::from(count) {
            let mut ace: *mut core::ffi::c_void = std::ptr::null_mut();
            // SAFETY: index < AceCount.
            if unsafe { GetAce(dacl, i, &mut ace) } == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: every ACE starts with an ACE_HEADER.
            let header = unsafe { *(ace as *const ACE_HEADER) };
            if !ALLOW_TYPES.contains(&header.AceType)
                || u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0
            {
                continue;
            }
            // SAFETY: ACCESS_ALLOWED_ACE layout: header, mask, SID.
            let mask = unsafe { *((ace as *const u8).add(4) as *const u32) };
            let sid_ptr = if header.AceType == 0x00 || header.AceType == 0x09 {
                // SAFETY: SID starts after header (4) + mask (4).
                unsafe { (ace as *mut u8).add(8) }
            } else {
                // Object ACE: flags field and optional GUIDs; record a
                // non-admin trustee so the decision refuses on any write.
                allow_aces.push(("object-ace".to_string(), mask));
                continue;
            };
            allow_aces.push((sid_string(sid_ptr.cast())?, mask));
        }
    }
    drop(sd);
    Ok(ObjectFacts {
        is_reparse_point: info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0,
        is_directory: info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
        owner_sid,
        size: (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow),
        null_dacl,
        allow_aces,
    })
}

/// Opens a regular file without following a link (C-4): the object at
/// `path` itself must not be a reparse point or a directory, judged
/// through the opened handle, so a link swapped in after any earlier
/// path check is refused instead of followed. The returned handle
/// pins the verified object for reading.
pub(crate) fn open_regular_no_follow(path: &Path) -> io::Result<File> {
    let text = path
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "non-UTF-8 path"))?;
    let h = open_no_follow(text, GENERIC_READ | FILE_READ_ATTRIBUTES)?;
    let facts = handle_facts(&h)?;
    if facts.is_reparse_point || facts.is_directory {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "reparse point or directory",
        ));
    }
    Ok(h.into_file())
}

/// Facts for one path, inspected without following a link.
pub fn object_facts(path: &str) -> io::Result<ObjectFacts> {
    let h = open_no_follow(path, READ_CONTROL | FILE_READ_ATTRIBUTES)?;
    handle_facts(&h)
}

/// Reads a client-supplied config file for `caller_sid` after
/// [`check_client_file`], from the same handle that was checked. Errors carry
/// no path and no content.
pub fn read_client_file(
    path: &str,
    caller_sid: Option<&str>,
    max_bytes: u64,
) -> Result<Vec<u8>, FileRefusal> {
    check_path_text(path).map_err(FileRefusal::Path)?;
    let h = open_no_follow(path, GENERIC_READ | READ_CONTROL | FILE_READ_ATTRIBUTES)
        .map_err(|_| FileRefusal::Unreadable)?;
    let facts = handle_facts(&h).map_err(|_| FileRefusal::Unreadable)?;
    check_client_file(&facts, caller_sid, max_bytes)?;
    let mut out = Vec::new();
    h.into_file()
        .take(max_bytes + 1)
        .read_to_end(&mut out)
        .map_err(|_| FileRefusal::Unreadable)?;
    if out.len() as u64 > max_bytes {
        return Err(FileRefusal::TooLarge);
    }
    Ok(out)
}

/// Facts for every component of `path`, root first.
pub fn component_facts(path: &str) -> Result<Vec<ObjectFacts>, BinRefusal> {
    check_path_text(path).map_err(BinRefusal::Path)?;
    component_prefixes(path)
        .iter()
        .map(|p| object_facts(p).map_err(|_| BinRefusal::Unreadable))
        .collect()
}

/// Trust roots for clash-rs: the Program Files environment values plus the
/// paths registered in `config_path` (normally
/// `%ProgramData%\Nextfo\service.json`). A missing config means no registered
/// paths; a config that exists but is not admin-owned / admin-only writable,
/// or does not parse, is an error.
pub fn trust_roots(config_path: &str) -> Result<TrustRoots, String> {
    let program_files = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .filter(|v| check_path_text(v).is_ok())
        .collect();
    let registered = match component_facts(config_path) {
        Err(BinRefusal::Unreadable) if !std::path::Path::new(config_path).exists() => Vec::new(),
        Err(e) => return Err(format!("service config refused: {e}")),
        Ok(components) => {
            let (_file, dirs) = components.split_last().ok_or("service config refused")?;
            // C-18: directory DACLs are checked, not only ownership,
            // and the config is read from the same handle whose facts
            // were checked, so it cannot be swapped between check and
            // read.
            for d in dirs.iter().skip(1) {
                check_admin_dir(d)
                    .map_err(|_| "service config directory is not admin-only writable")?;
            }
            let handle = open_no_follow(
                config_path,
                GENERIC_READ | READ_CONTROL | FILE_READ_ATTRIBUTES,
            )
            .map_err(|_| "service config could not be read".to_string())?;
            let facts = handle_facts(&handle)
                .map_err(|_| "service config could not be read".to_string())?;
            check_admin_file(&facts).map_err(|e| format!("service config refused: {e}"))?;
            if facts.size > crate::fs_trust::MAX_CLIENT_FILE_BYTES {
                return Err("service config refused: file is too large".into());
            }
            let mut bytes = Vec::new();
            handle
                .into_file()
                .take(crate::fs_trust::MAX_CLIENT_FILE_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| "service config could not be read".to_string())?;
            if bytes.len() as u64 > crate::fs_trust::MAX_CLIENT_FILE_BYTES {
                return Err("service config refused: file is too large".into());
            }
            let text = String::from_utf8(bytes)
                .map_err(|_| "service config could not be read".to_string())?;
            parse_registered(&text)?
        }
    };
    Ok(TrustRoots {
        program_files,
        registered,
    })
}

/// Verifies a `--clash-bin` path for the service (see
/// [`crate::fs_trust::check_clash_bin`]).
pub fn verify_clash_bin(path: &str, roots: &TrustRoots) -> Result<(), BinRefusal> {
    check_path_text(path).map_err(BinRefusal::Path)?;
    if !crate::fs_trust::location_trusted(path, roots) {
        return Err(BinRefusal::NotInTrustedLocation);
    }
    let facts = component_facts(path)?;
    check_clash_bin(path, &facts, roots)
}

/// A verified binary held open with read-only sharing
/// ([`PIN_SHARE_MODE`]): while it lives the file cannot be written, deleted
/// or renamed, so what the session copies and runs is what was verified.
pub struct PinnedFile {
    handle: Handle,
    path: String,
}

// SAFETY: a file HANDLE may be used and closed from any thread.
unsafe impl Send for PinnedFile {}

impl PinnedFile {
    /// The verified path.
    pub fn path(&self) -> &str {
        &self.path
    }
}

/// Opens `path` without following links, sharing read only.
pub fn open_pinned(path: &str) -> io::Result<PinnedFile> {
    let w = wide(path);
    // SAFETY: NUL-terminated path; no security attributes or template.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            GENERIC_READ | READ_CONTROL | FILE_READ_ATTRIBUTES,
            PIN_SHARE_MODE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(PinnedFile {
        handle: Handle(h),
        path: path.to_string(),
    })
}

/// The real [`PinOps`].
pub struct RealPinOps;

impl PinOps for RealPinOps {
    type Pin = PinnedFile;
    fn open_pinned(&mut self, path: &str) -> Result<PinnedFile, BinRefusal> {
        open_pinned(path).map_err(|_| BinRefusal::Unreadable)
    }
    fn pinned_facts(&mut self, pin: &PinnedFile) -> Result<ObjectFacts, BinRefusal> {
        handle_facts(&pin.handle).map_err(|_| BinRefusal::Unreadable)
    }
    fn dir_facts(&mut self, dir: &str) -> Result<ObjectFacts, BinRefusal> {
        object_facts(dir).map_err(|_| BinRefusal::Unreadable)
    }
}

/// Pins `path`, then verifies it ([`pin_trusted_binary`]); the returned pin
/// must be kept until the binary has been copied / started.
pub fn pin_verified_binary(path: &str, roots: &TrustRoots) -> Result<PinnedFile, BinRefusal> {
    pin_trusted_binary(&mut RealPinOps, path, roots)
}

/// Private diagnostic reader: caller supplies the strict pure trust predicate.
pub(crate) fn timing_read(
    path: &str,
    max: u64,
    trusted: impl Fn(&ObjectFacts) -> bool,
) -> Option<(Vec<u8>, File)> {
    let pin = open_pinned(path).ok()?;
    if !trusted(&handle_facts(&pin.handle).ok()?) {
        return None;
    }
    let mut file = pin.handle.into_file();
    let mut out = Vec::new();
    (&mut file).take(max + 1).read_to_end(&mut out).ok()?;
    (out.len() as u64 <= max).then_some((out, file))
}

pub(crate) fn timing_file_trusted(file: &File, trusted: impl Fn(&ObjectFacts) -> bool) -> bool {
    use std::os::windows::io::AsRawHandle;
    let borrowed = std::mem::ManuallyDrop::new(Handle(file.as_raw_handle() as _));
    handle_facts(&borrowed).is_ok_and(|facts| trusted(&facts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_trust::{MAX_CLIENT_FILE_BYTES, SID_ADMINISTRATORS};
    use std::process::Command;

    const OTHER: &str = "S-1-5-21-1000000001-1000000002-1000000003-1003";

    fn temp_file(name: &str, body: &[u8]) -> (std::path::PathBuf, String) {
        let dir =
            std::env::temp_dir().join(format!("nextfo-fstrust-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("exit.yaml");
        std::fs::write(&p, body).unwrap();
        let s = p.to_str().unwrap().to_string();
        (dir, s)
    }

    fn restrict_file_to_owner(path: &str, owner_sid: &str) {
        let reset = Command::new("icacls")
            .arg(path)
            .arg("/reset")
            .output()
            .expect("icacls is available on Windows");
        assert!(
            reset.status.success(),
            "failed to reset fixture ACL ({})",
            reset.status
        );
        let grant = format!("*{owner_sid}:F");
        let output = Command::new("icacls")
            .arg(path)
            .args(["/inheritance:r", "/grant:r"])
            .arg(grant)
            .output()
            .expect("icacls is available on Windows");
        assert!(
            output.status.success(),
            "failed to prepare owner-only ACL fixture ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }

    #[test]
    fn reads_own_file_and_refuses_other_caller() {
        let (dir, p) = temp_file("own", b"landing: example.com\n");
        let facts = object_facts(&p).unwrap();
        assert!(!facts.is_reparse_point && !facts.is_directory);
        assert!(facts.owner_sid.starts_with("S-1-5-"));
        restrict_file_to_owner(&p, &facts.owner_sid);
        let got = read_client_file(&p, Some(&facts.owner_sid), MAX_CLIENT_FILE_BYTES)
            .unwrap_or_else(|error| {
                let masks = object_facts(&p)
                    .map(|current| {
                        current
                            .allow_aces
                            .into_iter()
                            .map(|(_, mask)| mask)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                panic!("owner-only fixture refused: {error:?}; ACE masks: {masks:?}");
            });
        assert_eq!(got, b"landing: example.com\n");
        let other = read_client_file(&p, Some(OTHER), MAX_CLIENT_FILE_BYTES);
        if facts.owner_sid == SID_ADMINISTRATORS {
            assert!(other.is_ok(), "Administrators-owned files are accepted");
        } else {
            assert_eq!(other, Err(FileRefusal::OwnerNotAllowed));
        }
        assert_eq!(
            read_client_file(&p, Some(&facts.owner_sid), 4),
            Err(FileRefusal::TooLarge)
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn directories_missing_and_relative_paths_are_refused() {
        let (dir, _p) = temp_file("dir", b"x");
        let d = dir.to_str().unwrap();
        let owner = object_facts(d).unwrap().owner_sid;
        assert_eq!(
            read_client_file(d, Some(&owner), MAX_CLIENT_FILE_BYTES),
            Err(FileRefusal::NotAFile)
        );
        let missing = format!("{d}\\missing.yaml");
        assert_eq!(
            read_client_file(&missing, Some(&owner), MAX_CLIENT_FILE_BYTES),
            Err(FileRefusal::Unreadable)
        );
        assert!(matches!(
            read_client_file("exit.yaml", Some(&owner), MAX_CLIENT_FILE_BYTES),
            Err(FileRefusal::Path(_))
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn system_binary_facts_are_admin_only_and_temp_binary_is_refused() {
        // Read-only probe of a stock system binary, registered as if by an
        // admin: every component is admin-owned and admin-only writable.
        let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let cmd = format!("{windir}\\System32\\cmd.exe");
        let reg = TrustRoots {
            program_files: vec![],
            registered: vec![cmd.clone()],
        };
        assert_eq!(verify_clash_bin(&cmd, &reg), Ok(()));
        assert_eq!(
            verify_clash_bin(&cmd, &TrustRoots::default()),
            Err(BinRefusal::NotInTrustedLocation)
        );
        // A binary in the user's temp directory is refused even if registered.
        let (dir, p) = temp_file("bin", b"MZ");
        let reg = TrustRoots {
            program_files: vec![],
            registered: vec![p.clone()],
        };
        assert!(verify_clash_bin(&p, &reg).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_service_config_means_no_registered_paths() {
        let roots = trust_roots(r"C:\nextfo-test-missing-dir\service.json").unwrap();
        assert!(roots.registered.is_empty());
        assert!(!roots.program_files.is_empty());
    }

    #[test]
    fn pinned_file_cannot_be_written_renamed_or_deleted_until_released() {
        let (dir, p) = temp_file("pin", b"MZ");
        let pin = open_pinned(&p).unwrap();
        assert_eq!(pin.path(), p);
        // Reading still works (process creation / LoadLibrary need only this).
        assert_eq!(std::fs::read(&p).unwrap(), b"MZ");
        assert!(std::fs::OpenOptions::new().write(true).open(&p).is_err());
        assert!(std::fs::rename(&p, dir.join("moved.exe")).is_err());
        assert!(std::fs::remove_file(&p).is_err());
        drop(pin);
        std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pin_verified_binary_accepts_registered_system_binary_and_refuses_temp() {
        let windir = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        let cmd = format!("{windir}\\System32\\cmd.exe");
        let reg = TrustRoots {
            program_files: vec![],
            registered: vec![cmd.clone()],
        };
        let pin = pin_verified_binary(&cmd, &reg).unwrap();
        assert_eq!(pin.path(), cmd);
        drop(pin);
        let (dir, p) = temp_file("pinbin", b"MZ");
        let reg = TrustRoots {
            program_files: vec![],
            registered: vec![p.clone()],
        };
        assert!(pin_verified_binary(&p, &reg).is_err());
        // The refused file is not left pinned.
        std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
