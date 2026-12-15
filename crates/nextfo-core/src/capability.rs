//! Existing protocol policy, shared by admission and configuration generation.
//! Parsing is not connectability. Context differences are compatibility rules,
//! not normalization of the stored copy or an expansion of usable node order.
use std::borrow::Cow;

use crate::{LandingParams, LandingSupport, ProxyKind, DEFAULT_VLESS_FLOW};

/// Existing SS front ciphers; landing SS remains the three `SsMethod` variants.
pub const FRONT_SS_CIPHERS: &[&str] = &[
    "aes-128-gcm",
    "aes-256-gcm",
    "chacha20-ietf-poly1305",
    "2022-blake3-aes-128-gcm",
    "2022-blake3-aes-256-gcm",
];

/// Whether `method` names an accepted front SS cipher, after trimming
/// surrounding whitespace and ASCII-lowercasing the token. The stored
/// method string is never rewritten; normalization happens here, at the
/// decision point, so admission and rendering agree on the same token.
pub fn is_allowed_front_ss_cipher(method: &str) -> bool {
    let normalized = method.trim().to_ascii_lowercase();
    FRONT_SS_CIPHERS.contains(&normalized.as_str())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrontContext {
    /// Stored-copy membership decision. The cipher token is normalized
    /// (trim + ASCII lowercase) at decision time; the stored method
    /// string is never rewritten.
    Admission,
    /// The existing direct rendering API. Normalizes the cipher token
    /// the same way as [`FrontContext::Admission`].
    DirectRender,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireTransport {
    Tcp,
    Udp,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VlessNetwork {
    Tcp,
    Ws,
    Grpc,
}
impl VlessNetwork {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Ws => "ws",
            Self::Grpc => "grpc",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelUdpPolicy {
    /// Public UDP (QUIC included) relays through the landing like TCP.
    /// Changed 2026-12-15 by user decision: DNS-only dropped QUIC and
    /// made web browsing visibly slower than single-hop clients.
    ThroughLanding,
}
pub const TUNNEL_UDP_POLICY: TunnelUdpPolicy = TunnelUdpPolicy::ThroughLanding;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontCapabilities<'a> {
    pub protocol: &'static str,
    pub label: &'static str,
    pub transport: WireTransport,
    pub network: Option<VlessNetwork>,
    pub tls: bool,
    /// Explicit proxy `udp` setting; None preserves absence in generated YAML.
    pub udp: Option<bool>,
    pub ss_cipher: Option<Cow<'a, str>>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LandingCapabilities {
    pub support: LandingSupport,
    pub transport: WireTransport,
    pub tls: bool,
    pub udp: Option<bool>,
}

pub fn landing_capabilities(params: &LandingParams) -> LandingCapabilities {
    match params {
        LandingParams::VlessReality { .. } => LandingCapabilities {
            support: LandingSupport::ConnectReady,
            transport: WireTransport::Tcp,
            tls: true,
            udp: Some(true),
        },
        LandingParams::SsAead { .. } => LandingCapabilities {
            support: LandingSupport::ConnectReady,
            transport: WireTransport::Tcp,
            tls: false,
            udp: Some(true),
        },
        LandingParams::Hysteria2 { .. } => LandingCapabilities {
            support: LandingSupport::ParsedOnly,
            transport: WireTransport::Udp,
            tls: true,
            udp: None,
        },
    }
}
/// Wire metadata for even parsed-only kinds; never an admission decision.
pub fn front_wire_transport(kind: &ProxyKind) -> WireTransport {
    match kind {
        ProxyKind::Hysteria2 { .. } => WireTransport::Udp,
        _ => WireTransport::Tcp,
    }
}
pub fn protocol_name(kind: &ProxyKind) -> &'static str {
    match kind {
        ProxyKind::Shadowsocks { .. } => "ss",
        ProxyKind::Vmess { .. } => "vmess",
        ProxyKind::Vless { .. } => "vless",
        ProxyKind::Trojan { .. } => "trojan",
        ProxyKind::Hysteria2 { .. } => "hysteria2",
        ProxyKind::Anytls { .. } => "anytls",
    }
}
/// Reason [`front_capabilities`] rejects Hysteria2 in every context: the
/// pinned clash-rs v0.10.12 build cannot use Hysteria2 as a TCP-relay /
/// `connect-via` front (m2 trial report: "tcp relay not supported for
/// Hysteria2"). Hysteria2 nodes are still parsed and stored; they are
/// never admitted as fronts and never rendered into a profile.
pub const HYSTERIA2_FRONT_REJECTED: &str = "hysteria2 is not a supported front: the pinned clash-rs v0.10.12 build does not support hysteria2 as a TCP-relay front";

pub fn front_capabilities(
    kind: &ProxyKind,
    // Reserved: both contexts currently normalize the same way. Kept so
    // callers keep stating which decision they are making.
    _context: FrontContext,
) -> Result<FrontCapabilities<'_>, String> {
    let mut result = FrontCapabilities {
        protocol: protocol_name(kind),
        label: "",
        transport: front_wire_transport(kind),
        network: None,
        tls: false,
        udp: None,
        ss_cipher: None,
    };
    match kind {
        ProxyKind::Shadowsocks { method, .. } => {
            let cipher: Cow<'_, str> = Cow::Owned(method.trim().to_ascii_lowercase());
            if !is_allowed_front_ss_cipher(cipher.as_ref()) {
                return Err("unsupported shadowsocks cipher as a front hop".into());
            }
            result.label = "ss-aead";
            result.udp = Some(false);
            result.ss_cipher = Some(cipher);
        }
        ProxyKind::Vmess { .. } | ProxyKind::Trojan { .. } => {
            return Err("not a supported front in this milestone".into())
        }
        ProxyKind::Vless {
            network,
            tls,
            flow,
            reality,
            ws,
            grpc_service_name,
            ..
        } => {
            let raw = if network.trim().is_empty() {
                "tcp"
            } else {
                network.trim()
            };
            let normalized = raw.to_ascii_lowercase();
            let network = match normalized.as_str() {
                "tcp" => VlessNetwork::Tcp,
                "ws" => VlessNetwork::Ws,
                "grpc" => VlessNetwork::Grpc,
                _ => return Err(format!("unsupported vless network: {raw}")),
            };
            let flow_present = flow.as_deref().map(str::trim).filter(|s| !s.is_empty());
            if let Some(flow) = flow_present {
                if flow != DEFAULT_VLESS_FLOW {
                    return Err("unsupported vless flow".into());
                }
                // Vision flow is a TCP-only combination (C-12); with
                // ws/grpc it would render a profile clash-rs rejects or
                // silently downgrades.
                if network != VlessNetwork::Tcp {
                    return Err("vless flow requires tcp network".into());
                }
            }
            let has_reality = match reality {
                Some(r) if r.public_key.expose().trim().is_empty() => {
                    return Err("vless reality missing public key".into())
                }
                Some(_) => true,
                None => false,
            };
            // Reality is likewise TCP-only, and transport options for a
            // different network than the declared one are a mismatched
            // combination, never silently ignored (C-12).
            if has_reality && network != VlessNetwork::Tcp {
                return Err("vless reality requires tcp network".into());
            }
            if ws.is_some() && network != VlessNetwork::Ws {
                return Err("vless ws options require ws network".into());
            }
            if grpc_service_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_some()
                && network != VlessNetwork::Grpc
            {
                return Err("vless grpc service name requires grpc network".into());
            }
            result.tls = *tls || has_reality;
            result.network = Some(network);
            result.udp = Some(false);
            result.label = match network {
                VlessNetwork::Tcp if has_reality => "vless (tcp+reality)",
                VlessNetwork::Tcp if result.tls => "vless (tcp+tls)",
                VlessNetwork::Ws => {
                    if !result.tls {
                        return Err("vless is not a supported front combination".into());
                    }
                    if ws
                        .as_ref()
                        .map(|w| w.path.trim())
                        .filter(|s| !s.is_empty())
                        .is_none()
                    {
                        return Err("vless ws missing path".into());
                    }
                    "vless (ws+tls)"
                }
                VlessNetwork::Grpc => {
                    if !result.tls {
                        return Err("vless is not a supported front combination".into());
                    }
                    if grpc_service_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .is_none()
                    {
                        return Err("vless grpc missing service name".into());
                    }
                    "vless (grpc+tls)"
                }
                _ => return Err("vless is not a supported front combination".into()),
            };
        }
        ProxyKind::Hysteria2 { .. } => {
            return Err(HYSTERIA2_FRONT_REJECTED.into());
        }
        ProxyKind::Anytls { .. } => {
            result.label = "anytls";
            result.tls = true;
            // The stored `udp` flag is never passed through: the front
            // never relays UDP itself (landing UDP rides the front TCP
            // connection; front UDP relay is unverified). The stored
            // kind is untouched.
            result.udp = Some(false);
        }
    }
    Ok(result)
}

/// Legacy display label API, kept for existing callers. It applies the
/// same SS cipher allowlist as [`front_capabilities`] (C-8): a
/// non-allowlisted cipher is a skip reason here too, never an
/// "ss-aead" label, so no caller can mistake the label for admission.
/// Admission/render decisions still go through `front_capabilities`.
pub(crate) fn legacy_front_label(kind: &ProxyKind) -> Result<String, String> {
    if let ProxyKind::Shadowsocks { method, .. } = kind {
        if !is_allowed_front_ss_cipher(method) {
            return Err("unsupported shadowsocks cipher as a front hop".into());
        }
        return Ok(format!("ss-aead ({method})"));
    }
    front_capabilities(kind, FrontContext::Admission).map(|c| c.label.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RealityParams, Secret, SsMethod, VlessRealityFront, VlessWsOpts};

    #[test]
    fn role_transport_tls_udp_table() {
        let reality = RealityParams {
            public_key: Secret::new("fixture-key"),
            short_id: "fixture".into(),
            server_name: "example.invalid".into(),
        };
        for (params, support, transport, tls, udp) in [
            (
                LandingParams::VlessReality {
                    uuid: Secret::new("fixture"),
                    flow: DEFAULT_VLESS_FLOW.into(),
                    reality,
                },
                LandingSupport::ConnectReady,
                WireTransport::Tcp,
                true,
                Some(true),
            ),
            (
                LandingParams::SsAead {
                    method: SsMethod::Aes256Gcm,
                    password: Secret::new("fixture"),
                },
                LandingSupport::ConnectReady,
                WireTransport::Tcp,
                false,
                Some(true),
            ),
            (
                LandingParams::Hysteria2 {
                    password: Secret::new("fixture"),
                    sni: None,
                },
                LandingSupport::ParsedOnly,
                WireTransport::Udp,
                true,
                None,
            ),
        ] {
            assert_eq!(
                landing_capabilities(&params),
                LandingCapabilities {
                    support,
                    transport,
                    tls,
                    udp
                }
            );
        }
        for (kind, accepted, transport, tls, udp) in [
            (
                ProxyKind::Shadowsocks {
                    method: "aes-256-gcm".into(),
                    password: Secret::new("fixture"),
                },
                true,
                WireTransport::Tcp,
                false,
                Some(false),
            ),
            (
                ProxyKind::Vmess {
                    uuid: Secret::new("fixture"),
                },
                false,
                WireTransport::Tcp,
                false,
                None,
            ),
            (
                ProxyKind::Trojan {
                    password: Secret::new("fixture"),
                },
                false,
                WireTransport::Tcp,
                false,
                None,
            ),
            (
                ProxyKind::hysteria2(Secret::new("fixture"), None),
                // Parsed and stored, but never admitted as a front
                // (HYSTERIA2_FRONT_REJECTED). Wire metadata is still UDP.
                false,
                WireTransport::Udp,
                true,
                None,
            ),
            (
                ProxyKind::anytls(Secret::new("fixture"), None),
                true,
                WireTransport::Tcp,
                true,
                // Stored udp is absent; the decision clamps it to false
                // (front never relays UDP).
                Some(false),
            ),
        ] {
            assert_eq!(front_wire_transport(&kind), transport);
            let result = front_capabilities(&kind, FrontContext::Admission);
            assert_eq!(result.is_ok(), accepted);
            if let Ok(caps) = result {
                assert_eq!((caps.transport, caps.tls, caps.udp), (transport, tls, udp));
            }
        }
        // AnyTLS front udp is clamped to false in every context: the
        // front never relays UDP and a stored `udp: true` must never
        // reach a generated profile.
        for udp in [None, Some(false), Some(true)] {
            let mut kind = ProxyKind::anytls(Secret::new("fixture"), None);
            if let ProxyKind::Anytls { udp: setting, .. } = &mut kind {
                *setting = udp;
            }
            for context in [FrontContext::Admission, FrontContext::DirectRender] {
                assert_eq!(front_capabilities(&kind, context).unwrap().udp, Some(false));
            }
        }
        assert_eq!(TUNNEL_UDP_POLICY, TunnelUdpPolicy::ThroughLanding);
    }

    #[test]
    fn vless_combination_table() {
        for (network, tls, reality_key, path, grpc, flow, accepted) in [
            ("tcp", true, None, None, None, None, true),
            ("", true, None, None, None, None, true),
            (
                " TCP ",
                false,
                Some("key"),
                None,
                None,
                Some(DEFAULT_VLESS_FLOW),
                true,
            ),
            ("ws", true, None, Some("/ws"), None, None, true),
            ("grpc", true, None, None, Some("svc"), None, true),
            ("tcp", false, None, None, None, None, false),
            ("xhttp", true, None, None, None, None, false),
            ("ws", false, None, Some("/ws"), None, None, false),
            ("ws", true, None, Some(" "), None, None, false),
            ("grpc", true, None, None, Some(" "), None, false),
            ("grpc", false, None, None, Some("svc"), None, false),
            ("tcp", true, Some(" "), None, None, None, false),
            (
                "tcp",
                true,
                None,
                None,
                None,
                Some("xtls-rprx-origin"),
                false,
            ),
            // C-12: flow/reality are TCP-only; transport options for a
            // different network are mismatched combinations.
            (
                "ws",
                true,
                None,
                Some("/ws"),
                None,
                Some(DEFAULT_VLESS_FLOW),
                false,
            ),
            (
                "grpc",
                true,
                None,
                None,
                Some("svc"),
                Some(DEFAULT_VLESS_FLOW),
                false,
            ),
            ("ws", true, Some("key"), Some("/ws"), None, None, false),
            ("grpc", true, Some("key"), None, Some("svc"), None, false),
            ("tcp", true, None, Some("/ws"), None, None, false),
            ("tcp", true, None, None, Some("svc"), None, false),
            ("ws", true, None, Some("/ws"), Some("svc"), None, false),
        ] {
            let kind = ProxyKind::Vless {
                uuid: Secret::new("fixture"),
                network: network.into(),
                tls,
                skip_cert_verify: None,
                server_name: None,
                flow: flow.map(str::to_owned),
                reality: reality_key.map(|key| VlessRealityFront {
                    public_key: Secret::new(key),
                    short_id: String::new(),
                }),
                ws: path.map(|path| VlessWsOpts {
                    path: path.into(),
                    headers: Default::default(),
                }),
                grpc_service_name: grpc.map(str::to_owned),
            };
            for context in [FrontContext::Admission, FrontContext::DirectRender] {
                let result = front_capabilities(&kind, context);
                assert_eq!(result.is_ok(), accepted);
                assert_eq!(
                    result.clone().map(|c| c.label.to_owned()),
                    kind.front_protocol_or_skip()
                );
                if let Ok(caps) = result {
                    assert_eq!(
                        (caps.transport, caps.tls, caps.udp),
                        (WireTransport::Tcp, true, Some(false))
                    );
                }
            }
        }
    }

    #[test]
    fn cipher_context_table_and_hy2_front_rejected() {
        for method in FRONT_SS_CIPHERS {
            for token in [
                method.to_string(),
                format!(" {} ", method.to_ascii_uppercase()),
            ] {
                let kind = ProxyKind::Shadowsocks {
                    method: token.clone(),
                    password: Secret::new("fixture"),
                };
                // Both contexts normalize the token; the stored method
                // string keeps the original spelling (see the label
                // assertion below, which echoes the raw token).
                for context in [FrontContext::Admission, FrontContext::DirectRender] {
                    let caps = front_capabilities(&kind, context).unwrap();
                    assert_eq!(caps.ss_cipher.as_deref(), Some(*method));
                }
                assert_eq!(
                    kind.front_protocol_or_skip().unwrap(),
                    format!("ss-aead ({token})")
                );
            }
        }
        // Hysteria2 is rejected as a front in both contexts regardless
        // of obfs settings: the pinned clash-rs build cannot relay TCP
        // through it. Obfs rules are no longer evaluated at the front
        // decision point.
        for (obfs, password) in [
            (None, None),
            (Some(""), None),
            (Some("SaLaMaNdEr"), Some("fixture")),
            (Some("plain"), Some("fixture")),
            (Some("salamander"), None),
            (Some("salamander"), Some(" ")),
        ] {
            let mut kind = ProxyKind::hysteria2(Secret::new("fixture"), None);
            if let ProxyKind::Hysteria2 {
                obfs: setting,
                obfs_password,
                ..
            } = &mut kind
            {
                *setting = obfs.map(str::to_owned);
                *obfs_password = password.map(Secret::new);
            }
            for context in [FrontContext::Admission, FrontContext::DirectRender] {
                assert_eq!(
                    front_capabilities(&kind, context).unwrap_err(),
                    HYSTERIA2_FRONT_REJECTED
                );
            }
        }
    }

    #[test]
    fn legacy_label_rejects_non_allowlisted_ss_cipher() {
        // C-8: the display label must not vouch for a cipher admission
        // rejects; allowlisted ciphers keep the raw-token label.
        for method in ["rc4-md5", "aes-192-gcm", ""] {
            let kind = ProxyKind::Shadowsocks {
                method: method.into(),
                password: Secret::new("fixture"),
            };
            assert_eq!(
                kind.front_protocol_or_skip().unwrap_err(),
                "unsupported shadowsocks cipher as a front hop",
                "{method}"
            );
        }
        let kind = ProxyKind::Shadowsocks {
            method: " AES-256-GCM ".into(),
            password: Secret::new("fixture"),
        };
        assert_eq!(
            kind.front_protocol_or_skip().unwrap(),
            "ss-aead ( AES-256-GCM )"
        );
    }
}
