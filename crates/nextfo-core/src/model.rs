//! Shared landing and accelerator node types.

use std::collections::BTreeMap;
use std::fmt;

use crate::secret::Secret;

/// Default XTLS flow for VLESS Reality landings when the file omits `flow`.
pub const DEFAULT_VLESS_FLOW: &str = "xtls-rprx-vision";

/// Supported AEAD methods for Shadowsocks landings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SsMethod {
    /// aes-128-gcm
    Aes128Gcm,
    /// aes-256-gcm
    Aes256Gcm,
    /// chacha20-ietf-poly1305
    Chacha20IetfPoly1305,
}

impl SsMethod {
    /// Parses a conventional method name.
    pub fn parse_name(name: &str) -> Option<Self> {
        match name {
            "aes-128-gcm" => Some(Self::Aes128Gcm),
            "aes-256-gcm" => Some(Self::Aes256Gcm),
            "chacha20-ietf-poly1305" => Some(Self::Chacha20IetfPoly1305),
            _ => None,
        }
    }

    /// Returns the conventional method name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Aes128Gcm => "aes-128-gcm",
            Self::Aes256Gcm => "aes-256-gcm",
            Self::Chacha20IetfPoly1305 => "chacha20-ietf-poly1305",
        }
    }
}

/// Whether a parsed landing may be used for a later connect acceptance test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LandingSupport {
    /// Parsed and eligible for MVP connect acceptance (VLESS Reality or SS).
    ConnectReady,
    /// Parsed only. Hysteria2 is accepted in M1 but is not a connect-acceptance target.
    ParsedOnly,
}

/// REALITY parameters for a VLESS landing.
#[derive(Clone, PartialEq, Eq)]
pub struct RealityParams {
    /// REALITY public key (redacted in Debug).
    pub public_key: Secret,
    /// REALITY short id.
    pub short_id: String,
    /// Server name indication, for example `example.com`.
    pub server_name: String,
}

impl fmt::Debug for RealityParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RealityParams")
            .field("public_key", &self.public_key)
            .field("short_id", &self.short_id)
            .field("server_name", &self.server_name)
            .finish()
    }
}

/// Optional REALITY parameters on a VLESS front hop.
///
/// `short_id` may be empty; `public_key` must be present when this struct is used.
#[derive(Clone, PartialEq, Eq)]
pub struct VlessRealityFront {
    /// REALITY public key (redacted in Debug).
    pub public_key: Secret,
    /// REALITY short id; may be an empty string.
    pub short_id: String,
}

impl fmt::Debug for VlessRealityFront {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VlessRealityFront")
            .field("public_key", &self.public_key)
            .field("short_id", &self.short_id)
            .finish()
    }
}

/// WebSocket options for a VLESS front hop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VlessWsOpts {
    /// WebSocket path. Must be non-empty for a usable `ws+tls` front.
    pub path: String,
    /// Optional headers. The `Host` header is the usual SNI/host override.
    pub headers: BTreeMap<String, String>,
}

/// Protocol-specific landing parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LandingParams {
    /// VLESS with REALITY and (by default) Vision flow.
    VlessReality {
        /// Client UUID (redacted in Debug).
        uuid: Secret,
        /// XTLS flow, typically [`DEFAULT_VLESS_FLOW`].
        flow: String,
        /// REALITY parameters.
        reality: RealityParams,
    },
    /// Shadowsocks AEAD.
    SsAead {
        /// AEAD method.
        method: SsMethod,
        /// Password (redacted in Debug).
        password: Secret,
    },
    /// Hysteria2. Parsed in M1; not used for connect acceptance.
    Hysteria2 {
        /// Password (redacted in Debug).
        password: Secret,
        /// Optional SNI.
        sni: Option<String>,
    },
}

/// A single landing (exit) node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandingConfig {
    /// Operator-facing name.
    pub name: String,
    /// Hostname or address of the landing server.
    pub server: String,
    /// Destination port.
    pub port: u16,
    /// Protocol parameters.
    pub params: LandingParams,
    /// Whether this landing is eligible for later connect acceptance.
    pub support: LandingSupport,
}

impl LandingConfig {
    /// Returns true when the landing may be used for MVP connect acceptance.
    pub fn enabled_for_connect(&self) -> bool {
        matches!(self.support, LandingSupport::ConnectReady)
    }
}

