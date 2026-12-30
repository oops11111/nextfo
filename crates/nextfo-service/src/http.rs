//! HTTP rules for the service (M5 PR-e2), platform-independent.
//!
//! The service makes exactly two kinds of HTTP request, both through
//! [`crate::service_session::SessionHost::http_get`] (WinHTTP on Windows,
//! a fake in default/offline tests; a separately acknowledged, ignored Windows
//! subscription test can use fixed public HTTPS fixtures):
//!
//! - `update_subscription`: GET of the caller's front subscription URL
//!   (https only);
//! - the egress probe: GET of the landing's `check_url` (http or https),
//!   only while the session runs behind the Nextfo block.
//!
//! Neither opens a WFP permit, and neither uses a proxy: the request
//! follows the routing table (the tunnel while a session runs).
//!
//! Every error is a [`FetchError`] with a fixed text: never the URL, host,
//! response body, or an address.

use std::net::IpAddr;

use crate::protocol::{CountryCode, EgressCheck};

/// Largest egress probe answer read.
pub const MAX_PROBE_BYTES: usize = 64 * 1024;

/// Longest URL accepted.
pub const MAX_URL_LEN: usize = 2048;

/// Why a request failed. `Display` is a fixed text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FetchError {
    /// Not a URL we accept (syntax, user info, control characters, length).
    InvalidUrl,
    /// Not https (subscriptions must use https).
    NotHttps,
    /// Name resolution, connect, TLS, or timeout.
    Network,
    /// The server answered with a non-200 status.
    HttpStatus(u16),
    /// The answer is larger than allowed.
    TooLarge,
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::InvalidUrl => f.write_str("the URL is not valid"),
            FetchError::NotHttps => f.write_str("the URL must use https"),
            FetchError::Network => f.write_str("network error (resolve, connect, TLS or timeout)"),
            FetchError::HttpStatus(c) => write!(f, "the server answered HTTP {c}"),
            FetchError::TooLarge => f.write_str("the answer is too large"),
        }
    }
}

/// A URL split for WinHTTP.
#[derive(Clone, PartialEq, Eq)]
pub struct UrlParts {
    /// https.
    pub secure: bool,
    /// Host name or address (IPv6 without brackets).
    pub host: String,
    /// Port (default 443 / 80).
    pub port: u16,
    /// Path and query, starting with `/` (fragment dropped).
    pub path: String,
}

impl std::fmt::Debug for UrlParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UrlParts(***)")
    }
}

impl UrlParts {
    fn clear_sensitive(&mut self) {
        nextfo_core::secret::zero_string(&mut self.host);
        nextfo_core::secret::zero_string(&mut self.path);
    }
}

impl Drop for UrlParts {
    fn drop(&mut self) {
        self.clear_sensitive();
    }
}

/// Splits `url`. Accepts `http` / `https` only, no user info, a host of
/// letters, digits, `.`, `-` (or a bracketed IPv6 literal), an optional
/// port, and no whitespace or control characters anywhere.
pub fn parse_url(url: &str) -> Result<UrlParts, FetchError> {
    if url.len() > MAX_URL_LEN || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(FetchError::InvalidUrl);
    }
    let (scheme, rest) = url.split_once("://").ok_or(FetchError::InvalidUrl)?;
    let secure = scheme.eq_ignore_ascii_case("https");
    if !secure && !scheme.eq_ignore_ascii_case("http") {
        return Err(FetchError::InvalidUrl);
    }
    // Keep all fields borrowed until the authority and port pass validation.
    let rest = rest.split('#').next().unwrap_or_default();
    let (authority, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    if authority.is_empty() || authority.contains('@') {
        return Err(FetchError::InvalidUrl);
    }
    let (host, port) = if let Some(after) = authority.strip_prefix('[') {
        let (h, tail) = after.split_once(']').ok_or(FetchError::InvalidUrl)?;
        h.parse::<std::net::Ipv6Addr>()
            .map_err(|_| FetchError::InvalidUrl)?;
        let port = match tail {
            "" => None,
            t => Some(t.strip_prefix(':').ok_or(FetchError::InvalidUrl)?),
        };
        (h, port)
    } else {
        let (h, p) = match authority.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        };
        let ok = !h.is_empty()
            && h.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
        if !ok {
            return Err(FetchError::InvalidUrl);
        }
        (h, p)
    };
    let port = match port {
        None => {
            if secure {
                443
            } else {
                80
            }
        }
        Some(p) => match p.parse::<u16>() {
            Ok(n) if n > 0 => n,
            _ => return Err(FetchError::InvalidUrl),
        },
    };
    let host = if authority.starts_with('[') {
        host.to_owned()
    } else {
        host.to_ascii_lowercase()
    };
    let path = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("/{path}")
    };
    Ok(UrlParts {
        secure,
        host,
        port,
        path,
    })
}

