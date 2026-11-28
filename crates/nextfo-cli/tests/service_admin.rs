//! Real NextfoGuard service install / uninstall. Ignored: it changes the
//! system service configuration. Run manually, elevated, on a disposable VM
//! only (never in CI, never on the dev box):
//!
//! `cargo test -p nextfo-cli --test service_admin -- --ignored --test-threads=1`
//!
//! Stopping / uninstalling the service must not remove WFP filters.

#![cfg(windows)]

use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nextfo-cli"))
}

fn run(args: &[&str]) -> (Option<i32>, String) {
    let out = bin().args(args).output().expect("run nextfo-cli");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), text)
}

#[test]
#[ignore = "installs a real Windows service; elevated disposable VM only"]
fn install_status_pipe_uninstall() {
    let (code, text) = run(&["service", "install", "--i-understand"]);
    assert_eq!(code, Some(0), "{text}");
    let (code, text) = run(&["service", "status"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("installed"), "{text}");
    std::thread::sleep(std::time::Duration::from_secs(2));
    let (code, text) = run(&["guard", "status", "--via-service"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("session: idle"), "{text}");
    let (code, text) = run(&["service", "uninstall", "--i-understand"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("NOT unlocked"), "{text}");
}
