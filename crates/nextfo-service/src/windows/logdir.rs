//! `%ProgramData%\Nextfo\logs` for the audit log, created with a protected
//! DACL (SYSTEM and Administrators only) so other users cannot read, plant,
//! or rewrite audit files. Only the service calls [`ensure_audit_dir`]; tests
//! use a temp dir.

use std::io;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;

use super::pipe::SecurityDescriptor;
use crate::audit::LOG_DIR_SDDL;

/// `%ProgramData%\Nextfo\logs` (falls back to `C:\ProgramData`).
pub fn audit_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("Nextfo").join("logs")
}

/// Creates `dir` (one level) with the DACL `sddl`. An existing directory is
/// left as it is.
pub fn create_protected_dir(dir: &Path, sddl: &str) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let sd = SecurityDescriptor::from_sddl(sddl)?;
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.as_ptr(),
        bInheritHandle: 0,
    };
    let wide: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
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

/// Creates `%ProgramData%\Nextfo` and `…\logs` with the protected DACL.
pub fn ensure_audit_dir() -> io::Result<PathBuf> {
    let dir = audit_dir();
    if let Some(parent) = dir.parent() {
        create_protected_dir(parent, LOG_DIR_SDDL)?;
    }
    create_protected_dir(&dir, LOG_DIR_SDDL)?;
    Ok(dir)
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
}
