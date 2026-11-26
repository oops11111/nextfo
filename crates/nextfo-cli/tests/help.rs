//! Integration test: the nextfo-cli binary prints Nextfo in --help / --version
//! and rejects HY2 landings without starting a dataplane.

use std::path::PathBuf;
use std::process::Command;

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_nextfo-cli"))
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

#[test]
fn help_mentions_nextfo_and_succeeds() {
    let output = bin().arg("--help").output().expect("run nextfo-cli --help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Nextfo"), "help was: {stdout}");
    assert!(stdout.contains("smoke"), "help was: {stdout}");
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

#[test]
fn no_args_prints_help_and_succeeds() {
    let output = bin().output().expect("run nextfo-cli");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Nextfo"), "help was: {stdout}");
}

#[test]
fn smoke_hy2_exits_nonzero_without_secrets() {
    let file = fixtures().join("exit/hysteria2.yaml");
    let output = bin()
        .arg("smoke")
        .arg("--exit-file")
        .arg(&file)
        .arg("--listen")
        .arg("127.0.0.1:17890")
        .output()
        .expect("run smoke with hy2 fixture");
    assert_eq!(output.status.code(), Some(1), "hy2 must be a non-zero exit");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("仅解析，不作为连接验收"),
        "stderr was: {stderr}"
    );
    assert!(
        !stderr.to_lowercase().contains("password"),
        "stderr leaked a password field: {stderr}"
    );
}

#[test]
fn smoke_missing_exit_file_exits_nonzero() {
    let output = bin()
        .arg("smoke")
        .arg("--exit-file")
        .arg(fixtures().join("exit/does-not-exist.yaml"))
        .output()
        .expect("run smoke with missing file");
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn smoke_without_exit_file_is_usage_error() {
    let output = bin().arg("smoke").output().expect("run smoke");
    assert_eq!(output.status.code(), Some(2));
}
