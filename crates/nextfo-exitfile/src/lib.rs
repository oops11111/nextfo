//! Landing (exit) file parser.
//!
//! A landing file is YAML or JSON and contains exactly one landing node plus
//! an optional `check_url`. Field names are snake_case; see the crate-level
//! documentation in the repository README and the examples under
//! `fixtures/exit/`.
//!
//! This crate never performs network I/O. Hysteria2 landings parse successfully
//! and are marked [`nextfo_core::LandingSupport::ParsedOnly`]; MVP connect acceptance is
//! limited to VLESS Reality and Shadowsocks AEAD pending a later product
//! decision.

use std::fs;
use std::path::Path;

use nextfo_core::secret::{zero_string, SecretBytes};
use nextfo_core::{
    LandingConfig, LandingParams, RealityParams, Secret, SsMethod, DEFAULT_VLESS_FLOW,
};
use serde::de::IgnoredAny;
use serde::Deserialize;
use thiserror::Error;
use url::Url;

/// A fully parsed landing file.
#[derive(Clone, PartialEq, Eq)]
pub struct ExitFile {
    /// Format version. Currently `1`.
    pub version: u32,
    /// The single landing node.
    pub landing: LandingConfig,
    /// Optional HTTP(S) check URL. Absent when the field is omitted or empty.
    ///
    /// Rust callers now receive a protected value instead of a plain
    /// string. Use `is_some()` for availability and [`Secret::expose`] only
    /// where the original, trimmed address is required. Never log it.
    ///
    /// Plain `http://` is still accepted for compatibility (C-35):
    /// a check endpoint on the user's own VPS may have no
    /// certificate, and rejecting it here would also break loading
    /// already-stored exits, since import and load share this
    /// parser. But an http response can be forged by anyone on the
    /// landing-to-check-server path, so exit verification over http
    /// proves less than over https; callers should surface
    /// [`ExitFile::check_url_is_plaintext_http`] at import time.
    pub check_url: Option<Secret>,
}

impl ExitFile {
    /// Whether the configured check URL uses plaintext `http://`
    /// (C-35), in which case the exit-check response is forgeable
    /// on the landing-side network path. `false` when no check URL
    /// is configured or it uses https. Import paths should warn on
    /// `true`; stored exits keep loading either way.
    pub fn check_url_is_plaintext_http(&self) -> bool {
        self.check_url.as_ref().is_some_and(|url| {
            let value = url.expose().trim_start();
            value
                .get(..7)
                .is_some_and(|scheme| scheme.eq_ignore_ascii_case("http://"))
        })
    }
}

/// Errors raised while parsing a landing file.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ExitFileError {
    /// The file was empty or contained only whitespace.
    #[error("empty file")]
    EmptyFile,
    /// The text was not valid YAML. Payload is position only: the
    /// serde message can quote the offending scalar, which may be a
    /// misplaced secret (C-28).
    #[error("invalid yaml: {0}")]
    InvalidYaml(String),
    /// The text was not valid JSON. Payload is position only (C-28).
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
    /// `protocol` was not recognized. The value is not echoed: a
    /// misplaced secret must not reach logs through the error (C-28).
    #[error("unknown protocol")]
    UnknownProtocol,
    /// Shadowsocks method is not one of the supported AEAD methods.
    /// The value is not echoed (C-28).
    #[error("unsupported ss method")]
    UnsupportedSsMethod,
    /// `port` was missing or zero.
    #[error("invalid port")]
    InvalidPort,
    /// `check_url` was present but was not an `http://` or `https://` URL.
    #[error("invalid check_url")]
    InvalidCheckUrl,
    /// VLESS `flow` was present and is not `xtls-rprx-vision`.
    /// The value is not echoed (C-28).
    #[error("unsupported vless flow")]
    UnsupportedFlow,
    /// `network` was present and is not `tcp`. Value not echoed (C-28).
    #[error("unsupported network")]
    UnsupportedNetwork,
    /// A transport/plugin field this format does not support was present.
    #[error("unsupported field: {0}")]
    UnsupportedField(&'static str),
    /// The file exceeded the size limit (C-16).
    #[error("exit file too large")]
    TooLarge,
}

/// Cap on YAML alias references (C-30). A landing file is one node
/// and needs no aliases; the cap bounds clone expansion into the
/// `landings` list before the exactly-one check runs. Deep nesting
/// is bounded by the YAML/JSON parsers' own recursion budgets.
const MAX_YAML_ALIAS_REFS: usize = 64;

