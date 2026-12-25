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
    ///
    /// The token is normalized the same way as front SS ciphers
    /// ([`crate::capability::is_allowed_front_ss_cipher`]): surrounding
    /// whitespace is trimmed and ASCII case is ignored (P1-22), so a
    /// landing file and a front node accept the same spellings. The
    /// accepted set is unchanged — exactly the three classic AEAD
    /// methods; the 2022-blake3 front ciphers remain landing-rejected.
    /// Rendering always uses the canonical lowercase [`Self::as_str`].
    pub fn parse_name(name: &str) -> Option<Self> {
        let name = name.trim();
        if name.eq_ignore_ascii_case("aes-128-gcm") {
            Some(Self::Aes128Gcm)
        } else if name.eq_ignore_ascii_case("aes-256-gcm") {
            Some(Self::Aes256Gcm)
        } else if name.eq_ignore_ascii_case("chacha20-ietf-poly1305") {
            Some(Self::Chacha20IetfPoly1305)
        } else {
            None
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
#[derive(Clone, PartialEq, Eq)]
pub struct VlessWsOpts {
    /// WebSocket path. Must be non-empty for a usable `ws+tls` front.
    pub path: String,
    /// Optional headers. The `Host` header is the usual SNI/host override.
    pub headers: BTreeMap<String, String>,
}

// C-29: header values (and a token-bearing path) must not reach
// logs through derived `Debug`; only presence and counts show.
impl fmt::Debug for VlessWsOpts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VlessWsOpts")
            .field("path_present", &!self.path.is_empty())
            .field("headers", &self.headers.len())
            .finish()
    }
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

    /// Redaction-only view of this landing's secret values (P1-20).
    ///
    /// The returned set can only answer whether a text mentions one of
    /// the values (plain or percent-encoded); it exposes no accessor,
    /// iterator or formatting of the values themselves, so it cannot be
    /// used to log, return or otherwise carry a secret out. Its only
    /// intended caller is an error-redaction path.
    pub fn redaction_secrets(&self) -> RedactionSecrets {
        let mut values = Vec::new();
        match &self.params {
            LandingParams::VlessReality { uuid, reality, .. } => {
                values.push(uuid.expose().to_string());
                values.push(reality.public_key.expose().to_string());
                values.push(reality.short_id.clone());
                values.push(reality.server_name.clone());
            }
            LandingParams::SsAead { password, .. } => {
                values.push(password.expose().to_string());
            }
            LandingParams::Hysteria2 { password, sni } => {
                values.push(password.expose().to_string());
                values.extend(sni.iter().cloned());
            }
        }
        RedactionSecrets { values }
    }
}

/// Opaque set of secret values for error redaction only (P1-20).
///
/// Constructed by [`LandingConfig::redaction_secrets`] and
/// [`ProxyNode::redaction_secrets`]. The values are never exposed:
/// there is no accessor, `Debug` is fixed text, and dropping the set
/// zeroes its buffers. The single operation is [`Self::mentioned_in`],
/// which returns only a boolean.
pub struct RedactionSecrets {
    values: Vec<String>,
}

impl RedactionSecrets {
    /// Whether `text` mentions any value in the set, plain or
    /// percent-encoded (RFC 3986 form and fully-encoded form),
    /// case-insensitively. Values shorter than three characters are
    /// ignored, matching the service redaction rule.
    pub fn mentioned_in(&self, text: &str) -> bool {
        // C-34: every comparison copy (lowercased text, lowercased
        // value, percent-encoded forms and their lowercases) can
        // carry the secret itself, so each buffer is zeroed before
        // it drops instead of being left in freed heap.
        let mut lower = text.to_ascii_lowercase();
        let mut found = false;
        for value in self.values.iter().filter(|v| v.len() >= 3) {
            let mut value_lower = value.to_ascii_lowercase();
            found = lower.contains(&value_lower);
            crate::secret::zero_string(&mut value_lower);
            if !found {
                let mut forms = redaction_encoded_forms(value);
                for form in &mut forms {
                    let mut form_lower = form.to_ascii_lowercase();
                    if lower.contains(&form_lower) {
                        found = true;
                    }
                    crate::secret::zero_string(&mut form_lower);
                    crate::secret::zero_string(form);
                }
            }
            if found {
                break;
            }
        }
        crate::secret::zero_string(&mut lower);
        found
    }
}

