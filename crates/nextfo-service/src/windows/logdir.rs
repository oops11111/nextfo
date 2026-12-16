//! Secure one pinned service tree with a protected root and separate
//! results for file logging, work directories and configuration.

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
    FILE_ATTRIBUTE_DIRECTORY, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, READ_CONTROL,
    WRITE_DAC, WRITE_OWNER,
};

use super::pipe::SecurityDescriptor;
use crate::audit::{FILE_ATTRIBUTE_REPARSE_POINT, LOG_DIR_SDDL};
use crate::logdir_policy::{
    is_audit_file_name,
    service_dirs::{self, Ops},
    DirOps, LogDirRefusal as Refusal, LogSetup, PathProbe,
};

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

use crate::startup_trace::{count, Counter};

#[path = "logdir_acl.rs"]
mod acl;

struct Pin {
    handle: Handle,
    identity: (u32, u32, u32),
    dir: bool,
    managed: bool,
}

fn identity(h: &Handle, dir: bool) -> io::Result<(u32, u32, u32)> {
    // SAFETY: valid handle, initialized POD output buffer.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(h.0, &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != dir
        || (!dir && info.nNumberOfLinks != 1)
        || (info.nFileIndexHigh == 0 && info.nFileIndexLow == 0)
    {
        return Err(io::Error::other("unsafe service path"));
    }
    Ok((
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ))
}

impl Pin {
    fn open(path: &Path, dir: bool, managed: bool, access: u32, share: u32) -> io::Result<Self> {
        let w = wide_path(path);
        // SAFETY: valid terminated path. The final component cannot be
        // traversed, and each parent stays pinned without delete sharing.
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                access | FILE_READ_ATTRIBUTES,
                share,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let handle = Handle(h);
        let identity = identity(&handle, dir)?;
        Ok(Self {
            handle,
            identity,
            dir,
            managed,
        })
    }
    fn validate(&self) -> io::Result<()> {
        if identity(&self.handle, self.dir)? != self.identity {
            return Err(io::Error::other("service object changed"));
        }
        Ok(())
    }
}

// The subscription journal already holds an exclusive writer. Preserve
// write sharing for that path, but never allow delete or multiple links.
pub fn reset_acl_no_follow(p: &Path, is_dir: bool) -> io::Result<()> {
    let target = SecurityDescriptor::from_sddl(if is_dir {
        RESET_DIR_SDDL
    } else {
        RESET_FILE_SDDL
    })?;
    let pin = Pin::open(
        p,
        is_dir,
        true,
        READ_CONTROL | WRITE_DAC | WRITE_OWNER,
        FILE_SHARE_READ | FILE_SHARE_WRITE,
    )?;
    acl::reset(&pin, &target)?;
    if !acl::is_already_secured(&pin, &target)? {
        return Err(io::Error::other("ACL readback failed"));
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
        count(Counter::DirectoryScan);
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

pub(crate) struct ServiceDirsResult {
    pub logs: LogSetup,
    pub run: Option<PathBuf>,
    pub config: Option<crate::config_store::ConfigStore>,
}

pub(crate) fn secure_service_dirs() -> ServiceDirsResult {
    let root = super::session_host::program_data_dir();
    let [logs, run, config] = service_dirs::setup(ServiceOps::new(&root), &root);
    let enabled = |setup| match setup {
        LogSetup::Enabled(path) => Some(path),
        LogSetup::Disabled(_) => None,
    };
    ServiceDirsResult {
        logs,
        run: enabled(run),
        config: enabled(config)
            .map(|dir| crate::config_store::ConfigStore::new(dir, protected_subdir)),
    }
}

struct ServiceOps {
    _ancestors: Vec<Pin>,
    directory: SecurityDescriptor,
    file: SecurityDescriptor,
}

impl ServiceOps {
    fn new(root: &Path) -> Result<Self, Refusal> {
        let text = root.to_str().ok_or(Refusal::ProbeFailed)?;
        crate::fs_trust::check_path_text(text).map_err(|_| Refusal::ProbeFailed)?;
        let mut components = crate::fs_trust::component_prefixes(text);
        components.pop(); // Nextfo itself is checked once by setup.
        let mut ancestors = Vec::new();
        for path in components {
            ancestors.push(
                Pin::open(
                    Path::new(&path),
                    true,
                    false,
                    0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                )
                .map_err(|_| Refusal::ProbeFailed)?,
            );
        }
        Ok(Self {
            _ancestors: ancestors,
            directory: SecurityDescriptor::from_sddl(RESET_DIR_SDDL)
                .map_err(|_| Refusal::ResetFailed)?,
            file: SecurityDescriptor::from_sddl(RESET_FILE_SDDL)
                .map_err(|_| Refusal::ResetFailed)?,
        })
    }
    fn target(&self, pin: &Pin) -> &SecurityDescriptor {
        if pin.dir {
            &self.directory
        } else {
            &self.file
        }
    }
}

struct Entries(std::fs::ReadDir);
impl Iterator for Entries {
    type Item = Result<(PathBuf, bool), Refusal>;
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|entry| {
            let entry = entry.map_err(|_| Refusal::ProbeFailed)?;
            // Reject ambiguous Win32 names instead of inspecting an alias.
            let name = entry.file_name();
            let text = name.to_str().ok_or(Refusal::ProbeFailed)?;
            if text.ends_with(['.', ' ']) || text.contains(':') {
                return Err(Refusal::ProbeFailed);
            }
            let kind = entry.file_type().map_err(|_| Refusal::ProbeFailed)?;
            if kind.is_symlink() {
                return Err(Refusal::ReparsePoint);
            }
            Ok((entry.path(), kind.is_dir()))
        })
    }
}

impl Ops for ServiceOps {
    type Pin = Pin;
    type Entries = Entries;
    fn open(&mut self, p: &Path, dir: bool, managed: bool) -> Result<Option<Pin>, Refusal> {
        let access = if managed {
            READ_CONTROL | WRITE_DAC | WRITE_OWNER
        } else {
            READ_CONTROL
        };
        match Pin::open(p, dir, managed, access, FILE_SHARE_READ) {
            Ok(pin) => Ok(Some(pin)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(Refusal::ProbeFailed),
        }
    }
    fn create(&mut self, p: &Path) -> Result<(), Refusal> {
        create_with_descriptor(p, &self.directory).map_err(|_| Refusal::CreateFailed)
    }
    fn is_already_secured(&mut self, pin: &Pin) -> Result<bool, Refusal> {
        acl::is_already_secured(pin, self.target(pin)).map_err(|_| Refusal::ProbeFailed)
    }
    fn reset(&mut self, pin: &Pin) -> Result<(), Refusal> {
        acl::reset(pin, self.target(pin)).map_err(|_| Refusal::ResetFailed)
    }
    fn scan(&mut self, p: &Path) -> Result<Entries, Refusal> {
        count(Counter::DirectoryScan);
        std::fs::read_dir(p)
            .map(Entries)
            .map_err(|_| Refusal::ProbeFailed)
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
    create_with_descriptor(dir, &sd)
}

fn create_with_descriptor(dir: &Path, sd: &SecurityDescriptor) -> io::Result<()> {
    let sa = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.as_ptr(),
        bInheritHandle: 0,
    };
    let wide = wide_path(dir);
    count(Counter::AclWrite);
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
