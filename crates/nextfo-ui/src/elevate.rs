//! Explicit adjacent-CLI elevation for installation and confirmed emergency unlock.
//!
//! The UI never runs elevated itself. It asks Windows to start
//! a fixed install or explicitly confirmed unlock command (the `nextfo-cli.exe`
//! next to the UI; installation registers it as `nextfo-cli.exe service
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

/// Only the explicitly confirmed emergency action uses this command.
pub const UNLOCK_PARAMETERS: &str = "guard unlock --i-understand --via-service";
pub const RELEASE_PARAMETERS: &str = "guard release --i-understand --via-service";

/// How long an elevated child may run before the wait gives up.
/// The child is not killed on timeout: only our handle is closed, the
/// child keeps running, and its result stays unknown.
pub const ELEVATE_WAIT_BUDGET: std::time::Duration = std::time::Duration::from_secs(60);

/// Why an elevated start did not happen or did not succeed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElevateError {
    /// The user declined the UAC prompt.
    Cancelled,
    /// Windows could not start the program (Win32 error code).
    Os(u32),
    /// A child may have started, but its actual completion is unconfirmed.
    StartedUnknown,
    /// The wait budget expired; the child may still be running and its
    /// result is unconfirmed.
    Timeout,
}

/// What a bounded wait observed.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaitOutcome {
    /// The child exited within the budget.
    Exited,
    /// The budget expired with the child still running.
    TimedOut,
    /// The wait itself failed; the child's state is unknown.
    Failed,
}

/// Starts a program elevated and waits for it.
pub trait Elevator {
    /// Runs `program` with `parameters` elevated, waits up to `budget`
    /// for it to exit and returns its exit code.
    fn run_elevated(
        &self,
        program: &Path,
        parameters: &str,
        budget: std::time::Duration,
    ) -> Result<u32, ElevateError>;
}

/// Why step 1 did not complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallError {
    /// The local background worker was not created; no install work ran.
    WorkerNotStarted,
    /// The user declined the UAC prompt.
    Cancelled,
    /// No `nextfo-cli.exe` next to the UI.
    CliMissing,
    /// A file named `nextfo-cli.exe` is next to the UI but is not a
    /// plausible Windows executable (see `cli_looks_valid`).
    CliInvalid,
    /// Windows could not start the CLI (Win32 error code).
    Os(u32),
    /// The CLI ran and exited with this code.
    ExitCode(u32),
    /// A started install has no confirmed terminal result.
    StartedUnknown,
    /// The install wait timed out; the install may still be running.
    Timeout,
}

impl InstallError {
    /// Code shown after the fixed text, when there is one.
    pub fn code(self) -> Option<String> {
        match self {
            InstallError::Os(c) => Some(format!("os {c}")),
            InstallError::ExitCode(c) => Some(format!("exit {c}")),
            InstallError::WorkerNotStarted
            | InstallError::Cancelled
            | InstallError::CliMissing
            | InstallError::CliInvalid
            | InstallError::StartedUnknown
            | InstallError::Timeout => None,
        }
    }
}

/// The injected starter must not invoke work when returning Err. Production
/// uses Builder::spawn; fake tests reject or invoke the closure synchronously.
#[cfg(any(windows, test))]
pub(crate) fn start_install_worker<W, E>(
    start: impl FnOnce(W) -> Result<(), E>,
    work: W,
) -> Result<(), InstallError>
where
    W: FnOnce() + Send + 'static,
{
    start(work).map_err(|_| InstallError::WorkerNotStarted)
}

