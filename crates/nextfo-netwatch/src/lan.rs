//! Physical-NIC LAN detection (platform-independent).
//!
//! Adapter filter (all must hold, otherwise the adapter is skipped):
//!
//! 1. `OperStatus` is `IfOperStatusUp`.
//! 2. `IfType` is `IF_TYPE_ETHERNET_CSMACD` (6) or `IF_TYPE_IEEE80211` (71).
//!    Everything else is skipped, notably software loopback (24), PPP (23),
//!    tunnel (131), and proprietary virtual (53, used by Wintun and most VPN
//!    / TUN drivers).
//! 3. `TunnelType` is `TUNNEL_TYPE_NONE` (0).
//! 4. The friendly name is not the Nextfo TUN adapter (`nextfo`,
//!    case-insensitive).
//! 5. The description does not contain a known virtual-adapter marker
//!    ([`VIRTUAL_MARKERS`], case-insensitive): Wintun, WireGuard, TAP,
//!    Hyper-V / VMware / VirtualBox virtual adapters, loopback, VPN clients.
//! 6. If the caller names an interface index (the default-route NIC), only
//!    that adapter is used.
//!
//! Each unicast address with its on-link prefix length becomes a network
//! prefix (host bits cleared, duplicates removed). Those then go through
//! [`select_lan_prefixes`]: the PR-b private-range whitelist
//! (`nextfo_guard::policy::lan_prefix_allowed`) and the minimum prefix
//! length (IPv4 /16, IPv6 /48). Anything else is dropped, never widened.
//! Dropping an adapter only makes the LAN exception smaller (fail-closed).

use std::net::IpAddr;

use nextfo_guard::policy::{lan_prefix_allowed, MIN_LAN_PREFIX_V4, MIN_LAN_PREFIX_V6};
use nextfo_guard::Prefix;

/// `IF_TYPE_ETHERNET_CSMACD`.
pub const IF_TYPE_ETHERNET: u32 = 6;
/// `IF_TYPE_IEEE80211`.
pub const IF_TYPE_WIFI: u32 = 71;
/// `TUNNEL_TYPE_NONE`.
pub const TUNNEL_TYPE_NONE: i32 = 0;

/// Description markers of virtual adapters (lowercase substrings).
pub const VIRTUAL_MARKERS: [&str; 12] = [
    "wintun",
    "wireguard",
    "tap-windows",
    "tap adapter",
    "hyper-v virtual",
    "vmware virtual",
    "virtualbox",
    "loopback",
    "vpn",
    "zerotier",
    "tailscale",
    "npcap",
];

/// One adapter as seen by `GetAdaptersAddresses` (only non-secret fields).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterInfo {
    /// `IfIndex`.
    pub if_index: u32,
    /// `FriendlyName`.
    pub friendly_name: String,
    /// `Description`.
    pub description: String,
    /// `IfType`.
    pub if_type: u32,
    /// `OperStatus == IfOperStatusUp`.
    pub oper_up: bool,
    /// `TunnelType`.
    pub tunnel_type: i32,
    /// Unicast addresses with their on-link prefix length.
    pub addresses: Vec<(IpAddr, u8)>,
}

/// Why an adapter was skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exclusion {
    /// Not operationally up.
    NotUp,
    /// `IfType` other than Ethernet / Wi-Fi.
    IfType(u32),
    /// A tunnel adapter.
    Tunnel(i32),
    /// The Nextfo TUN adapter.
    NextfoTun,
    /// Description names a virtual adapter.
    Virtual,
    /// Not the requested interface index.
    OtherInterface,
}

