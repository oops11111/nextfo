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
//! which only parses the profile. No sockets are opened. The parser must
//! reject malformed YAML and accept all eight repository fixture profiles.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use nextfo_core::ProxyNode;
use nextfo_dataplane::clashrs_config::{render_with_tun_runtime, ConfigGenError};
use nextfo_dataplane::{render_clash_rs_config, ChainConfig, Inbound};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn front_named(fixture_file: &str, name: &str) -> ProxyNode {
    let nodes = nextfo_sub::parse_path(&fixtures().join("sub").join(fixture_file))
        .unwrap_or_else(|_| panic!("invalid front fixture"))
        .nodes;
    nodes
        .into_iter()
        .find(|n| n.name == name)
        .unwrap_or_else(|| panic!("missing fixture front"))
}

fn chain(exit: &str, front: Option<(&str, &str)>) -> ChainConfig {
    let landing = nextfo_exitfile::parse_path(&fixtures().join("exit").join(exit))
        .unwrap_or_else(|_| panic!("invalid landing fixture"))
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
    assert!(matches!(
        render_clash_rs_config(&config),
        Err(ConfigGenError::UnsupportedFront("hysteria2"))
    ));
}

#[test]
#[ignore = "needs NEXTFO_CLASH_BIN pointing to a local clash-rs build"]
fn clash_rs_binary_accepts_generated_profiles() {
    let bin = std::env::var_os("NEXTFO_CLASH_BIN").expect("set NEXTFO_CLASH_BIN");
    let dir = check_dir("parser");
    check_profiles(&dir, |path| {
        Command::new(&bin)
            .arg("-d")
            .arg(&dir)
            .arg("-t")
            .arg("-c")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|status| status.code())
    })
    .unwrap_or_else(|failure| panic!("{failure}"));
}

fn check_dir(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "nextfo-profile-check-{}-{label}",
        std::process::id()
    ))
}

struct OwnedDirectory<'a>(&'a Path);

impl Drop for OwnedDirectory<'_> {
    fn drop(&mut self) {
        if fs::remove_dir_all(self.0).is_err() {
            if std::thread::panicking() {
                eprintln!("profile check cleanup failed");
            } else {
                panic!("profile check cleanup failed");
            }
        }
    }
}

fn check_profiles(
    dir: &Path,
    mut run: impl FnMut(&Path) -> io::Result<Option<i32>>,
) -> Result<(), String> {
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
    let profiles = cases.map(|(label, exit, front, interface)| {
        let mut config = chain(exit, front);
        let profile = if let Some(interface) = interface {
            config.inbound = Inbound::tun_default();
            render_with_tun_runtime(&config, Some((interface, 49152)))
        } else {
            render_clash_rs_config(&config)
        }
        .unwrap_or_else(|_| panic!("{label}: render failed"));
        (label, profile, 0)
    });

    fs::create_dir(dir).map_err(|_| "profile check directory creation failed")?;
    let _owned = OwnedDirectory(dir);
    // The pinned parser uses exit 1 for invalid YAML. A no-op returning
    // success on every invocation must fail before testing valid profiles.
    let control = ("invalid-yaml", String::from("proxies: ["), 1);
    for (label, profile, expected) in std::iter::once(control).chain(profiles) {
        let path = dir.join(format!("{label}.yaml"));
        fs::File::create_new(&path)
            .and_then(|mut file| file.write_all(profile.as_bytes()))
            .map_err(|_| format!("{label}: input creation failed"))?;
        let code = run(&path).map_err(|_| format!("{label}: launch failed"))?;
        if code != Some(expected) {
            return Err(format!("{label}: exit {code:?}, expected {expected}"));
        }
    }
    Ok(())
}

#[test]
fn profile_control_requires_rejection_then_eight_successes() {
    let dir = check_dir("fake");
    let mut calls = 0;
    check_profiles(&dir, |path| {
        calls += 1;
        assert!(path.is_file());
        if calls == 1 {
            assert!(serde_yaml::from_slice::<serde_yaml::Value>(&fs::read(path)?).is_err());
            Ok(Some(1))
        } else {
            Ok(Some(0))
        }
    })
    .unwrap();
    assert_eq!(calls, 9);
    assert!(!dir.try_exists().unwrap());

    for (outcome, count) in [(Some(0), 1), (Some(1), 2), (Some(101), 1), (None, 1)] {
        calls = 0;
        let result = check_profiles(&dir, |_| {
            calls += 1;
            Ok(outcome)
        });
        assert!(result.is_err());
        assert_eq!(calls, count);
        assert!(!dir.try_exists().unwrap());
    }
    let error = check_profiles(&dir, |_| Err(io::Error::other("private detail"))).unwrap_err();
    assert_eq!(error, "invalid-yaml: launch failed");
    assert!(!dir.try_exists().unwrap());
}

#[test]
fn profile_control_refuses_to_reuse_directories_or_inputs() {
    let dir = check_dir("collision");
    fs::create_dir(&dir).unwrap();
    let result = check_profiles(&dir, |_| panic!("unexpected launch"));
    assert!(result.is_err());
    fs::remove_dir(&dir).unwrap();

    let result = check_profiles(&dir, |_| {
        fs::File::create_new(dir.join("single-vless.yaml"))?;
        Ok(Some(1))
    });
    assert_eq!(result.unwrap_err(), "single-vless: input creation failed");
    assert!(!dir.try_exists().unwrap());
}

#[test]
#[should_panic(expected = "profile check cleanup failed")]
fn profile_control_reports_cleanup_failure() {
    let dir = check_dir("cleanup");
    let mut calls = 0;
    check_profiles(&dir, |_| {
        calls += 1;
        if calls == 9 {
            // Simulate a missing directory when the owner tries to remove it.
            fs::remove_dir_all(&dir)?;
        }
        Ok(Some(i32::from(calls == 1)))
    })
    .unwrap();
}