/// Counts `*anchor` alias references textually (C-30); see the
/// subscription parser's identical scan.
fn count_yaml_alias_refs(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut count = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'*' {
            continue;
        }
        let prev_ok = i == 0
            || matches!(
                bytes[i - 1],
                b' ' | b'\t' | b'\n' | b'\r' | b'[' | b'{' | b',' | b':'
            );
        let next_ok = bytes
            .get(i + 1)
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'));
        if prev_ok && next_ok {
            count += 1;
        }
    }
    count
}

/// Largest exit file accepted (C-16). A landing file is one node;
/// this is generous headroom, not a format expectation.
pub const MAX_EXIT_FILE_BYTES: usize = 1024 * 1024;

/// Parses a landing file from a filesystem path.
pub fn parse_path(path: &Path) -> Result<ExitFile, ExitFileError> {
    let file = fs::File::open(path).map_err(|e| ExitFileError::Io(e.to_string()))?;
    let bytes = SecretBytes::read_prefix(file, MAX_EXIT_FILE_BYTES)
        .map_err(|e| ExitFileError::Io(e.to_string()))?;
    parse_bytes(&bytes)
}

/// Parses a landing file from raw bytes.
pub fn parse_bytes(bytes: &[u8]) -> Result<ExitFile, ExitFileError> {
    if bytes.len() > MAX_EXIT_FILE_BYTES {
        return Err(ExitFileError::TooLarge);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ExitFileError::InvalidUtf8)?;
    parse_str(text)
}

/// Parses a landing file from a UTF-8 string (YAML or JSON).
pub fn parse_str(text: &str) -> Result<ExitFile, ExitFileError> {
    if text.len() > MAX_EXIT_FILE_BYTES {
        return Err(ExitFileError::TooLarge);
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(ExitFileError::EmptyFile);
    }
    if !trimmed.starts_with('{') && count_yaml_alias_refs(trimmed) > MAX_YAML_ALIAS_REFS {
        return Err(ExitFileError::TooLarge);
    }
    if trimmed.starts_with('{') {
        let raw: RawFile = serde_json::from_str(trimmed).map_err(|e| {
            ExitFileError::InvalidJson(format!("line {}, column {}", e.line(), e.column()))
        })?;
        raw.into_exit_file()
    } else {
        let raw: RawFile = serde_yaml::from_str(trimmed).map_err(|e| {
            ExitFileError::InvalidYaml(match e.location() {
                Some(loc) => format!("line {}, column {}", loc.line(), loc.column()),
                None => "unknown position".to_string(),
            })
        })?;
        raw.into_exit_file()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    version: Option<u32>,
    landing: Option<RawLandingField>,
    landings: Option<Vec<RawLanding>>,
    check_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawLandingField {
    One(Box<RawLanding>),
    Many(Vec<RawLanding>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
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
    /// Only `tcp` is supported; any other value is rejected. The field
    /// exists only so a non-TCP transport fails loudly instead of being
    /// silently ignored.
    network: Option<String>,
    /// Presence is rejected: this format has no WebSocket options.
    #[serde(rename = "ws-opts")]
    ws_opts: Option<IgnoredAny>,
    /// Presence is rejected: this format has no gRPC options.
    #[serde(rename = "grpc-opts")]
    grpc_opts: Option<IgnoredAny>,
    /// Presence is rejected: this format has no plugin support.
    plugin: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawReality {
    public_key: Option<String>,
    short_id: Option<String>,
    server_name: Option<String>,
}

// P1-31: the raw structs hold plaintext secrets between deserialization
// and conversion into `Secret`s. They get hand-written redacted `Debug`
// (a derived one printed uuid/password/public_key/check_url verbatim)
// and `Drop` impls that zero the secret fields, so early-error returns
// and partially-deserialized values do not leave plaintext buffers
// behind. Conversion therefore `take()`s fields out instead of moving
// them, which a `Drop` type forbids.
impl std::fmt::Debug for RawFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawFile")
            .field("version", &self.version)
            .field("landing", &self.landing)
            .field("landings", &self.landings)
            .field("check_url_present", &self.check_url.is_some())
            .finish()
    }
}

impl Drop for RawFile {
    fn drop(&mut self) {
        if let Some(check_url) = &mut self.check_url {
            zero_string(check_url);
        }
    }
}

impl std::fmt::Debug for RawLandingField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::One(one) => f.debug_tuple("One").field(one).finish(),
            Self::Many(many) => f.debug_tuple("Many").field(many).finish(),
        }
    }
}

