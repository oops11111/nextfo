//! `nextfo-ui`: the 跨步 / Nextfo window and tray icon.
//!
//! `nextfo-ui --no-service` runs the window without ever opening the
//! service pipe (a smoke check of the window only). `nextfo-ui --first-run`
//! shows the five first-run steps even when they were completed before.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    let mut backend = nextfo_ui::app::BackendChoice::Pipe;
    let mut force_first_run = false;
    let mut startup = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--startup" => startup = true,
            "--no-service" => backend = nextfo_ui::app::BackendChoice::None,
            "--first-run" => force_first_run = true,
            _ => {
                eprintln!("usage: nextfo-ui [--startup | [--no-service] [--first-run]]");
                return ExitCode::from(2);
            }
        }
    }
    if startup {
        if force_first_run || !matches!(backend, nextfo_ui::app::BackendChoice::Pipe) {
            return ExitCode::from(2);
        }
        let marker = nextfo_ui::first_run::marker_path(std::env::var_os("LOCALAPPDATA").as_deref());
        if !marker.is_some_and(|p| p.is_file()) {
            return ExitCode::SUCCESS;
        }
        backend = nextfo_ui::app::BackendChoice::SignIn;
    }
    // U-12: one resident instance per session. A second launch would
    // add a second tray icon, double-poll the single-client pipe and
    // race meta writes; refuse it instead. The handle is held for the
    // life of the process (dropping it would release the name).
    let _instance = match acquire_single_instance() {
        Some(handle) => handle,
        None => {
            eprintln!("nextfo-ui: already running");
            return ExitCode::SUCCESS;
        }
    };
    if startup && _instance.0.is_null() {
        return ExitCode::FAILURE;
    }
    match nextfo_ui::app::run(backend, force_first_run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("nextfo-ui: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Named-mutex single-instance guard (U-12). `None` when another
/// instance already holds the name. A mutex that cannot be created at
/// all does not block startup: single-instance is a guard against
/// duplicate residents, not a reason to refuse to run.
#[cfg(windows)]
fn acquire_single_instance() -> Option<InstanceHandle> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
    use windows_sys::Win32::System::Threading::CreateMutexW;

    let name: Vec<u16> = "Local\\NextfoUiSingleInstance-v1"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: null attributes (default security, non-inheritable),
    // no initial ownership, NUL-terminated UTF-16 name that outlives
    // the call.
    let handle: HANDLE = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    if handle.is_null() {
        // Could not create or open the mutex; run unguarded rather
        // than not at all (see the doc comment).
        return Some(InstanceHandle(std::ptr::null_mut()));
    }
    // SAFETY: no other call in between.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        // SAFETY: this exact handle was just returned and is owned once.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(handle) };
        return None;
    }
    Some(InstanceHandle(handle))
}

#[cfg(windows)]
struct InstanceHandle(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Drop for InstanceHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: owned once, from CreateMutexW above.
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
        }
    }
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("nextfo-ui runs on Windows only");
    ExitCode::from(2)
}