/// A subscription URL: [`parse_url`] plus https, and no non-global host:
/// the service fetches this URL as LocalSystem on a standard user's word,
/// so loopback/private/link-local literals and local names are refused
/// (S-44). Host names are checked again after resolution by
/// [`ensure_resolved_host_global`].
pub fn validate_subscription_url(url: &str) -> Result<UrlParts, FetchError> {
    let parts = parse_url(url)?;
    if !parts.secure {
        return Err(FetchError::NotHttps);
    }
    if host_is_local_name(&parts.host) {
        return Err(FetchError::InvalidUrl);
    }
    if let Ok(ip) = parts.host.parse::<IpAddr>() {
        if !is_global_ip(ip) {
            return Err(FetchError::InvalidUrl);
        }
    }
    Ok(parts)
}

/// `localhost` and mDNS/local suffixes never name a public subscription.
fn host_is_local_name(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local")
}

/// True only for a globally routable unicast address. Documentation,
/// benchmarking, CGNAT, private, loopback, link-local, multicast and
/// reserved ranges are all refused.
pub fn is_global_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(a) => {
            let [x, y, z, _] = a.octets();
            !(x == 0
                || x == 10
                || x == 127
                || (x == 100 && (64..128).contains(&y))
                || (x == 169 && y == 254)
                || (x == 172 && (16..32).contains(&y))
                || (x == 192 && y == 0 && z == 0)
                || (x == 192 && y == 0 && z == 2)
                || (x == 192 && y == 88 && z == 99)
                || (x == 192 && y == 168)
                || (x == 198 && (18..20).contains(&y))
                || (x == 198 && y == 51 && z == 100)
                || (x == 203 && y == 0 && z == 113)
                || x >= 240)
        }
        IpAddr::V6(a) => {
            let seg = a.segments();
            !(a.is_loopback()
                || a.is_unspecified()
                || a.is_multicast()
                || (seg[0] & 0xfe00) == 0xfc00
                || (seg[0] & 0xffc0) == 0xfe80
                || (seg[0] == 0x2001 && seg[1] == 0x0db8))
        }
    }
}

/// Resolves `host` and refuses unless every answer is global (S-44).
/// Residual TOCTOU: WinHTTP resolves again when connecting, so a name
/// whose answers change between the two resolutions (DNS rebinding with
/// a near-zero TTL) can still reach a private address. Closing that
/// needs connecting to the checked address with the name kept for TLS,
/// which WinHTTP does not offer here; the check still stops the plain
/// private-hostname case and every literal.
pub fn ensure_resolved_host_global(host: &str, port: u16) -> Result<(), FetchError> {
    use std::net::ToSocketAddrs;
    let mut addrs = (host, port)
        .to_socket_addrs()
        .map_err(|_| FetchError::Network)?
        .peekable();
    if addrs.peek().is_none() || !addrs.all(|a| is_global_ip(a.ip())) {
        return Err(FetchError::InvalidUrl);
    }
    Ok(())
}