impl std::fmt::Debug for RawLanding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawLanding")
            .field("name", &self.name)
            .field("protocol", &self.protocol)
            .field("server", &self.server)
            .field("port", &self.port)
            .field("uuid", &self.uuid.as_ref().map(|_| "***"))
            .field("flow", &self.flow)
            .field("reality", &self.reality)
            .field("method", &self.method)
            .field("password", &self.password.as_ref().map(|_| "***"))
            .field("sni", &self.sni)
            .field("network", &self.network)
            .field("ws_opts", &self.ws_opts.is_some())
            .field("grpc_opts", &self.grpc_opts.is_some())
            .field("plugin", &self.plugin.is_some())
            .finish()
    }
}

impl Drop for RawLanding {
    fn drop(&mut self) {
        if let Some(uuid) = &mut self.uuid {
            zero_string(uuid);
        }
        if let Some(password) = &mut self.password {
            zero_string(password);
        }
    }
}

impl std::fmt::Debug for RawReality {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawReality")
            .field("public_key", &self.public_key.as_ref().map(|_| "***"))
            .field("short_id", &self.short_id)
            .field("server_name", &self.server_name)
            .finish()
    }
}

impl Drop for RawReality {
    fn drop(&mut self) {
        if let Some(public_key) = &mut self.public_key {
            zero_string(public_key);
        }
    }
}

impl RawFile {
    fn into_exit_file(mut self) -> Result<ExitFile, ExitFileError> {
        let version = self.version.take().unwrap_or(1);
        if version != 1 {
            return Err(ExitFileError::UnsupportedVersion(version));
        }

        let landing = unique_landing(self.landing.take(), self.landings.take())?;
        let check_url = normalize_check_url(self.check_url.take())?;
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

fn normalize_check_url(raw: Option<String>) -> Result<Option<Secret>, ExitFileError> {
    let Some(value) = raw.map(Secret::new) else {
        return Ok(None);
    };
    let trimmed = value.expose().trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let parsed = Url::parse(trimmed).map_err(|_| ExitFileError::InvalidCheckUrl)?;
    let valid = matches!(parsed.scheme(), "http" | "https")
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed.fragment().is_none();
    // Reclaim the parser's serialization even on policy rejection. This
    // does not cover internal scratch buffers or unsuccessful parses.
    zero_string(&mut String::from(parsed));
    if !valid {
        return Err(ExitFileError::InvalidCheckUrl);
    }
    // Preserve spelling, escaping and explicit ports for signed targets.
    if trimmed.len() == value.expose().len() {
        Ok(Some(value))
    } else {
        Ok(Some(Secret::new(trimmed)))
    }
}

impl std::fmt::Debug for ExitFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExitFile")
            .field("version", &self.version)
            .field("landing", &self.landing)
            .field("check_url_present", &self.check_url.is_some())
            .finish()
    }
}

impl RawLanding {
    fn into_config(mut self) -> Result<LandingConfig, ExitFileError> {
        // Secret fields stay in `self` until consumed, so an early
        // error return drops them through the zeroing `Drop` (P1-31).
        let name = sanitize_label(&required_string(self.name.take(), "name")?);
        if name.is_empty() {
            return Err(ExitFileError::MissingField("name"));
        }
        let protocol = required_string(self.protocol.take(), "protocol")?;
        let server = required_string(self.server.take(), "server")?;
        let port = match self.port.take() {
            Some(port) if port > 0 => port,
            _ => return Err(ExitFileError::InvalidPort),
        };

        // Transport fields are format-level: a non-TCP network or any
        // ws-opts/grpc-opts/plugin entry must fail loudly, never be
        // silently ignored (a ws/grpc landing would otherwise render
        // as plain TCP).
        if let Some(network) = self
            .network
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !network.eq_ignore_ascii_case("tcp") {
                return Err(ExitFileError::UnsupportedNetwork);
            }
            // P1-21 residual: `network: tcp` is meaningful only for the
            // TCP landings. On Hysteria2 (UDP) it would be silently
            // dropped while the file claims a TCP transport, so the
            // field itself is foreign there.
            if protocol == "hysteria2" {
                return Err(ExitFileError::UnsupportedField("network"));
            }
        }
        if self.ws_opts.is_some() {
            return Err(ExitFileError::UnsupportedField("ws-opts"));
        }
        if self.grpc_opts.is_some() {
            return Err(ExitFileError::UnsupportedField("grpc-opts"));
        }
        if self.plugin.is_some() {
            return Err(ExitFileError::UnsupportedField("plugin"));
        }
        // `sni` is a Hysteria2-only field; on other protocols it would
        // be ambiguous with the Reality server name and is rejected.
        let sni = self
            .sni
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        if protocol != "hysteria2" && sni.is_some() {
            return Err(ExitFileError::UnsupportedField("sni"));
        }
        // Per-protocol field whitelist (C-7): a field belonging to another
        // protocol must fail loudly instead of being silently dropped, so a
        // misplaced `method`/`uuid`/`reality` cannot render as a different
        // landing than the file describes. Empty strings count as absent,
        // matching the `network`/`sni` handling above.
        let present = |value: &Option<String>| {
            value
                .as_deref()
                .map(str::trim)
                .is_some_and(|s| !s.is_empty())
        };
        let foreign: &[(&str, bool)] = match protocol.as_str() {
            "vless-reality" => &[
                ("method", present(&self.method)),
                (
                    "password",
                    self.password.as_deref().is_some_and(|s| !s.is_empty()),
                ),
            ],
            "ss-aead" => &[
                ("uuid", present(&self.uuid)),
                ("flow", present(&self.flow)),
                ("reality", self.reality.is_some()),
            ],
            "hysteria2" => &[
                ("uuid", present(&self.uuid)),
                ("flow", present(&self.flow)),
                ("reality", self.reality.is_some()),
                ("method", present(&self.method)),
            ],
            _ => &[],
        };
        for (field, is_present) in foreign {
            if *is_present {
                return Err(ExitFileError::UnsupportedField(field));
            }
        }

