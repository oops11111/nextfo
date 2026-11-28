//! `%ProgramData%\Nextfo\logs` for the audit log, created with a protected
//! DACL (SYSTEM and Administrators only) so other users cannot read, plant,
//! or rewrite audit files. An existing directory is checked and reset by
//! [`secure_audit_dir`] ([`crate::logdir_policy`]). Only the service calls
//! it; tests use a temp dir and never reset ACLs.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{SetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    GetSecurityDescriptorDacl, GetSecurityDescriptorOwner, ACL, DACL_SECURITY_INFORMATION,
    OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};

use super::pipe::SecurityDescriptor;
use crate::audit::{FILE_ATTRIBUTE_REPARSE_POINT, LOG_DIR_SDDL};
use crate::logdir_policy::{is_audit_file_name, secure_log_dirs, DirOps, LogSetup, PathProbe};

/// Owner Administrators + protected DACL for an existing log directory.
pub const RESET_DIR_SDDL: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
/// Same for an existing log file (no inheritance flags on a file).
pub const RESET_FILE_SDDL: &str = "O:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)";

fn wide_path(p: &Path) -> Vec<u16> {
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle from CreateFileW.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Sets owner + protected DACL on the object at `p` itself: opened with
/// `FILE_FLAG_OPEN_REPARSE_POINT`, and refused if that object is a reparse
/// point, so a link swapped in after the probe is never followed.
pub fn reset_acl_no_follow(p: &Path, is_dir: bool) -> io::Result<()> {
    let sd = SecurityDescriptor::from_sddl(if is_dir {
        RESET_DIR_SDDL
    } else {
        RESET_FILE_SDDL
    })?;
    let w = wide_path(p);
    let mut flags = FILE_FLAG_OPEN_REPARSE_POINT;
    if is_dir {
        flags |= FILE_FLAG_BACKUP_SEMANTICS;
    }
    // SAFETY: NUL-terminated path; no security attributes; no template.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            READ_CONTROL | WRITE_DAC | WRITE_OWNER,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            flags,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let h = Handle(h);
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: valid handle and out pointer.
    if unsafe { GetFileInformationByHandle(h.0, &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "reparse point",
        ));
    }
    let mut owner: PSID = std::ptr::null_mut();
    let mut owner_defaulted = 0;
    let mut present = 0;
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut dacl_defaulted = 0;
    // SAFETY: `sd` is a valid descriptor; out pointers are valid and point
    // into `sd`, which outlives the SetSecurityInfo call.
    unsafe {
        if GetSecurityDescriptorOwner(sd.as_ptr(), &mut owner, &mut owner_defaulted) == 0
            || GetSecurityDescriptorDacl(sd.as_ptr(), &mut present, &mut dacl, &mut dacl_defaulted)
                == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    if owner.is_null() || present == 0 || dacl.is_null() {
        return Err(io::Error::other("bad reset descriptor"));
    }
    // SAFETY: valid handle opened with WRITE_DAC | WRITE_OWNER.
    let rc = unsafe {
        SetSecurityInfo(
            h.0,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION
                | DACL_SECURITY_INFORMATION
                | PROTECTED_DACL_SECURITY_INFORMATION,
            owner,
            std::ptr::null_mut(),
            dacl,
            std::ptr::null(),
        )
    };
    if rc != 0 {
        return Err(io::Error::from_raw_os_error(rc as i32));
    }
    Ok(())
}

/// Read-only probe that does not follow links.
pub fn probe_no_follow(p: &Path) -> io::Result<PathProbe> {
    use std::os::windows::fs::MetadataExt;
    match std::fs::symlink_metadata(p) {
        Ok(m) => Ok(PathProbe {
            exists: true,
            is_dir: m.is_dir(),
            is_reparse_point: m.file_type().is_symlink()
                || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0,
        }),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(PathProbe::default()),
        Err(e) => Err(e),
    }
}

/// The real [`DirOps`].
pub struct RealDirOps;

impl DirOps for RealDirOps {
    fn probe(&self, p: &Path) -> io::Result<PathProbe> {
        probe_no_follow(p)
    }
    fn create_protected(&mut self, p: &Path) -> io::Result<()> {
        create_protected_dir(p, LOG_DIR_SDDL)
    }
    fn reset_acl(&mut self, p: &Path, is_dir: bool) -> io::Result<()> {
        reset_acl_no_follow(p, is_dir)
    }
    fn audit_files(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir)? {
            let e = e?;
            if e.file_name().to_str().is_some_and(is_audit_file_name) {
                out.push(e.path());
            }
        }
        out.sort();
        Ok(out)
    }
}

