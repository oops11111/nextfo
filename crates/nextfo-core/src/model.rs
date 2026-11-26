//! Shared landing and accelerator node types.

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
    /// VLESS.
    Vless {
        /// Client UUID (redacted in Debug).
        uuid: Secret,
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
        }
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
}