/// Whether `path` looks like the shipped Windows executable: a
/// regular, non-link file whose DOS header (`MZ`) points at a PE
/// signature (`PE\0\0`) with an AMD64 COFF machine type and a PE32+
/// optional header. This rejects a planted script, text file, link,
/// or wrong-architecture binary dropped next to the UI before it is
/// ever elevated. It does not authenticate the binary: no signature
/// or hash pin exists yet (the signing identity is undecided), so a
/// replaced `nextfo-cli.exe` that is a valid AMD64 PE still runs —
/// see the report's U-1 residual. `ShellRunas` additionally opens the
/// file with deny-write/delete sharing, re-checks the header on that
/// handle and holds it across the elevation, to narrow the
/// check-to-exec window.
pub fn cli_looks_valid(path: &Path) -> bool {
    // A link next to the UI must never redirect elevation elsewhere.
    let Ok(link_meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if link_meta.file_type().is_symlink() || !link_meta.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT: junctions and other reparse
        // points are links by another name.
        if link_meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    pe_header_ok(&mut file)
}

/// The header half of [`cli_looks_valid`], on a file that is already open,
/// so the same check can run on the handle that is later held across the
/// elevation.
fn pe_header_ok(file: &mut std::fs::File) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(meta) = file.metadata() else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    let mut dos = [0u8; 64];
    if file.read_exact(&mut dos).is_err() {
        return false;
    }
    if &dos[0..2] != b"MZ" {
        return false;
    }
    let pe_at = u32::from_le_bytes([dos[0x3c], dos[0x3d], dos[0x3e], dos[0x3f]]);
    let pe_at = u64::from(pe_at);
    // Signature (4) + COFF header (20) + optional-header magic (2).
    if pe_at.checked_add(26).is_none_or(|end| end > meta.len()) {
        return false;
    }
    if file.seek(SeekFrom::Start(pe_at)).is_err() {
        return false;
    }
    let mut head = [0u8; 26];
    if file.read_exact(&mut head).is_err() || &head[0..4] != b"PE\0\0" {
        return false;
    }
    // COFF Machine must be AMD64 (0x8664); optional header PE32+ (0x20b).
    let machine = u16::from_le_bytes([head[4], head[5]]);
    let magic = u16::from_le_bytes([head[24], head[25]]);
    if machine != 0x8664 || magic != 0x20b {
        return false;
    }
    // U-1, short of a signature: the header must also be structurally
    // the shipped console executable, not any AMD64 PE. A DLL, a GUI
    // binary, a truncated section table or an entry point outside every
    // section is rejected before elevation.
    let sections = u16::from_le_bytes([head[6], head[7]]);
    let optional_size = u16::from_le_bytes([head[20], head[21]]);
    let characteristics = u16::from_le_bytes([head[22], head[23]]);
    // IMAGE_FILE_EXECUTABLE_IMAGE set, IMAGE_FILE_DLL clear.
    if !(1..=96).contains(&sections)
        || optional_size < 240
        || characteristics & 0x0002 == 0
        || characteristics & 0x2000 != 0
    {
        return false;
    }
    let table_at = pe_at + 24 + u64::from(optional_size);
    let table_end = table_at + u64::from(sections) * 40;
    if table_end > meta.len() {
        return false;
    }
    // Optional header fields (PE32+ offsets): entry point at 16,
    // subsystem at 68 (3 = console, the CLI has no window).
    let mut optional = [0u8; 240];
    if file.seek(SeekFrom::Start(pe_at + 24)).is_err() || file.read_exact(&mut optional).is_err() {
        return false;
    }
    let entry = u32::from_le_bytes(optional[16..20].try_into().unwrap());
    let subsystem = u16::from_le_bytes([optional[68], optional[69]]);
    if entry == 0 || subsystem != 3 {
        return false;
    }
    if file.seek(SeekFrom::Start(table_at)).is_err() {
        return false;
    }
    let mut entry_in_section = false;
    for _ in 0..sections {
        let mut section = [0u8; 40];
        if file.read_exact(&mut section).is_err() {
            return false;
        }
        let virtual_size = u32::from_le_bytes(section[8..12].try_into().unwrap());
        let virtual_at = u32::from_le_bytes(section[12..16].try_into().unwrap());
        let raw_size = u32::from_le_bytes(section[16..20].try_into().unwrap());
        let raw_at = u32::from_le_bytes(section[20..24].try_into().unwrap());
        if raw_size > 0 && u64::from(raw_at) + u64::from(raw_size) > meta.len() {
            return false;
        }
        let span = virtual_size.max(raw_size);
        if entry >= virtual_at && entry < virtual_at.saturating_add(span) {
            entry_in_section = true;
        }
    }
    entry_in_section
}

/// `nextfo-cli.exe` in the directory of `ui_exe`.
pub fn cli_next_to(ui_exe: &Path) -> Option<PathBuf> {
    ui_exe.parent().map(|dir| dir.join(CLI_FILE_NAME))
}

