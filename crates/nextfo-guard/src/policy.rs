//! Guard policy input and validation (platform-independent, no I/O).
//!
//! The caller passes the current first hop (landing when single-hop, front
//! when two-hop was explicitly selected) with **pre-resolved** addresses,
//! the TUN interface LUID if it is already known, and the current physical
//! NIC subnet(s). This module never performs DNS.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

/// Maximum number of first-hop addresses accepted for one policy.
pub const MAX_FIRST_HOP_ADDRS: usize = 16;

/// Maximum raw resolved candidates accepted before de-duplication
/// (G-26: input scale is bounded before any O(n^2) work).
pub const MAX_FIRST_HOP_CANDIDATES: usize = 256;

/// Maximum number of LAN exception prefixes in one policy (G-26).
pub const MAX_LAN_PREFIXES: usize = 16;

/// Maximum first-hop host string length (DNS name limit).
pub const MAX_HOST_LEN: usize = 253;

/// Shortest IPv4 prefix accepted as a LAN exception (current NIC subnet).
pub const MIN_LAN_PREFIX_V4: u8 = 16;

/// Shortest IPv6 prefix accepted as a LAN exception (current NIC subnet).
pub const MIN_LAN_PREFIX_V6: u8 = 48;

/// An address prefix with host bits cleared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Prefix {
    addr: IpAddr,
    len: u8,
}

impl Prefix {
    /// Builds a prefix, clearing host bits. Fails if `len` is too long.
    pub fn new(addr: IpAddr, len: u8) -> Result<Self, PolicyError> {
        match addr {
            IpAddr::V4(v4) => {
                if len > 32 {
                    return Err(PolicyError::BadPrefix(format!("{addr}/{len}")));
                }
                let mask = if len == 0 {
                    0
                } else {
                    u32::MAX << (32 - u32::from(len))
                };
                Ok(Self {
                    addr: IpAddr::V4(Ipv4Addr::from(u32::from(v4) & mask)),
                    len,
                })
            }
            IpAddr::V6(v6) => {
                if len > 128 {
                    return Err(PolicyError::BadPrefix(format!("{addr}/{len}")));
                }
                let mask = if len == 0 {
                    0
                } else {
                    u128::MAX << (128 - u32::from(len))
                };
                Ok(Self {
                    addr: IpAddr::V6(Ipv6Addr::from(u128::from(v6) & mask)),
                    len,
                })
            }
        }
    }

    /// A single-host prefix (`/32` or `/128`).
    pub fn host(addr: IpAddr) -> Self {
        let len = if addr.is_ipv4() { 32 } else { 128 };
        Self { addr, len }
    }

    /// Network address.
    pub fn addr(&self) -> IpAddr {
        self.addr
    }

    /// Prefix length.
    pub fn len(&self) -> u8 {
        self.len
    }

    /// Whether this is the zero-length prefix.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Whether this is an IPv4 prefix.
    pub fn is_ipv4(&self) -> bool {
        self.addr.is_ipv4()
    }

    /// Whether `ip` is inside this prefix.
    pub fn contains(&self, ip: IpAddr) -> bool {
        match (self.addr, ip) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                let mask = if self.len == 0 {
                    0
                } else {
                    u32::MAX << (32 - u32::from(self.len))
                };
                u32::from(ip) & mask == u32::from(net)
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                let mask = if self.len == 0 {
                    0
                } else {
                    u128::MAX << (128 - u32::from(self.len))
                };
                u128::from(ip) & mask == u128::from(net)
            }
            _ => false,
        }
    }
}

impl fmt::Display for Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.addr, self.len)
    }
}

impl FromStr for Prefix {
    type Err = PolicyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // G-26: never echo an unbounded input back in the error.
        let bad = || PolicyError::BadPrefix(s.chars().take(64).collect());
        let (addr, len) = s.trim().split_once('/').ok_or_else(bad)?;
        let addr: IpAddr = addr.parse().map_err(|_| bad())?;
        let len: u8 = len.parse().map_err(|_| bad())?;
        Prefix::new(addr, len)
    }
}

/// Transport protocol(s) the first hop uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// TCP only (SS AEAD/TCP, VLESS, AnyTLS).
    Tcp,
    /// UDP only (Hysteria2).
    Udp,
    /// Both TCP and UDP.
    TcpUdp,
}

