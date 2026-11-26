//! Landing (exit) file parser.
//!
//! A landing file is YAML or JSON and contains exactly one landing node plus
//! an optional `check_url`. Field names are snake_case; see the crate-level
//! documentation in the repository README and the examples under
//! `fixtures/exit/`.
//!
//! This crate never performs network I/O. Hysteria2 landings parse successfully
//! and are marked [`LandingSupport::ParsedOnly`]; MVP connect acceptance is
//! limited to VLESS Reality and Shadowsocks AEAD pending a later product
//! decision.

use std::fs;
use std::path::Path;

use nextfo_core::{
    LandingConfig, LandingParams, LandingSupport, RealityParams, Secret, SsMethod,
    DEFAULT_VLESS_FLOW,
};
use serde::Deserialize;
use thiserror::Error;
use url::Url;

/// A fully parsed landing file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExitFile {
    /// Format version. Currently `1`.
    pub version: u32,
    /// The single landing node.
    pub landing: LandingConfig,
    /// Optional HTTP(S) check URL. Absent when the field is omitted or empty.
    pub check_url: Option<String>,
}

/// Errors raised while parsing a landing file.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ExitFileError {
    /// The file was empty or contained only whitespace.
    #[error("empty file")]
    EmptyFile,
    /// The text was not valid YAML.
    #[error("invalid yaml: {0}")]
    InvalidYaml(String),
    /// The text was not valid JSON.
    #[error("invalid json: {0}")]
    InvalidJson(String),
    /// The file was not valid UTF-8.
    #[error("invalid utf-8")]
    InvalidUtf8,
    /// The file could not be read.
    #[error("io error: {0}")]
    Io(String),
    /// `version` was present and is not supported.
    #[error("unsupported version: {0}")]
    UnsupportedVersion(u32),
    /// The file did not contain exactly one landing node.
    #[error("expected exactly one landing node")]
    LandingCount,
    /// A required field was missing or empty.
    #[error("missing field: {0}")]
    MissingField(&'static str),
    /// `protocol` was not recognized.
    #[error("unknown protocol: {0}")]
    UnknownProtocol(String),
    /// Shadowsocks method is not one of the supported AEAD methods.
    #[error("unsupported ss method: {0}")]
    UnsupportedSsMethod(String),
    /// `port` was missing or zero.
    #[error("invalid port")]
    InvalidPort,
    /// `check_url` was present but was not an `http://` or `https://` URL.
    #[error("invalid check_url")]
    InvalidCheckUrl,
}

/// Parses a landing file from a filesystem path.
pub fn parse_path(path: &Path) -> Result<ExitFile, ExitFileError> {
    let bytes = fs::read(path).map_err(|e| ExitFileError::Io(e.to_string()))?;
    parse_bytes(&bytes)
}

/// Parses a landing file from raw bytes.
pub fn parse_bytes(bytes: &[u8]) -> Result<ExitFile, ExitFileError> {
    let text = std::str::from_utf8(bytes).map_err(|_| ExitFileError::InvalidUtf8)?;
    parse_str(text)
}

/// Parses a landing file from a UTF-8 string (YAML or JSON).
pub fn parse_str(text: &str) -> Result<ExitFile, ExitFileError> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(ExitFileError::EmptyFile);
    }
    if trimmed.starts_with('{') {
        let raw: RawFile =
            serde_json::from_str(trimmed).map_err(|e| ExitFileError::InvalidJson(e.to_string()))?;
        raw.into_exit_file()
    } else {
        let raw: RawFile =
            serde_yaml::from_str(trimmed).map_err(|e| ExitFileError::InvalidYaml(e.to_string()))?;
        raw.into_exit_file()
    }
}