/// Step 1: runs the elevated install. `peek` vets the CLI path (the
/// file system, via `cli_looks_valid`, in the app; a fake in tests).
/// A missing CLI and a present-but-implausible one are distinct
/// errors, so the user can tell them apart.
pub fn install_guard(
    elevator: &dyn Elevator,
    ui_exe: &Path,
    peek: &dyn Fn(&Path) -> bool,
) -> Result<(), InstallError> {
    let cli = cli_next_to(ui_exe).ok_or(InstallError::CliMissing)?;
    if !cli.is_absolute() {
        return Err(InstallError::CliMissing);
    }
    if !peek(&cli) {
        return Err(InstallError::CliInvalid);
    }
    match elevator.run_elevated(&cli, INSTALL_PARAMETERS, ELEVATE_WAIT_BUDGET) {
        Ok(0) => Ok(()),
        Ok(code) => Err(InstallError::ExitCode(code)),
        Err(ElevateError::Cancelled) => Err(InstallError::Cancelled),
        Err(ElevateError::Os(c)) => Err(InstallError::Os(c)),
        Err(ElevateError::StartedUnknown) => Err(InstallError::StartedUnknown),
        Err(ElevateError::Timeout) => Err(InstallError::Timeout),
    }
}

/// Runs exactly one confirmed unlock. It never falls back to the ordinary pipe.
/// `peek` vets the CLI path, as in `install_guard`.
pub fn unlock_guard(
    elevator: &dyn Elevator,
    ui_exe: &Path,
    peek: &dyn Fn(&Path) -> bool,
) -> Result<(), crate::model::Failure> {
    elevate_guard(elevator, ui_exe, peek, UNLOCK_PARAMETERS)
}

pub fn release_guard(
    elevator: &dyn Elevator,
    ui_exe: &Path,
    peek: &dyn Fn(&Path) -> bool,
) -> Result<(), crate::model::Failure> {
    elevate_guard(elevator, ui_exe, peek, RELEASE_PARAMETERS)
}

fn elevate_guard(
    elevator: &dyn Elevator,
    ui_exe: &Path,
    peek: &dyn Fn(&Path) -> bool,
    params: &'static str,
) -> Result<(), crate::model::Failure> {
    use crate::model::Failure;
    let cli = cli_next_to(ui_exe)
        .filter(|p| p.is_absolute() && peek(p))
        .ok_or(Failure::ElevationFailed)?;
    match elevator.run_elevated(&cli, params, ELEVATE_WAIT_BUDGET) {
        Ok(0) => Ok(()),
        // A nonzero CLI exit may follow an issued service mutation, and
        // so may a timed-out wait: the result goes through the existing
        // finite recheck, never a second unlock.
        Ok(_) | Err(ElevateError::StartedUnknown | ElevateError::Timeout) => Err(Failure::Unknown),
        Err(ElevateError::Cancelled) => Err(Failure::ElevationCancelled),
        Err(ElevateError::Os(_)) => Err(Failure::ElevationFailed),
    }
}

#[cfg(any(windows, test))]
trait StartedProcess {
    fn wait(&mut self, budget: std::time::Duration) -> WaitOutcome;
    fn exit_code(&self) -> Option<u32>;
}

// Consumes the exact owner; its Drop closes the handle once on every path.
#[cfg(any(windows, test))]
fn finish_started_process(
    mut child: Option<impl StartedProcess>,
    budget: std::time::Duration,
) -> Result<u32, ElevateError> {
    let child = child.as_mut().ok_or(ElevateError::StartedUnknown)?;
    match child.wait(budget) {
        WaitOutcome::Exited => child.exit_code().ok_or(ElevateError::StartedUnknown),
        WaitOutcome::TimedOut => Err(ElevateError::Timeout),
        WaitOutcome::Failed => Err(ElevateError::StartedUnknown),
    }
}

/// The real elevation: `ShellExecuteExW` with the `runas` verb (UAC
/// prompt), then wait for the process and read its exit code.
#[cfg(windows)]
#[derive(Debug, Default)]
pub struct ShellRunas;

