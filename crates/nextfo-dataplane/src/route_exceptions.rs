//! Route-exception list for Windows TUN.
//!
//! Public IPv4 is steered into TUN by clash-rs `route-all` (split default
//! `0.0.0.0/1` and `128.0.0.0/1`). More-specific routes must keep the
//! landing (and the front, when two-hop) on the physical NIC, otherwise the
//! chain loops. The current physical NIC subnet is also recorded so LAN and
//! DHCP stay off-TUN.
//!
//! This module is platform-independent and never performs I/O. Callers
//! resolve domain names *before* TUN is up and pass the addresses in.

use std::net::IpAddr;

/// Why a destination is kept off the TUN adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExceptionKind {
    /// Landing (VPS) address, taken from the exit file or resolved from it.
    Landing,
    /// Front-hop address, only present when a front was explicitly selected.
    Front,
    /// Current physical NIC subnet (covers LAN and typically DHCP).
    Lan,
}

/// One bypass prefix that must be routed via the physical NIC.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct RouteException {
    /// Network address (host bits should already be masked).
    pub addr: IpAddr,
    /// Prefix length (`32` / `128` for a single host).
    pub prefix_len: u8,
    /// Why this prefix is excepted.
    pub kind: ExceptionKind,
}

impl RouteException {
    /// Formats the prefix as `addr/len`.
    pub fn cidr_string(&self) -> String {
        format!("{}/{}", self.addr, self.prefix_len)
    }

    /// A host route (`/32` or `/128`) of `kind`.
    pub fn host(addr: IpAddr, kind: ExceptionKind) -> Self {
        let prefix_len = if addr.is_ipv4() { 32 } else { 128 };
        Self {
            addr,
            prefix_len,
            kind,
        }
    }
}

/// A host string from an exit file or a front node: literal IP or a domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostLiteral {
    /// Already an IP address; no DNS is required.
    Literal(IpAddr),
    /// A domain that must be resolved before TUN is up.
    Domain(String),
}

/// Classifies `host` without performing DNS.
///
/// Bracketed IPv6 literals (`[2001:db8::1]`) are accepted. Anything that
/// is not a literal IP is treated as a domain, including `example.com`.
pub fn classify_host(host: &str) -> HostLiteral {
    let trimmed = host.trim();
    let unbracketed = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    match unbracketed.parse::<IpAddr>() {
        Ok(ip) => HostLiteral::Literal(ip),
        Err(_) => HostLiteral::Domain(trimmed.to_string()),
    }
}

/// Input for [`build_route_exceptions`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExceptionRequest<'a> {
    /// Landing `server` field (IP or domain).
    pub landing_host: &'a str,
    /// Addresses already resolved for the landing when `landing_host` is a domain.
    pub landing_resolved: &'a [IpAddr],
    /// Optional front `server` field.
    pub front_host: Option<&'a str>,
    /// Addresses already resolved for the front when `front_host` is a domain.
    pub front_resolved: &'a [IpAddr],
    /// Current physical NIC subnets as `(network, prefix_len)`.
    pub lan_subnets: &'a [(IpAddr, u8)],
}

/// Why the exception list could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExceptionError {
    /// A host was a domain but no resolved addresses were supplied.
    UnresolvedDomain(String),
    /// A landing host was empty.
    EmptyLanding,
    /// A prefix length was invalid for the address family.
    BadPrefix { addr: IpAddr, prefix_len: u8 },
}

impl std::fmt::Display for ExceptionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExceptionError::UnresolvedDomain(d) => {
                write!(
                    f,
                    "host '{d}' is a domain and must be resolved before TUN is up"
                )
            }
            ExceptionError::EmptyLanding => write!(f, "landing host is empty"),
            ExceptionError::BadPrefix { addr, prefix_len } => {
                write!(f, "invalid prefix {addr}/{prefix_len}")
            }
        }
    }
}

impl std::error::Error for ExceptionError {}