        let params = match protocol.as_str() {
            "vless-reality" => {
                let uuid = Secret::new(required_string(self.uuid.take(), "uuid")?);
                let flow = self
                    .flow
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(DEFAULT_VLESS_FLOW)
                    .to_string();
                if flow != DEFAULT_VLESS_FLOW {
                    return Err(ExitFileError::UnsupportedFlow);
                }
                let mut reality = self
                    .reality
                    .take()
                    .ok_or(ExitFileError::MissingField("reality"))?;
                let reality = RealityParams {
                    public_key: Secret::new(required_string(
                        reality.public_key.take(),
                        "reality.public_key",
                    )?),
                    short_id: required_string(reality.short_id.take(), "reality.short_id")?,
                    server_name: required_string(
                        reality.server_name.take(),
                        "reality.server_name",
                    )?,
                };
                LandingParams::VlessReality {
                    uuid,
                    flow,
                    reality,
                }
            }
            "ss-aead" => {
                let method_name = required_string(self.method.take(), "method")?;
                let method =
                    SsMethod::parse_name(&method_name).ok_or(ExitFileError::UnsupportedSsMethod)?;
                let password =
                    Secret::new(required_secret_string(self.password.take(), "password")?);
                LandingParams::SsAead { method, password }
            }
            "hysteria2" => {
                // MVP connect acceptance is limited to VLESS Reality and SS;
                // Hysteria2 landings are parsed only, pending a product decision.
                let password =
                    Secret::new(required_secret_string(self.password.take(), "password")?);
                LandingParams::Hysteria2 { password, sni }
            }
            _other => return Err(ExitFileError::UnknownProtocol),
        };

        let support = nextfo_core::capability::landing_capabilities(&params).support;
        Ok(LandingConfig {
            name,
            server,
            port,
            params,
            support,
        })
    }
}

