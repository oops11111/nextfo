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
fn list_fronts_prints_vless_variants_and_hysteria2_skips() {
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
        "does not support hysteria2 as a TCP-relay front",
        "unsupported vless network: xhttp",
        "vless ws missing path",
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

const CONNECT_GUARD_ACK_LINE: &str = "我知道开启后公网只能经隧道；退出后默认保持阻断，需要手动解锁";

// The guard gate runs before the landing file is read and before any TUN /
// route / DNS / WFP action, on every platform. A missing file proves the
// rejection happens first. Never pass `--guard --i-understand` to connect on
// Windows in tests: windows-latest runners are elevated.
#[test]
fn connect_guard_without_ack_is_rejected_before_anything() {
    let output = bin()
        .args([
            "connect",
            "--exit-file",
            "does-not-exist/landing.yaml",
            "--tun",
            "--guard",
        ])
        .output()
        .expect("connect --guard without ack");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stderr.contains(CONNECT_GUARD_ACK_LINE),
        "stderr was: {stderr}"
    );
    assert!(stderr.contains("--i-understand"), "stderr was: {stderr}");
    assert!(
        stderr.contains("Nothing was changed"),
        "stderr was: {stderr}"
    );
    assert!(!stderr.contains("landing file"), "stderr was: {stderr}");
    assert!(!stdout.contains("guard phase"), "stdout was: {stdout}");
}

#[test]
fn connect_guard_flags_without_guard_are_rejected() {
    for extra in ["--i-understand", "--unlock-on-exit"] {
        let output = bin()
            .args([
                "connect",
                "--exit-file",
                "does-not-exist/landing.yaml",
                "--tun",
                extra,
            ])
            .output()
            .expect("connect stray guard flag");
        assert_eq!(output.status.code(), Some(2), "{extra}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("only apply with --guard"),
            "stderr was: {stderr}"
        );
    }
}

#[test]
fn connect_help_lists_guard_flags() {
    let output = bin()
        .args(["connect", "--help"])
        .output()
        .expect("connect help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for flag in ["--guard", "--i-understand", "--unlock-on-exit"] {
        assert!(stdout.contains(flag), "connect help was: {stdout}");
    }
}

#[test]
fn help_mentions_connect_guard() {
    let output = bin().arg("--help").output().expect("help");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("connect --exit-file <path> --tun --guard --i-understand"),
        "help was: {stdout}"
    );
    assert!(stdout.contains("--unlock-on-exit"), "help was: {stdout}");
    assert!(
        stdout.contains(CONNECT_GUARD_ACK_LINE),
        "help was: {stdout}"
    );
    assert!(stdout.contains("KEPT"), "help was: {stdout}");
}

#[cfg(not(windows))]
#[test]
fn connect_guard_with_ack_is_windows_only_elsewhere() {
    let output = bin()
        .arg("connect")
        .arg("--exit-file")
        .arg(fixtures().join("exit/ss-aead-no-checkurl.yaml"))
        .args(["--tun", "--guard", "--i-understand"])
        .output()
        .expect("connect --guard on non-Windows");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains(CONNECT_GUARD_ACK_LINE),
        "stderr was: {stderr}"
    );
    assert!(!stderr.contains("guard phase"), "stderr was: {stderr}");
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

const ACK_LINE: &str = "我知道此时公网不再经 VPS，保护已关闭";
const APPLY_ACK_LINE: &str = "我知道应用后公网将被阻断，只放行第一跳、局域网和隧道";

#[test]
fn help_mentions_guard_unlock_and_cleanup() {
    let output = bin().arg("--help").output().expect("help");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("guard unlock --i-understand"),
        "help was: {stdout}"
    );
    assert!(
        stdout.contains("guard emergency-unlock --i-understand"),
        "help was: {stdout}"
    );
    assert!(
        stdout.contains("guard cleanup --i-understand"),
        "help was: {stdout}"
    );
    assert!(stdout.contains("guard status"), "help was: {stdout}");
    assert!(
        stdout.contains("guard apply --i-understand"),
        "help was: {stdout}"
    );
    assert!(stdout.contains(APPLY_ACK_LINE), "help was: {stdout}");
    // Unlock is listed before apply.
    let unlock = stdout.find("guard unlock").unwrap();
    let apply = stdout.find("guard apply").unwrap();
    assert!(unlock < apply, "help was: {stdout}");
}