/// Applies the adapter filter.
pub fn classify(
    a: &AdapterInfo,
    tun_name: &str,
    only_if_index: Option<u32>,
) -> Result<(), Exclusion> {
    if !a.oper_up {
        return Err(Exclusion::NotUp);
    }
    if a.if_type != IF_TYPE_ETHERNET && a.if_type != IF_TYPE_WIFI {
        return Err(Exclusion::IfType(a.if_type));
    }
    if a.tunnel_type != TUNNEL_TYPE_NONE {
        return Err(Exclusion::Tunnel(a.tunnel_type));
    }
    if a.friendly_name.eq_ignore_ascii_case(tun_name) {
        return Err(Exclusion::NextfoTun);
    }
    let desc = a.description.to_ascii_lowercase();
    if VIRTUAL_MARKERS.iter().any(|m| desc.contains(m)) {
        return Err(Exclusion::Virtual);
    }
    if only_if_index.is_some_and(|i| i != a.if_index) {
        return Err(Exclusion::OtherInterface);
    }
    Ok(())
}

/// Network prefixes of the adapters that pass [`classify`], host bits
/// cleared, de-duplicated, in input order. Invalid lengths are kept as given
/// so that [`select_lan_prefixes`] counts them as skipped.
pub fn physical_subnets(
    adapters: &[AdapterInfo],
    tun_name: &str,
    only_if_index: Option<u32>,
) -> Vec<(IpAddr, u8)> {
    let mut out: Vec<(IpAddr, u8)> = Vec::new();
    for a in adapters {
        if classify(a, tun_name, only_if_index).is_err() {
            continue;
        }
        for &(addr, len) in &a.addresses {
            let item = match Prefix::new(addr, len) {
                Ok(p) => (p.addr(), p.len()),
                Err(_) => (addr, len),
            };
            if !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out
}

/// LAN prefixes accepted for the guard, plus how many were skipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanSelection {
    /// Accepted prefixes.
    pub accepted: Vec<Prefix>,
    /// Skipped (invalid, not private, or too broad).
    pub skipped: usize,
}

/// The PR-b whitelist + minimum prefix filter.
pub fn select_lan_prefixes(subnets: &[(IpAddr, u8)]) -> LanSelection {
    let mut accepted = Vec::new();
    let mut skipped = 0;
    for &(addr, len) in subnets {
        let Ok(p) = Prefix::new(addr, len) else {
            skipped += 1;
            continue;
        };
        let min = if p.is_ipv4() {
            MIN_LAN_PREFIX_V4
        } else {
            MIN_LAN_PREFIX_V6
        };
        if !lan_prefix_allowed(&p) || p.len() < min {
            skipped += 1;
            continue;
        }
        if !accepted.contains(&p) {
            accepted.push(p);
        }
    }
    LanSelection { accepted, skipped }
}

#[cfg(test)]
pub(crate) mod fakes {
    use super::*;

    pub fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    pub fn adapter(
        index: u32,
        name: &str,
        desc: &str,
        if_type: u32,
        addrs: &[(&str, u8)],
    ) -> AdapterInfo {
        AdapterInfo {
            if_index: index,
            friendly_name: name.into(),
            description: desc.into(),
            if_type,
            oper_up: true,
            tunnel_type: 0,
            addresses: addrs.iter().map(|(a, l)| (ip(a), *l)).collect(),
        }
    }

    /// A typical laptop: Ethernet, Wi-Fi, loopback, Nextfo TUN, a VPN TAP,
    /// Hyper-V switch, a down adapter, a Teredo tunnel.
    pub fn laptop() -> Vec<AdapterInfo> {
        let mut down = adapter(7, "Ethernet 2", "USB GbE", 6, &[("192.168.77.10", 24)]);
        down.oper_up = false;
        let mut teredo = adapter(
            8,
            "Teredo",
            "Microsoft Teredo Tunneling Adapter",
            131,
            &[("2001:db8::77", 64)],
        );
        teredo.tunnel_type = 14;
        vec![
            adapter(
                3,
                "Ethernet",
                "Intel(R) Ethernet Connection",
                6,
                &[
                    ("192.168.50.23", 24),
                    ("fe80::1234", 64),
                    ("fd12:3456:789a::23", 64),
                ],
            ),
            adapter(
                4,
                "Wi-Fi",
                "Intel(R) Wi-Fi 6 AX201",
                71,
                &[("10.20.30.40", 24), ("192.168.50.99", 24)],
            ),
            adapter(
                1,
                "Loopback Pseudo-Interface 1",
                "Software Loopback Interface 1",
                24,
                &[("127.0.0.1", 8)],
            ),
            adapter(20, "nextfo", "Nextfo Tunnel", 53, &[("192.168.200.1", 30)]),
            adapter(
                21,
                "nextfo",
                "Some Ethernet-looking TUN",
                6,
                &[("172.19.0.1", 30)],
            ),
            adapter(
                22,
                "OpenVPN",
                "TAP-Windows Adapter V9",
                6,
                &[("10.8.0.6", 24)],
            ),
            adapter(
                23,
                "vEthernet (Default Switch)",
                "Hyper-V Virtual Ethernet Adapter",
                6,
                &[("172.30.16.1", 20)],
            ),
            down,
            teredo,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::fakes::*;
    use super::*;

    fn strs(v: &[(IpAddr, u8)]) -> Vec<String> {
        v.iter().map(|(a, l)| format!("{a}/{l}")).collect()
    }

    #[test]
    fn filter_rules() {
        let a = laptop();
        let got: Vec<Result<(), Exclusion>> =
            a.iter().map(|x| classify(x, "nextfo", None)).collect();
        assert_eq!(
            got,
            vec![
                Ok(()),
                Ok(()),
                Err(Exclusion::IfType(24)),
                Err(Exclusion::IfType(53)),
                Err(Exclusion::NextfoTun),
                Err(Exclusion::Virtual),
                Err(Exclusion::Virtual),
                Err(Exclusion::NotUp),
                Err(Exclusion::IfType(131)),
            ]
        );
    }

    #[test]
    fn tunnel_type_is_excluded_even_on_ethernet_type() {
        let mut a = adapter(9, "x", "Generic", 6, &[("192.168.9.1", 24)]);
        a.tunnel_type = 2;
        assert_eq!(classify(&a, "nextfo", None), Err(Exclusion::Tunnel(2)));
    }

    #[test]
    fn subnets_of_physical_adapters_masked_and_deduplicated() {
        assert_eq!(
            strs(&physical_subnets(&laptop(), "nextfo", None)),
            vec![
                "192.168.50.0/24",
                "fe80::/64",
                "fd12:3456:789a::/64",
                "10.20.30.0/24"
            ]
        );
    }

    #[test]
    fn only_the_default_route_interface_when_given() {
        assert_eq!(
            strs(&physical_subnets(&laptop(), "nextfo", Some(4))),
            vec!["10.20.30.0/24", "192.168.50.0/24"]
        );
        assert!(physical_subnets(&laptop(), "nextfo", Some(20)).is_empty());
    }

    #[test]
    fn whitelist_and_min_prefix_still_apply() {
        let a = vec![adapter(
            3,
            "Ethernet",
            "Realtek PCIe GbE",
            6,
            &[
                ("192.168.50.23", 24),
                ("10.20.30.40", 8),    // too broad
                ("203.0.113.5", 24),   // public
                ("2001:db8:1::5", 64), // public v6
                ("fd12:3456:789a::1", 64),
                ("100.64.1.2", 16),
                ("192.168.1.1", 40), // invalid length
            ],
        )];
        let sel = select_lan_prefixes(&physical_subnets(&a, "nextfo", None));
        let got: Vec<String> = sel.accepted.iter().map(|p| p.to_string()).collect();
        assert_eq!(
            got,
            vec!["192.168.50.0/24", "fd12:3456:789a::/64", "100.64.0.0/16"]
        );
        assert_eq!(sel.skipped, 4);
    }

    #[test]
    fn no_physical_adapter_means_no_lan_exception() {
        let only_virtual: Vec<AdapterInfo> = laptop().into_iter().skip(2).collect();
        let sel = select_lan_prefixes(&physical_subnets(&only_virtual, "nextfo", None));
        assert!(sel.accepted.is_empty());
    }
}
