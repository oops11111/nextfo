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
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--no-service" => backend = nextfo_ui::app::BackendChoice::None,
            "--first-run" => force_first_run = true,
            _ => {
                eprintln!("usage: nextfo-ui [--no-service] [--first-run]");
                return ExitCode::from(2);
            }
        }
    }
    match nextfo_ui::app::run(backend, force_first_run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("nextfo-ui: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("nextfo-ui runs on Windows only");
    ExitCode::from(2)
}