impl Transport {
    /// Lower-case name used in audit output and CLI flags.
    pub fn as_str(&self) -> &'static str {
        match self {
            Transport::Tcp => "tcp",
            Transport::Udp => "udp",
            Transport::TcpUdp => "tcp-udp",
        }
    }
}

/// Which hop is the first hop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HopRole {
    /// Single-hop: the landing (VPS) is dialed directly.
    Landing,
    /// Two-hop (explicitly selected): the front is dialed first.
    Front,
}

impl HopRole {
    /// Lower-case name used in audit output.
    pub fn as_str(&self) -> &'static str {
        match self {
            HopRole::Landing => "landing",
            HopRole::Front => "front",
        }
    }
}

/// The first hop as given by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstHopInput {
    /// Landing or front.
    pub role: HopRole,
    /// `server` field from the exit file or the front node (IP or domain).
    pub host: String,
    /// Addresses resolved by the caller *before* filters go on. Required
    /// when `host` is a domain.
    pub resolved: Vec<IpAddr>,
    /// Destination port.
    pub port: u16,
    /// Transport protocol(s).
    pub transport: Transport,
}

/// Everything needed to build a [`GuardPolicy`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardInput {
    /// The current first hop.
    pub first_hop: FirstHopInput,
    /// LUID of the M3 TUN adapter, if it is already up. `None` installs the
    /// policy without a TUN permit (public traffic stays blocked) until a
    /// later `guard apply --tun-luid` replaces it.
    pub tun_luid: Option<u64>,
    /// Current physical NIC subnet(s).
    pub lan: Vec<Prefix>,
    /// Extra private prefixes. Out of scope in M4 PR-a: must be empty.
    pub extra_lan: Vec<Prefix>,
}

/// TUN permit state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunPermit {
    /// Permit traffic on the adapter with this LUID.
    Luid(u64),
    /// Adapter not known yet: no TUN permit, public traffic stays blocked.
    Pending,
}

/// A validated, fail-closed guard policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardPolicy {
    /// Landing (single-hop) or front (two-hop).
    pub role: HopRole,
    /// First-hop addresses (de-duplicated, in input order).
    pub first_hop_addrs: Vec<IpAddr>,
    /// First-hop port.
    pub port: u16,
    /// First-hop transport.
    pub transport: Transport,
    /// TUN permit.
    pub tun: TunPermit,
    /// LAN exception prefixes (current NIC subnet only).
    pub lan: Vec<Prefix>,
}

/// Why a policy could not be built. Messages never include the first-hop
/// host or addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyError {
    /// The first-hop host string was empty.
    EmptyHost,
    /// The first-hop host is a domain and no pre-resolved addresses were given.
    UnresolvedDomain,
    /// Port 0.
    ZeroPort,
    /// A first-hop address is unspecified, loopback, multicast, or a
    /// private / CGNAT / link-local / ULA address (G-23).
    BadFirstHopAddr,
    /// Too many first-hop addresses.
    TooManyFirstHopAddrs(usize),
    /// TUN LUID 0.
    ZeroLuid,
    /// A prefix string or length was invalid.
    BadPrefix(String),
    /// A LAN prefix is broader than the current NIC subnet can be.
    LanTooBroad(String),
    /// A LAN prefix is outside the private / CGNAT / link-local (IPv4) or
    /// ULA / link-local (IPv6) ranges.
    LanNotPrivate(String),
    /// Extra LAN prefixes are out of scope.
    ExtraLanNotSupported,
    /// Too many LAN prefixes.
    TooManyLanPrefixes(usize),
    /// The first-hop host string is implausibly long.
    HostTooLong,
}

impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PolicyError::EmptyHost => write!(f, "first-hop host is empty"),
            PolicyError::UnresolvedDomain => write!(
                f,
                "first-hop host is a domain and no pre-resolved address was given (host not printed); resolve it before the guard is applied, the guard never falls back to system DNS"
            ),
            PolicyError::ZeroPort => write!(f, "first-hop port must not be 0"),
            PolicyError::BadFirstHopAddr => write!(
                f,
                "first-hop address must be a public unicast address: not loopback, multicast, private, CGNAT, link-local, or ULA (address not printed)"
            ),
            PolicyError::TooManyFirstHopAddrs(n) => write!(
                f,
                "too many first-hop addresses ({n}; at most {MAX_FIRST_HOP_ADDRS})"
            ),
            PolicyError::ZeroLuid => write!(f, "TUN LUID must not be 0"),
            PolicyError::BadPrefix(p) => write!(f, "invalid prefix '{p}'"),
            PolicyError::LanTooBroad(p) => write!(
                f,
                "LAN prefix {p} is too broad: the LAN exception is only the current physical NIC subnet (IPv4 /{MIN_LAN_PREFIX_V4} or longer, IPv6 /{MIN_LAN_PREFIX_V6} or longer)"
            ),
            PolicyError::LanNotPrivate(p) => write!(
                f,
                "LAN prefix {p} is not a local network: --lan accepts only {}; public addresses never get a LAN exception",
                ALLOWED_LAN_TEXT
            ),
            PolicyError::ExtraLanNotSupported => {
                write!(f, "extra LAN prefixes are not supported in this version")
            }
            PolicyError::TooManyLanPrefixes(n) => write!(
                f,
                "too many LAN prefixes ({n}; at most {MAX_LAN_PREFIXES})"
            ),
            PolicyError::HostTooLong => {
                write!(f, "first-hop host is longer than {MAX_HOST_LEN} characters")
            }
        }
    }
}

impl std::error::Error for PolicyError {}

/// Ranges a `--lan` prefix must fall inside (PR #9 review item 4).
pub const ALLOWED_LAN_RANGES: [&str; 7] = [
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "100.64.0.0/10",
    "169.254.0.0/16",
    "fc00::/7",
    "fe80::/10",
];

const ALLOWED_LAN_TEXT: &str = "IPv4 private 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, CGNAT 100.64.0.0/10, link-local 169.254.0.0/16; IPv6 ULA fc00::/7, link-local fe80::/10";

/// Whether `p` lies entirely inside one of [`ALLOWED_LAN_RANGES`].
pub fn lan_prefix_allowed(p: &Prefix) -> bool {
    ALLOWED_LAN_RANGES.iter().any(|r| {
        let range: Prefix = r.parse().expect("static LAN range");
        range.is_ipv4() == p.is_ipv4() && p.len() >= range.len() && range.contains(p.addr())
    })
}

fn classify(host: &str) -> Option<IpAddr> {
    let trimmed = host.trim();
    let unbracketed = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(trimmed);
    unbracketed.parse::<IpAddr>().ok()
}

/// Whether `ip` may be a first-hop permit target (shared by policy
/// building and status read-back verification, G-22).
pub(crate) fn first_hop_addr_permitted(ip: IpAddr) -> bool {
    // G-23: the first hop is the public landing/front. A private,
    // CGNAT, link-local, or ULA address here would punch a tier-15
    // permit into the LAN (e.g. a rebound DNS answer pointing the
    // landing name at a LAN service); LAN access already has its own
    // scoped exception. Documentation ranges stay allowed for tests
    // and offline plans.
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            !(v4.is_unspecified()
                || v4.is_loopback()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_private()
                || v4.is_link_local()
                || v4.octets()[0] == 0
                || (v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1]))
                || v4.octets()[0] >= 240)
        }
        IpAddr::V6(v6) => {
            !(v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || (v6.segments()[0] & 0xffc0) == 0xfec0)
        }
    }
}