/// Reads an address and a country code from a check URL answer: plain text
/// (`203.0.113.9`) or a JSON object with `ip` / `query` / `origin` and
/// `country_code` / `countryCode` / `country` (two letters only).
pub fn parse_probe_answer(body: &[u8]) -> (Option<IpAddr>, Option<CountryCode>) {
    let Ok(text) = std::str::from_utf8(body) else {
        return (None, None);
    };
    let text = text.trim();
    if let Ok(ip) = text.parse::<IpAddr>() {
        return (Some(ip), None);
    }
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(text) else {
        return (None, None);
    };
    let ip = ["ip", "query", "origin"]
        .iter()
        .filter_map(|k| map.get(*k).and_then(|v| v.as_str()))
        .find_map(|v| v.trim().parse::<IpAddr>().ok());
    let country = ["country_code", "countryCode", "country"]
        .iter()
        .filter_map(|k| map.get(*k).and_then(|v| v.as_str()))
        .find_map(CountryCode::parse);
    (ip, country)
}

/// Compares the probe answer with the landing's addresses. Only enums and
/// the country code leave this function.
pub fn classify_egress(body: &[u8], landing: &[IpAddr]) -> (EgressCheck, Option<CountryCode>) {
    use nextfo_dataplane::clashrs_config::is_fake_ip;
    let (ip, country) = parse_probe_answer(body);
    let mut real = landing
        .iter()
        .copied()
        .filter(|ip| !is_fake_ip(*ip))
        .peekable();
    let result = match ip {
        None => EgressCheck::Unrecognized,
        Some(ip) if is_fake_ip(ip) => return (EgressCheck::Unverified, None),
        Some(_) if real.peek().is_none() => EgressCheck::Unverified,
        Some(ip) if real.any(|l| same_ip(l, ip)) => EgressCheck::MatchesLanding,
        Some(_) => EgressCheck::DiffersFromLanding,
    };
    (result, country)
}

