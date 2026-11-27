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

#[test]
fn help_mentions_front_flags() {
    let output = bin().arg("--help").output().expect("help");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("list-fronts"), "help was: {stdout}");
    assert!(stdout.contains("front-id"), "help was: {stdout}");
}

#[test]
fn list_fronts_requires_sub_file() {
    let output = bin()
        .arg("smoke")
        .arg("--list-fronts")
        .output()
        .expect("list-fronts");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn list_fronts_prints_usable_ss_and_skipped_without_secrets() {
    let output = bin()
        .arg("smoke")
        .arg("--sub-file")
        .arg(fixtures().join("sub/clash-ss-and-wireguard.yaml"))
        .arg("--list-fronts")
        .output()
        .expect("list-fronts fixture");
    assert!(
        output.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("ss-example"), "stdout was: {stdout}");
    assert!(
        stdout.contains("ss-aead (aes-256-gcm)"),
        "stdout was: {stdout}"
    );
    assert!(stdout.contains("wireguard"), "stdout was: {stdout}");
    assert!(stdout.contains("skipped:"), "stdout was: {stdout}");
    assert!(!stdout.contains("example-password-not-real"));
    assert!(!stdout.contains("example-private-key"));
    assert!(!stdout.to_lowercase().contains("token="));
}

#[test]
fn list_fronts_skips_plugin_ss_and_incomplete_vless() {
    let output = bin()
        .arg("smoke")
        .arg("--sub-file")
        .arg(fixtures().join("sub/clash-ss-plugin.yaml"))
        .arg("--list-fronts")
        .output()
        .expect("list-fronts plugin fixture");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("ss-plain"));
    assert!(stdout.contains("ss-obfs"));
    assert!(stdout.contains("plugin"));
    assert!(stdout.contains("vless-incomplete"));
    assert!(
        stdout.contains("supported front combination") || stdout.contains("missing"),
        "stdout was: {stdout}"
    );
    assert!(!stdout.contains("example-password-not-real"));
    assert!(!stdout.contains("00000000-0000-4000-8000-000000000006"));
}

#[test]
fn list_fronts_prints_vless_and_hysteria2_variants() {
    let output = bin()
        .arg("smoke")
        .arg("--sub-file")
        .arg(fixtures().join("sub/clash-vless-hy2-fronts.yaml"))
        .arg("--list-fronts")
        .output()
        .expect("list-fronts vless hy2 fixture");
    assert!(
        output.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    for label in [
        "vless (tcp+tls)",
        "vless (tcp+reality)",
        "vless (ws+tls)",
        "vless (grpc+tls)",
        "hysteria2",
        "unsupported vless network: xhttp",
        "vless ws missing path",
        "unsupported hysteria2 obfs",
        "unsupported vless flow",
    ] {
        assert!(stdout.contains(label), "missing {label} in {stdout}");
    }
    assert!(!stdout.contains("example-password-not-real"));
    assert!(!stdout.contains("00000000-0000-4000-8000-000000000010"));
    assert!(!stdout.contains("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"));
    assert!(!stdout.contains("example-obfs-password"));
}

#[test]
fn smoke_with_sub_file_but_no_front_does_not_downgrade() {
    let output = bin()
        .arg("smoke")
        .arg("--exit-file")
        .arg(fixtures().join("exit/vless-reality-vision.yaml"))
        .arg("--sub-file")
        .arg(fixtures().join("sub/clash-ss-and-wireguard.yaml"))
        .output()
        .expect("smoke sub without front");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Refusing to start a single-hop") || stderr.contains("list-fronts"),
        "stderr was: {stderr}"
    );
}

#[test]
fn smoke_unknown_front_id_does_not_start() {
    let output = bin()
        .arg("smoke")
        .arg("--exit-file")
        .arg(fixtures().join("exit/vless-reality-vision.yaml"))
        .arg("--sub-file")
        .arg(fixtures().join("sub/clash-ss-and-wireguard.yaml"))
        .arg("--front-id")
        .arg("00000000000000000000000000000000")
        .output()
        .expect("smoke bad front id");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("no usable"), "stderr was: {stderr}");
    assert!(!stderr.contains("example-password-not-real"));
}

#[test]
fn help_mentions_connect_tun() {
    let output = bin().arg("--help").output().expect("help");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("connect"), "help was: {stdout}");
    assert!(
        stdout.contains("--tun") || stdout.contains("tun"),
        "help was: {stdout}"
    );
    assert!(stdout.contains("wintun"), "help was: {stdout}");
}

#[test]
fn connect_without_tun_is_usage_error() {
    let output = bin()
        .arg("connect")
        .arg("--exit-file")
        .arg(fixtures().join("exit/ss-aead-no-checkurl.yaml"))
        .output()
        .expect("connect without tun");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn connect_hy2_exits_nonzero_without_secrets() {
    let file = fixtures().join("exit/hysteria2.yaml");
    let output = bin()
        .arg("connect")
        .arg("--exit-file")
        .arg(&file)
        .arg("--tun")
        .output()
        .expect("run connect with hy2 fixture");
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