/// Stable identifier for an accelerator node (hex of the first 16 SHA-256 bytes).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct NodeId(String);

impl NodeId {
    /// Constructs an id from a 32-character lowercase hex string.
    pub fn from_hex(hex: impl Into<String>) -> Self {
        Self(hex.into())
    }

    /// Returns the hex identifier.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("NodeId").field(&self.0).finish()
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Accelerator / front-node protocol kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyKind {
    /// Shadowsocks.
    Shadowsocks {
        /// Method / cipher name as it appeared in the source.
        method: String,
        /// Password (redacted in Debug).
        password: Secret,
    },
    /// VMess.
    Vmess {
        /// Client UUID (redacted in Debug).
        uuid: Secret,
    },
    /// VLESS front hop, with transport fields required for a usable front.
    Vless {
        /// Client UUID (redacted in Debug).
        uuid: Secret,
        /// Transport: `tcp`, `ws`, `grpc`, or another value that will be skipped.
        /// Missing source values are stored as `tcp`.
        network: String,
        /// Whether TLS is enabled. Reality fronts are treated as TLS.
        tls: bool,
        /// Optional skip-cert-verify. Absent means the source did not set it.
        skip_cert_verify: Option<bool>,
        /// Optional SNI / server name.
        server_name: Option<String>,
        /// Optional XTLS flow.
        flow: Option<String>,
        /// Optional REALITY parameters (`public_key` required when present).
        reality: Option<VlessRealityFront>,
        /// Optional WebSocket options.
        ws: Option<VlessWsOpts>,
        /// Optional gRPC service name.
        grpc_service_name: Option<String>,
    },
    /// Trojan.
    Trojan {
        /// Password (redacted in Debug).
        password: Secret,
    },
    /// Hysteria2 (including the `hy2` URI alias).
    Hysteria2 {
        /// Password (redacted in Debug).
        password: Secret,
        /// Optional SNI.
        sni: Option<String>,
        /// Optional skip-cert-verify. Absent means the source did not set it;
        /// callers must not invent `true`.
        skip_cert_verify: Option<bool>,
        /// Optional obfuscation type (only `salamander` is usable).
        obfs: Option<String>,
        /// Optional obfuscation password (redacted in Debug).
        obfs_password: Option<Secret>,
        /// Optional port-hopping range.
        ports: Option<String>,
        /// Optional hop interval, as it appeared in the source.
        hop_interval: Option<String>,
        /// Optional up rate, as it appeared in the source.
        up: Option<String>,
        /// Optional down rate, as it appeared in the source.
        down: Option<String>,
    },
    /// AnyTLS front hop (`type: anytls` in Clash YAML).
    ///
    /// Required identity fields are `password` plus the node's server and
    /// port. Optional fields that clash-rs applies (`sni`, `skip-cert-verify`,
    /// `alpn`, `udp`) are stored when present. mTLS (`tls-cert` / `tls-key`)
    /// is not represented: such entries are skipped at parse time. Fields
    /// that clash-rs parses but does not apply (`fingerprint`,
    /// `client-fingerprint`, idle-session-*) are not stored.
    Anytls {
        /// Password (redacted in Debug).
        password: Secret,
        /// Optional SNI. Absent means the source did not set it.
        sni: Option<String>,
        /// Optional skip-cert-verify. Absent means the source did not set it;
        /// callers must not invent `true`.
        skip_cert_verify: Option<bool>,
        /// Optional ALPN list, in source order.
        alpn: Option<Vec<String>>,
        /// Optional UDP flag. Absent means the source did not set it.
        udp: Option<bool>,
    },
}

impl ProxyKind {
    /// Canonical protocol key used when computing a stable node id.
    pub fn protocol_key(&self) -> &'static str {
        match self {
            Self::Shadowsocks { .. } => "ss",
            Self::Vmess { .. } => "vmess",
            Self::Vless { .. } => "vless",
            Self::Trojan { .. } => "trojan",
            Self::Hysteria2 { .. } => "hysteria2",
            Self::Anytls { .. } => "anytls",
        }
    }

    /// An AnyTLS kind with only password and optional SNI set.
    pub fn anytls(password: Secret, sni: Option<String>) -> Self {
        Self::Anytls {
            password,
            sni,
            skip_cert_verify: None,
            alpn: None,
            udp: None,
        }
    }

