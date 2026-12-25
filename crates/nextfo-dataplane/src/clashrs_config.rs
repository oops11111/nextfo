//! `ChainConfig` -> clash-rs configuration text.
//!
//! The output targets the pinned clash-rs release [`CLASH_RS_TAG`]. Field
//! names were checked against that tag's `clash-lib` config definitions
//! (`clash-lib/src/config/internal/proxy.rs`) and its reference
//! configuration (`clash-bin/tests/data/config/full.yaml`):
//!
//! - chaining uses `connect-via` on the landing proxy (clash-rs also accepts
//!   the alias `dialer-proxy`, but `connect-via` is the canonical field);
//! - VLESS REALITY uses `tls: true`, `server-name`, `network: tcp`, `flow`,
//!   and `reality-opts: { public-key, short-id }`;
//! - Shadowsocks uses `type: ss`, `cipher`, and `password`.
//! - AnyTLS uses `type: anytls` with `password` and optional `sni`,
//!   `skip-cert-verify`, `alpn`, and `udp`. Fields that clash-rs parses but
//!   does not apply (`fingerprint`, `client-fingerprint`, idle-session-*)
//!   are never written.
//!
//! The generated SOCKS profile is exactly one chain plus a single `MATCH`
//! rule. It has no rule sets, no proxy groups, no DNS hijack, no TUN, and
//! no external controller. The SOCKS inbound is bound to `127.0.0.1` only.
//!
//! A TUN profile (Windows) additionally emits the clash-rs v0.11.0 `tun`
//! fields that actually take effect on Windows (`enable`, `device-id`,
//! `gateway`, `route-all`, `dns-hijack`, `mtu`), a `dns` block, and a
//! single MATCH rule (TCP and UDP through the landing). It still binds a loopback SOCKS port as a readiness probe only.
//! Unknown or Linux-only tun keys (`stack`, `auto-route`, `strict-route`,
//! `so-mark`, `route-table`, `gateway-v6`) are never written.
//!
//! The returned text contains secrets taken from [`nextfo_core::Secret`]. It
//! must only be written to a temporary file outside the source tree and must
//! never be logged.

use std::net::{Ipv4Addr, SocketAddr};

use nextfo_core::capability::{self, FrontCapabilities, FrontContext, TunnelUdpPolicy};
use nextfo_core::{LandingParams, LandingSupport, ProxyKind, DEFAULT_VLESS_FLOW};
use serde_yaml::{Mapping, Sequence, Value};
use thiserror::Error;

use crate::{ChainConfig, Inbound};

/// G-21: best-effort wipe of every string in a rendered profile tree
/// before it drops. Same limits as `nextfo_core` secret wiping:
/// reallocation copies are not covered.
fn wipe_value(value: &mut Value) {
    match value {
        Value::String(text) => wipe_string(text),
        Value::Sequence(items) => items.iter_mut().for_each(wipe_value),
        Value::Mapping(map) => {
            // Keys are field names; serde_yaml mapping keys are not
            // mutable through iter_mut.
            for (_, item) in map.iter_mut() {
                wipe_value(item);
            }
        }
        Value::Tagged(tagged) => wipe_value(&mut tagged.value),
        _ => {}
    }
}