/// Builds the ordered, de-duplicated bypass list.
///
/// Domain hosts require a non-empty `*_resolved` slice. Literal IPs are
/// taken from the host string even if the resolved slice is empty. LAN
/// prefixes are included as given (DHCP is expected to sit on those
/// prefixes and is not a separate route).
pub fn build_route_exceptions(
    req: ExceptionRequest<'_>,
) -> Result<Vec<RouteException>, ExceptionError> {
    let mut out = Vec::new();
    push_hosts(
        &mut out,
        req.landing_host,
        req.landing_resolved,
        ExceptionKind::Landing,
        true,
    )?;
    if let Some(front) = req.front_host {
        push_hosts(
            &mut out,
            front,
            req.front_resolved,
            ExceptionKind::Front,
            false,
        )?;
    }
    for (addr, prefix_len) in req.lan_subnets {
        let network = network_address(*addr, *prefix_len)?;
        out.push(RouteException {
            addr: network,
            prefix_len: *prefix_len,
            kind: ExceptionKind::Lan,
        });
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn push_hosts(
    out: &mut Vec<RouteException>,
    host: &str,
    resolved: &[IpAddr],
    kind: ExceptionKind,
    landing: bool,
) -> Result<(), ExceptionError> {
    if host.trim().is_empty() {
        if landing {
            return Err(ExceptionError::EmptyLanding);
        }
        return Err(ExceptionError::UnresolvedDomain(host.to_string()));
    }
    match classify_host(host) {
        HostLiteral::Literal(ip) => {
            out.push(RouteException::host(ip, kind));
        }
        HostLiteral::Domain(name) => {
            if resolved.is_empty() {
                return Err(ExceptionError::UnresolvedDomain(name));
            }
            for ip in resolved {
                out.push(RouteException::host(*ip, kind));
            }
        }
    }
    Ok(())
}

fn network_address(addr: IpAddr, prefix_len: u8) -> Result<IpAddr, ExceptionError> {
    match addr {
        IpAddr::V4(v4) => {
            if prefix_len > 32 {
                return Err(ExceptionError::BadPrefix { addr, prefix_len });
            }
            let mask = if prefix_len == 0 {
                0
            } else {
                u32::MAX << (32 - prefix_len)
            };
            Ok(IpAddr::V4((u32::from(v4) & mask).into()))
        }
        IpAddr::V6(v6) => {
            if prefix_len > 128 {
                return Err(ExceptionError::BadPrefix { addr, prefix_len });
            }
            let bits = u128::from(v6);
            let mask = if prefix_len == 0 {
                0
            } else {
                u128::MAX << (128 - prefix_len)
            };
            Ok(IpAddr::V6((bits & mask).into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn v4(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(a, b, c, d))
    }

    fn v6() -> IpAddr {
        "2001:db8::10".parse().unwrap()
    }

    #[test]
    fn classify_literal_and_domain() {
        assert_eq!(
            classify_host("203.0.113.10"),
            HostLiteral::Literal(v4(203, 0, 113, 10))
        );
        assert_eq!(classify_host("[2001:db8::10]"), HostLiteral::Literal(v6()));
        assert_eq!(classify_host("2001:db8::10"), HostLiteral::Literal(v6()));
        assert_eq!(
            classify_host("example.com"),
            HostLiteral::Domain("example.com".into())
        );
    }

    #[test]
    fn landing_literal_plus_lan_and_optional_front() {
        let lan = [(v4(203, 0, 113, 40), 24)];
        let list = build_route_exceptions(ExceptionRequest {
            landing_host: "203.0.113.10",
            landing_resolved: &[],
            front_host: Some("203.0.113.20"),
            front_resolved: &[],
            lan_subnets: &lan,
        })
        .unwrap();
        let rendered: Vec<(String, ExceptionKind)> =
            list.iter().map(|e| (e.cidr_string(), e.kind)).collect();
        assert!(rendered.contains(&("203.0.113.10/32".into(), ExceptionKind::Landing)));
        assert!(rendered.contains(&("203.0.113.20/32".into(), ExceptionKind::Front)));
        assert!(rendered.contains(&("203.0.113.0/24".into(), ExceptionKind::Lan)));
        // Documentation-range only: no leftover public space.
        for (cidr, _) in &rendered {
            assert!(
                cidr.starts_with("203.0.113.") || cidr.starts_with("2001:db8:"),
                "unexpected prefix {cidr}"
            );
        }
    }

    #[test]
    fn domain_requires_pre_tun_resolution() {
        let err = build_route_exceptions(ExceptionRequest {
            landing_host: "example.com",
            landing_resolved: &[],
            front_host: None,
            front_resolved: &[],
            lan_subnets: &[],
        })
        .unwrap_err();
        assert_eq!(err, ExceptionError::UnresolvedDomain("example.com".into()));

        let resolved = [v4(203, 0, 113, 99)];
        let list = build_route_exceptions(ExceptionRequest {
            landing_host: "example.com",
            landing_resolved: &resolved,
            front_host: None,
            front_resolved: &[],
            lan_subnets: &[],
        })
        .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].cidr_string(), "203.0.113.99/32");
        assert_eq!(list[0].kind, ExceptionKind::Landing);
    }

    #[test]
    fn ipv6_landing_and_lan() {
        let lan = [("2001:db8:1::aaaa".parse().unwrap(), 32u8)];
        let list = build_route_exceptions(ExceptionRequest {
            landing_host: "2001:db8::10",
            landing_resolved: &[],
            front_host: None,
            front_resolved: &[],
            lan_subnets: &lan,
        })
        .unwrap();
        let cidrs: Vec<String> = list.iter().map(RouteException::cidr_string).collect();
        assert!(cidrs.contains(&"2001:db8::10/128".to_string()));
        assert!(cidrs.contains(&"2001:db8::/32".to_string()));
    }

    #[test]
    fn empty_landing_is_an_error() {
        let err = build_route_exceptions(ExceptionRequest {
            landing_host: "  ",
            landing_resolved: &[],
            front_host: None,
            front_resolved: &[],
            lan_subnets: &[],
        })
        .unwrap_err();
        assert_eq!(err, ExceptionError::EmptyLanding);
    }

    #[test]
    fn dedups_overlapping_identical_entries() {
        let resolved = [v4(203, 0, 113, 10), v4(203, 0, 113, 10)];
        let list = build_route_exceptions(ExceptionRequest {
            landing_host: "example.com",
            landing_resolved: &resolved,
            front_host: None,
            front_resolved: &[],
            lan_subnets: &[],
        })
        .unwrap();
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn rejects_bad_lan_prefix() {
        let lan = [(v4(203, 0, 113, 0), 33u8)];
        let err = build_route_exceptions(ExceptionRequest {
            landing_host: "203.0.113.10",
            landing_resolved: &[],
            front_host: None,
            front_resolved: &[],
            lan_subnets: &lan,
        })
        .unwrap_err();
        assert!(matches!(
            err,
            ExceptionError::BadPrefix { prefix_len: 33, .. }
        ));
    }

    #[test]
    fn fixtures_stay_in_documentation_ranges() {
        // Guard the test data itself.
        let sample = [
            v4(203, 0, 113, 10),
            "2001:db8::1".parse().unwrap(),
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 255)),
            IpAddr::V6("2001:db8:ffff::1".parse::<Ipv6Addr>().unwrap()),
        ];
        for ip in sample {
            match ip {
                IpAddr::V4(v) => {
                    let o = v.octets();
                    assert_eq!([o[0], o[1], o[2]], [203, 0, 113]);
                }
                IpAddr::V6(v) => {
                    let s = v.segments();
                    assert_eq!(s[0], 0x2001);
                    assert_eq!(s[1], 0xdb8);
                }
            }
        }
    }
}