#[test]
fn guard_subcommand_help_lists_unlock_first() {
    let output = bin()
        .args(["guard", "--help"])
        .output()
        .expect("guard help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let unlock = stdout.find("unlock").expect("unlock in guard help");
    let apply = stdout.find("apply").expect("apply in guard help");
    assert!(unlock < apply, "guard help was: {stdout}");
    assert!(
        stdout.contains("emergency-unlock"),
        "guard help was: {stdout}"
    );
}

// The acknowledgement is checked before any WFP call on every platform, so
// these tests never touch the filtering engine (also on elevated CI).
fn assert_ack_rejected(args: &[&str]) {
    let output = bin().args(args).output().expect("run guard");
    assert_eq!(output.status.code(), Some(2), "args: {args:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stderr.contains(ACK_LINE), "stderr was: {stderr}");
    assert!(
        stderr.contains("Nothing was changed"),
        "stderr was: {stderr}"
    );
    assert!(!stdout.contains("deleted"), "stdout was: {stdout}");
    assert!(
        !stdout.contains("protection is OFF"),
        "stdout was: {stdout}"
    );
}

#[test]
fn guard_unlock_without_ack_is_rejected() {
    assert_ack_rejected(&["guard", "unlock"]);
}

#[test]
fn guard_emergency_unlock_without_ack_is_rejected() {
    assert_ack_rejected(&["guard", "emergency-unlock"]);
}

#[test]
fn guard_cleanup_without_ack_is_rejected() {
    assert_ack_rejected(&["guard", "cleanup"]);
}

// Never pass --i-understand to `guard apply` in tests: windows-latest
// runners are elevated and would really install filters.
fn assert_apply_ack_rejected(args: &[&str]) {
    let output = bin().args(args).output().expect("run guard apply");
    assert_eq!(output.status.code(), Some(2), "args: {args:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stderr.contains(APPLY_ACK_LINE), "stderr was: {stderr}");
    assert!(stderr.contains("--i-understand"), "stderr was: {stderr}");
    assert!(
        stderr.contains("Nothing was changed"),
        "stderr was: {stderr}"
    );
    // Rejected before the plan is built or any WFP call.
    assert!(!stderr.contains("Windows only"), "stderr was: {stderr}");
    assert!(!stdout.contains("installing"), "stdout was: {stdout}");
    assert!(!stdout.contains("applied"), "stdout was: {stdout}");
    assert!(!stdout.contains("first hop:"), "stdout was: {stdout}");
}

#[test]
fn guard_apply_without_ack_is_rejected_before_any_wfp_call() {
    assert_apply_ack_rejected(&[
        "guard",
        "apply",
        "--first-hop-host",
        "203.0.113.10",
        "--first-hop-port",
        "443",
        "--lan",
        "192.168.50.0/24",
    ]);
    // Even with otherwise invalid input the ack is checked first.
    assert_apply_ack_rejected(&["guard", "apply"]);
}

#[test]
fn guard_apply_help_mentions_ack() {
    let output = bin()
        .args(["guard", "apply", "--help"])
        .output()
        .expect("guard apply help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--i-understand"), "help was: {stdout}");
}

#[test]
fn guard_plan_rejects_public_lan() {
    for lan in ["203.0.113.0/24", "2001:db8:1::/48", "203.0.113.128/25"] {
        let output = bin()
            .args([
                "guard",
                "plan",
                "--first-hop-host",
                "203.0.113.10",
                "--first-hop-port",
                "443",
                "--lan",
                lan,
            ])
            .output()
            .expect("guard plan public lan");
        assert_eq!(output.status.code(), Some(1), "{lan}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("not a local network"),
            "stderr was: {stderr}"
        );
        assert!(stderr.contains("100.64.0.0/10"), "stderr was: {stderr}");
    }
}

#[test]
fn guard_plan_prints_fail_closed_rules_without_addresses() {
    let output = bin()
        .args([
            "guard",
            "plan",
            "--first-hop-host",
            "203.0.113.10",
            "--first-hop-port",
            "443",
            "--lan",
            "192.168.50.0/24",
            "--tun-luid",
            "1234",
        ])
        .output()
        .expect("guard plan");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("block v4 w=12 name-resolution dns-53 rport=53"),
        "stdout was: {stdout}"
    );
    assert!(stdout.contains("permit v4 w=8 lan nic-subnet remote=192.168.50.0/24"));
    assert!(stdout.contains("block v6 w=2 public-v6 2000::/3 remote=2000::/3"));
    assert!(stdout.contains("block v4 w=1 default all"));
    assert!(stdout.contains("remote=<FIRST-HOP> rport=<FIRST-HOP-PORT>"));
    assert!(stdout.contains("plan only: nothing was installed"));
    assert!(!stdout.contains("203.0.113.10"), "stdout was: {stdout}");
}

#[test]
fn guard_plan_from_exit_file_uses_the_landing() {
    let output = bin()
        .arg("guard")
        .arg("plan")
        .arg("--exit-file")
        .arg(fixtures().join("exit/vless-reality-vision.yaml"))
        .output()
        .expect("guard plan exit file");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("first hop: landing (single-hop)"),
        "stdout was: {stdout}"
    );
    assert!(stdout.contains("tun: pending"), "stdout was: {stdout}");
    assert!(
        stdout.contains("first-hop landing-tcp"),
        "stdout was: {stdout}"
    );
    assert!(!stdout.contains("203.0.113.10"), "stdout was: {stdout}");
    assert!(!stdout.contains("example.com"), "stdout was: {stdout}");
}

