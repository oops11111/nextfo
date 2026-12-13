//! SCM install / uninstall / status for the `NextfoGuard` service. Only
//! reached from `nextfo-cli service install|uninstall|status`; never from a
//! default test (real-install tests are `#[ignore]`).

use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows_service::service::{
    ServiceAccess, ServiceDependency, ServiceErrorControl, ServiceInfo, ServiceStartType,
    ServiceState, ServiceType,
};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_sys::Win32::Foundation::ERROR_SERVICE_DOES_NOT_EXIST;

use crate::fs_trust::BinRefusal;
use crate::{SERVICE_DISPLAY_NAME, SERVICE_NAME};

/// Arguments the SCM passes to the registered executable.
pub const SERVICE_RUN_ARGS: [&str; 2] = ["service", "run"];

/// Installed state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstalledState {
    /// No `NextfoGuard` service.
    NotInstalled,
    /// Installed; current SCM state.
    Installed(ServiceState),
}

impl InstalledState {
    /// Whether no service process can be running: not installed, or
    /// installed and stopped. Used by the journal repair gate (S-8).
    pub fn is_stopped_or_absent(&self) -> bool {
        matches!(
            self,
            Self::NotInstalled | Self::Installed(ServiceState::Stopped)
        )
    }
}

/// The service registration (pure; no SCM call).
pub fn service_info(executable: &Path) -> ServiceInfo {
    ServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from(SERVICE_DISPLAY_NAME),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: executable.to_path_buf(),
        launch_arguments: SERVICE_RUN_ARGS.iter().map(OsString::from).collect(),
        // Base Filtering Engine: WFP must be up before the guard service.
        dependencies: vec![ServiceDependency::Service(OsString::from("BFE"))],
        // Explicit LocalSystem (I-7): the installer profile matches the
        // stored account name, so registration must not rely on the SCM
        // default for a null account name.
        account_name: Some(OsString::from("LocalSystem")),
        account_password: None,
    }
}

fn is_not_installed(e: &windows_service::Error) -> bool {
    matches!(e, windows_service::Error::Winapi(io)
        if io.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32))
}

/// Registers and starts the service (Administrator).
pub fn install(executable: &Path) -> windows_service::Result<()> {
    verify_install_executable(executable)?;
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )?;
    let service = manager.create_service(
        &service_info(executable),
        ServiceAccess::CHANGE_CONFIG
            | ServiceAccess::START
            | ServiceAccess::QUERY_STATUS
            | ServiceAccess::DELETE,
    )?;
    // S-11: a failure after registration must not leave an orphan
    // service behind. Delete the just-created registration (best
    // effort) and return the original error.
    if let Err(e) = service.set_description(
        "Nextfo Guard: fail-closed WFP guard and local control pipe. Stopping it does not unlock.",
    ) {
        let _ = service.delete();
        return Err(e);
    }
    if let Err(e) = service.start::<&str>(&[]) {
        let _ = service.delete();
        return Err(e);
    }
    Ok(())
}

/// Refuses to register an executable that a non-administrator could
/// replace before the SCM starts it (S-5): the executable must pass the
/// same location / ownership / DACL decision as a clash-rs binary, over
/// the trust roots from the admin-owned service config. Only already
/// public `fs_trust` APIs are used; no `fs_trust.rs` change was needed.
/// The check is point-in-time and the verified location is
/// admin-only-writable, so a non-administrator cannot swap the file in
/// the window between verification and the first start; an administrator
/// could, which is outside this threat model.
fn verify_install_executable(executable: &Path) -> windows_service::Result<()> {
    let path = executable.to_str().ok_or_else(|| {
        windows_service::Error::Winapi(io::Error::new(
            io::ErrorKind::InvalidInput,
            "service executable path is not valid UTF-8",
        ))
    })?;
    let config = super::session_host::service_config_path();
    let config = config.to_str().ok_or_else(|| {
        windows_service::Error::Winapi(io::Error::new(
            io::ErrorKind::InvalidInput,
            "service config path is not valid UTF-8",
        ))
    })?;
    let roots = super::fs_trust::trust_roots(config).map_err(|message| {
        windows_service::Error::Winapi(io::Error::new(io::ErrorKind::PermissionDenied, message))
    })?;
    super::fs_trust::verify_clash_bin(path, &roots).map_err(|refusal| {
        let reason = match refusal {
            BinRefusal::Path(_) => {
                "the service executable path must be an absolute local path (X:\\...)"
            }
            BinRefusal::NotInTrustedLocation => {
                "the service executable must be under Program Files or registered in the admin-owned service config"
            }
            BinRefusal::ReparsePoint => {
                "the service executable path contains a symlink or junction; refused"
            }
            BinRefusal::NotAFile => "the service executable is not a regular file",
            BinRefusal::OwnerNotAdmin => {
                "the service executable path is not owned by SYSTEM / Administrators / TrustedInstaller"
            }
            BinRefusal::WritableByNonAdmin => {
                "the service executable or one of its directories is writable by a non-administrator; refused"
            }
            BinRefusal::NullDacl => {
                "the service executable path has no access control list; refused"
            }
            BinRefusal::Unreadable => "the service executable path could not be inspected",
        };
        windows_service::Error::Winapi(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "refusing to register the service executable: {reason}; move nextfo-cli.exe under %ProgramFiles% (or register its location in the admin-owned service config) so only administrators can replace it"
            ),
        ))
    })?;
    Ok(())
}

/// Stops (if running) and deletes the service (Administrator). Stopping does
/// not unlock: the WFP block stays until `guard unlock --i-understand`.
/// Returns whether the deletion completed within a few seconds (otherwise it
/// is only marked for deletion). A failed stop is returned as an error
/// (S-11): the service keeps running, and the caller must not report a
/// clean removal. Deletion is still attempted first, so the entry is
/// marked for deletion when the SCM allows it.
pub fn uninstall() -> windows_service::Result<bool> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let service = manager.open_service(
        SERVICE_NAME,
        ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE,
    )?;
    let mut stop_error = None;
    if service.query_status()?.current_state != ServiceState::Stopped {
        if let Err(e) = service.stop() {
            stop_error = Some(e);
        }
    }
    service.delete()?;
    if let Some(e) = stop_error {
        return Err(e);
    }
    drop(service);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        if let Err(e) = manager.open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS) {
            if is_not_installed(&e) {
                return Ok(true);
            }
        }
        sleep(Duration::from_millis(500));
    }
    Ok(false)
}

/// Reads the installed state (read-only).
pub fn query() -> windows_service::Result<InstalledState> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    match manager.open_service(SERVICE_NAME, ServiceAccess::QUERY_STATUS) {
        Ok(s) => Ok(InstalledState::Installed(s.query_status()?.current_state)),
        Err(e) if is_not_installed(&e) => Ok(InstalledState::NotInstalled),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Builds the registration struct only; no SCM call.
    #[test]
    fn service_info_runs_as_localsystem_after_bfe() {
        let info = service_info(Path::new(r"C:\Program Files\Nextfo\nextfo-cli.exe"));
        assert_eq!(info.name, OsString::from("NextfoGuard"));
        assert_eq!(info.account_name, Some(OsString::from("LocalSystem")));
        assert_eq!(
            info.launch_arguments,
            vec![OsString::from("service"), OsString::from("run")]
        );
        assert_eq!(
            info.dependencies,
            vec![ServiceDependency::Service(OsString::from("BFE"))]
        );
        assert_eq!(info.service_type, ServiceType::OWN_PROCESS);
    }
}
