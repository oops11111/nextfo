//! Library-mode probe for clash-rs (`clashrs` feature only).
//!
//! M2 PR-a only proves that the pinned `clash-lib` builds as an optional
//! dependency and accepts the profiles produced by
//! [`crate::clashrs_config::render_clash_rs_config`]. It does not start a
//! runtime or open sockets.

/// Parses `profile` with the pinned `clash-lib` in strict mode (unknown
/// top-level fields are rejected). The error text never includes the profile.
pub fn validate_profile(profile: &str) -> Result<(), String> {
    clash_lib::Config::Str(profile.to_string())
        .try_parse_strict()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::validate_profile;
    use crate::clashrs_config::render_clash_rs_config;
    use crate::{ChainConfig, Inbound};
    use nextfo_core::ProxyKind;
    use std::path::PathBuf;

    fn root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
    }

    fn chain(exit: &str, with_front: bool) -> ChainConfig {
        let landing = nextfo_exitfile::parse_path(&root().join("exit").join(exit))
            .unwrap()
            .landing;
        let front = if with_front {
            nextfo_sub::parse_path(&root().join("sub/clash-ss-and-wireguard.yaml"))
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
    fn clash_lib_accepts_generated_profiles() {
        for (exit, with_front) in [
            ("vless-reality-vision.yaml", false),
            ("ss-aead-no-checkurl.yaml", false),
            ("vless-reality-vision.yaml", true),
        ] {
            let profile = render_clash_rs_config(&chain(exit, with_front)).unwrap();
            if let Err(e) = validate_profile(&profile) {
                panic!("clash-lib rejected profile for {exit} (front={with_front}): {e}");
            }
        }
    }
}
