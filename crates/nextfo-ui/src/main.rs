//! `nextfo-ui`: the 跨步 / Nextfo window and tray icon.
//!
//! `nextfo-ui --no-service` runs the window without ever opening the
//! service pipe (a smoke check of the window only).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    let mut backend = nextfo_ui::app::BackendChoice::Pipe;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--no-service" => backend = nextfo_ui::app::BackendChoice::None,
            _ => {
                eprintln!("usage: nextfo-ui [--no-service]");
                return ExitCode::from(2);
            }
        }
    }
    match nextfo_ui::app::run(backend) {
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