/// Password fields are never trimmed (C-15): leading/trailing spaces
/// can be part of the real password. Only a truly empty value counts
/// as missing.
/// Makes the landing display name safe to show and log (C-32):
/// control and bidi/format characters become spaces and the name
/// is capped at 128 chars, matching the subscription parser.
fn sanitize_label(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|c| {
            if c.is_control()
                || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
            {
                ' '
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= 128 {
        return trimmed.to_string();
    }
    let mut out: String = trimmed.chars().take(128).collect();
    out.push('…');
    out
}

fn required_secret_string(
    value: Option<String>,
    field: &'static str,
) -> Result<String, ExitFileError> {
    match value {
        Some(value) if !value.is_empty() => Ok(value),
        _ => Err(ExitFileError::MissingField(field)),
    }
}

fn required_string(value: Option<String>, field: &'static str) -> Result<String, ExitFileError> {
    let Some(mut value) = value else {
        return Err(ExitFileError::MissingField(field));
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        zero_string(&mut value);
        return Err(ExitFileError::MissingField(field));
    }
    let out = trimmed.to_string();
    // The untrimmed original may be a uuid/public_key (P1-31); the
    // trimmed copy is the one that lives on, inside a `Secret` for
    // those fields.
    zero_string(&mut value);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nextfo_core::LandingSupport;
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
            file.check_url.as_ref().map(Secret::expose),
            Some("https://check.example.com/ip")
        );
        assert!(!file.check_url_is_plaintext_http());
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
        assert!(!file.check_url_is_plaintext_http());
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
            file.check_url.as_ref().map(Secret::expose),
            Some("http://check.example.com/ip")
        );
        // C-35: http stays loadable but is explicitly classifiable.
        assert!(file.check_url_is_plaintext_http());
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
    fn unsupported_transport_fields_are_rejected() {
        let base = r#"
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
        // Non-vision flow.
        let err = parse_str(&base.replace(
            "server_name: \"example.com\"",
            "server_name: \"example.com\"\n  flow: xtls-rprx-origin",
        ))
        .unwrap_err();
        assert_eq!(err, ExitFileError::UnsupportedFlow);
        // Non-TCP network.
        for network in ["ws", "grpc", "xhttp"] {
            let text = base.replace(
                "server_name: \"example.com\"",
                &format!("server_name: \"example.com\"\n  network: {network}"),
            );
            assert_eq!(
                parse_str(&text).unwrap_err(),
                ExitFileError::UnsupportedNetwork,
                "{network}"
            );
        }
        // Transport/plugin option blocks, in any shape.
        for field in [
            "ws-opts:\n    path: /ws",
            "grpc-opts:\n    grpc-service-name: tun",
            "plugin: obfs-local",
        ] {
            let text = base.replace(
                "server_name: \"example.com\"",
                &format!("server_name: \"example.com\"\n  {field}"),
            );
            let label = field.split(':').next().unwrap();
            assert_eq!(
                parse_str(&text).unwrap_err(),
                ExitFileError::UnsupportedField(match label {
                    "ws-opts" => "ws-opts",
                    "grpc-opts" => "grpc-opts",
                    _ => "plugin",
                }),
                "{field}"
            );
        }
        // sni is Hysteria2-only.
        let err = parse_str(&base.replace(
            "server_name: \"example.com\"",
            "server_name: \"example.com\"\n  sni: \"example.com\"",
        ))
        .unwrap_err();
        assert_eq!(err, ExitFileError::UnsupportedField("sni"));
        // Explicit TCP network is accepted (trimmed, case-insensitive).
        for network in ["tcp", " TCP "] {
            let text = base.replace(
                "server_name: \"example.com\"",
                &format!("server_name: \"example.com\"\n  network: \"{network}\""),
            );
            assert!(parse_str(&text).is_ok(), "{network}");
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
        assert_eq!(
            parse_fixture("unknown-protocol.yaml").unwrap_err(),
            ExitFileError::UnknownProtocol
        );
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
    fn errors_never_echo_misplaced_secret() {
        // C-28: document-level serde errors and field-value errors must
        // not carry the offending value into logs.
        let secret = "fixture-secret-value";
        let docs = [
            format!("version: {secret}\nlanding: {{}}\n"),
            format!("{{\"version\": \"{secret}\"}}"),
            format!(
                "version: 1\nlanding:\n  name: x\n  protocol: {secret}\n  server: 203.0.113.10\n  port: 443\n"
            ),
            format!(
                "version: 1\nlanding:\n  name: x\n  protocol: ss-aead\n  server: 203.0.113.10\n  port: 443\n  method: {secret}\n  password: pw\n"
            ),
        ];
        for doc in docs {
            let err = parse_str(&doc).unwrap_err();
            assert!(!err.to_string().contains(secret), "{err}");
            assert!(!format!("{err:?}").contains(secret), "{err:?}");
        }
    }

    #[test]
    fn rejects_unsupported_ss_method() {
        assert_eq!(
            parse_fixture("ss-bad-method.yaml").unwrap_err(),
            ExitFileError::UnsupportedSsMethod
        );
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

    #[test]
    fn unknown_and_cross_protocol_fields_are_rejected() {
        // C-7: a misspelled top-level `check-url` must not silently
        // disable exit checking; the correct spelling still parses.
        let ss = r#"
version: 1
landing:
  name: "ss-vps"
  protocol: ss-aead
  server: "203.0.113.10"
  port: 8388
  method: aes-256-gcm
  password: "example-password-not-real"
"#;
        assert!(parse_str(&format!(
            "{ss}check_url: \"https://check.example.com/ip\"\n"
        ))
        .is_ok());
        assert!(parse_str(&format!(
            "{ss}check-url: \"https://check.example.com/ip\"\n"
        ))
        .is_err());
        // Unknown landing fields, including transport variants that used
        // to be silently dropped.
        for field in [
            "plugin-opts:\n    mode: websocket",
            "ws_opts:\n    path: /ws",
            "transport: ws",
            "check_url: \"https://check.example.com/ip\"",
        ] {
            let text = format!("{ss}  {field}\n");
            assert!(parse_str(&text).is_err(), "{field}");
        }
        // Unknown reality sub-field.
        let vless = r#"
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
    fingerprint: chrome
"#;
        assert!(parse_str(vless).is_err());
        // Cross-protocol fields are rejected by name.
        let err = parse_str(&format!(
            "{ss}  uuid: \"00000000-0000-4000-8000-000000000001\"\n"
        ))
        .unwrap_err();
        assert_eq!(err, ExitFileError::UnsupportedField("uuid"));
        let err = parse_str(&vless.replace("    fingerprint: chrome\n", "  method: aes-256-gcm\n"))
            .unwrap_err();
        assert_eq!(err, ExitFileError::UnsupportedField("method"));
        let hy2 = r#"
version: 1
landing:
  name: "hy2-vps"
  protocol: hysteria2
  server: "2001:db8::10"
  port: 443
  password: "example-password-not-real"
  sni: "example.com"
  reality:
    public_key: "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
    short_id: "aabbccdd"
    server_name: "example.com"
"#;
        assert_eq!(
            parse_str(hy2).unwrap_err(),
            ExitFileError::UnsupportedField("reality")
        );
        // JSON path rejects unknown fields too.
        let json = r#"{"version":1,"landing":{"name":"ss-vps","protocol":"ss-aead","server":"203.0.113.10","port":8388,"method":"aes-256-gcm","password":"example-password-not-real"},"check-url":"https://check.example.com/ip"}"#;
        assert!(parse_str(json).is_err());
    }

    #[test]
    fn cross_protocol_whitelist_matrix_is_complete() {
        // P1-21 residual: every RawLanding field checked against every
        // protocol, plus the known front-node field names that have no
        // landing meaning at all. Anything foreign or unknown must be
        // rejected, never silently dropped.
        let vless = "version: 1\nlanding:\n  name: v\n  protocol: vless-reality\n  server: 203.0.113.10\n  port: 443\n  uuid: \"00000000-0000-4000-8000-000000000001\"\n  reality:\n    public_key: \"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\"\n    short_id: \"aabbccdd\"\n    server_name: \"example.com\"\n";
        let ss = "version: 1\nlanding:\n  name: s\n  protocol: ss-aead\n  server: 203.0.113.10\n  port: 8388\n  method: aes-256-gcm\n  password: \"example-password-not-real\"\n";
        let hy2 = "version: 1\nlanding:\n  name: h\n  protocol: hysteria2\n  server: 2001:db8::10\n  port: 443\n  password: \"example-password-not-real\"\n  sni: \"example.com\"\n";
        for base in [vless, ss, hy2] {
            assert!(parse_str(base).is_ok(), "{base}");
        }
        // Legitimate per-protocol fields still parse.
        assert!(parse_str(&format!("{vless}  flow: xtls-rprx-vision\n")).is_ok());
        assert!(parse_str(&format!("{vless}  network: tcp\n")).is_ok());
        assert!(parse_str(&format!("{ss}  network: tcp\n")).is_ok());

        let reality_block = "  reality:\n    public_key: \"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\"\n    short_id: \"aabbccdd\"\n    server_name: \"example.com\"\n";
        // Foreign fields, rejected by name.
        let foreign: &[(&str, &str, &'static str)] = &[
            (vless, "  method: aes-256-gcm\n", "method"),
            (
                vless,
                "  password: \"example-password-not-real\"\n",
                "password",
            ),
            // Spaces are password characters (C-15), not absence.
            (vless, "  password: \" \"\n", "password"),
            (vless, "  sni: \"example.com\"\n", "sni"),
            (
                ss,
                "  uuid: \"00000000-0000-4000-8000-000000000001\"\n",
                "uuid",
            ),
            (ss, "  flow: xtls-rprx-vision\n", "flow"),
            (ss, reality_block, "reality"),
            (ss, "  sni: \"example.com\"\n", "sni"),
            (
                hy2,
                "  uuid: \"00000000-0000-4000-8000-000000000001\"\n",
                "uuid",
            ),
            (hy2, "  flow: xtls-rprx-vision\n", "flow"),
            (hy2, reality_block, "reality"),
            (hy2, "  method: aes-256-gcm\n", "method"),
            // `network: tcp` on the UDP landing would be dropped silently.
            (hy2, "  network: tcp\n", "network"),
        ];
        for (base, field, label) in foreign {
            assert_eq!(
                parse_str(&format!("{base}{field}")).unwrap_err(),
                ExitFileError::UnsupportedField(label),
                "{field}"
            );
        }
        // Empty/null foreign fields count as absent (existing contract).
        assert!(parse_str(&format!("{ss}  uuid: \"\"\n")).is_ok());
        assert!(parse_str(&format!("{ss}  uuid:\n")).is_ok());
        assert!(parse_str(&format!("{vless}  password: \"\"\n")).is_ok());
        assert!(parse_str(&format!("{hy2}  method: \"  \"\n")).is_ok());

        // Field names from front-node formats (Clash/share-link) have no
        // landing meaning on any protocol, including the protocol they
        // belong to as a front: a Hysteria2 landing has no obfs, and
        // there is no AnyTLS landing for `alpn` to attach to.
        let unknown = [
            "obfs: salamander",
            "obfs-password: \"example-obfs-password\"",
            "alpn: h2",
            "skip-cert-verify: true",
            "udp: true",
            "tls: true",
            "cipher: aes-256-gcm",
            "type: ss",
            "plugin-opts: {mode: websocket}",
            "ws_opts: {path: /ws}",
            "grpc_opts: {grpc-service-name: tun}",
            "transport: ws",
            "fingerprint: chrome",
            "client-fingerprint: chrome",
            "ports: \"20000-30000\"",
            "hop-interval: 30",
            "up: \"100 Mbps\"",
            "down: \"100 Mbps\"",
            "servername: \"example.com\"",
            "public-key: \"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\"",
            "short-id: \"aabbccdd\"",
            "alter-id: 0",
            "check-url: \"https://check.example.com/ip\"",
            "listen: 1080",
            "dialer-proxy: front",
        ];
        for base in [vless, ss, hy2] {
            for field in unknown {
                assert!(
                    parse_str(&format!("{base}  {field}\n")).is_err(),
                    "{field} on {base}"
                );
            }
        }
        // Hyphenated variants inside `reality` are unknown too.
        assert!(parse_str(&vless.replace("public_key:", "public-key:")).is_err());
        assert!(parse_str(&vless.replace("short_id:", "short-id:")).is_err());
        assert!(parse_str(&vless.replace("server_name:", "server-name:")).is_err());
        // Duplicate keys must not let a second value win silently.
        assert!(parse_str(&format!("{ss}  method: aes-128-gcm\n")).is_err());
        let dup_json = r#"{"version":1,"landing":{"name":"s","protocol":"ss-aead","server":"203.0.113.10","port":8388,"method":"aes-256-gcm","method":"aes-128-gcm","password":"example-password-not-real"}}"#;
        assert!(parse_str(dup_json).is_err());
    }

    #[test]
    fn ss_method_case_and_whitespace_are_normalized() {
        // P1-22: landing method accepts the same spellings as a front
        // cipher (trim + ASCII lowercase); rendering uses as_str(), so
        // the canonical lowercase form is what reaches any profile.
        let text = "version: 1\nlanding:\n  name: s\n  protocol: ss-aead\n  server: 203.0.113.10\n  port: 8388\n  method: \" AES-256-GCM \"\n  password: \"example-password-not-real\"\n";
        let file = parse_str(text).unwrap();
        match &file.landing.params {
            LandingParams::SsAead { method, .. } => {
                assert_eq!(*method, SsMethod::Aes256Gcm);
                assert_eq!(method.as_str(), "aes-256-gcm");
            }
            other => panic!("expected ss-aead, got {other:?}"),
        }
        // Normalization does not widen the accepted set.
        for bad in ["2022-blake3-aes-256-gcm", "RC4-MD5"] {
            let text = text.replace(" AES-256-GCM ", bad);
            assert_eq!(
                parse_str(&text).unwrap_err(),
                ExitFileError::UnsupportedSsMethod,
                "{bad}"
            );
        }
    }

    #[test]
    fn raw_debug_redacts_secrets() {
        // P1-31: the intermediate raw structs must not print plaintext
        // uuid/password/public_key/check_url through Debug.
        let raw: RawFile = serde_yaml::from_str(
            "version: 1\nlanding:\n  name: v\n  protocol: vless-reality\n  server: 203.0.113.10\n  port: 443\n  uuid: \"00000000-0000-4000-8000-000000000001\"\n  password: \"example-password-not-real\"\n  reality:\n    public_key: \"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\"\n    short_id: \"aabbccdd\"\n    server_name: \"example.com\"\ncheck_url: \"https://check.example.com/ip?token=secret-value\"\n",
        )
        .unwrap();
        let debug = format!("{raw:?}");
        assert!(
            !debug.contains("00000000-0000-4000-8000-000000000001"),
            "{debug}"
        );
        assert!(!debug.contains("example-password-not-real"), "{debug}");
        assert!(
            !debug.contains("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
            "{debug}"
        );
        assert!(!debug.contains("secret-value"), "{debug}");
        assert!(debug.contains("***"), "{debug}");
        for marker in [
            "https://",
            "check.example.com",
            "/ip",
            "token",
            "secret-value",
        ] {
            assert!(!debug.contains(marker));
        }
        assert!(debug.contains("check_url_present: true"));
    }

    #[test]
    fn password_spaces_are_preserved() {
        // C-15: quoted leading/trailing spaces are part of the password.
        let parsed = parse_str(
            "version: 1\nlanding:\n  name: fixture\n  protocol: ss-aead\n  server: 203.0.113.20\n  port: 8388\n  method: aes-256-gcm\n  password: ' fixture-only '\n",
        )
        .unwrap();
        match &parsed.landing.params {
            LandingParams::SsAead { password, .. } => {
                assert_eq!(password.expose(), " fixture-only ");
            }
            other => panic!("expected ss-aead, got {other:?}"),
        }
    }

    #[test]
    fn yaml_alias_expansion_and_deep_nesting_are_bounded() {
        // C-30: many aliases to one landing abort as TooLarge
        // instead of cloning each copy before the count check.
        let mut doc = String::from(
            "base: &b {name: s, protocol: ss-aead, server: 203.0.113.10, port: 8388, method: aes-256-gcm, password: pw123456}\nlandings: [",
        );
        for _ in 0..(MAX_YAML_ALIAS_REFS + 1) {
            doc.push_str("*b,");
        }
        doc.push_str("]\n");
        assert_eq!(parse_str(&doc), Err(ExitFileError::TooLarge));
        // Deep nesting is rejected by the parsers' recursion budgets.
        let deep_yaml = format!("landing: {}{}\n", "[".repeat(500), "]".repeat(500));
        assert!(parse_str(&deep_yaml).is_err());
        let deep_json = format!("{{\"landing\": {}{}}}", "[".repeat(500), "]".repeat(500));
        assert!(matches!(
            parse_str(&deep_json),
            Err(ExitFileError::InvalidJson(_))
        ));
    }

    #[test]
    fn landing_name_is_sanitized_and_capped() {
        // C-32: control characters in the display name cannot forge
        // log lines; over-long names are truncated.
        let long = "x".repeat(500);
        let text = format!(
            "version: 1\nlanding:\n  name: \"evil\\nFORGED {long}\"\n  protocol: ss-aead\n  server: 203.0.113.10\n  port: 8388\n  method: aes-256-gcm\n  password: pw123456\n"
        );
        let file = parse_str(&text).unwrap();
        assert!(!file.landing.name.contains('\n'), "{:?}", file.landing.name);
        assert!(file.landing.name.chars().count() <= 129);
        assert!(file.landing.name.ends_with('…'));
    }

    #[test]
    fn oversized_exit_file_is_refused() {
        let big = vec![b'x'; MAX_EXIT_FILE_BYTES + 1];
        assert_eq!(parse_bytes(&big), Err(ExitFileError::TooLarge));
    }

    #[test]
    fn check_url_preserves_trimmed_spelling_and_hides_standalone_debug() {
        let original = "HtTpS://Private.invalid:443/Mixed/../target?Key=%2f%2B";
        for raw in [original.to_owned(), format!("  {original}\t")] {
            let protected = normalize_check_url(Some(raw)).unwrap().unwrap();
            assert!(protected.expose() == original);
            assert_eq!(format!("{protected:?}"), "***");
        }
        assert_eq!(normalize_check_url(Some(" \t ".into())).unwrap(), None);
    }

    #[test]
    fn check_url_rejects_credentials_and_fragment_and_debug_hides_target() {
        // C-14.
        let ss = r#"
version: 1
landing:
  name: "ss-vps"
  protocol: ss-aead
  server: "203.0.113.10"
  port: 8388
  method: aes-256-gcm
  password: "example-password-not-real"
"#;
        for bad in [
            "https://user:secret@check.example.com/ip",
            "https://user@check.example.com/ip",
            "https://check.example.com/ip#token-value",
        ] {
            let text = format!("{ss}check_url: \"{bad}\"\n");
            assert_eq!(
                parse_str(&text).unwrap_err(),
                ExitFileError::InvalidCheckUrl,
                "{bad}"
            );
        }
        // A query token is accepted at parse time but never shown by Debug.
        let text = format!("{ss}check_url: \"https://check.example.com/ip?token=secret-value\"\n");
        let file = parse_str(&text).unwrap();
        let debug = format!("{file:?}");
        assert!(!debug.contains("secret-value"), "{debug}");
        for marker in [
            "https://",
            "check.example.com",
            "/ip",
            "token",
            "secret-value",
        ] {
            assert!(!debug.contains(marker));
        }
        assert!(debug.contains("check_url_present: true"));
    }
}
