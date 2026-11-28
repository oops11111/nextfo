//! Offline check of generated profiles against a locally built clash-rs binary.
//!
//! Ignored by default (CI has no clash-rs binary). Run manually with:
//!
//! ```text
//! set NEXTFO_CLASH_BIN=C:\path\to\clash-rs.exe
//! cargo test -p nextfo-dataplane --test sidecar_profile_check -- --ignored
//! ```
//!
//! The binary is invoked with `-t -c <file>` ("test configuration and exit"),
//! which only parses the profile. No sockets are opened. Profiles are built
//! from repository fixtures only and are deleted afterwards.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use nextfo_core::ProxyKind;
use nextfo_dataplane::clashrs_config::render_with_tun_runtime;
use nextfo_dataplane::{render_clash_rs_config, ChainConfig, Inbound};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn chain(exit: &str, with_front: bool) -> ChainConfig {
    let landing = nextfo_exitfile::parse_path(&fixtures().join("exit").join(exit))
        .unwrap()
        .landing;
    let front = if with_front {
        nextfo_sub::parse_path(&fixtures().join("sub/clash-ss-and-wireguard.yaml"))
            .unwrap()
            .nodes
            .into_iter()
            .find(|n| matches!(n.kind, ProxyKind::Shadowsocks { .. }))
    } else {
        None
    };
    ChainConfig {
        landing,
        front,
        inbound: Inbound::Socks {
            listen: "127.0.0.1:17890".into(),
        },
    }
}

#[test]
#[ignore = "needs NEXTFO_CLASH_BIN pointing to a local clash-rs build"]
fn clash_rs_binary_accepts_generated_profiles() {
    let bin = std::env::var_os("NEXTFO_CLASH_BIN").expect("set NEXTFO_CLASH_BIN");
    let dir = std::env::temp_dir().join(format!("nextfo-profile-check-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();

    let cases = [
        ("single-vless", "vless-reality-vision.yaml", false, None),
        ("single-ss", "ss-aead-no-checkurl.yaml", false, None),
        ("chain-ss-vless", "vless-reality-vision.yaml", true, None),
        (
            "tun-chinese-interface",
            "vless-reality-vision.yaml",
            false,
            Some("以太网"),
        ),
        (
            "tun-spaced-interface",
            "ss-aead-no-checkurl.yaml",
            true,
            Some("Ethernet 2"),
        ),
    ];
    let mut failures = Vec::new();
    for (label, exit, with_front, interface) in cases {
        let mut config = chain(exit, with_front);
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