/// Service startup: secure `%ProgramData%\Nextfo` and `…\logs`.
pub fn secure_audit_dir() -> LogSetup {
    let dir = audit_dir();
    let mut levels = Vec::new();
    if let Some(parent) = dir.parent() {
        levels.push(parent.to_path_buf());
    }
    levels.push(dir);
    secure_log_dirs(&mut RealDirOps, &levels)
}

/// Service startup: secure `%ProgramData%\Nextfo\run`, the session work
/// directory (clash-rs profile, copied binaries, first-hop cache), with the
/// same create / reset rules as the log directory. `None` (connect refused)
/// if it is a reparse point or cannot be secured.
pub fn secure_run_dir() -> Option<PathBuf> {
    let dir = super::session_host::run_dir();
    let mut levels = Vec::new();
    if let Some(parent) = dir.parent() {
        levels.push(parent.to_path_buf());
    }
    levels.push(dir);
    match secure_log_dirs(&mut RealDirOps, &levels) {
        LogSetup::Enabled(d) => Some(d),
        LogSetup::Disabled(_) => None,
    }
}

/// `%ProgramData%\Nextfo\config` secured like the run directory, as a
/// store with protected per-SID directories; `None` if it could not be
/// secured (import / imported-landing connect are then refused).
pub fn secure_config_store() -> Option<crate::config_store::ConfigStore> {
    let dir = super::session_host::config_dir();
    let mut levels = Vec::new();
    if let Some(parent) = dir.parent() {
        levels.push(parent.to_path_buf());
    }
    levels.push(dir);
    match secure_log_dirs(&mut RealDirOps, &levels) {
        LogSetup::Enabled(d) => Some(crate::config_store::ConfigStore::new(d, protected_subdir)),
        LogSetup::Disabled(_) => None,
    }
}

fn protected_subdir(p: &Path) -> io::Result<()> {
    create_protected_dir(p, RESET_DIR_SDDL)
}

/// `%ProgramData%\Nextfo\logs` (falls back to `C:\ProgramData`).
pub fn audit_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("Nextfo").join("logs")
}

/// Creates `dir` (one level) with the DACL `sddl`. An existing directory is
/// left as it is (the startup path probes and resets it separately).
pub fn create_protected_dir(dir: &Path, sddl: &str) -> io::Result<()> {
    let sd = SecurityDescriptor::from_sddl(sddl)?;
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.as_ptr(),
        bInheritHandle: 0,
    };
    let wide = wide_path(dir);
    // SAFETY: NUL-terminated path and valid security attributes.
    if unsafe { CreateDirectoryW(wide.as_ptr(), &sa) } == 0 {
        // SAFETY: trivially safe.
        let err = unsafe { GetLastError() };
        if err != ERROR_ALREADY_EXISTS {
            return Err(io::Error::from_raw_os_error(err as i32));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_dir_is_under_programdata() {
        let d = audit_dir();
        assert!(d.ends_with(Path::new("Nextfo").join("logs")));
    }

    // Creates and removes a directory under the user's temp dir only. The
    // test adds OWNER RIGHTS so a non-elevated test run can delete it again.
    #[test]
    fn protected_dir_in_temp() {
        let dir = std::env::temp_dir().join(format!("nextfo-logdir-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sddl = format!("{LOG_DIR_SDDL}(A;OICI;FA;;;OW)");
        create_protected_dir(&dir, &sddl).expect("create");
        create_protected_dir(&dir, &sddl).expect("idempotent");
        assert!(dir.is_dir());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    // Read-only probes in the temp dir (no ACL changes).
    #[test]
    fn probe_does_not_follow_and_reports_kinds() {
        let base = std::env::temp_dir().join(format!("nextfo-probe-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir(&base).unwrap();
        std::fs::write(base.join("audit.log"), "").unwrap();
        let d = probe_no_follow(&base).unwrap();
        assert!(d.exists && d.is_dir && !d.is_reparse_point);
        let f = probe_no_follow(&base.join("audit.log")).unwrap();
        assert!(f.exists && !f.is_dir && !f.is_reparse_point);
        assert_eq!(
            probe_no_follow(&base.join("missing")).unwrap(),
            PathProbe::default()
        );
        assert_eq!(
            RealDirOps.audit_files(&base).unwrap(),
            vec![base.join("audit.log")]
        );
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn reset_descriptors_parse_with_owner_administrators() {
        for sddl in [RESET_DIR_SDDL, RESET_FILE_SDDL] {
            assert!(sddl.starts_with("O:BAD:P"));
            SecurityDescriptor::from_sddl(sddl).expect("valid SDDL");
        }
    }
}
