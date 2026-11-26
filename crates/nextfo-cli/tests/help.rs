//! Integration test: the nextfo-cli binary prints Nextfo in --help / --version.

use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nextfo-cli"))
}

#[test]
fn help_mentions_nextfo_and_succeeds() {
    let output = bin().arg("--help").output().expect("run nextfo-cli --help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Nextfo"), "help was: {stdout}");
}

#[test]
fn version_mentions_nextfo_and_succeeds() {
    let output = bin()
        .arg("--version")
        .output()
        .expect("run nextfo-cli --version");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Nextfo"), "version was: {stdout}");
    assert!(stdout.contains("0.1.0"), "version was: {stdout}");
}
