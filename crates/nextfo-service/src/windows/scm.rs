//! SCM install / uninstall / status for the `NextfoGuard` service. Only
//! reached from `nextfo-cli service install|uninstall|status`; never from a
//! default test (real-install tests are `#[ignore]`).

use std::ffi::OsString;
use std::path::Path;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows_service::service::{
    ServiceAccess, ServiceDependency, ServiceErrorControl, ServiceInfo, ServiceStartType,
    ServiceState, ServiceType,
};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_sys::Win32::Foundation::ERROR_SERVICE_DOES_NOT_EXIST;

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
        account_name: None, // LocalSystem
        account_password: None,
    }
}

fn is_not_installed(e: &windows_service::Error) -> bool {
    matches!(e, windows_service::Error::Winapi(io)
        if io.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32))
}

/// Registers and starts the service (Administrator).
pub fn install(executable: &Path) -> windows_service::Result<()> {
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )?;
    let service = manager.create_service(
        &service_info(executable),
        ServiceAccess::CHANGE_CONFIG | ServiceAccess::START | ServiceAccess::QUERY_STATUS,
    )?;
    service.set_description(
        "Nextfo Guard: fail-closed WFP guard and local control pipe. Stopping it does not unlock.",
    )?;
    service.start::<&str>(&[])?;
    Ok(())
}

/// Stops (if running) and deletes the service (Administrator). Stopping does
/// not unlock: the WFP block stays until `guard unlock --i-understand`.
/// Returns whether the deletion completed within a few seconds (otherwise it
/// is only marked for deletion).
pub fn uninstall() -> windows_service::Result<bool> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let service = manager.open_service(
        SERVICE_NAME,
        ServiceAccess::QUERY_STATUS | ServiceAccess::STOP | ServiceAccess::DELETE,
    )?;
    if service.query_status()?.current_state != ServiceState::Stopped {
        let _ = service.stop();
    }
    service.delete()?;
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
        assert_eq!(info.account_name, None);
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