fn wipe_string(text: &mut String) {
    // SAFETY: clearing first keeps the string valid UTF-8 while the
    // retained allocation (including spare capacity) is overwritten.
    let buffer = unsafe { text.as_mut_vec() };
    buffer.clear();
    for slot in buffer.spare_capacity_mut() {
        // SAFETY: writable, aligned slot; volatile write only.
        unsafe { std::ptr::write_volatile(slot.as_mut_ptr(), 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Release tag required by the version probe. TUN also requires a build pin.
pub const CLASH_RS_TAG: &str = "v0.11.0";

const FAKE_IP_BASE: Ipv4Addr = Ipv4Addr::new(198, 19, 0, 1);
const FAKE_IP_PREFIX: u32 = 16;

/// Synthetic DNS answers cannot establish either equality or inequality of
/// a landing and an observed exit. Keep the subnet shared with the renderer.
pub fn is_fake_ip(ip: std::net::IpAddr) -> bool {
    let std::net::IpAddr::V4(v4) = ip.to_canonical() else {
        return false;
    };
    let mask = u32::MAX << (32 - FAKE_IP_PREFIX);
    u32::from(v4) & mask == u32::from(FAKE_IP_BASE) & mask
}

/// Commit that [`CLASH_RS_TAG`] points to.
///
/// Provenance pin only (P1-23): nothing at runtime can read a commit
/// out of a binary, so this constant is not, and must not be presented
/// as, a runtime check. The TUN identity gate checks the staged executable
/// against the SHA-256 compiled into the host.
pub const CLASH_RS_COMMIT: &str = "e9820d3b296c9a2db4419c90b31080a1b8fc5561";
/// Git URL of the clash-rs repository. Provenance only; see
/// [`CLASH_RS_COMMIT`].
pub const CLASH_RS_GIT_URL: &str = "https://github.com/Watfaq/clash-rs";

/// Proxy name used for the landing node in generated configuration.
pub const LANDING_PROXY_NAME: &str = "nextfo-landing";
/// Proxy name used for the optional front node in generated configuration.
pub const FRONT_PROXY_NAME: &str = "nextfo-front";
/// clash-rs TUN device-id used in generated profiles (`dev://` form).
pub const TUN_DEVICE_ID: &str = "dev://nextfo";
/// Windows adapter name clash-rs creates for [`TUN_DEVICE_ID`] (used to
/// look up the TUN LUID for the WFP guard).
pub const TUN_ADAPTER_NAME: &str = "nextfo";
/// IPv4 gateway/prefix assigned to the TUN adapter.
pub const TUN_GATEWAY: &str = "198.18.0.1/24";
/// MTU written for the TUN adapter.
pub const TUN_MTU: u16 = 9000;

/// Shadowsocks ciphers accepted for a front node. Only AEAD ciphers that the
/// pinned clash-rs release documents are accepted.
pub use nextfo_core::capability::FRONT_SS_CIPHERS;

/// Returns true if `method` is an accepted plugin-free SS AEAD cipher for a front hop.
pub fn is_allowed_front_ss_cipher(method: &str) -> bool {
    capability::is_allowed_front_ss_cipher(method)
}

/// Why a [`ChainConfig`] could not be rendered.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ConfigGenError {
    /// The SOCKS listen address could not be parsed as `ip:port`.
    #[error("invalid socks listen address")]
    InvalidListen,
    /// The SOCKS listen address is not `127.0.0.1`.
    #[error("socks inbound must bind 127.0.0.1")]
    ListenNotLoopback,
    /// The landing is parsed only (for example Hysteria2) and must not be used to connect.
    #[error("landing is parsed only and not enabled for connect")]
    LandingNotConnectReady,
    /// A directly constructed landing carries a VLESS flow other than
    /// `xtls-rprx-vision`. Exit-file parsing rejects this first; the
    /// generator re-checks so a hand-built config cannot smuggle a
    /// different flow into the profile.
    #[error("unsupported landing vless flow: {0}")]
    UnsupportedLandingFlow(String),
    /// The front node protocol is not supported as a front hop in this milestone.
    #[error("unsupported front protocol: {0}")]
    UnsupportedFront(&'static str),
    /// The front Shadowsocks cipher is not an accepted AEAD cipher.
    #[error("unsupported front shadowsocks cipher")]
    UnsupportedFrontCipher,
    /// The selected adapter alias cannot be represented exactly in rule options.
    #[error("physical outbound interface cannot be represented safely in clash-rs rules")]
    InvalidOutboundInterface,
    /// YAML serialization failed.
    #[error("yaml serialization failed: {0}")]
    Serialize(String),
    /// TUN runtime values were missing, mismatched with the inbound
    /// kind, or carried a zero DNS port (C-21).
    #[error("invalid tun runtime values")]
    InvalidTunRuntime,
}

/// Renders a clash-rs YAML profile for `chain`.
///
/// Errors are returned for a non-loopback or malformed listen address, a
/// landing that is not enabled for connect, or an unsupported front node.
/// Nothing is silently downgraded to a direct connection or a single hop.
///
/// This entry point renders only the offline SOCKS profile. A TUN chain
/// is refused with [`ConfigGenError::InvalidTunRuntime`] (P1-26): without
/// the preflight-selected outbound interface and DNS listener port the
/// profile would be unbound and could route via the wrong NIC, so no
/// public entry point may produce it. TUN callers must use
/// [`render_with_tun_runtime`] with the runtime values instead (and
/// [`write_clash_rs_profile`](crate::clashrs_sidecar::write_clash_rs_profile)
/// refuses TUN chains outright).
pub fn render_clash_rs_config(chain: &ChainConfig) -> Result<String, ConfigGenError> {
    render_with_tun_runtime(chain, None)
}

/// Renders with the preflight-selected outbound interface and DNS listener.
/// The DNS hijack uses clash-rs's in-process resolver, independently of this listener.
///
/// `runtime` is required for a TUN chain and refused for a SOCKS chain
/// (P1-26/C-21); there is no default interface or DNS port to fall back to.
pub fn render_with_tun_runtime(
    chain: &ChainConfig,
    runtime: Option<(&str, u16)>,
) -> Result<String, ConfigGenError> {
    render_with_plan_runtime(chain, runtime, crate::TunnelDnsPolicy::default())
}

pub fn render_with_plan_runtime(
    chain: &ChainConfig,
    runtime: Option<(&str, u16)>,
    dns_policy: crate::TunnelDnsPolicy,
) -> Result<String, ConfigGenError> {
    let port = socks_port(&chain.inbound)?;
    // C-21/P1-26: runtime values belong to TUN chains only, a TUN chain
    // without them would render an unbound profile (no outbound
    // interface, default DNS port), and a TUN DNS port of 0 would
    // render `listen: <addr>:0`. None of these is silently ignored or
    // defaulted here.
    match (&chain.inbound, runtime) {
        (Inbound::Tun { .. }, Some((_, dns_port))) => {
            if dns_port == 0 {
                return Err(ConfigGenError::InvalidTunRuntime);
            }
        }
        (Inbound::Tun { .. }, None) | (Inbound::Socks { .. }, Some(_)) => {
            return Err(ConfigGenError::InvalidTunRuntime);
        }
        (Inbound::Socks { .. }, None) => {}
    }
    if !chain.landing.enabled_for_connect() {
        return Err(ConfigGenError::LandingNotConnectReady);
    }

    let mut proxies = Sequence::new();
    let front_name = match &chain.front {
        Some(front) => {
            proxies.push(Value::Mapping(front_proxy(front)?));
            Some(FRONT_PROXY_NAME)
        }
        None => None,
    };
    match landing_proxy(chain, front_name) {
        Ok(landing) => proxies.push(Value::Mapping(landing)),
        Err(error) => {
            // G-21: the front mapping already holds secrets.
            proxies.iter_mut().for_each(wipe_value);
            return Err(error);
        }
    }

    let mut root = Mapping::new();
    insert(&mut root, "socks-port", Value::from(port));
    insert(&mut root, "bind-address", s("127.0.0.1"));
    insert(&mut root, "allow-lan", Value::Bool(false));
    insert(&mut root, "mode", s("rule"));
    insert(&mut root, "log-level", s("warning"));
    insert(&mut root, "ipv6", Value::Bool(false));
    insert(&mut root, "proxies", Value::Sequence(proxies));
    let tun_mode = matches!(chain.inbound, Inbound::Tun { .. });
    if tun_mode {
        insert(&mut root, "tun", Value::Mapping(tun_inbound()));
        // The match above guarantees runtime values for a TUN chain.
        let (interface, dns_port) = runtime.expect("TUN runtime checked above");
        validate_rule_interface(interface)?;
        insert(&mut root, "interface", s(interface));
        insert(
            &mut root,
            "dns",
            Value::Mapping(tun_dns(dns_port, dns_policy)),
        );
        insert(
            &mut root,
            "rules",
            Value::Sequence(tun_rules(Some(interface))),
        );
    } else {
        insert(
            &mut root,
            "rules",
            Value::Sequence(vec![s(&format!("MATCH,{LANDING_PROXY_NAME}"))]),
        );
    }

    let mut root = Value::Mapping(root);
    let rendered = serde_yaml::to_string(&root);
    // G-21: the tree holds secret copies; wipe before drop, and wipe
    // the serialized body after copying it into the returned profile.
    wipe_value(&mut root);
    let mut body = rendered.map_err(|e| ConfigGenError::Serialize(e.to_string()))?;
    let mut profile = String::with_capacity(body.len() + 96);
    profile.push_str("# Generated by Nextfo for clash-rs ");
    profile.push_str(CLASH_RS_TAG);
    profile.push_str(". Contains secrets; do not commit or log.\n");
    profile.push_str(&body);
    wipe_string(&mut body);
    Ok(profile)
}

fn tun_inbound() -> Mapping {
    let mut tun = Mapping::new();
    insert(&mut tun, "enable", Value::Bool(true));
    insert(&mut tun, "device-id", s(TUN_DEVICE_ID));
    insert(&mut tun, "gateway", s(TUN_GATEWAY));
    insert(&mut tun, "route-all", Value::Bool(true));
    insert(&mut tun, "dns-hijack", Value::Bool(true));
    insert(&mut tun, "mtu", Value::from(TUN_MTU));
    tun
}

fn tun_dns(port: u16, policy: crate::TunnelDnsPolicy) -> Mapping {
    let mut dns = Mapping::new();
    insert(&mut dns, "enable", Value::Bool(true));
    insert(&mut dns, "ipv6", Value::Bool(false));
    insert(
        &mut dns,
        "listen",
        s(&format!("{}:{port}", policy.listener())),
    );
    // Keep synthetic addresses outside the TUN gateway subnet. Filtered
    // names still use the configured resolver and its routing policy.
    insert(&mut dns, "enhanced-mode", s("fake-ip"));
    insert(
        &mut dns,
        "fake-ip-range",
        s(&format!("{FAKE_IP_BASE}/{FAKE_IP_PREFIX}")),
    );
    // G-21: no fake-ip-filter for *.lan/*.local — filtered names would
    // resolve for real through the landing DoH, leaking LAN names and
    // returning landing-side answers. They get synthetic addresses
    // like everything else (LAN by literal IP still uses the permit).
    // No default-nameserver either: the DoH nameservers are IP
    // literals, and a plaintext default resolver could re-resolve the
    // landing hostname on the physical interface.
    insert(&mut dns, "respect-rules", Value::Bool(true));
    insert(
        &mut dns,
        "nameserver",
        Value::Sequence(vec![
            s("https://1.1.1.1/dns-query"),
            s("https://8.8.8.8/dns-query"),
        ]),
    );
    dns
}

fn validate_rule_interface(interface: &str) -> Result<(), ConfigGenError> {
    // Upstream splits comma-delimited options with parenthesis depth and
    // trims each token. Refuse aliases that would change rule grammar or
    // no longer refer to the exact preflight-selected adapter after trimming.
    if interface.is_empty()
        || interface.trim() != interface
        || interface
            .chars()
            .any(|c| c.is_control() || matches!(c, ',' | '(' | ')'))
    {
        return Err(ConfigGenError::InvalidOutboundInterface);
    }
    Ok(())
}

fn tun_rules(interface: Option<&str>) -> Sequence {
    let binding = interface
        .map(|name| format!(",interface={name}"))
        .unwrap_or_default();
    match capability::TUNNEL_UDP_POLICY {
        // UDP relays through the landing like TCP (QUIC included);
        // DNS hijack still intercepts port 53 before rules.
        TunnelUdpPolicy::ThroughLanding => {
            vec![s(&format!("MATCH,{LANDING_PROXY_NAME}{binding}"))]
        }
    }
}

fn socks_port(inbound: &Inbound) -> Result<u16, ConfigGenError> {
    let listen = match inbound {
        Inbound::Socks { listen } => listen,
        Inbound::Tun { control_socks } => control_socks,
    };
    let addr: SocketAddr = listen
        .trim()
        .parse()
        .map_err(|_| ConfigGenError::InvalidListen)?;
    match addr {
        SocketAddr::V4(v4) if *v4.ip() == Ipv4Addr::LOCALHOST => {}
        _ => return Err(ConfigGenError::ListenNotLoopback),
    }
    if addr.port() == 0 {
        return Err(ConfigGenError::InvalidListen);
    }
    Ok(addr.port())
}

fn landing_proxy(
    chain: &ChainConfig,
    connect_via: Option<&str>,
) -> Result<Mapping, ConfigGenError> {
    let landing = &chain.landing;
    let caps = capability::landing_capabilities(&landing.params);
    if caps.support != LandingSupport::ConnectReady {
        return Err(ConfigGenError::LandingNotConnectReady);
    }
    let mut m = Mapping::new();
    insert(&mut m, "name", s(LANDING_PROXY_NAME));
    match &landing.params {
        LandingParams::VlessReality {
            uuid,
            flow,
            reality,
        } => {
            if flow.trim() != DEFAULT_VLESS_FLOW {
                return Err(ConfigGenError::UnsupportedLandingFlow(flow.clone()));
            }
            insert(&mut m, "type", s("vless"));
            insert(&mut m, "server", s(&landing.server));
            insert(&mut m, "port", Value::from(landing.port));
            insert(&mut m, "uuid", s(uuid.expose()));
            insert(&mut m, "tls", Value::Bool(caps.tls));
            insert(&mut m, "server-name", s(&reality.server_name));
            insert(&mut m, "network", s("tcp"));
            insert(&mut m, "flow", s(flow.trim()));
            let mut opts = Mapping::new();
            insert(&mut opts, "public-key", s(reality.public_key.expose()));
            insert(&mut opts, "short-id", s(&reality.short_id));
            insert(&mut m, "reality-opts", Value::Mapping(opts));
            insert(&mut m, "udp", Value::Bool(caps.udp.unwrap_or(false)));
        }
        LandingParams::SsAead { method, password } => {
            insert(&mut m, "type", s("ss"));
            insert(&mut m, "server", s(&landing.server));
            insert(&mut m, "port", Value::from(landing.port));
            insert(&mut m, "cipher", s(method.as_str()));
            insert(&mut m, "password", s(password.expose()));
            insert(&mut m, "udp", Value::Bool(caps.udp.unwrap_or(false)));
        }
        LandingParams::Hysteria2 { .. } => return Err(ConfigGenError::LandingNotConnectReady),
    }
    if let Some(via) = connect_via {
        insert(&mut m, "connect-via", s(via));
    }
    Ok(m)
}

fn front_proxy(front: &nextfo_core::ProxyNode) -> Result<Mapping, ConfigGenError> {
    // Usable fronts: plugin-free SS AEAD/TCP, complete VLESS combinations,
    // and AnyTLS. Hysteria2 is never rendered: the pinned clash-rs build
    // cannot use it as a TCP-relay front (front_capabilities rejects it
    // before this match is reached). connect-via is written only on the
    // landing, never here. client-fingerprint and dialer-proxy are never
    // written.
    let caps =
        capability::front_capabilities(&front.kind, FrontContext::DirectRender).map_err(|_| {
            if matches!(front.kind, ProxyKind::Shadowsocks { .. }) {
                ConfigGenError::UnsupportedFrontCipher
            } else {
                ConfigGenError::UnsupportedFront(capability::protocol_name(&front.kind))
            }
        })?;
    match &front.kind {
        ProxyKind::Shadowsocks { password, .. } => {
            let cipher = caps.ss_cipher.as_deref().expect("SS decision has cipher");
            let mut m = Mapping::new();
            insert(&mut m, "name", s(FRONT_PROXY_NAME));
            insert(&mut m, "type", s("ss"));
            insert(&mut m, "server", s(&front.server));
            insert(&mut m, "port", Value::from(front.port));
            insert(&mut m, "cipher", s(cipher));
            insert(&mut m, "password", s(password.expose()));
            insert(
                &mut m,
                "udp",
                Value::Bool(caps.udp.expect("SS decision has UDP policy")),
            );
            Ok(m)
        }
        ProxyKind::Vless { .. } => front_vless(front, &caps),
        // Unreachable through front_capabilities, which rejects Hysteria2
        // first; kept explicit so a future capability change cannot
        // silently re-enable Hy2 rendering.
        ProxyKind::Hysteria2 { .. } => Err(ConfigGenError::UnsupportedFront("hysteria2")),
        ProxyKind::Anytls { .. } => front_anytls(front, &caps),
        ProxyKind::Vmess { .. } => Err(ConfigGenError::UnsupportedFront("vmess")),
        ProxyKind::Trojan { .. } => Err(ConfigGenError::UnsupportedFront("trojan")),
    }
}

fn front_vless(
    front: &nextfo_core::ProxyNode,
    caps: &FrontCapabilities<'_>,
) -> Result<Mapping, ConfigGenError> {
    let ProxyKind::Vless {
        uuid,
        network: _,
        tls: _,
        skip_cert_verify,
        server_name,
        flow,
        reality,
        ws,
        grpc_service_name,
    } = &front.kind
    else {
        return Err(ConfigGenError::UnsupportedFront("vless"));
    };
    let network = caps.network.expect("VLESS decision has network").as_str();
    let tls = caps.tls;

    let mut m = Mapping::new();
    insert(&mut m, "name", s(FRONT_PROXY_NAME));
    insert(&mut m, "type", s("vless"));
    insert(&mut m, "server", s(&front.server));
    insert(&mut m, "port", Value::from(front.port));
    insert(&mut m, "uuid", s(uuid.expose()));
    insert(&mut m, "tls", Value::Bool(tls));
    insert(&mut m, "network", s(&network.to_ascii_lowercase()));
    insert(
        &mut m,
        "udp",
        Value::Bool(caps.udp.expect("VLESS decision has UDP policy")),
    );
    if let Some(skip) = skip_cert_verify {
        insert(&mut m, "skip-cert-verify", Value::Bool(*skip));
    }
    if let Some(name) = server_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        insert(&mut m, "server-name", s(name));
    }
    if let Some(flow) = flow.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        insert(&mut m, "flow", s(flow.trim()));
    }
    if let Some(reality) = reality {
        let mut opts = Mapping::new();
        insert(&mut opts, "public-key", s(reality.public_key.expose()));
        insert(&mut opts, "short-id", s(&reality.short_id));
        insert(&mut m, "reality-opts", Value::Mapping(opts));
        insert(&mut m, "tls", Value::Bool(caps.tls));
    }
    if network.eq_ignore_ascii_case("ws") {
        if let Some(ws) = ws {
            let mut opts = Mapping::new();
            insert(&mut opts, "path", s(&ws.path));
            if !ws.headers.is_empty() {
                let mut headers = Mapping::new();
                for (k, v) in &ws.headers {
                    insert(&mut headers, k, s(v));
                }
                insert(&mut opts, "headers", Value::Mapping(headers));
            }
            insert(&mut m, "ws-opts", Value::Mapping(opts));
        }
    }
    if network.eq_ignore_ascii_case("grpc") {
        if let Some(svc) = grpc_service_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let mut opts = Mapping::new();
            insert(&mut opts, "grpc-service-name", s(svc));
            insert(&mut m, "grpc-opts", Value::Mapping(opts));
        }
    }
    Ok(m)
}

fn front_anytls(
    front: &nextfo_core::ProxyNode,
    caps: &FrontCapabilities<'_>,
) -> Result<Mapping, ConfigGenError> {
    let ProxyKind::Anytls {
        password,
        sni,
        skip_cert_verify,
        alpn,
        udp: _,
    } = &front.kind
    else {
        unreachable!("front_anytls requires ProxyKind::Anytls");
    };
    let mut m = Mapping::new();
    insert(&mut m, "name", s(FRONT_PROXY_NAME));
    insert(&mut m, "type", s("anytls"));
    insert(&mut m, "server", s(&front.server));
    insert(&mut m, "port", Value::from(front.port));
    insert(&mut m, "password", s(password.expose()));
    if let Some(sni) = sni
        .as_deref()
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        insert(&mut m, "sni", s(sni));
    }
    if let Some(skip) = skip_cert_verify {
        insert(&mut m, "skip-cert-verify", Value::Bool(*skip));
    }
    if let Some(alpn) = alpn.as_ref().filter(|v| !v.is_empty()) {
        insert(
            &mut m,
            "alpn",
            Value::Sequence(alpn.iter().map(|v| s(v)).collect()),
        );
    }
    if let Some(udp) = caps.udp {
        insert(&mut m, "udp", Value::Bool(udp));
    }
    Ok(m)
}

