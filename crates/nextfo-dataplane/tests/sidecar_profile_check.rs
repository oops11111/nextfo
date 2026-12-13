//! Offline check of generated profiles against a locally built clash-rs binary.
//!
//! Ignored by default (the binary is not in this repository). The
//! `.github/workflows/sidecar-profile-check.yml` workflow runs this
//! suite on manual dispatch and weekly schedule: it downloads the
//! pinned release asset, verifies its SHA-256, and sets
//! `NEXTFO_CLASH_BIN`; with no asset configured it fails explicitly
//! rather than passing without running (P1-32). Dispatching that
//! workflow green is a release gate for any build that bundles or
//! pins clash-rs. Run manually with:
//!
//! ```text
//! set NEXTFO_CLASH_BIN=C:\path\to\clash-rs.exe
//! cargo test -p nextfo-dataplane --test sidecar_profile_check -- --ignored
//! ```
//!
//! The binary is invoked with `-t -c <file>` ("test configuration and exit"),
//! which only parses the profile. No sockets are opened. Profiles are built
//! from repository fixtures only and are deleted afterwards.
//!
//! The binary cases below have NOT been run against a real clash-rs
//! binary in this environment (no binary is available here); they are
//! runnable-or-skippable harnesses for a machine that has one. The
//! `rendering_rejects_hysteria2_front_without_a_binary` test is not
//! ignored: it asserts offline that a Hy2 front fails rendering.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use nextfo_core::ProxyNode;
use nextfo_dataplane::clashrs_config::{render_with_tun_runtime, ConfigGenError};
use nextfo_dataplane::{render_clash_rs_config, ChainConfig, Inbound};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn front_named(fixture_file: &str, name: &str) -> ProxyNode {
    let nodes = nextfo_sub::parse_path(&fixtures().join("sub").join(fixture_file))
        .unwrap()
        .nodes;
    nodes
        .into_iter()
        .find(|n| n.name == name)
        .unwrap_or_else(|| panic!("missing fixture front {name} in {fixture_file}"))
}

fn chain(exit: &str, front: Option<(&str, &str)>) -> ChainConfig {
    let landing = nextfo_exitfile::parse_path(&fixtures().join("exit").join(exit))
        .unwrap()
        .landing;
    let front = front.map(|(file, name)| front_named(file, name));
    ChainConfig {
        landing,
        front,
        inbound: Inbound::Socks {
            listen: "127.0.0.1:17890".into(),
        },
    }
}

#[test]
fn rendering_rejects_hysteria2_front_without_a_binary() {
    let config = chain(
        "vless-reality-vision.yaml",
        Some(("clash-vless-hy2-fronts.yaml", "hy2-plain")),
    );
    assert_eq!(
        render_clash_rs_config(&config).unwrap_err(),
        ConfigGenError::UnsupportedFront("hysteria2")
    );
}

#[test]
#[ignore = "needs NEXTFO_CLASH_BIN pointing to a local clash-rs build"]
fn clash_rs_binary_accepts_generated_profiles() {
    let bin = std::env::var_os("NEXTFO_CLASH_BIN").expect("set NEXTFO_CLASH_BIN");
    let dir = std::env::temp_dir().join(format!("nextfo-profile-check-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();

    let cases = [
        ("single-vless", "vless-reality-vision.yaml", None, None),
        ("single-ss", "ss-aead-no-checkurl.yaml", None, None),
        (
            "chain-ss-vless",
            "vless-reality-vision.yaml",
            Some(("clash-ss-and-wireguard.yaml", "ss-example")),
            None,
        ),
        (
            "vless-ws-front",
            "vless-reality-vision.yaml",
            Some(("clash-vless-hy2-fronts.yaml", "vless-ws-tls")),
            None,
        ),
        (
            "vless-grpc-front",
            "vless-reality-vision.yaml",
            Some(("clash-vless-hy2-fronts.yaml", "vless-grpc-tls")),
            None,
        ),
        (
            "anytls-full-front",
            "ss-aead-no-checkurl.yaml",
            Some(("clash-anytls-fronts.yaml", "anytls-full")),
            None,
        ),
        (
            "tun-chinese-interface",
            "vless-reality-vision.yaml",
            None,
            Some("以太网"),
        ),
        (
            "tun-spaced-interface",
            "ss-aead-no-checkurl.yaml",
            Some(("clash-ss-and-wireguard.yaml", "ss-example")),
            Some("Ethernet 2"),
        ),
    ];
    let mut failures = Vec::new();
    for (label, exit, front, interface) in cases {
        let mut config = chain(exit, front);
        let profile = if let Some(interface) = interface {
            config.inbound = Inbound::tun_default();
            render_with_tun_runtime(&config, Some((interface, 49152))).unwrap()
        } else {
            render_clash_rs_config(&config).unwrap()
        };
        let path = dir.join(format!("{label}.yaml"));
        fs::write(&path, profile).unwrap();
        let out = Command::new(&bin)
            .arg("-d")
            .arg(&dir)
            .arg("-t")
            .arg("-c")
            .arg(&path)
            .output()
            .unwrap();
        if !out.status.success() {
            failures.push(format!(
                "{label}: exit {:?}: {}",
                out.status.code(),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    let _ = fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "clash-rs rejected: {failures:#?}");
}