/// Validates `input` and builds the fail-closed policy.
pub fn build_policy(input: &GuardInput) -> Result<GuardPolicy, PolicyError> {
    let hop = &input.first_hop;
    if hop.host.trim().is_empty() {
        return Err(PolicyError::EmptyHost);
    }
    if hop.host.len() > MAX_HOST_LEN {
        return Err(PolicyError::HostTooLong);
    }
    if hop.resolved.len() > MAX_FIRST_HOP_CANDIDATES {
        return Err(PolicyError::TooManyFirstHopAddrs(hop.resolved.len()));
    }
    if input.lan.len() > MAX_LAN_PREFIXES {
        return Err(PolicyError::TooManyLanPrefixes(input.lan.len()));
    }
    if hop.port == 0 {
        return Err(PolicyError::ZeroPort);
    }
    let candidates: Vec<IpAddr> = match classify(&hop.host) {
        Some(ip) => vec![ip],
        None => {
            if hop.resolved.is_empty() {
                return Err(PolicyError::UnresolvedDomain);
            }
            hop.resolved.clone()
        }
    };
    let mut addrs = Vec::new();
    for ip in candidates {
        // Fold IPv4-mapped IPv6 (`::ffff:a.b.c.d`) to plain IPv4 first. Without
        // this, `::ffff:127.0.0.1` passes the loopback check, and a mapped
        // landing address gets a V6-layer permit that real IPv4 traffic to it
        // never matches.
        let ip = ip.to_canonical();
        if !first_hop_addr_permitted(ip) {
            return Err(PolicyError::BadFirstHopAddr);
        }
        if !addrs.contains(&ip) {
            addrs.push(ip);
        }
    }
    if addrs.len() > MAX_FIRST_HOP_ADDRS {
        return Err(PolicyError::TooManyFirstHopAddrs(addrs.len()));
    }

    let tun = match input.tun_luid {
        Some(0) => return Err(PolicyError::ZeroLuid),
        Some(luid) => TunPermit::Luid(luid),
        None => TunPermit::Pending,
    };

    if !input.extra_lan.is_empty() {
        return Err(PolicyError::ExtraLanNotSupported);
    }
    let mut lan = Vec::new();
    for p in &input.lan {
        if !lan_prefix_allowed(p) {
            return Err(PolicyError::LanNotPrivate(p.to_string()));
        }
        let min = if p.is_ipv4() {
            MIN_LAN_PREFIX_V4
        } else {
            MIN_LAN_PREFIX_V6
        };
        if p.len() < min {
            return Err(PolicyError::LanTooBroad(p.to_string()));
        }
        if !lan.contains(p) {
            lan.push(*p);
        }
    }

    Ok(GuardPolicy {
        role: hop.role,
        first_hop_addrs: addrs,
        port: hop.port,
        transport: hop.transport,
        tun,
        lan,
    })
}