impl fmt::Debug for RedactionSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RedactionSecrets(<redacted>)")
    }
}

impl Drop for RedactionSecrets {
    fn drop(&mut self) {
        for value in &mut self.values {
            crate::secret::zero_string(value);
        }
    }
}

/// Percent-encoded forms of `value`: RFC 3986 (unreserved characters
/// left bare) and fully encoded (every byte `%XX`, upper-case hex).
fn redaction_encoded_forms(value: &str) -> [String; 2] {
    fn encode(value: &str, all: bool) -> String {
        let mut out = String::new();
        for b in value.bytes() {
            let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
            if !all && unreserved {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }
    [encode(value, false), encode(value, true)]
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
    /// SS cipher allowlisting is applied here as well as at admission
    /// (C-8), so an `Ok` label never vouches for a cipher admission
    /// would reject. Hysteria2 is always a skip: the pinned
    /// clash-rs build cannot use it as a TCP-relay front (see
    /// [`crate::capability::HYSTERIA2_FRONT_REJECTED`]). AnyTLS with
    /// required fields already parsed is always a usable front. VMess and
    /// Trojan are never usable fronts in this milestone.
    pub fn front_protocol_or_skip(&self) -> Result<String, String> {
        crate::capability::legacy_front_label(self)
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

impl ProxyNode {
    /// Redaction-only view of this node's secret values (P1-20); see
    /// [`LandingConfig::redaction_secrets`] for the contract.
    pub fn redaction_secrets(&self) -> RedactionSecrets {
        let mut values = Vec::new();
        match &self.kind {
            ProxyKind::Shadowsocks { password, .. }
            | ProxyKind::Trojan { password }
            | ProxyKind::Anytls { password, .. } => {
                values.push(password.expose().to_string());
            }
            ProxyKind::Vmess { uuid } => values.push(uuid.expose().to_string()),
            ProxyKind::Vless {
                uuid,
                server_name,
                reality,
                ws,
                grpc_service_name,
                ..
            } => {
                values.push(uuid.expose().to_string());
                values.extend(server_name.iter().cloned());
                if let Some(reality) = reality {
                    values.push(reality.public_key.expose().to_string());
                    values.push(reality.short_id.clone());
                }
                if let Some(ws) = ws {
                    values.push(ws.path.clone());
                    values.extend(ws.headers.values().cloned());
                }
                values.extend(grpc_service_name.iter().cloned());
            }
            ProxyKind::Hysteria2 {
                password,
                sni,
                obfs_password,
                ..
            } => {
                values.push(password.expose().to_string());
                values.extend(sni.iter().cloned());
                if let Some(obfs_password) = obfs_password {
                    values.push(obfs_password.expose().to_string());
                }
            }
        }
        if let ProxyKind::Anytls { sni, .. } = &self.kind {
            values.extend(sni.iter().cloned());
        }
        RedactionSecrets { values }
    }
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
        // P1-22: trim + ASCII case-insensitive, like front ciphers;
        // the accepted set does not grow.
        assert_eq!(
            SsMethod::parse_name(" AES-256-GCM "),
            Some(SsMethod::Aes256Gcm)
        );
        assert_eq!(
            SsMethod::parse_name("ChaCha20-IETF-Poly1305"),
            Some(SsMethod::Chacha20IetfPoly1305)
        );
        assert!(SsMethod::parse_name("2022-BLAKE3-AES-256-GCM").is_none());
        assert!(SsMethod::parse_name("aes-256-gcm-extra").is_none());
        assert!(SsMethod::parse_name("").is_none());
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
    fn hysteria2_front_is_rejected() {
        // Every Hysteria2 shape is a front skip, including a well-formed
        // salamander-obfs node: the pinned clash-rs build cannot relay
        // TCP through Hysteria2. Parsing is unaffected (see
        // hysteria2_is_parsed_only); only front admission rejects.
        for kind in [
            ProxyKind::hysteria2(
                Secret::new("example-password-not-real"),
                Some("example.com".into()),
            ),
            ProxyKind::Hysteria2 {
                password: Secret::new("example-password-not-real"),
                sni: None,
                skip_cert_verify: None,
                obfs: Some("plain".into()),
                obfs_password: Some(Secret::new("example-obfs-password")),
                ports: None,
                hop_interval: None,
                up: None,
                down: None,
            },
            ProxyKind::Hysteria2 {
                password: Secret::new("example-password-not-real"),
                sni: None,
                skip_cert_verify: None,
                obfs: Some("salamander".into()),
                obfs_password: None,
                ports: None,
                hop_interval: None,
                up: None,
                down: None,
            },
        ] {
            assert_eq!(
                kind.front_protocol_or_skip().unwrap_err(),
                crate::capability::HYSTERIA2_FRONT_REJECTED
            );
            assert!(!format!("{kind:?}").contains("example-password-not-real"));
        }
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

    #[test]
    fn vless_ws_opts_debug_redacts_path_and_headers() {
        // C-29: derived Debug printed header values verbatim.
        let ws = VlessWsOpts {
            path: "/ws?token=fixture-secret-value".into(),
            headers: BTreeMap::from([(
                "Authorization".to_string(),
                "Bearer fixture-secret-value".to_string(),
            )]),
        };
        let debug = format!("{ws:?}");
        assert!(!debug.contains("fixture-secret-value"), "{debug}");
        assert!(!debug.contains("Authorization"), "{debug}");
        assert!(debug.contains("headers: 1"), "{debug}");
    }

    #[test]
    fn redaction_secrets_match_secret_values_without_exposing_them() {
        // P1-20: the true Secret values (password / UUID / REALITY key)
        // are in the set, plain and percent-encoded, while the set
        // itself formats as fixed text and offers no value accessor.
        let landing = LandingConfig {
            name: "landing".into(),
            server: "example.com".into(),
            port: 443,
            params: LandingParams::VlessReality {
                uuid: Secret::new("00000000-0000-4000-8000-000000000001"),
                flow: DEFAULT_VLESS_FLOW.into(),
                reality: RealityParams {
                    public_key: Secret::new("example-reality-public-key"),
                    short_id: "aabbccdd".into(),
                    server_name: "sni.example.com".into(),
                },
            },
            support: LandingSupport::ConnectReady,
        };
        let set = landing.redaction_secrets();
        assert!(set.mentioned_in("host echoed 00000000-0000-4000-8000-000000000001"));
        assert!(set.mentioned_in("key example-reality-public-key refused"));
        assert!(set.mentioned_in("sni sni.example.com refused"));
        assert!(!set.mentioned_in("guard phase 1 failed"));
        assert_eq!(format!("{set:?}"), "RedactionSecrets(<redacted>)");

        let front = ProxyNode {
            id: NodeId::from_hex("0123456789abcdef0123456789abcdef"),
            name: "front".into(),
            server: "front.example.com".into(),
            port: 443,
            kind: ProxyKind::Hysteria2 {
                password: Secret::new("p@ss w0rd-front"),
                sni: None,
                skip_cert_verify: None,
                obfs: Some("salamander".into()),
                obfs_password: Some(Secret::new("obfs-secret-value")),
                ports: None,
                hop_interval: None,
                up: None,
                down: None,
            },
        };
        let set = front.redaction_secrets();
        assert!(set.mentioned_in("echo p@ss w0rd-front"));
        assert!(set.mentioned_in("echo p%40ss%20w0rd-front"));
        // C-34: lower-case percent hex matches too, after the
        // comparison copies were made zero-on-drop.
        assert!(set.mentioned_in("echo p%40ss%20w0rd-front".to_ascii_lowercase().as_str()));
        assert!(!set.mentioned_in("echo p%40ss%20other-front"));
        assert!(set.mentioned_in("echo obfs-secret-value"));
        assert!(!format!("{set:?}").contains("p@ss"));
    }
}