    /// A Hysteria2 kind with only password and optional SNI set.
    pub fn hysteria2(password: Secret, sni: Option<String>) -> Self {
        Self::Hysteria2 {
            password,
            sni,
            skip_cert_verify: None,
            obfs: None,
            obfs_password: None,
            ports: None,
            hop_interval: None,
            up: None,
            down: None,
        }
    }

    /// Display label for a usable front, or a skip reason when the hop is not connectable.
    ///
    /// SS cipher allowlisting is applied by the caller; this method only checks
    /// VLESS combinations and Hysteria2 obfs rules. AnyTLS with required
    /// fields already parsed is always a usable front. VMess and Trojan are
    /// never usable fronts in this milestone.
    pub fn front_protocol_or_skip(&self) -> Result<String, String> {
        match self {
            Self::Shadowsocks { method, .. } => Ok(format!("ss-aead ({method})")),
            Self::Vmess { .. } | Self::Trojan { .. } => {
                Err("not a supported front in this milestone".into())
            }
            Self::Vless { .. } => vless_front_label(self),
            Self::Anytls { .. } => Ok("anytls".into()),
            Self::Hysteria2 {
                obfs,
                obfs_password,
                ..
            } => {
                if let Some(obfs) = obfs.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    if !obfs.eq_ignore_ascii_case("salamander") {
                        return Err("unsupported hysteria2 obfs".into());
                    }
                    if obfs_password
                        .as_ref()
                        .map(|p| p.expose().trim().is_empty())
                        .unwrap_or(true)
                    {
                        return Err("hysteria2 obfs missing obfs-password".into());
                    }
                }
                Ok("hysteria2".into())
            }
        }
    }
}

fn vless_front_label(kind: &ProxyKind) -> Result<String, String> {
    let ProxyKind::Vless {
        network,
        tls,
        flow,
        reality,
        ws,
        grpc_service_name,
        ..
    } = kind
    else {
        unreachable!("vless_front_label requires ProxyKind::Vless");
    };

    let network = if network.trim().is_empty() {
        "tcp"
    } else {
        network.trim()
    };
    let network_l = network.to_ascii_lowercase();
    if !matches!(network_l.as_str(), "tcp" | "ws" | "grpc") {
        return Err(format!("unsupported vless network: {network}"));
    }

    if let Some(flow) = flow.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if flow != DEFAULT_VLESS_FLOW {
            return Err("unsupported vless flow".into());
        }
    }

    let has_reality = match reality {
        Some(r) if r.public_key.expose().trim().is_empty() => {
            return Err("vless reality missing public key".into());
        }
        Some(_) => true,
        None => false,
    };
    // Reality implies TLS for classification and generation.
    let tls = *tls || has_reality;

    match network_l.as_str() {
        "tcp" if has_reality => Ok("vless (tcp+reality)".into()),
        "tcp" if tls => Ok("vless (tcp+tls)".into()),
        "ws" => {
            if !tls {
                return Err("vless is not a supported front combination".into());
            }
            let path = ws.as_ref().map(|w| w.path.trim()).filter(|s| !s.is_empty());
            if path.is_none() {
                return Err("vless ws missing path".into());
            }
            Ok("vless (ws+tls)".into())
        }
        "grpc" => {
            if !tls {
                return Err("vless is not a supported front combination".into());
            }
            let name = grpc_service_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if name.is_none() {
                return Err("vless grpc missing service name".into());
            }
            Ok("vless (grpc+tls)".into())
        }
        _ => Err("vless is not a supported front combination".into()),
    }
}