#[derive(Debug, Deserialize)]
struct RawFile {
    version: Option<u32>,
    landing: Option<RawLandingField>,
    landings: Option<Vec<RawLanding>>,
    check_url: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawLandingField {
    One(Box<RawLanding>),
    Many(Vec<RawLanding>),
}

#[derive(Debug, Deserialize)]
struct RawLanding {
    name: Option<String>,
    protocol: Option<String>,
    server: Option<String>,
    port: Option<u16>,
    uuid: Option<String>,
    flow: Option<String>,
    reality: Option<RawReality>,
    method: Option<String>,
    password: Option<String>,
    sni: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawReality {
    public_key: Option<String>,
    short_id: Option<String>,
    server_name: Option<String>,
}

impl RawFile {
    fn into_exit_file(self) -> Result<ExitFile, ExitFileError> {
        let version = self.version.unwrap_or(1);
        if version != 1 {
            return Err(ExitFileError::UnsupportedVersion(version));
        }

        let landing = unique_landing(self.landing, self.landings)?;
        let check_url = normalize_check_url(self.check_url)?;
        Ok(ExitFile {
            version,
            landing: landing.into_config()?,
            check_url,
        })
    }
}

fn unique_landing(
    landing: Option<RawLandingField>,
    landings: Option<Vec<RawLanding>>,
) -> Result<RawLanding, ExitFileError> {
    let from_singular = match landing {
        Some(RawLandingField::One(one)) => Some(*one),
        Some(RawLandingField::Many(many)) => {
            if many.len() == 1 {
                many.into_iter().next()
            } else {
                return Err(ExitFileError::LandingCount);
            }
        }
        None => None,
    };

    match (from_singular, landings) {
        (Some(_), Some(_)) => Err(ExitFileError::LandingCount),
        (Some(one), None) => Ok(one),
        (None, Some(many)) => {
            if many.len() == 1 {
                many.into_iter().next().ok_or(ExitFileError::LandingCount)
            } else {
                Err(ExitFileError::LandingCount)
            }
        }
        (None, None) => Err(ExitFileError::LandingCount),
    }
}

fn normalize_check_url(raw: Option<String>) -> Result<Option<String>, ExitFileError> {
    let Some(value) = raw else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let parsed = Url::parse(trimmed).map_err(|_| ExitFileError::InvalidCheckUrl)?;
    match parsed.scheme() {
        "http" | "https" => Ok(Some(trimmed.to_string())),
        _ => Err(ExitFileError::InvalidCheckUrl),
    }
}

impl RawLanding {
    fn into_config(self) -> Result<LandingConfig, ExitFileError> {
        let name = required_string(self.name, "name")?;
        let protocol = required_string(self.protocol, "protocol")?;
        let server = required_string(self.server, "server")?;
        let port = match self.port {
            Some(port) if port > 0 => port,
            _ => return Err(ExitFileError::InvalidPort),
        };

        let (params, support) = match protocol.as_str() {
            "vless-reality" => {
                let uuid = Secret::new(required_string(self.uuid, "uuid")?);
                let flow = self
                    .flow
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(DEFAULT_VLESS_FLOW)
                    .to_string();
                let reality = self.reality.ok_or(ExitFileError::MissingField("reality"))?;
                let reality = RealityParams {
                    public_key: Secret::new(required_string(
                        reality.public_key,
                        "reality.public_key",
                    )?),
                    short_id: required_string(reality.short_id, "reality.short_id")?,
                    server_name: required_string(reality.server_name, "reality.server_name")?,
                };
                (
                    LandingParams::VlessReality {
                        uuid,
                        flow,
                        reality,
                    },
                    LandingSupport::ConnectReady,
                )
            }
            "ss-aead" => {
                let method_name = required_string(self.method, "method")?;
                let method = SsMethod::parse_name(&method_name)
                    .ok_or(ExitFileError::UnsupportedSsMethod(method_name))?;
                let password = Secret::new(required_string(self.password, "password")?);
                (
                    LandingParams::SsAead { method, password },
                    LandingSupport::ConnectReady,
                )
            }
            "hysteria2" => {
                // MVP connect acceptance is limited to VLESS Reality and SS;
                // Hysteria2 landings are parsed only, pending a product decision.
                let password = Secret::new(required_string(self.password, "password")?);
                let sni = self
                    .sni
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                (
                    LandingParams::Hysteria2 { password, sni },
                    LandingSupport::ParsedOnly,
                )
            }
            other => return Err(ExitFileError::UnknownProtocol(other.to_string())),
        };

        Ok(LandingConfig {
            name,
            server,
            port,
            params,
            support,
        })
    }
}

fn required_string(value: Option<String>, field: &'static str) -> Result<String, ExitFileError> {
    let Some(value) = value else {
        return Err(ExitFileError::MissingField(field));
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ExitFileError::MissingField(field));
    }
    Ok(trimmed.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/exit")
            .join(name)
    }

    fn parse_fixture(name: &str) -> Result<ExitFile, ExitFileError> {
        parse_path(&fixture(name))
    }

    fn assert_vless(file: &ExitFile) {
        assert_eq!(file.version, 1);
        assert_eq!(file.landing.name, "my-vps");
        assert_eq!(file.landing.server, "203.0.113.10");
        assert_eq!(file.landing.port, 443);
        assert!(file.landing.enabled_for_connect());
        assert_eq!(
            file.check_url.as_deref(),
            Some("https://check.example.com/ip")
        );
        match &file.landing.params {
            LandingParams::VlessReality {
                uuid,
                flow,
                reality,
            } => {
                assert_eq!(uuid.expose(), "00000000-0000-4000-8000-000000000001");
                assert_eq!(flow, DEFAULT_VLESS_FLOW);
                assert_eq!(
                    reality.public_key.expose(),
                    "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
                );
                assert_eq!(reality.short_id, "aabbccdd");
                assert_eq!(reality.server_name, "example.com");
            }
            other => panic!("expected vless-reality, got {other:?}"),
        }
        let debug = format!("{:?}", file.landing);
        assert!(debug.contains("***"));
        assert!(!debug.contains("00000000-0000-4000-8000-000000000001"));
        assert!(!debug.contains("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"));
    }

    #[test]
    fn parses_vless_reality_yaml() {
        let file = parse_fixture("vless-reality-vision.yaml").unwrap();
        assert_vless(&file);
    }

