//! Turns the subscription nodes an exit file can express into exit files, so
//! that `connect` reads them like any other exit. Such a file has no
//! `check_url`, so no egress check can call it the user's landing.

use nextfo_core::secret::SecretBytes;
use nextfo_core::{ProxyKind, ProxyNode};
use serde_json::json;

use crate::exit_list::clean_name;
use crate::service_session::landing_from_bytes;

/// Exit-file bytes and protocol label for `node`; `None` if the exit format
/// cannot express it or the result would not be connectable.
pub fn exit_file_from_node(node: &ProxyNode) -> Option<(SecretBytes, &'static str)> {
    let (protocol, mut landing) = match &node.kind {
        ProxyKind::Shadowsocks { method, password } => (
            "ss-aead",
            json!({"method": method, "password": password.expose()}),
        ),
        ProxyKind::Vless {
            uuid,
            network,
            flow: Some(flow),
            reality: Some(reality),
            server_name: Some(server_name),
            ..
        } if network == "tcp" => (
            "vless-reality",
            json!({
                "uuid": uuid.expose(),
                "flow": flow,
                "reality": {
                    "public_key": reality.public_key.expose(),
                    "short_id": reality.short_id,
                    "server_name": server_name
                }
            }),
        ),
        _ => return None,
    };
    landing["protocol"] = json!(protocol);
    landing["name"] = json!(clean_name(&node.name));
    landing["server"] = json!(node.server);
    landing["port"] = json!(node.port);
    let file = json!({"version": 1, "landing": landing});
    let bytes = SecretBytes::from(serde_json::to_vec(&file).ok()?);
    let parsed = landing_from_bytes(&bytes).ok()?;
    parsed
        .landing
        .enabled_for_connect()
        .then_some((bytes, protocol))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUB: &str = "proxies:\n\
        - {name: a, type: ss, server: 203.0.113.10, port: 8388, cipher: aes-128-gcm, password: example-password-not-real}\n\
        - {name: t, type: trojan, server: 203.0.113.11, port: 443, password: example-password-not-real}\n\
        - {name: v, type: vless, server: 203.0.113.12, port: 443, uuid: 00000000-0000-4000-8000-000000000001, flow: xtls-rprx-vision, tls: true, network: tcp, servername: example.com, reality-opts: {public-key: AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA, short-id: aabbccdd}}\n";

    #[test]
    fn only_expressible_nodes_become_exit_files() {
        let nodes = nextfo_sub::parse_subscription(SUB).unwrap().nodes;
        let exits: Vec<_> = nodes.iter().filter_map(exit_file_from_node).collect();
        let labels: Vec<_> = exits.iter().map(|(_, protocol)| *protocol).collect();
        assert_eq!(labels, ["ss-aead", "vless-reality"]);
        for (bytes, _) in &exits {
            let file = landing_from_bytes(bytes).unwrap();
            assert!(file.check_url.is_none());
        }
    }
}