/// A parsed accelerator node that may be selected as a front hop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyNode {
    /// Stable id derived from canonical identity fields (not the display name).
    pub id: NodeId,
    /// Display name from the subscription or share link.
    pub name: String,
    /// Server hostname or address.
    pub server: String,
    /// Server port.
    pub port: u16,
    /// Protocol-specific fields.
    pub kind: ProxyKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ss_method_roundtrip() {
        for name in ["aes-128-gcm", "aes-256-gcm", "chacha20-ietf-poly1305"] {
            let method = SsMethod::parse_name(name).unwrap();
            assert_eq!(method.as_str(), name);
        }
        assert!(SsMethod::parse_name("rc4-md5").is_none());
    }

    #[test]
    fn hysteria2_is_parsed_only() {
        let landing = LandingConfig {
            name: "hy2-vps".into(),
            server: "2001:db8::10".into(),
            port: 443,
            params: LandingParams::Hysteria2 {
                password: Secret::new("example-password-not-real"),
                sni: Some("example.com".into()),
            },
            support: LandingSupport::ParsedOnly,
        };
        assert!(!landing.enabled_for_connect());
        assert_eq!(landing.support, LandingSupport::ParsedOnly);
    }

    #[test]
    fn vless_front_labels_and_skips() {
        fn vless(
            network: &str,
            tls: bool,
            reality: bool,
            ws_path: Option<&str>,
            grpc: Option<&str>,
            flow: Option<&str>,
        ) -> ProxyKind {
            ProxyKind::Vless {
                uuid: Secret::new("00000000-0000-4000-8000-000000000001"),
                network: network.into(),
                tls,
                skip_cert_verify: None,
                server_name: Some("example.com".into()),
                flow: flow.map(ToOwned::to_owned),
                reality: reality.then(|| VlessRealityFront {
                    public_key: Secret::new("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
                    short_id: "aabbccdd".into(),
                }),
                ws: ws_path.map(|path| VlessWsOpts {
                    path: path.into(),
                    headers: BTreeMap::new(),
                }),
                grpc_service_name: grpc.map(ToOwned::to_owned),
            }
        }

        assert_eq!(
            vless("tcp", true, false, None, None, None)
                .front_protocol_or_skip()
                .unwrap(),
            "vless (tcp+tls)"
        );
        assert_eq!(
            vless("tcp", false, true, None, None, Some("xtls-rprx-vision"))
                .front_protocol_or_skip()
                .unwrap(),
            "vless (tcp+reality)"
        );
        assert_eq!(
            vless("ws", true, false, Some("/ws"), None, None)
                .front_protocol_or_skip()
                .unwrap(),
            "vless (ws+tls)"
        );
        assert_eq!(
            vless("grpc", true, false, None, Some("tun"), None)
                .front_protocol_or_skip()
                .unwrap(),
            "vless (grpc+tls)"
        );
        let err = vless("xhttp", true, false, None, None, None)
            .front_protocol_or_skip()
            .unwrap_err();
        assert_eq!(err, "unsupported vless network: xhttp");
        assert!(vless("ws", true, false, None, None, None)
            .front_protocol_or_skip()
            .unwrap_err()
            .contains("missing path"));
        assert_eq!(
            vless("tcp", true, true, None, None, Some("xtls-rprx-origin"))
                .front_protocol_or_skip()
                .unwrap_err(),
            "unsupported vless flow"
        );
        assert!(vless("tcp", false, false, None, None, None)
            .front_protocol_or_skip()
            .is_err());
    }

    #[test]
    fn hysteria2_front_obfs_rules() {
        let ok = ProxyKind::hysteria2(
            Secret::new("example-password-not-real"),
            Some("example.com".into()),
        );
        assert_eq!(ok.front_protocol_or_skip().unwrap(), "hysteria2");

        let bad = ProxyKind::Hysteria2 {
            password: Secret::new("example-password-not-real"),
            sni: None,
            skip_cert_verify: None,
            obfs: Some("plain".into()),
            obfs_password: Some(Secret::new("example-obfs-password")),
            ports: None,
            hop_interval: None,
            up: None,
            down: None,
        };
        assert_eq!(
            bad.front_protocol_or_skip().unwrap_err(),
            "unsupported hysteria2 obfs"
        );

        let missing_pw = ProxyKind::Hysteria2 {
            password: Secret::new("example-password-not-real"),
            sni: None,
            skip_cert_verify: None,
            obfs: Some("salamander".into()),
            obfs_password: None,
            ports: None,
            hop_interval: None,
            up: None,
            down: None,
        };
        assert_eq!(
            missing_pw.front_protocol_or_skip().unwrap_err(),
            "hysteria2 obfs missing obfs-password"
        );
        assert!(!format!("{missing_pw:?}").contains("example-password-not-real"));
    }

    #[test]
    fn anytls_front_is_usable_and_redacts_password() {
        let ok = ProxyKind::anytls(
            Secret::new("example-password-not-real"),
            Some("example.com".into()),
        );
        assert_eq!(ok.front_protocol_or_skip().unwrap(), "anytls");
        assert_eq!(ok.protocol_key(), "anytls");
        assert!(!format!("{ok:?}").contains("example-password-not-real"));
    }
}
