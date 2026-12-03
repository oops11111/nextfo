//! The first hop the guard permits, and pinning hop hosts to the addresses
//! resolved before the guard went on. Moved from `nextfo-cli`'s
//! `connect_guard` (M5 PR-d1) so the CLI and the service share it.

use std::net::IpAddr;

use nextfo_core::capability::{front_wire_transport, landing_capabilities, WireTransport};
use nextfo_core::{LandingConfig, LandingParams, ProxyKind, ProxyNode};
use nextfo_guard::{FirstHopInput, HopRole, Transport};

/// Transport of a landing as the first hop.
pub fn landing_transport(params: &LandingParams) -> Transport {
    transport(landing_capabilities(params).transport)
}

/// Transport of a front as the first hop.
pub fn front_transport(kind: &ProxyKind) -> Transport {
    transport(front_wire_transport(kind))
}

fn transport(value: WireTransport) -> Transport {
    match value {
        WireTransport::Tcp => Transport::Tcp,
        WireTransport::Udp => Transport::Udp,
    }
}

/// The first hop the guard permits: the landing in single-hop, the front
/// (only) in two-hop. `resolved` are the addresses resolved once before
/// apply (or the literal).
pub fn first_hop_input(
    landing: &LandingConfig,
    landing_resolved: &[IpAddr],
    front: Option<(&ProxyNode, &[IpAddr])>,
) -> FirstHopInput {
    match front {
        Some((node, resolved)) => FirstHopInput {
            role: HopRole::Front,
            host: node.server.clone(),
            resolved: resolved.to_vec(),
            port: node.port,
            transport: front_transport(&node.kind),
        },
        None => FirstHopInput {
            role: HopRole::Landing,
            host: landing.server.clone(),
            resolved: landing_resolved.to_vec(),
            port: landing.port,
            transport: landing_transport(&landing.params),
        },
    }
}

/// With the guard on, clash-rs must not need system DNS for the hops (DNS
/// off the tunnel is blocked). Domains are replaced by the address resolved
/// once before apply; TLS names default to the original domain so SNI /
/// Host do not change. Literal hosts are left alone.
pub fn pin_host(server: &mut String, resolved: &[IpAddr]) -> Option<String> {
    if server.trim().parse::<IpAddr>().is_ok()
        || server
            .trim()
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .is_some_and(|s| s.parse::<IpAddr>().is_ok())
    {
        return None;
    }
    let pick = resolved
        .iter()
        .find(|ip| ip.is_ipv4())
        .or_else(|| resolved.first())?;
    let original = std::mem::replace(server, pick.to_string());
    Some(original)
}

fn empty(v: &Option<String>) -> bool {
    v.as_deref().map(str::trim).is_none_or(str::is_empty)
}

/// Pins the landing host. VLESS-REALITY carries its own server name and
/// SS has none, so only `server` changes.
pub fn pin_landing(landing: &mut LandingConfig, resolved: &[IpAddr]) {
    let _ = pin_host(&mut landing.server, resolved);
}

/// Pins a front host and keeps its TLS name / ws Host on the original
/// domain.
pub fn pin_front(front: &mut ProxyNode, resolved: &[IpAddr]) {
    let Some(domain) = pin_host(&mut front.server, resolved) else {
        return;
    };
    match &mut front.kind {
        ProxyKind::Vless {
            tls,
            reality,
            server_name,
            ws,
            ..
        } => {
            if (*tls || reality.is_some()) && empty(server_name) {
                *server_name = Some(domain.clone());
            }
            if let Some(ws) = ws {
                if !ws.headers.keys().any(|k| k.eq_ignore_ascii_case("host")) {
                    ws.headers.insert("Host".into(), domain);
                }
            }
        }
        ProxyKind::Hysteria2 { sni, .. } | ProxyKind::Anytls { sni, .. } if empty(sni) => {
            *sni = Some(domain);
        }
        _ => {}
    }
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    use nextfo_core::{LandingSupport, Secret};

    pub fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    pub fn landing(server: &str) -> LandingConfig {
        LandingConfig {
            name: "fixture".into(),
            server: server.into(),
            port: 443,
            params: LandingParams::SsAead {
                method: nextfo_core::SsMethod::Aes256Gcm,
                password: Secret::new("fixture-password"),
            },
            support: LandingSupport::ConnectReady,
        }
    }

    pub fn hy2_front(server: &str, sni: Option<&str>) -> ProxyNode {
        ProxyNode {
            id: nextfo_core::NodeId::from_hex("0123456789abcdef0123456789abcdef"),
            name: "front".into(),
            server: server.into(),
            port: 8443,
            kind: ProxyKind::Hysteria2 {
                password: Secret::new("fixture-password"),
                sni: sni.map(str::to_string),
                skip_cert_verify: None,
                obfs: None,
                obfs_password: None,
                ports: None,
                hop_interval: None,
                up: None,
                down: None,
            },
        }
    }

    /// A usable two-hop front (P1-25: Hysteria2 is rejected as a front, so
    /// plan tests that need a working second hop use AnyTLS, TCP transport).
    pub fn anytls_front(server: &str, sni: Option<&str>) -> ProxyNode {
        ProxyNode {
            id: nextfo_core::NodeId::from_hex("0123456789abcdef0123456789abcdef"),
            name: "front".into(),
            server: server.into(),
            port: 8443,
            kind: ProxyKind::Anytls {
                password: Secret::new("fixture-password"),
                sni: sni.map(str::to_string),
                skip_cert_verify: None,
                alpn: None,
                udp: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    // ---------- pinning ----------

    #[test]
    fn pin_replaces_domain_and_keeps_tls_name() {
        let mut l = landing("example.com");
        pin_landing(&mut l, &[ip("2001:db8::1"), ip("203.0.113.10")]);
        assert_eq!(l.server, "203.0.113.10");

        let mut lit = landing("203.0.113.9");
        pin_landing(&mut lit, &[ip("203.0.113.10")]);
        assert_eq!(lit.server, "203.0.113.9");

        let mut f = hy2_front("front.example.com", None);
        pin_front(&mut f, &[ip("203.0.113.30")]);
        assert_eq!(f.server, "203.0.113.30");
        match &f.kind {
            ProxyKind::Hysteria2 { sni, .. } => {
                assert_eq!(sni.as_deref(), Some("front.example.com"))
            }
            _ => unreachable!(),
        }
        let mut f = hy2_front("front.example.com", Some("sni.example.com"));
        pin_front(&mut f, &[ip("203.0.113.30")]);
        match &f.kind {
            ProxyKind::Hysteria2 { sni, .. } => {
                assert_eq!(sni.as_deref(), Some("sni.example.com"))
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn first_hop_is_landing_or_front_only() {
        let l = landing("203.0.113.20");
        let f = hy2_front("203.0.113.30", None);
        let single = first_hop_input(&l, &[ip("203.0.113.20")], None);
        assert_eq!(single.role, HopRole::Landing);
        assert_eq!(single.transport, Transport::Tcp);
        let two = first_hop_input(&l, &[ip("203.0.113.20")], Some((&f, &[ip("203.0.113.30")])));
        assert_eq!(two.role, HopRole::Front);
        assert_eq!(two.port, 8443);
        assert_eq!(two.transport, Transport::Udp);
        assert_eq!(two.resolved, vec![ip("203.0.113.30")]);
    }
}
