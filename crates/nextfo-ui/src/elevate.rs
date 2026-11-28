//! First-run step 1: install the guard service with administrator rights.
//!
//! The UI never runs elevated itself. It asks Windows to start
//! `nextfo-cli.exe service install --i-understand` (the `nextfo-cli.exe`
//! next to the UI, which the service then runs as `nextfo-cli.exe service
//! run`) through `ShellExecuteExW` with the `runas` verb, so the user sees
//! the normal UAC prompt and can decline it.
//!
//! Elevation sits behind [`Elevator`]; tests use a fake and never elevate
//! or start a process.

use std::path::{Path, PathBuf};

/// The CLI next to the UI executable.
pub const CLI_FILE_NAME: &str = "nextfo-cli.exe";

/// Parameters for the elevated CLI. The service is the CLI itself
/// (`nextfo-cli.exe service run`); `install` registers and starts it.
pub const INSTALL_PARAMETERS: &str = "service install --i-understand";

/// Why an elevated start did not happen or did not succeed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevateError {
    /// The user declined the UAC prompt.
    Cancelled,
    /// Windows could not start the program (Win32 error code).
    Os(u32),
}

/// Starts a program elevated and waits for it.
pub trait Elevator {
    /// Runs `program` with `parameters` elevated, waits for it to exit and
    /// returns its exit code.
    fn run_elevated(&self, program: &Path, parameters: &str) -> Result<u32, ElevateError>;
}

/// Why step 1 did not complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallError {
    /// The user declined the UAC prompt.
    Cancelled,
    /// No `nextfo-cli.exe` next to the UI.
    CliMissing,
    /// Windows could not start the CLI (Win32 error code).
    Os(u32),
    /// The CLI ran and exited with this code.
    ExitCode(u32),
}

impl InstallError {
    /// Code shown after the fixed text, when there is one.
    pub fn code(self) -> Option<String> {
        match self {
            InstallError::Os(c) => Some(format!("os {c}")),
            InstallError::ExitCode(c) => Some(format!("exit {c}")),
            InstallError::Cancelled | InstallError::CliMissing => None,
        }
    }
}

/// `nextfo-cli.exe` in the directory of `ui_exe`.
pub fn cli_next_to(ui_exe: &Path) -> Option<PathBuf> {
    ui_exe.parent().map(|dir| dir.join(CLI_FILE_NAME))
}

/// Step 1: runs the elevated install. `exists` checks the CLI path (the
/// file system in the app, a fake in tests).
pub fn install_guard(
    elevator: &dyn Elevator,
    ui_exe: &Path,
    exists: &dyn Fn(&Path) -> bool,
) -> Result<(), InstallError> {
    let cli = cli_next_to(ui_exe).ok_or(InstallError::CliMissing)?;
    if !cli.is_absolute() || !exists(&cli) {
        return Err(InstallError::CliMissing);
    }
    match elevator.run_elevated(&cli, INSTALL_PARAMETERS) {
        Ok(0) => Ok(()),
        Ok(code) => Err(InstallError::ExitCode(code)),
        Err(ElevateError::Cancelled) => Err(InstallError::Cancelled),
        Err(ElevateError::Os(c)) => Err(InstallError::Os(c)),
    }
}

/// The real elevation: `ShellExecuteExW` with the `runas` verb (UAC
/// prompt), then wait for the process and read its exit code.
#[cfg(windows)]
#[derive(Debug, Default)]
pub struct ShellRunas;

#[cfg(windows)]
impl Elevator for ShellRunas {
    fn run_elevated(&self, program: &Path, parameters: &str) -> Result<u32, ElevateError> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, WaitForSingleObject, INFINITE,
        };
        use windows_sys::Win32::UI::Shell::{
            ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

        fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
            s.encode_wide().chain(std::iter::once(0)).collect()
        }
        let verb = wide("runas".as_ref());
        let file = wide(program.as_os_str());
        let params = wide(parameters.as_ref());
        // SAFETY: SHELLEXECUTEINFOW is a plain C struct; all-zero is a valid
        // "unset" value for every field.
        let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = SW_HIDE;
        // SAFETY: `info` and the UTF-16 buffers it points to outlive the
        // call.
        let ok = unsafe { ShellExecuteExW(&mut info) };
        if ok == 0 {
            // SAFETY: no other call in between.
            let err = unsafe { GetLastError() };
            return Err(if err == ERROR_CANCELLED {
                ElevateError::Cancelled
            } else {
                ElevateError::Os(err)
            });
        }
        if info.hProcess.is_null() {
            // Started without a process handle (should not happen for an
            // .exe); nothing to wait for.
            return Ok(0);
        }
        let mut code: u32 = 0;
        // SAFETY: hProcess is a valid process handle we own until
        // CloseHandle.
        let got = unsafe {
            WaitForSingleObject(info.hProcess, INFINITE);
            let got = GetExitCodeProcess(info.hProcess, &mut code);
            CloseHandle(info.hProcess);
            got
        };
        if got == 0 {
            return Err(ElevateError::Os(0));
        }
        Ok(code)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Records every elevated start and returns a scripted result. Never
    /// starts anything.
    struct FakeElevator {
        result: Result<u32, ElevateError>,
        calls: RefCell<Vec<(PathBuf, String)>>,
    }

    impl FakeElevator {
        fn new(result: Result<u32, ElevateError>) -> Self {
            Self {
                result,
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl Elevator for FakeElevator {
        fn run_elevated(&self, program: &Path, parameters: &str) -> Result<u32, ElevateError> {
            self.calls
                .borrow_mut()
                .push((program.to_path_buf(), parameters.to_string()));
            self.result
        }
    }

    fn ui_exe() -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(r"C:\Program Files\Nextfo\nextfo-ui.exe")
        } else {
            PathBuf::from("/opt/nextfo/nextfo-ui.exe")
        }
    }

    #[test]
    fn installs_the_cli_next_to_the_ui_through_the_elevator() {
        let fake = FakeElevator::new(Ok(0));
        assert_eq!(install_guard(&fake, &ui_exe(), &|_| true), Ok(()));
        let calls = fake.calls.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0].0,
            ui_exe().parent().unwrap().join("nextfo-cli.exe")
        );
        assert_eq!(calls[0].1, "service install --i-understand");
    }

    #[test]
    fn failures_map_to_fixed_errors() {
        for (result, want) in [
            (Err(ElevateError::Cancelled), InstallError::Cancelled),
            (Err(ElevateError::Os(5)), InstallError::Os(5)),
            (Ok(2), InstallError::ExitCode(2)),
        ] {
            let fake = FakeElevator::new(result);
            assert_eq!(install_guard(&fake, &ui_exe(), &|_| true), Err(want));
        }
        assert_eq!(InstallError::ExitCode(2).code().as_deref(), Some("exit 2"));
        assert_eq!(InstallError::Cancelled.code(), None);
    }

    #[test]
    fn a_missing_cli_is_reported_without_elevating() {
        let fake = FakeElevator::new(Ok(0));
        assert_eq!(
            install_guard(&fake, &ui_exe(), &|_| false),
            Err(InstallError::CliMissing)
        );
        assert_eq!(
            install_guard(&fake, Path::new("nextfo-ui.exe"), &|_| true),
            Err(InstallError::CliMissing),
            "a relative path is never elevated"
        );
        assert!(fake.calls.borrow().is_empty());
    }
}