fn insert(map: &mut Mapping, key: &str, value: Value) {
    map.insert(Value::String(key.to_string()), value);
}

fn s(value: &str) -> Value {
    Value::String(value.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nextfo_core::{
        LandingConfig, LandingSupport, NodeId, ProxyKind, ProxyNode, RealityParams, Secret,
        VlessRealityFront, VlessWsOpts,
    };
    use std::path::PathBuf;

    const LISTEN: &str = "127.0.0.1:17890";

    fn exit_fixture(name: &str) -> LandingConfig {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/exit")
            .join(name);
        nextfo_exitfile::parse_path(&path).unwrap().landing
    }

    fn ss_front_fixture() -> ProxyNode {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/sub/clash-ss-and-wireguard.yaml");
        let parsed = nextfo_sub::parse_path(&path).unwrap();
        parsed
            .nodes
            .into_iter()
            .find(|n| matches!(n.kind, ProxyKind::Shadowsocks { .. }))
            .unwrap()
    }

    fn chain(landing: LandingConfig, front: Option<ProxyNode>) -> ChainConfig {
        ChainConfig {
            landing,
            front,
            inbound: Inbound::Socks {
                listen: LISTEN.into(),
            },
        }
    }

    fn parse(text: &str) -> Value {
        serde_yaml::from_str(text).unwrap()
    }

    fn get<'a>(v: &'a Value, key: &str) -> &'a Value {
        v.get(key).unwrap_or_else(|| panic!("missing key {key}"))
    }

    fn proxies(doc: &Value) -> &Sequence {
        get(doc, "proxies").as_sequence().unwrap()
    }

    fn assert_common(doc: &Value) {
        assert_eq!(get(doc, "socks-port").as_u64(), Some(17890));
        assert_eq!(get(doc, "bind-address").as_str(), Some("127.0.0.1"));
        assert_eq!(get(doc, "allow-lan").as_bool(), Some(false));
        assert_eq!(get(doc, "mode").as_str(), Some("rule"));
        let rules = get(doc, "rules").as_sequence().unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].as_str(), Some("MATCH,nextfo-landing"));
        for absent in [
            "proxy-groups",
            "rule-providers",
            "tun",
            "external-controller",
            "dns",
        ] {
            assert!(doc.get(absent).is_none(), "unexpected key {absent}");
        }
    }

    #[test]
    fn single_hop_vless_reality() {
        let text = render_clash_rs_config(&chain(exit_fixture("vless-reality-vision.yaml"), None))
            .unwrap();
        let doc = parse(&text);
        assert_common(&doc);
        let list = proxies(&doc);
        assert_eq!(list.len(), 1);
        let p = &list[0];
        assert_eq!(get(p, "name").as_str(), Some("nextfo-landing"));
        assert_eq!(get(p, "type").as_str(), Some("vless"));
        assert_eq!(get(p, "server").as_str(), Some("203.0.113.10"));
        assert_eq!(get(p, "port").as_u64(), Some(443));
        assert_eq!(get(p, "tls").as_bool(), Some(true));
        assert_eq!(get(p, "network").as_str(), Some("tcp"));
        assert_eq!(get(p, "flow").as_str(), Some("xtls-rprx-vision"));
        assert_eq!(get(p, "server-name").as_str(), Some("example.com"));
        let reality = get(p, "reality-opts");
        assert!(reality.get("public-key").is_some());
        assert_eq!(get(reality, "short-id").as_str(), Some("aabbccdd"));
        assert!(p.get("uuid").is_some());
        assert!(p.get("connect-via").is_none());
        assert!(!text.contains("connect-via"));
    }

    #[test]
    fn single_hop_ss_aead() {
        let text =
            render_clash_rs_config(&chain(exit_fixture("ss-aead-no-checkurl.yaml"), None)).unwrap();
        let doc = parse(&text);
        assert_common(&doc);
        let list = proxies(&doc);
        assert_eq!(list.len(), 1);
        let p = &list[0];
        assert_eq!(get(p, "type").as_str(), Some("ss"));
        assert_eq!(get(p, "server").as_str(), Some("203.0.113.10"));
        assert_eq!(get(p, "port").as_u64(), Some(8388));
        assert_eq!(get(p, "cipher").as_str(), Some("aes-256-gcm"));
        assert!(p.get("password").is_some());
        assert!(p.get("plugin").is_none());
        assert!(p.get("connect-via").is_none());
    }

    #[test]
    fn two_hop_ss_front_then_reality_landing() {
        let text = render_clash_rs_config(&chain(
            exit_fixture("vless-reality-vision.yaml"),
            Some(ss_front_fixture()),
        ))
        .unwrap();
        let doc = parse(&text);
        assert_common(&doc);
        let list = proxies(&doc);
        assert_eq!(list.len(), 2);
        let front = &list[0];
        assert_eq!(get(front, "name").as_str(), Some("nextfo-front"));
        assert_eq!(get(front, "type").as_str(), Some("ss"));
        assert_eq!(get(front, "server").as_str(), Some("203.0.113.20"));
        assert_eq!(get(front, "cipher").as_str(), Some("aes-256-gcm"));
        assert!(front.get("connect-via").is_none());
        let landing = &list[1];
        assert_eq!(get(landing, "type").as_str(), Some("vless"));
        assert_eq!(get(landing, "connect-via").as_str(), Some("nextfo-front"));
        assert!(!text.contains("dialer-proxy"));
        assert!(!text.contains("client-fingerprint"));
    }

    fn assert_no_unsupported_tun_keys(text: &str) {
        for banned in [
            "auto-route",
            "strict-route",
            "stack:",
            "so-mark",
            "route-table",
            "gateway-v6",
            "inet4-address",
            "inet6-address",
            "endpoint-independent-nat",
        ] {
            assert!(
                !text.contains(banned),
                "unsupported or no-op tun field emitted: {banned}"
            );
        }
    }

    #[test]
    fn tun_runtime_values_are_validated() {
        // C-21: zero DNS port and SOCKS+runtime are refused, and the
        // landing flow is written trimmed.
        let mut c = chain(exit_fixture("vless-reality-vision.yaml"), None);
        c.inbound = Inbound::tun_default();
        assert_eq!(
            render_with_tun_runtime(&c, Some(("Ethernet", 0))),
            Err(ConfigGenError::InvalidTunRuntime)
        );
        assert_eq!(
            render_with_tun_runtime(&c, Some(("  ", 49152))),
            Err(ConfigGenError::InvalidOutboundInterface)
        );
        let socks = chain(exit_fixture("vless-reality-vision.yaml"), None);
        assert_eq!(
            render_with_tun_runtime(&socks, Some(("Ethernet", 49152))),
            Err(ConfigGenError::InvalidTunRuntime)
        );
        if let LandingParams::VlessReality { flow, .. } = &mut c.landing.params {
            *flow = format!(" {DEFAULT_VLESS_FLOW} ");
        }
        let text = render_with_tun_runtime(&c, Some(("Ethernet", 49152))).unwrap();
        let doc = parse(&text);
        let proxies = doc["proxies"].as_sequence().unwrap();
        assert_eq!(get(&proxies[0], "flow").as_str(), Some(DEFAULT_VLESS_FLOW));
    }

    #[test]
    fn tun_adapter_name_matches_device_id() {
        assert_eq!(TUN_DEVICE_ID, format!("dev://{TUN_ADAPTER_NAME}"));
    }

    #[test]
    fn tun_profile_emits_supported_windows_fields_and_udp_policy() {
        let mut c = chain(exit_fixture("vless-reality-vision.yaml"), None);
        c.inbound = Inbound::tun_default();
        let text = render_with_tun_runtime(&c, Some(("以太网", 49152))).unwrap();
        let doc = parse(&text);
        assert_eq!(get(&doc, "interface").as_str(), Some("以太网"));
        assert_eq!(
            get(get(&doc, "dns"), "listen").as_str(),
            Some("127.0.0.1:49152")
        );
        assert_eq!(get(&doc, "socks-port").as_u64(), Some(17890));
        assert_eq!(get(&doc, "bind-address").as_str(), Some("127.0.0.1"));
        assert_eq!(get(&doc, "ipv6").as_bool(), Some(false));
        let tun = get(&doc, "tun");
        assert_eq!(get(tun, "enable").as_bool(), Some(true));
        assert_eq!(get(tun, "device-id").as_str(), Some(TUN_DEVICE_ID));
        assert_eq!(get(tun, "gateway").as_str(), Some(TUN_GATEWAY));
        assert_eq!(get(tun, "route-all").as_bool(), Some(true));
        assert_eq!(get(tun, "dns-hijack").as_bool(), Some(true));
        assert_eq!(get(tun, "mtu").as_u64(), Some(u64::from(TUN_MTU)));
        assert!(tun.get(Value::String("gateway-v6".into())).is_none());
        let dns = get(&doc, "dns");
        assert_eq!(get(dns, "enable").as_bool(), Some(true));
        assert_eq!(get(dns, "ipv6").as_bool(), Some(false));
        assert_eq!(get(dns, "enhanced-mode").as_str(), Some("fake-ip"));
        assert_eq!(get(dns, "fake-ip-range").as_str(), Some("198.19.0.1/16"));
        // G-21: no LAN fake-ip filter, no plaintext default resolver.
        assert!(dns.get(Value::String("fake-ip-filter".into())).is_none());
        assert!(dns
            .get(Value::String("default-nameserver".into()))
            .is_none());
        assert_eq!(get(dns, "respect-rules").as_bool(), Some(true));
        let rules = get(&doc, "rules").as_sequence().unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(
            rules[0].as_str(),
            Some("MATCH,nextfo-landing,interface=以太网")
        );
        assert_no_unsupported_tun_keys(&text);
        // Allowed addresses only: loopback, documentation landing, TUN net, public DNS anycast.
        assert!(text.contains("203.0.113.10"));
        assert!(text.contains("198.18.0.1/24"));
        assert!(text.contains("1.1.1.1"));
        assert!(!text.contains("auto-route"));
    }

    #[test]
    fn runtime_rule_binding_preserves_space_and_unicode_aliases_and_targets() {
        let mut chain = chain(exit_fixture("vless-reality-vision.yaml"), None);
        chain.inbound = Inbound::tun_default();
        for interface in ["以太网", "Ethernet 2", "网卡 家庭"] {
            let doc = parse(&render_with_tun_runtime(&chain, Some((interface, 49152))).unwrap());
            let rules = get(&doc, "rules").as_sequence().unwrap();
            assert_eq!(rules.len(), 1);
            assert_eq!(
                rules[0].as_str().unwrap(),
                format!("MATCH,nextfo-landing,interface={interface}")
            );
        }
        // P1-26: no entry point renders an unbound TUN profile. The
        // public SOCKS entry and a runtime-less TUN render both refuse
        // instead of defaulting the interface/DNS port.
        assert_eq!(
            render_clash_rs_config(&chain),
            Err(ConfigGenError::InvalidTunRuntime)
        );
        assert_eq!(
            render_with_tun_runtime(&chain, None),
            Err(ConfigGenError::InvalidTunRuntime)
        );
    }

    #[test]
    fn runtime_rule_binding_refuses_delimiters_controls_and_trimmed_aliases() {
        let mut chain = chain(exit_fixture("vless-reality-vision.yaml"), None);
        chain.inbound = Inbound::tun_default();
        for interface in [
            "",
            " ",
            " Ethernet",
            "Ethernet ",
            "Ethernet,interface=other",
            "Ethernet\r\nMATCH,DIRECT",
            "Ethernet\t2",
            "Ethernet(foo",
            "Ethernet)",
        ] {
            assert_eq!(
                render_with_tun_runtime(&chain, Some((interface, 49152))),
                Err(ConfigGenError::InvalidOutboundInterface)
            );
        }
        assert!(!ConfigGenError::InvalidOutboundInterface
            .to_string()
            .contains("Ethernet"));
    }

    #[test]
    fn socks_profile_still_has_no_tun_or_dns() {
        let text = render_clash_rs_config(&chain(exit_fixture("vless-reality-vision.yaml"), None))
            .unwrap();
        let doc = parse(&text);
        assert_common(&doc);
        assert_no_unsupported_tun_keys(&text);
    }

    #[test]
    fn rejects_non_loopback_or_bad_listen() {
        for (listen, expected) in [
            ("0.0.0.0:17890", ConfigGenError::ListenNotLoopback),
            ("203.0.113.5:17890", ConfigGenError::ListenNotLoopback),
            ("[::1]:17890", ConfigGenError::ListenNotLoopback),
            ("127.0.0.1", ConfigGenError::InvalidListen),
            ("127.0.0.1:0", ConfigGenError::InvalidListen),
            ("localhost:17890", ConfigGenError::InvalidListen),
        ] {
            let mut c = chain(exit_fixture("vless-reality-vision.yaml"), None);
            c.inbound = Inbound::Socks {
                listen: listen.into(),
            };
            assert_eq!(
                render_clash_rs_config(&c).unwrap_err(),
                expected,
                "{listen}"
            );
        }
    }

    #[test]
    fn rejects_hysteria2_landing() {
        let landing = exit_fixture("hysteria2.yaml");
        assert!(!landing.enabled_for_connect());
        assert_eq!(
            render_clash_rs_config(&chain(landing, None)).unwrap_err(),
            ConfigGenError::LandingNotConnectReady
        );
    }

    #[test]
    fn rejects_non_vision_landing_flow() {
        // Exit-file parsing rejects this first; the generator must also
        // refuse a directly constructed landing with a foreign flow.
        let mut landing = exit_fixture("vless-reality-vision.yaml");
        if let LandingParams::VlessReality { flow, .. } = &mut landing.params {
            *flow = "xtls-rprx-origin".into();
        } else {
            panic!("expected vless-reality fixture");
        }
        assert_eq!(
            render_clash_rs_config(&chain(landing, None)).unwrap_err(),
            ConfigGenError::UnsupportedLandingFlow("xtls-rprx-origin".into())
        );
    }

    fn vless_front(
        network: &str,
        tls: bool,
        reality: bool,
        ws_path: Option<&str>,
        grpc: Option<&str>,
    ) -> ProxyNode {
        use std::collections::BTreeMap;
        ProxyNode {
            id: NodeId::from_hex("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            name: "vless-front".into(),
            server: "203.0.113.30".into(),
            port: 443,
            kind: ProxyKind::Vless {
                uuid: Secret::new("00000000-0000-4000-8000-000000000003"),
                network: network.into(),
                tls,
                skip_cert_verify: None,
                server_name: Some("example.com".into()),
                flow: reality.then(|| "xtls-rprx-vision".into()),
                reality: reality.then(|| VlessRealityFront {
                    public_key: Secret::new("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
                    short_id: "aabbccdd".into(),
                }),
                ws: ws_path.map(|path| VlessWsOpts {
                    path: path.into(),
                    headers: {
                        let mut h = BTreeMap::new();
                        h.insert("Host".into(), "example.com".into());
                        h
                    },
                }),
                grpc_service_name: grpc.map(ToOwned::to_owned),
            },
        }
    }

    fn hy2_front() -> ProxyNode {
        ProxyNode {
            id: NodeId::from_hex("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
            name: "hy2-front".into(),
            server: "203.0.113.40".into(),
            port: 443,
            kind: ProxyKind::hysteria2(
                Secret::new("example-password-not-real"),
                Some("example.com".into()),
            ),
        }
    }

    fn assert_chain_connect_via_on_landing_only(text: &str, front_type: &str) {
        assert!(!text.contains("client-fingerprint"));
        assert!(!text.contains("dialer-proxy"));
        let doc = parse(text);
        assert_common(&doc);
        let list = proxies(&doc);
        assert_eq!(list.len(), 2);
        let front = &list[0];
        assert_eq!(get(front, "name").as_str(), Some("nextfo-front"));
        assert_eq!(get(front, "type").as_str(), Some(front_type));
        assert!(
            front.get("connect-via").is_none(),
            "connect-via must not be on the front"
        );
        let landing = &list[1];
        assert_eq!(get(landing, "type").as_str(), Some("vless"));
        assert_eq!(get(landing, "connect-via").as_str(), Some("nextfo-front"));
    }

    #[test]
    fn two_hop_vless_tcp_tls_front_then_reality_landing() {
        let text = render_clash_rs_config(&chain(
            exit_fixture("vless-reality-vision.yaml"),
            Some(vless_front("tcp", true, false, None, None)),
        ))
        .unwrap();
        assert_chain_connect_via_on_landing_only(&text, "vless");
        let parsed = parse(&text);
        let front = &proxies(&parsed)[0];
        assert_eq!(get(front, "tls").as_bool(), Some(true));
        assert_eq!(get(front, "network").as_str(), Some("tcp"));
        assert!(front.get("reality-opts").is_none());
        assert_eq!(get(front, "server-name").as_str(), Some("example.com"));
        assert_eq!(get(front, "server").as_str(), Some("203.0.113.30"));
    }

    #[test]
    fn two_hop_vless_tcp_reality_front_then_reality_landing() {
        let text = render_clash_rs_config(&chain(
            exit_fixture("vless-reality-vision.yaml"),
            Some(vless_front("tcp", false, true, None, None)),
        ))
        .unwrap();
        assert_chain_connect_via_on_landing_only(&text, "vless");
        let parsed = parse(&text);
        let front = &proxies(&parsed)[0];
        assert_eq!(get(front, "tls").as_bool(), Some(true));
        assert_eq!(get(front, "network").as_str(), Some("tcp"));
        assert_eq!(get(front, "flow").as_str(), Some("xtls-rprx-vision"));
        let opts = get(front, "reality-opts");
        assert!(opts.get("public-key").is_some());
        assert_eq!(get(opts, "short-id").as_str(), Some("aabbccdd"));
    }

    #[test]
    fn two_hop_vless_ws_tls_front_then_reality_landing() {
        let text = render_clash_rs_config(&chain(
            exit_fixture("vless-reality-vision.yaml"),
            Some(vless_front("ws", true, false, Some("/vless-ws"), None)),
        ))
        .unwrap();
        assert_chain_connect_via_on_landing_only(&text, "vless");
        let parsed = parse(&text);
        let front = &proxies(&parsed)[0];
        assert_eq!(get(front, "network").as_str(), Some("ws"));
        let ws = get(front, "ws-opts");
        assert_eq!(get(ws, "path").as_str(), Some("/vless-ws"));
        assert_eq!(
            get(get(ws, "headers"), "Host").as_str(),
            Some("example.com")
        );
    }

    #[test]
    fn two_hop_vless_grpc_tls_front_then_reality_landing() {
        let text = render_clash_rs_config(&chain(
            exit_fixture("vless-reality-vision.yaml"),
            Some(vless_front("grpc", true, false, None, Some("tun"))),
        ))
        .unwrap();
        assert_chain_connect_via_on_landing_only(&text, "vless");
        let parsed = parse(&text);
        let front = &proxies(&parsed)[0];
        assert_eq!(get(front, "network").as_str(), Some("grpc"));
        assert_eq!(
            get(get(front, "grpc-opts"), "grpc-service-name").as_str(),
            Some("tun")
        );
    }

    #[test]
    fn rejects_hysteria2_front() {
        // The pinned clash-rs build cannot relay TCP through Hysteria2,
        // so a Hy2 front must fail rendering instead of producing a
        // profile whose chain silently degrades. Parsing the node is
        // unaffected; only front use is rejected.
        let err = render_clash_rs_config(&chain(
            exit_fixture("vless-reality-vision.yaml"),
            Some(hy2_front()),
        ))
        .unwrap_err();
        assert_eq!(err, ConfigGenError::UnsupportedFront("hysteria2"));
    }

    fn anytls_front(name: &str) -> ProxyNode {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/sub/clash-anytls-fronts.yaml");
        let parsed = nextfo_sub::parse_path(&path).unwrap();
        parsed
            .nodes
            .into_iter()
            .find(|n| n.name == name)
            .unwrap_or_else(|| panic!("missing fixture front {name}"))
    }

    #[test]
    fn two_hop_anytls_front_then_reality_landing() {
        let text = render_clash_rs_config(&chain(
            exit_fixture("vless-reality-vision.yaml"),
            Some(anytls_front("anytls-plain")),
        ))
        .unwrap();
        assert_chain_connect_via_on_landing_only(&text, "anytls");
        let doc = parse(&text);
        let front = &proxies(&doc)[0];
        assert_eq!(get(front, "sni").as_str(), Some("example.com"));
        assert!(front.get("skip-cert-verify").is_none());
        assert!(front.get("alpn").is_none());
        // Front UDP is always written as false, even when the stored
        // node sets no udp flag.
        assert_eq!(get(front, "udp").as_bool(), Some(false));
        assert!(front.get("connect-via").is_none());
        assert_eq!(get(front, "server").as_str(), Some("203.0.113.50"));
        assert!(!text.contains("fingerprint"));
        assert!(!text.contains("idle-session"));
        assert_eq!(CLASH_RS_TAG, "v0.11.0");
        assert_eq!(CLASH_RS_COMMIT, "e9820d3b296c9a2db4419c90b31080a1b8fc5561");
    }

    #[test]
    fn two_hop_anytls_front_then_ss_landing() {
        let text = render_clash_rs_config(&chain(
            exit_fixture("ss-aead-no-checkurl.yaml"),
            Some(anytls_front("anytls-full")),
        ))
        .unwrap();
        assert!(!text.contains("client-fingerprint"));
        assert!(!text.contains("dialer-proxy"));
        assert!(!text.contains("fingerprint"));
        assert!(!text.contains("idle-session"));
        let doc = parse(&text);
        assert_common(&doc);
        let list = proxies(&doc);
        assert_eq!(list.len(), 2);
        let front = &list[0];
        assert_eq!(get(front, "name").as_str(), Some("nextfo-front"));
        assert_eq!(get(front, "type").as_str(), Some("anytls"));
        assert_eq!(get(front, "skip-cert-verify").as_bool(), Some(true));
        // Stored `udp: true` is clamped to false at the capability
        // decision: the front never relays UDP.
        assert_eq!(get(front, "udp").as_bool(), Some(false));
        let alpn = get(front, "alpn").as_sequence().unwrap();
        assert_eq!(
            alpn.iter().map(|v| v.as_str().unwrap()).collect::<Vec<_>>(),
            ["h2", "http/1.1"]
        );
        assert!(front.get("connect-via").is_none());
        let landing = &list[1];
        assert_eq!(get(landing, "type").as_str(), Some("ss"));
        assert_eq!(get(landing, "connect-via").as_str(), Some("nextfo-front"));
        assert_eq!(get(landing, "cipher").as_str(), Some("aes-256-gcm"));
    }

    #[test]
    fn anytls_ignored_source_fields_are_not_emitted() {
        let text = render_clash_rs_config(&chain(
            exit_fixture("vless-reality-vision.yaml"),
            Some(anytls_front("anytls-ignored-fields")),
        ))
        .unwrap();
        assert_chain_connect_via_on_landing_only(&text, "anytls");
        assert!(!text.contains("fingerprint"));
        assert!(!text.contains("idle-session-check-interval"));
        assert!(!text.contains("idle-session-timeout"));
        assert!(!text.contains("min-idle-session"));
        assert!(!text.contains("tls-cert"));
        assert!(!text.contains("tls-key"));
    }

    #[test]
    fn rejects_unsupported_front_kinds() {
        let base = ss_front_fixture();
        for (kind, label) in [
            (
                ProxyKind::Vless {
                    uuid: Secret::new("00000000-0000-4000-8000-000000000003"),
                    network: "tcp".into(),
                    tls: false,
                    skip_cert_verify: None,
                    server_name: None,
                    flow: None,
                    reality: None,
                    ws: None,
                    grpc_service_name: None,
                },
                "vless",
            ),
            (
                ProxyKind::Vmess {
                    uuid: Secret::new("00000000-0000-4000-8000-000000000004"),
                },
                "vmess",
            ),
            (
                ProxyKind::Trojan {
                    password: Secret::new("example-password-not-real"),
                },
                "trojan",
            ),
            (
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
                "hysteria2",
            ),
        ] {
            let mut front = base.clone();
            front.kind = kind;
            let err = render_clash_rs_config(&chain(
                exit_fixture("vless-reality-vision.yaml"),
                Some(front),
            ))
            .unwrap_err();
            assert_eq!(err, ConfigGenError::UnsupportedFront(label));
        }
    }

    #[test]
    fn rejects_unsupported_front_cipher() {
        let front = ProxyNode {
            id: NodeId::from_hex("00000000000000000000000000000000"),
            name: "legacy".into(),
            server: "203.0.113.21".into(),
            port: 8388,
            kind: ProxyKind::Shadowsocks {
                method: "rc4-md5".into(),
                password: Secret::new("example-password-not-real"),
            },
        };
        assert_eq!(
            render_clash_rs_config(&chain(
                exit_fixture("vless-reality-vision.yaml"),
                Some(front)
            ))
            .unwrap_err(),
            ConfigGenError::UnsupportedFrontCipher
        );
    }

    #[test]
    fn output_uses_only_fixture_addresses() {
        let text = render_clash_rs_config(&chain(
            exit_fixture("vless-reality-vision.yaml"),
            Some(ss_front_fixture()),
        ))
        .unwrap();
        let doc = parse(&text);
        for p in proxies(&doc) {
            let server = get(p, "server").as_str().unwrap();
            assert!(
                server.starts_with("203.0.113.") || server.ends_with("example.com"),
                "non-fixture server address"
            );
        }
        let landing = &proxies(&doc)[1];
        assert_eq!(get(landing, "server-name").as_str(), Some("example.com"));
    }

    #[test]
    fn rendered_landing_from_struct_matches_fixture_shape() {
        // Built directly (not from a fixture file) to cover the default flow path.
        let landing = LandingConfig {
            name: "inline".into(),
            server: "2001:db8::20".into(),
            port: 443,
            params: LandingParams::VlessReality {
                uuid: Secret::new("00000000-0000-4000-8000-000000000005"),
                flow: nextfo_core::DEFAULT_VLESS_FLOW.into(),
                reality: RealityParams {
                    public_key: Secret::new("BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"),
                    short_id: "01".into(),
                    server_name: "example.com".into(),
                },
            },
            support: LandingSupport::ConnectReady,
        };
        let text = render_clash_rs_config(&chain(landing, None)).unwrap();
        let doc = parse(&text);
        let p = &proxies(&doc)[0];
        assert_eq!(get(p, "server").as_str(), Some("2001:db8::20"));
        assert_eq!(get(p, "flow").as_str(), Some("xtls-rprx-vision"));
    }
}
