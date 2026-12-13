//! Real NextfoGuard service install / uninstall. Ignored: it changes the
//! system service configuration. Run manually, elevated, on a disposable VM
//! only (never in CI, never on the dev box):
//!
//! `cargo test -p nextfo-cli --test service_admin -- --ignored --test-threads=1`
//!
//! Stop preserves WFP filters. Uninstall clears them only after SCM deletion
//! succeeds; merely marking the service for deletion preserves the guard.
//! This test requires a clean VM and never applies a guard or connects. Its
//! idle/clean checks do not prove preservation of previously installed filters.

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

fn assert_no_guard_objects() {
    let (code, text) = run(&["guard", "status"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("state: no Nextfo WFP objects (guard off)"),
        "{text}"
    );
}

#[test]
#[ignore = "installs a real Windows service; elevated disposable VM only"]
fn install_status_pipe_uninstall() {
    assert_no_guard_objects();
    let (code, text) = run(&["service", "install", "--i-understand"]);
    assert_eq!(code, Some(0), "{text}");
    let (code, text) = run(&["service", "status"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("installed"), "{text}");
    std::thread::sleep(std::time::Duration::from_secs(2));
    let (code, text) = run(&["guard", "status", "--via-service"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("session: idle"), "{text}");
    assert!(
        text.contains("guard: no Nextfo WFP objects (guard off)"),
        "{text}"
    );
    let (code, text) = run(&["service", "uninstall", "--i-understand"]);
    let deleted_and_cleared = code == Some(0)
        && text.contains("service NextfoGuard removed.")
        && text.contains("guard rules cleared by uninstall:");
    // P0-4: marked-for-deletion did not clear the rules, so it must
    // exit non-zero and say so; it must never report success.
    let marked_and_preserved = code != Some(0)
        && text.contains("service NextfoGuard marked for deletion.")
        && text.contains("uninstall did NOT clear the WFP guard rules");
    assert!(deleted_and_cleared ^ marked_and_preserved, "{text}");
    assert_no_guard_objects();
}