#[test]
fn guard_plan_rejects_unresolved_domain() {
    let output = bin()
        .args([
            "guard",
            "plan",
            "--first-hop-host",
            "example.com",
            "--first-hop-port",
            "443",
        ])
        .output()
        .expect("guard plan domain");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("pre-resolved"), "stderr was: {stderr}");
    assert!(!stderr.contains("example.com"), "stderr was: {stderr}");
}

#[test]
fn guard_plan_rejects_broad_lan() {
    let output = bin()
        .args([
            "guard",
            "plan",
            "--first-hop-host",
            "203.0.113.10",
            "--first-hop-port",
            "443",
            "--lan",
            "10.0.0.0/8",
        ])
        .output()
        .expect("guard plan broad lan");
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("too broad"), "stderr was: {stderr}");
}

// Non-Windows only: on Windows `apply --i-understand` would really install.
#[cfg(not(windows))]
#[test]
fn guard_engine_commands_are_windows_only_elsewhere() {
    for args in [
        vec!["guard", "status"],
        vec!["guard", "unlock", "--i-understand"],
        vec!["guard", "cleanup", "--i-understand"],
        vec![
            "guard",
            "apply",
            "--i-understand",
            "--first-hop-host",
            "203.0.113.10",
            "--first-hop-port",
            "443",
        ],
    ] {
        let output = bin().args(&args).output().expect("guard windows only");
        assert_eq!(output.status.code(), Some(1), "args: {args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("Windows only"), "stderr was: {stderr}");
    }
}

#[test]
fn help_mentions_service_commands() {
    let output = bin().arg("--help").output().expect("run --help");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in [
        "service install --i-understand",
        "service uninstall --i-understand",
        "service status",
        "--via-service",
        r"\\.\pipe\NextfoGuard",
        "never unlocks",
    ] {
        assert!(stdout.contains(needle), "missing {needle}: {stdout}");
    }
    let output = bin()
        .args(["service", "--help"])
        .output()
        .expect("service --help");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in [
        "install",
        "uninstall",
        "status",
        "disconnect",
        "retry",
        "import-landing",
        "check",
        "log-dir",
        "update-subscription",
    ] {
        assert!(stdout.contains(needle), "service help was: {stdout}");
    }
    assert!(!stdout.contains("  run "), "run is hidden: {stdout}");
}

// The acknowledgement is checked before the pipe is opened, on every
// platform.
#[test]
fn guard_unlock_via_service_without_ack_is_rejected() {
    assert_ack_rejected(&["guard", "unlock", "--via-service"]);
}

// Precondition: no NextfoGuard service pipe exists (as on CI runners).
// Do not run this test on a dev machine with the service installed: these
// commands would reach it. Without a service, only pipe opening is tried.
#[test]
fn via_service_without_a_service_fails_cleanly() {
    for args in [
        vec!["guard", "status", "--via-service"],
        vec!["service", "disconnect"],
        vec!["service", "retry"],
        vec!["service", "check"],
        vec!["service", "log-dir"],
        vec!["service", "import-landing", "does-not-exist.yaml"],
        vec!["service", "update-subscription"],
        vec!["service", "check", "--egress"],
    ] {
        let output = bin().args(&args).output().expect("via service");
        assert_eq!(output.status.code(), Some(1), "args: {args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("NextfoGuard"), "stderr was: {stderr}");
    }
}

// Refused before any file is read and before the pipe is opened.
#[test]
fn connect_via_service_requires_acknowledged_guard() {
    let output = bin()
        .args([
            "connect",
            "--exit-file",
            "does-not-exist.yaml",
            "--tun",
            "--via-service",
        ])
        .output()
        .expect("connect via service");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--via-service requires --guard --i-understand"),
        "stderr was: {stderr}"
    );
}

// Non-Windows only: on (elevated) Windows runners these would reach the SCM.
#[cfg(not(windows))]
#[test]
fn service_install_uninstall_need_ack_and_are_windows_only_elsewhere() {
    for verb in ["install", "uninstall"] {
        let output = bin().args(["service", verb]).output().expect("service");
        assert_eq!(output.status.code(), Some(2), "verb: {verb}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("--i-understand"), "stderr was: {stderr}");
        assert!(stderr.contains("NOT unlock"), "stderr was: {stderr}");
    }
    for args in [
        vec!["service", "install", "--i-understand"],
        vec!["service", "uninstall", "--i-understand"],
        vec!["service", "status"],
        vec!["service", "run"],
    ] {
        let output = bin().args(&args).output().expect("service");
        assert_eq!(output.status.code(), Some(1), "args: {args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("only supported on Windows"),
            "stderr was: {stderr}"
        );
    }
}

// Usage errors before any file is read or the pipe is opened.
#[test]
fn connect_landing_source_usage_errors() {
    for args in [
        // Neither --exit-file nor --imported-landing.
        vec!["connect", "--tun"],
        // --imported-landing is service-only.
        vec!["connect", "--imported-landing", "--tun"],
        // --stored-subscription is service-only.
        vec![
            "connect",
            "--exit-file",
            "does-not-exist.yaml",
            "--stored-subscription",
            "--front-name",
            "f",
            "--tun",
        ],
        // Both front sources.
        vec![
            "connect",
            "--exit-file",
            "does-not-exist.yaml",
            "--stored-subscription",
            "--sub-file",
            "does-not-exist-sub.yaml",
            "--front-name",
            "f",
            "--tun",
            "--via-service",
        ],
        // Both sources.
        vec![
            "connect",
            "--imported-landing",
            "--exit-file",
            "does-not-exist.yaml",
            "--tun",
            "--via-service",
        ],
    ] {
        let output = bin().args(&args).output().expect("connect usage");
        assert_eq!(output.status.code(), Some(2), "args: {args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("NextfoGuard"), "pipe not opened: {stderr}");
    }
}

#[test]
fn help_mentions_v2_service_commands() {
    let output = bin().arg("--help").output().expect("run --help");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for needle in [
        "service retry",
        "service import-landing <path>",
        "service check",
        "service log-dir [--open]",
        "service update-subscription [--url-stdin]",
        "service check [--egress]",
        "--stored-subscription",
        "no permit is opened",
        "connect --imported-landing",
        "fronts only from a subscription",
    ] {
        assert!(stdout.contains(needle), "missing {needle}: {stdout}");
    }
}