    #[test]
    fn parses_vless_reality_json() {
        let file = parse_fixture("vless-reality-vision.json").unwrap();
        assert_vless(&file);
    }

    #[test]
    fn yaml_and_json_vless_are_equivalent() {
        let yaml = parse_fixture("vless-reality-vision.yaml").unwrap();
        let json = parse_fixture("vless-reality-vision.json").unwrap();
        assert_eq!(yaml, json);
    }

    #[test]
    fn parses_ss_aead_without_check_url() {
        let file = parse_fixture("ss-aead-no-checkurl.yaml").unwrap();
        assert_eq!(file.check_url, None);
        assert!(file.landing.enabled_for_connect());
        match &file.landing.params {
            LandingParams::SsAead { method, password } => {
                assert_eq!(*method, SsMethod::Aes256Gcm);
                assert_eq!(password.expose(), "example-password-not-real");
            }
            other => panic!("expected ss-aead, got {other:?}"),
        }
    }

    #[test]
    fn parses_hysteria2_as_parsed_only() {
        let file = parse_fixture("hysteria2.yaml").unwrap();
        assert_eq!(file.landing.support, LandingSupport::ParsedOnly);
        assert!(!file.landing.enabled_for_connect());
        assert_eq!(file.landing.server, "2001:db8::10");
        assert_eq!(
            file.check_url.as_deref(),
            Some("http://check.example.com/ip")
        );
        match &file.landing.params {
            LandingParams::Hysteria2 { password, sni } => {
                assert_eq!(password.expose(), "example-password-not-real");
                assert_eq!(sni.as_deref(), Some("example.com"));
            }
            other => panic!("expected hysteria2, got {other:?}"),
        }
    }

    #[test]
    fn vless_flow_defaults_to_vision() {
        let text = r#"
version: 1
landing:
  name: "my-vps"
  protocol: vless-reality
  server: "203.0.113.10"
  port: 443
  uuid: "00000000-0000-4000-8000-000000000001"
  reality:
    public_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
    short_id: "aabbccdd"
    server_name: "example.com"
"#;
        let file = parse_str(text).unwrap();
        match file.landing.params {
            LandingParams::VlessReality { flow, .. } => {
                assert_eq!(flow, DEFAULT_VLESS_FLOW);
            }
            other => panic!("expected vless-reality, got {other:?}"),
        }
    }

    #[test]
    fn empty_check_url_becomes_none() {
        let text = r#"
version: 1
landing:
  name: "ss-vps"
  protocol: ss-aead
  server: "203.0.113.10"
  port: 8388
  method: aes-256-gcm
  password: "example-password-not-real"
check_url: ""
"#;
        let file = parse_str(text).unwrap();
        assert_eq!(file.check_url, None);
    }

    #[test]
    fn rejects_two_landings() {
        assert_eq!(
            parse_fixture("two-landings.yaml").unwrap_err(),
            ExitFileError::LandingCount
        );
    }

    #[test]
    fn rejects_missing_server() {
        assert_eq!(
            parse_fixture("missing-server.yaml").unwrap_err(),
            ExitFileError::MissingField("server")
        );
    }

    #[test]
    fn rejects_missing_port() {
        let text = r#"
version: 1
landing:
  name: "ss-vps"
  protocol: ss-aead
  server: "203.0.113.10"
  method: aes-256-gcm
  password: "example-password-not-real"
"#;
        assert_eq!(parse_str(text).unwrap_err(), ExitFileError::InvalidPort);
    }

    #[test]
    fn rejects_unknown_protocol() {
        match parse_fixture("unknown-protocol.yaml").unwrap_err() {
            ExitFileError::UnknownProtocol(name) => {
                assert_eq!(name, "not-a-real-protocol");
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn rejects_empty_file() {
        assert_eq!(
            parse_fixture("empty.yaml").unwrap_err(),
            ExitFileError::EmptyFile
        );
        assert_eq!(parse_str("   \n\t").unwrap_err(), ExitFileError::EmptyFile);
    }

    #[test]
    fn rejects_invalid_yaml() {
        match parse_fixture("invalid.yaml").unwrap_err() {
            ExitFileError::InvalidYaml(_) => {}
            other => panic!("expected invalid yaml, got {other:?}"),
        }
    }

    #[test]
    fn rejects_unsupported_ss_method() {
        match parse_fixture("ss-bad-method.yaml").unwrap_err() {
            ExitFileError::UnsupportedSsMethod(method) => assert_eq!(method, "rc4-md5"),
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn rejects_non_http_check_url() {
        assert_eq!(
            parse_fixture("bad-check-url.yaml").unwrap_err(),
            ExitFileError::InvalidCheckUrl
        );
        let text = r#"
version: 1
landing:
  name: "ss-vps"
  protocol: ss-aead
  server: "203.0.113.10"
  port: 8388
  method: aes-256-gcm
  password: "example-password-not-real"
check_url: "not-a-url"
"#;
        assert_eq!(parse_str(text).unwrap_err(), ExitFileError::InvalidCheckUrl);
    }
}