#[cfg(windows)]
impl Elevator for ShellRunas {
    fn run_elevated(
        &self,
        program: &Path,
        parameters: &str,
        budget: std::time::Duration,
    ) -> Result<u32, ElevateError> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{
            CloseHandle, GetLastError, ERROR_CANCELLED, HANDLE, WAIT_OBJECT_0,
        };
        use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
        use windows_sys::Win32::UI::Shell::{
            ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

        fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
            s.encode_wide().chain(std::iter::once(0)).collect()
        }
        // U-1: open the file with deny-write/delete sharing, validate
        // that handle, and hold it across the elevation, so the checked
        // file cannot be swapped before ShellExecuteExW. The handle lives
        // until the child exits (end of this function).
        let _pin = {
            use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
            // FILE_SHARE_READ only: no write or delete sharing.
            // FILE_FLAG_OPEN_REPARSE_POINT: a link swapped in after the
            // caller's check is opened as a link and rejected below, not
            // followed.
            let mut pinned = match std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0x1)
                .custom_flags(0x0020_0000)
                .open(program)
            {
                Ok(f) => f,
                Err(e) => return Err(ElevateError::Os(e.raw_os_error().unwrap_or(0) as u32)),
            };
            // The caller's `peek` ran on a different handle, so a swap
            // between that check and this open was possible. Validate the
            // exact file now held; nothing can replace it from here on.
            let linked = match pinned.metadata() {
                Ok(m) => m.file_attributes() & 0x400 != 0,
                Err(_) => true,
            };
            if linked || !pe_header_ok(&mut pinned) {
                // ERROR_BAD_EXE_FORMAT
                return Err(ElevateError::Os(193));
            }
            pinned
        };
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
        struct Child(HANDLE);
        impl Drop for Child {
            fn drop(&mut self) {
                // SAFETY: this exact non-null process handle is owned once.
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
        impl StartedProcess for Child {
            fn wait(&mut self, budget: std::time::Duration) -> WaitOutcome {
                use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
                // SAFETY: the owned handle remains open throughout the wait.
                let waited = unsafe {
                    WaitForSingleObject(self.0, budget.as_millis().min(u32::MAX as u128) as u32)
                };
                if waited == WAIT_OBJECT_0 {
                    WaitOutcome::Exited
                } else if waited == WAIT_TIMEOUT {
                    WaitOutcome::TimedOut
                } else {
                    WaitOutcome::Failed
                }
            }
            fn exit_code(&self) -> Option<u32> {
                let mut code = 0;
                // SAFETY: the process was successfully waited and the handle is owned.
                let got = unsafe { GetExitCodeProcess(self.0, &mut code) };
                (got != 0).then_some(code)
            }
        }
        let child = if info.hProcess.is_null() {
            None
        } else {
            Some(Child(info.hProcess))
        };
        finish_started_process(child, budget)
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
        fn run_elevated(
            &self,
            program: &Path,
            parameters: &str,
            _budget: std::time::Duration,
        ) -> Result<u32, ElevateError> {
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
    fn release_only_elevates_the_fixed_service_command_once() {
        let fake = FakeElevator::new(Err(ElevateError::Cancelled));
        assert_eq!(
            release_guard(&fake, &ui_exe(), &|_| true),
            Err(crate::model::Failure::ElevationCancelled)
        );
        let calls = fake.calls.borrow();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1, "guard release --i-understand --via-service");
    }

    #[test]
    fn confirmed_unlock_has_fixed_adjacent_command_and_no_retry() {
        use crate::model::Failure;
        for (result, expected) in [
            (Ok(0), Ok(())),
            (Ok(1), Err(Failure::Unknown)),
            (
                Err(ElevateError::Cancelled),
                Err(Failure::ElevationCancelled),
            ),
            (Err(ElevateError::Os(5)), Err(Failure::ElevationFailed)),
            (Err(ElevateError::StartedUnknown), Err(Failure::Unknown)),
        ] {
            let fake = FakeElevator::new(result);
            assert_eq!(unlock_guard(&fake, &ui_exe(), &|_| true), expected);
            let calls = fake.calls.borrow();
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].0, ui_exe().parent().unwrap().join(CLI_FILE_NAME));
            assert_eq!(calls[0].1, "guard unlock --i-understand --via-service");
        }
        let fake = FakeElevator::new(Ok(0));
        assert_eq!(
            unlock_guard(&fake, &ui_exe(), &|_| false),
            Err(Failure::ElevationFailed)
        );
        assert_eq!(
            unlock_guard(&fake, Path::new("nextfo-ui.exe"), &|_| true),
            Err(Failure::ElevationFailed)
        );
        assert!(fake.calls.borrow().is_empty());
    }

    #[test]
    fn started_process_unknown_never_becomes_success_or_no_start() {
        use std::cell::Cell;
        struct Child<'a> {
            wait_ok: bool,
            exit: Option<u32>,
            waits: &'a Cell<u32>,
            reads: &'a Cell<u32>,
            closes: &'a Cell<u32>,
        }
        impl StartedProcess for Child<'_> {
            fn wait(&mut self, _budget: std::time::Duration) -> WaitOutcome {
                self.waits.set(self.waits.get() + 1);
                if self.wait_ok {
                    WaitOutcome::Exited
                } else {
                    WaitOutcome::Failed
                }
            }
            fn exit_code(&self) -> Option<u32> {
                self.reads.set(self.reads.get() + 1);
                self.exit
            }
        }
        impl Drop for Child<'_> {
            fn drop(&mut self) {
                self.closes.set(self.closes.get() + 1);
            }
        }
        let budget = std::time::Duration::from_secs(60);
        assert_eq!(
            finish_started_process(None::<Child<'_>>, budget),
            Err(ElevateError::StartedUnknown)
        );
        for (wait_ok, exit, expected, read_count) in [
            (true, Some(0), Ok(0), 1),
            (true, Some(2), Ok(2), 1),
            (false, Some(0), Err(ElevateError::StartedUnknown), 0),
            (true, None, Err(ElevateError::StartedUnknown), 1),
        ] {
            let (waits, reads, closes) = (Cell::new(0), Cell::new(0), Cell::new(0));
            assert_eq!(
                finish_started_process(
                    Some(Child {
                        wait_ok,
                        exit,
                        waits: &waits,
                        reads: &reads,
                        closes: &closes
                    }),
                    budget
                ),
                expected
            );
            assert_eq!((waits.get(), reads.get(), closes.get()), (1, read_count, 1));
        }
        // A timeout never reads the exit code and still closes the
        // handle exactly once; the child itself is not killed.
        struct TimingOut<'a> {
            waits: &'a Cell<u32>,
            reads: &'a Cell<u32>,
            closes: &'a Cell<u32>,
        }
        impl StartedProcess for TimingOut<'_> {
            fn wait(&mut self, budget: std::time::Duration) -> WaitOutcome {
                assert_eq!(budget, std::time::Duration::from_secs(60));
                self.waits.set(self.waits.get() + 1);
                WaitOutcome::TimedOut
            }
            fn exit_code(&self) -> Option<u32> {
                self.reads.set(self.reads.get() + 1);
                Some(0)
            }
        }
        impl Drop for TimingOut<'_> {
            fn drop(&mut self) {
                self.closes.set(self.closes.get() + 1);
            }
        }
        let (waits, reads, closes) = (Cell::new(0), Cell::new(0), Cell::new(0));
        assert_eq!(
            finish_started_process(
                Some(TimingOut {
                    waits: &waits,
                    reads: &reads,
                    closes: &closes
                }),
                budget
            ),
            Err(ElevateError::Timeout)
        );
        assert_eq!((waits.get(), reads.get(), closes.get()), (1, 0, 1));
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
            (
                Err(ElevateError::StartedUnknown),
                InstallError::StartedUnknown,
            ),
            (Err(ElevateError::Timeout), InstallError::Timeout),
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
            install_guard(&fake, Path::new("nextfo-ui.exe"), &|_| true),
            Err(InstallError::CliMissing),
            "a relative path is never elevated"
        );
        assert!(fake.calls.borrow().is_empty());
    }

    #[test]
    fn an_implausible_cli_is_rejected_before_elevation() {
        let fake = FakeElevator::new(Ok(0));
        assert_eq!(
            install_guard(&fake, &ui_exe(), &|_| false),
            Err(InstallError::CliInvalid)
        );
        assert_eq!(
            unlock_guard(&fake, &ui_exe(), &|_| false),
            Err(crate::model::Failure::ElevationFailed)
        );
        assert!(fake.calls.borrow().is_empty());
    }

    #[test]
    fn cli_peek_accepts_only_a_pe_header() {
        let dir = std::env::temp_dir().join("nextfo-ui-peek-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, bytes: &[u8]| -> PathBuf {
            let p = dir.join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        };
        // A minimal valid header: MZ, e_lfanew = 64, PE signature at
        // 64, AMD64 COFF machine, PE32+ optional-header magic.
        // MZ, e_lfanew = 64, PE at 64, AMD64, one section, 240-byte
        // PE32+ optional header, console subsystem, entry in section.
        let mut valid = vec![0u8; 64 + 24 + 240 + 40 + 16];
        valid[0] = b'M';
        valid[1] = b'Z';
        valid[0x3c] = 64;
        valid[64..68].copy_from_slice(b"PE\0\0");
        valid[68..70].copy_from_slice(&0x8664u16.to_le_bytes());
        valid[70..72].copy_from_slice(&1u16.to_le_bytes());
        valid[84..86].copy_from_slice(&240u16.to_le_bytes());
        valid[86..88].copy_from_slice(&0x0002u16.to_le_bytes());
        valid[88..90].copy_from_slice(&0x20bu16.to_le_bytes());
        valid[104..108].copy_from_slice(&0x1000u32.to_le_bytes());
        valid[156..158].copy_from_slice(&3u16.to_le_bytes());
        let section = 64 + 24 + 240;
        valid[section + 8..section + 12].copy_from_slice(&16u32.to_le_bytes());
        valid[section + 12..section + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        valid[section + 16..section + 20].copy_from_slice(&16u32.to_le_bytes());
        valid[section + 20..section + 24].copy_from_slice(&((section + 40) as u32).to_le_bytes());
        assert!(cli_looks_valid(&write("valid.exe", &valid)));
        let mut wrong_machine = valid.clone();
        wrong_machine[68..70].copy_from_slice(&0x14cu16.to_le_bytes());
        assert!(!cli_looks_valid(&write("x86.exe", &wrong_machine)));
        let mut wrong_magic = valid.clone();
        wrong_magic[88..90].copy_from_slice(&0x10bu16.to_le_bytes());
        assert!(!cli_looks_valid(&write("pe32.exe", &wrong_magic)));
        #[cfg(unix)]
        {
            let link = dir.join("link.exe");
            std::os::unix::fs::symlink(dir.join("valid.exe"), &link).unwrap();
            assert!(!cli_looks_valid(&link), "a link is never elevated");
        }
        assert!(!cli_looks_valid(&write(
            "text.exe",
            b"#!/bin/sh\necho hi\n"
        )));
        assert!(!cli_looks_valid(&write("mz-only.exe", &valid[..64])));
        let mut bad_sig = valid.clone();
        bad_sig[64] = b'P';
        bad_sig[65] = b'X';
        assert!(!cli_looks_valid(&write("bad-sig.exe", &bad_sig)));
        let mut past_eof = valid.clone();
        past_eof[0x3c] = 200;
        assert!(!cli_looks_valid(&write("past-eof.exe", &past_eof)));
        let mut dll = valid.clone();
        dll[86..88].copy_from_slice(&0x2002u16.to_le_bytes());
        assert!(
            !cli_looks_valid(&write("dll.exe", &dll)),
            "a DLL is not the CLI"
        );
        let mut gui = valid.clone();
        gui[156..158].copy_from_slice(&2u16.to_le_bytes());
        assert!(
            !cli_looks_valid(&write("gui.exe", &gui)),
            "the CLI is console"
        );
        let mut stray_entry = valid.clone();
        stray_entry[104..108].copy_from_slice(&0x9000u32.to_le_bytes());
        assert!(!cli_looks_valid(&write("stray.exe", &stray_entry)));
        assert!(!cli_looks_valid(&write("empty.exe", &[])));
        assert!(!cli_looks_valid(&dir), "a directory is not a file");
        assert!(!cli_looks_valid(&dir.join("missing.exe")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