fn same_ip(a: IpAddr, b: IpAddr) -> bool {
    a.to_canonical() == b.to_canonical()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_parts_debug_is_opaque_for_host_path_and_query() {
        let parts =
            parse_url("https://private.invalid:43127/private-path?token=private-token").unwrap();
        assert_eq!(format!("{parts:?}"), "UrlParts(***)");
        assert_eq!(format!("{parts:#?}"), "UrlParts(***)");
        let mut copy = parts.clone();
        assert_eq!(copy, parts);
        copy.clear_sensitive();
        assert!(copy.host.is_empty() && copy.path.is_empty());
        assert!(!parts.host.is_empty() && !parts.path.is_empty());
    }

    #[test]
    fn urls_are_split_strictly() {
        let ipv6 = parse_url("HtTpS://[2001:DB8::A]:443?#fragment").unwrap();
        assert!(ipv6.secure);
        assert_eq!(ipv6.host, "2001:DB8::A");
        assert_eq!(ipv6.path, "/?");
        assert_eq!(
            parse_url("https://Sub.Example.com/api/v1?token=x#frag").unwrap(),
            UrlParts {
                secure: true,
                host: "sub.example.com".into(),
                port: 443,
                path: "/api/v1?token=x".into(),
            }
        );
        assert_eq!(
            parse_url("http://203.0.113.9:8080").unwrap(),
            UrlParts {
                secure: false,
                host: "203.0.113.9".into(),
                port: 8080,
                path: "/".into(),
            }
        );
        assert_eq!(
            parse_url("https://[2001:db8::1]/x").unwrap().host,
            "2001:db8::1"
        );
        assert_eq!(parse_url("https://example.com?t=1").unwrap().path, "/?t=1");
        for bad in [
            "",
            "example.com/x",
            "ftp://example.com/",
            "https://user:pw@example.com/",
            "https:///x",
            "https://exa mple.com/",
            "https://example.com/\nx",
            "https://example.com:0/",
            "https://example.com:99999/",
            "https://[2001:db8::1/",
            "https://ex_ample.com/",
        ] {
            assert!(parse_url(bad).is_err(), "{bad}");
        }
        assert!(parse_url(&format!("https://example.com/{}", "a".repeat(MAX_URL_LEN))).is_err());
    }

    #[test]
    fn subscriptions_need_https() {
        assert_eq!(
            validate_subscription_url("http://sub.example.com/x"),
            Err(FetchError::NotHttps)
        );
        assert!(validate_subscription_url("https://sub.example.com/x").is_ok());
    }

    #[test]
    fn subscription_hosts_must_be_global() {
        for bad in [
            "https://127.0.0.1/x",
            "https://10.0.0.5/x",
            "https://192.168.1.1/x",
            "https://169.254.169.254/latest/meta-data",
            "https://198.18.0.1/x",
            "https://198.19.255.254/x",
            "https://[::1]/x",
            "https://[fd00::1]/x",
            "https://[fe80::1]/x",
            "https://[::ffff:127.0.0.1]/x",
            "https://localhost/x",
            "https://nas.local/x",
            "https://a.localhost/x",
        ] {
            assert_eq!(
                validate_subscription_url(bad),
                Err(FetchError::InvalidUrl),
                "{bad}"
            );
        }
        assert!(validate_subscription_url("https://8.8.8.8/x").is_ok());
        assert!(validate_subscription_url("https://sub.example.com/x").is_ok());
        assert!(!is_global_ip("100.64.0.1".parse().unwrap()));
        assert!(!is_global_ip("198.18.0.1".parse().unwrap()));
        assert!(is_global_ip("203.0.114.1".parse().unwrap()));
        assert_eq!(
            ensure_resolved_host_global("127.0.0.1", 443),
            Err(FetchError::InvalidUrl)
        );
        assert!(ensure_resolved_host_global("8.8.8.8", 443).is_ok());
    }

    #[test]
    fn fetch_errors_never_carry_the_url() {
        for e in [
            FetchError::InvalidUrl,
            FetchError::NotHttps,
            FetchError::Network,
            FetchError::HttpStatus(403),
            FetchError::TooLarge,
        ] {
            let t = e.to_string();
            assert!(!t.contains("://") && !t.contains("example"), "{t}");
        }
    }

    #[test]
    fn synthetic_landing_is_not_proof_of_different_exit() {
        let fake = "198.19.0.9".parse().unwrap();
        let mapped = "::ffff:198.19.255.254".parse().unwrap();
        let v4 = "192.0.2.10".parse().unwrap();
        let v6 = "2001:db8::10".parse().unwrap();
        let check = |body, list: &[IpAddr]| classify_egress(body, list).0;
        assert_eq!(
            check(b"192.0.2.10", &[fake, mapped]),
            EgressCheck::Unverified
        );
        assert_eq!(check(b"198.19.0.9", &[fake, v4]), EgressCheck::Unverified);
        assert_eq!(
            check(b"192.0.2.10", &[mapped, v4]),
            EgressCheck::MatchesLanding
        );
        assert_eq!(
            check(b"2001:db8::10", &[fake, v6]),
            EgressCheck::MatchesLanding
        );
        assert_eq!(
            check(b"192.0.2.11", &[fake, v4]),
            EgressCheck::DiffersFromLanding
        );
    }

    #[test]
    fn probe_answers_are_classified_without_addresses() {
        let landing: Vec<IpAddr> = vec!["203.0.113.10".parse().unwrap()];
        assert_eq!(
            classify_egress(b"203.0.113.10\n", &landing),
            (EgressCheck::MatchesLanding, None)
        );
        assert_eq!(
            classify_egress(b"::ffff:203.0.113.10", &landing),
            (EgressCheck::MatchesLanding, None)
        );
        assert_eq!(
            classify_egress(br#"{"ip":"203.0.113.77","country_code":"jp"}"#, &landing),
            (EgressCheck::DiffersFromLanding, CountryCode::parse("JP"))
        );
        assert_eq!(
            classify_egress(br#"{"query":"203.0.113.10","countryCode":"DE"}"#, &landing),
            (EgressCheck::MatchesLanding, CountryCode::parse("DE"))
        );
        assert_eq!(
            classify_egress(br#"{"country":"Germany"}"#, &landing),
            (EgressCheck::Unrecognized, None)
        );
        assert_eq!(
            classify_egress(b"<html>hello</html>", &landing),
            (EgressCheck::Unrecognized, None)
        );
        assert_eq!(
            classify_egress(b"2001:db8::5", &[]),
            (EgressCheck::Unverified, None)
        );
        assert_eq!(
            classify_egress(&[0xff, 0xfe], &landing).0,
            EgressCheck::Unrecognized
        );
    }
}