/// Re-validates a [`GuardPolicy`] that may have been constructed
/// directly through its public fields, bypassing [`build_policy`]
/// (G-25). An empty first-hop list is the explicit block-only policy
/// (MSI rollback); everything else must satisfy the same checks
/// `build_policy` applies.
pub(crate) fn validate_guard_policy(policy: &GuardPolicy) -> Result<(), PolicyError> {
    if policy.port == 0 {
        return Err(PolicyError::ZeroPort);
    }
    if policy.first_hop_addrs.len() > MAX_FIRST_HOP_ADDRS {
        return Err(PolicyError::TooManyFirstHopAddrs(
            policy.first_hop_addrs.len(),
        ));
    }
    for ip in &policy.first_hop_addrs {
        if !first_hop_addr_permitted(*ip) {
            return Err(PolicyError::BadFirstHopAddr);
        }
    }
    if let TunPermit::Luid(0) = policy.tun {
        return Err(PolicyError::ZeroLuid);
    }
    if policy.lan.len() > MAX_LAN_PREFIXES {
        return Err(PolicyError::TooManyLanPrefixes(policy.lan.len()));
    }
    for p in &policy.lan {
        if !lan_prefix_allowed(p) {
            return Err(PolicyError::LanNotPrivate(p.to_string()));
        }
        let min = if p.is_ipv4() {
            MIN_LAN_PREFIX_V4
        } else {
            MIN_LAN_PREFIX_V6
        };
        if p.len() < min {
            return Err(PolicyError::LanTooBroad(p.to_string()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hop(host: &str, resolved: &[&str]) -> FirstHopInput {
        FirstHopInput {
            role: HopRole::Landing,
            host: host.into(),
            resolved: resolved.iter().map(|s| s.parse().unwrap()).collect(),
            port: 443,
            transport: Transport::Tcp,
        }
    }

    fn input(first_hop: FirstHopInput) -> GuardInput {
        GuardInput {
            first_hop,
            tun_luid: Some(0x0123_4567),
            lan: vec!["192.168.50.0/24".parse().unwrap()],
            extra_lan: vec![],
        }
    }

    #[test]
    fn prefix_parsing_masks_host_bits() {
        let p: Prefix = "192.168.50.77/24".parse().unwrap();
        assert_eq!(p.to_string(), "192.168.50.0/24");
        let p: Prefix = "2001:db8::1234/64".parse().unwrap();
        assert_eq!(p.to_string(), "2001:db8::/64");
        assert!("203.0.113.1/33".parse::<Prefix>().is_err());
        assert!("not-an-ip/24".parse::<Prefix>().is_err());
        assert!("203.0.113.1".parse::<Prefix>().is_err());
    }

    #[test]
    fn prefix_contains() {
        let p: Prefix = "203.0.113.0/25".parse().unwrap();
        assert!(p.contains("203.0.113.9".parse().unwrap()));
        assert!(!p.contains("203.0.113.200".parse().unwrap()));
        assert!(!p.contains("2001:db8::1".parse().unwrap()));
        let p6: Prefix = "2000::/3".parse().unwrap();
        assert!(p6.contains("2001:db8::1".parse().unwrap()));
        assert!(!p6.contains("fe80::1".parse().unwrap()));
    }

    #[test]
    fn literal_host_is_used_directly() {
        let policy = build_policy(&input(hop("203.0.113.10", &[]))).unwrap();
        assert_eq!(
            policy.first_hop_addrs,
            vec!["203.0.113.10".parse::<IpAddr>().unwrap()]
        );
        let policy = build_policy(&input(hop("[2001:db8::10]", &[]))).unwrap();
        assert_eq!(
            policy.first_hop_addrs,
            vec!["2001:db8::10".parse::<IpAddr>().unwrap()]
        );
    }

    #[test]
    fn ipv4_mapped_unusable_first_hops_are_rejected() {
        for host in [
            "::ffff:127.0.0.1",
            "::ffff:0.0.0.0",
            "::ffff:224.0.0.1",
            "::ffff:255.255.255.255",
        ] {
            assert_eq!(
                build_policy(&input(hop(host, &[]))).unwrap_err(),
                PolicyError::BadFirstHopAddr,
                "{host}"
            );
        }
    }

    #[test]
    fn ipv4_mapped_first_hop_is_stored_and_deduplicated_as_ipv4() {
        let policy = build_policy(&input(hop("::ffff:203.0.113.10", &[]))).unwrap();
        assert_eq!(
            policy.first_hop_addrs,
            vec!["203.0.113.10".parse::<IpAddr>().unwrap()]
        );
        let policy = build_policy(&input(hop(
            "example.com",
            &["203.0.113.10", "::ffff:203.0.113.10"],
        )))
        .unwrap();
        assert_eq!(policy.first_hop_addrs.len(), 1);
    }

    #[test]
    fn domain_without_resolved_addresses_is_an_error() {
        let err = build_policy(&input(hop("example.com", &[]))).unwrap_err();
        assert_eq!(err, PolicyError::UnresolvedDomain);
        assert!(!err.to_string().contains("example.com"));
    }

    #[test]
    fn domain_with_resolved_addresses_is_accepted_and_deduplicated() {
        let policy = build_policy(&input(hop(
            "example.com",
            &["203.0.113.10", "2001:db8::10", "203.0.113.10"],
        )))
        .unwrap();
        assert_eq!(policy.first_hop_addrs.len(), 2);
    }

    #[test]
    fn empty_host_zero_port_and_bad_addresses_are_errors() {
        assert_eq!(
            build_policy(&input(hop("  ", &[]))).unwrap_err(),
            PolicyError::EmptyHost
        );
        let mut h = hop("203.0.113.10", &[]);
        h.port = 0;
        assert_eq!(build_policy(&input(h)).unwrap_err(), PolicyError::ZeroPort);
        for bad in ["0.0.0.0", "127.0.0.1", "224.0.0.1", "::", "::1"] {
            assert_eq!(
                build_policy(&input(hop(bad, &[]))).unwrap_err(),
                PolicyError::BadFirstHopAddr,
                "{bad}"
            );
        }
    }

    #[test]
    fn tun_luid_zero_is_rejected_and_none_is_pending() {
        let mut i = input(hop("203.0.113.10", &[]));
        i.tun_luid = Some(0);
        assert_eq!(build_policy(&i).unwrap_err(), PolicyError::ZeroLuid);
        i.tun_luid = None;
        assert_eq!(build_policy(&i).unwrap().tun, TunPermit::Pending);
    }

    #[test]
    fn lan_must_be_the_current_subnet_not_all_private_space() {
        for broad in [
            "10.0.0.0/8",
            "172.16.0.0/12",
            "100.64.0.0/10",
            "fc00::/7",
            "fe80::/10",
        ] {
            let mut i = input(hop("203.0.113.10", &[]));
            i.lan = vec![broad.parse().unwrap()];
            assert!(
                matches!(build_policy(&i), Err(PolicyError::LanTooBroad(_))),
                "{broad}"
            );
        }
        let mut i = input(hop("203.0.113.10", &[]));
        i.extra_lan = vec!["192.168.60.0/24".parse().unwrap()];
        assert_eq!(
            build_policy(&i).unwrap_err(),
            PolicyError::ExtraLanNotSupported
        );
    }

    #[test]
    fn lan_accepts_private_cgnat_link_local_ula() {
        for ok in [
            "10.1.0.0/16",
            "10.20.30.0/24",
            "172.16.0.0/16",
            "172.31.255.0/24",
            "192.168.0.0/16",
            "192.168.50.0/24",
            "100.64.0.0/16",
            "100.127.1.0/24",
            "169.254.0.0/16",
            "fd12:3456:789a::/48",
            "fc00:1::/64",
            "fe80::/64",
        ] {
            let mut i = input(hop("203.0.113.10", &[]));
            i.lan = vec![ok.parse().unwrap()];
            assert!(build_policy(&i).is_ok(), "{ok}");
        }
    }

    #[test]
    fn lan_rejects_public_and_special_ranges() {
        for bad in [
            "0.0.0.0/0",
            "203.0.113.0/24",
            "203.0.113.0/25",
            "203.0.113.128/25",
            "172.32.0.0/16",
            "172.15.0.0/16",
            "192.169.0.0/16",
            "100.128.0.0/16",
            "100.63.0.0/16",
            "169.255.0.0/16",
            "127.0.0.0/16",
            "224.0.0.0/24",
            "::/0",
            "2001:db8::/32",
            "2001:db8:1::/48",
            "fe00::/64",
            "fec0::/64",
            "ff02::/64",
        ] {
            let mut i = input(hop("203.0.113.10", &[]));
            i.lan = vec![bad.parse().unwrap()];
            let err = build_policy(&i).unwrap_err();
            assert_eq!(
                err,
                PolicyError::LanNotPrivate(bad.parse::<Prefix>().unwrap().to_string()),
                "{bad}"
            );
            let text = err.to_string();
            assert!(
                text.contains("100.64.0.0/10") && text.contains("fc00::/7"),
                "{text}"
            );
        }
    }

    #[test]
    fn private_first_hop_addresses_are_rejected() {
        // G-23: no tier-15 permit into the LAN, literal or resolved.
        for bad in [
            "10.0.0.5",
            "172.16.0.5",
            "172.31.255.5",
            "192.168.1.1",
            "100.64.0.5",
            "100.127.0.5",
            "169.254.1.5",
            "0.1.2.3",
            "240.0.0.5",
            "::ffff:192.168.1.1",
            "fd00::5",
            "fc00::5",
            "fe80::5",
            "fec0::5",
        ] {
            assert_eq!(
                build_policy(&input(hop(bad, &[]))).unwrap_err(),
                PolicyError::BadFirstHopAddr,
                "{bad}"
            );
        }
        assert_eq!(
            build_policy(&input(hop("example.com", &["203.0.113.10", "192.168.1.1"]))).unwrap_err(),
            PolicyError::BadFirstHopAddr
        );
        // Public and documentation addresses still build.
        for ok in ["203.0.113.10", "198.51.100.10", "8.8.8.8", "2001:db8::10"] {
            assert!(build_policy(&input(hop(ok, &[]))).is_ok(), "{ok}");
        }
    }

    #[test]
    fn oversized_inputs_are_rejected_before_dedup() {
        // G-26: raw candidate/LAN/host scale is bounded up front.
        let many: Vec<IpAddr> = (0..=MAX_FIRST_HOP_CANDIDATES)
            .map(|_| "203.0.113.10".parse().unwrap())
            .collect();
        let mut h = hop("example.com", &[]);
        h.resolved = many;
        assert!(matches!(
            build_policy(&input(h)),
            Err(PolicyError::TooManyFirstHopAddrs(_))
        ));
        let mut i = input(hop("203.0.113.10", &[]));
        i.lan = (0..=MAX_LAN_PREFIXES)
            .map(|_| "192.168.50.0/24".parse().unwrap())
            .collect();
        assert!(matches!(
            build_policy(&i),
            Err(PolicyError::TooManyLanPrefixes(_))
        ));
        let long_host = "a".repeat(MAX_HOST_LEN + 1);
        assert_eq!(
            build_policy(&input(hop(&long_host, &[]))).unwrap_err(),
            PolicyError::HostTooLong
        );
        let err = "x".repeat(500).parse::<Prefix>().unwrap_err();
        assert!(err.to_string().len() < 128, "{err}");
    }
}
