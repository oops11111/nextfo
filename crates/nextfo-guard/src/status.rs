//! Guard status as read back from the engine (platform-independent view).

use std::fmt;

use crate::ids::{PROVIDER_KEY, SUBLAYER_KEY};
use crate::policy::{
    first_hop_addr_permitted, lan_prefix_allowed, Prefix, MIN_LAN_PREFIX_V4, MIN_LAN_PREFIX_V6,
};

/// One Nextfo filter as read back from WFP. Only non-sensitive fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusFilter {
    /// Display name (`Nextfo: <action> <kind> <label> (<family>)`).
    pub name: String,
    /// `v4`, `v6`, or `other`.
    pub family: &'static str,
    /// `permit`, `block`, or `other`. A permit whose read-back shape is
    /// not one this crate generates is reported as `other` (G-22): it is
    /// never counted as a Nextfo permit, and its presence makes
    /// [`GuardStatus::has_default_blocks`] false.
    pub action: &'static str,
    /// Read back as an enabled, persistent, unconditional owned ALE block.
    /// A name or key prefix alone cannot establish this property.
    pub default_block: bool,
}

/// Nextfo objects currently present in the engine.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GuardStatus {
    /// Whether the Nextfo provider exists.
    pub provider_present: bool,
    /// Whether the Nextfo sublayer exists.
    pub sublayer_present: bool,
    /// Nextfo filters.
    pub filters: Vec<StatusFilter>,
}

impl GuardStatus {
    /// True when no Nextfo object is present.
    pub fn is_clean(&self) -> bool {
        !self.provider_present && !self.sublayer_present && self.filters.is_empty()
    }

    /// Both default blocks are required even if other blocking rules
    /// remain, and every listed filter must be accounted for: a filter
    /// reported as `other` (an unverified permit shape, G-22, or an
    /// unknown action/family) means the installed set is not the
    /// generated fail-closed set, however good the blocks look.
    pub fn has_default_blocks(&self) -> bool {
        self.provider_present
            && self.sublayer_present
            && self
                .filters
                .iter()
                .all(|f| matches!(f.action, "permit" | "block") && matches!(f.family, "v4" | "v6"))
            && ["v4", "v6"].iter().all(|family| {
                self.filters
                    .iter()
                    .any(|f| f.family == *family && f.action == "block" && f.default_block)
            })
    }

    fn count(&self, action: &str) -> usize {
        self.filters.iter().filter(|f| f.action == action).count()
    }
}

impl fmt::Display for GuardStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "provider {PROVIDER_KEY}: {}",
            if self.provider_present {
                "present"
            } else {
                "absent"
            }
        )?;
        writeln!(
            f,
            "sublayer {SUBLAYER_KEY}: {}",
            if self.sublayer_present {
                "present"
            } else {
                "absent"
            }
        )?;
        writeln!(
            f,
            "filters: {} (permit {}, block {})",
            self.filters.len(),
            self.count("permit"),
            self.count("block")
        )?;
        for flt in &self.filters {
            writeln!(f, "  [{} {}] {}", flt.action, flt.family, flt.name)?;
        }
        if self.is_clean() {
            write!(f, "state: no Nextfo WFP objects (guard off)")
        } else if !self.has_default_blocks() {
            write!(f, "state: incomplete Nextfo guard, not a \"protected\" status. Remove with `nextfo-cli guard unlock --i-understand`.")
        } else {
            write!(
                f,
                "state: Nextfo fail-closed filters are installed. This is a block, not a \"protected\" status: it does not prove the tunnel is up. Remove with `nextfo-cli guard unlock --i-understand`."
            )
        }
    }
}

/// One filter condition as read back from WFP, reduced to the fields the
/// generated rule set uses. Anything else is [`ConditionShape::Unknown`]
/// and can never verify.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConditionShape {
    /// Remote address prefix.
    RemotePrefix(Prefix),
    /// Remote port, inclusive range (`lo == hi` for a single port).
    RemotePort(u16, u16),
    /// Local port, inclusive range.
    LocalPort(u16, u16),
    /// IP protocol number.
    Protocol(u8),
    /// Local interface LUID.
    LocalInterface(u64),
    /// A field, match type, or value type the generator never emits.
    Unknown,
}

fn remote_prefixes(conditions: &[ConditionShape]) -> Vec<Prefix> {
    conditions
        .iter()
        .filter_map(|c| match c {
            ConditionShape::RemotePrefix(p) => Some(*p),
            _ => None,
        })
        .collect()
}

fn lan_shape(p: &Prefix) -> bool {
    let min = if p.is_ipv4() {
        MIN_LAN_PREFIX_V4
    } else {
        MIN_LAN_PREFIX_V6
    };
    lan_prefix_allowed(p) && p.len() >= min
}

/// Whether a read-back permit is exactly one of the shapes
/// `rules::generate_rules` emits (G-22). The display name is not
/// consulted: a copied name proves nothing, the conditions do.
/// `family` is `v4`/`v6`; `weight` is the `FWP_UINT8` tier.
pub(crate) fn permit_shape_verified(
    family: &str,
    weight: Option<u8>,
    conditions: &[ConditionShape],
) -> bool {
    use ConditionShape::*;
    if conditions.contains(&Unknown) {
        return false;
    }
    // Every remote prefix must belong to the filter's own family.
    for c in conditions {
        if let RemotePrefix(p) = c {
            if p.is_ipv4() != (family == "v4") {
                return false;
            }
        }
    }
    let prefixes = remote_prefixes(conditions);
    match weight {
        // Tier 15: loopback, TUN, first hop, DHCP.
        Some(15) => {
            if conditions.len() == 1 {
                return match conditions[0] {
                    RemotePrefix(p) => {
                        (family == "v4" && p.to_string() == "127.0.0.0/8")
                            || (family == "v6" && p.to_string() == "::1/128")
                    }
                    LocalInterface(luid) => luid != 0,
                    _ => false,
                };
            }
            // First hop: host prefix + single non-zero port + TCP/UDP.
            if conditions.len() == 3 && prefixes.len() == 1 {
                let host = prefixes[0];
                let host_len = if host.is_ipv4() { 32 } else { 128 };
                let port_ok = conditions
                    .iter()
                    .any(|c| matches!(c, RemotePort(lo, hi) if lo == hi && *lo != 0));
                let proto_ok = conditions
                    .iter()
                    .any(|c| matches!(c, Protocol(6) | Protocol(17)));
                return host.len() == host_len
                    && first_hop_addr_permitted(host.addr().to_canonical())
                    && port_ok
                    && proto_ok;
            }
            // DHCP / DHCPv6: fixed ports and protocol, remote prefixes
            // limited to the broadcast / relay / link-local set plus
            // current-LAN prefixes.
            let (local, remote, required): (u16, u16, &[&str]) = if family == "v4" {
                (68, 67, &["255.255.255.255/32"])
            } else {
                (546, 547, &["ff02::1:2/128", "fe80::/10"])
            };
            if !conditions.contains(&Protocol(17))
                || !conditions.contains(&LocalPort(local, local))
                || !conditions.contains(&RemotePort(remote, remote))
                || conditions.len() != prefixes.len() + 3
            {
                return false;
            }
            required.iter().all(|r| {
                let want: Prefix = r.parse().expect("static DHCP prefix");
                prefixes.contains(&want)
            }) && prefixes.iter().all(|p| {
                required
                    .iter()
                    .any(|r| *p == r.parse::<Prefix>().expect("static DHCP prefix"))
                    || lan_shape(p)
            })
        }
        // Tier 8: current LAN subnet, IPv6 link-local.
        Some(8) => {
            conditions.len() == 1
                && match conditions[0] {
                    RemotePrefix(p) => {
                        lan_shape(&p) || (family == "v6" && p.to_string() == "fe80::/10")
                    }
                    _ => false,
                }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_status_says_guard_off() {
        let s = GuardStatus::default();
        assert!(s.is_clean());
        let text = s.to_string();
        assert!(text.contains("filters: 0"));
        assert!(text.contains("guard off"));
        assert!(text.contains("14e3bb9a-857b-4c2e-b892-ead698f86c08"));
    }

    #[test]
    fn installed_status_never_claims_protected() {
        let s = GuardStatus {
            provider_present: true,
            sublayer_present: true,
            filters: vec![
                StatusFilter {
                    name: "Nextfo: permit loopback 127.0.0.0/8 (v4)".into(),
                    family: "v4",
                    action: "permit",
                    default_block: false,
                },
                StatusFilter {
                    name: "Nextfo: block default all (v4)".into(),
                    family: "v4",
                    action: "block",
                    default_block: true,
                },
            ],
        };
        let text = s.to_string();
        assert!(text.contains("filters: 2 (permit 1, block 1)"));
        assert!(text.contains("not a \"protected\" status"));
        assert!(text.contains("guard unlock --i-understand"));
    }
    #[test]
    fn unverified_permit_shape_voids_default_blocks() {
        // G-22: two good default blocks do not make the set verified
        // when an unaccounted filter is present.
        let block = |family: &'static str| StatusFilter {
            name: format!("Nextfo: block default all ({family})"),
            family,
            action: "block",
            default_block: true,
        };
        let mut s = GuardStatus {
            provider_present: true,
            sublayer_present: true,
            filters: vec![block("v4"), block("v6")],
        };
        assert!(s.has_default_blocks());
        s.filters.push(StatusFilter {
            name: "Nextfo: permit first-hop landing-tcp (v4)".into(),
            family: "v4",
            action: "other",
            default_block: false,
        });
        assert!(!s.has_default_blocks());
        assert!(s.to_string().contains("incomplete"));
    }

    #[test]
    fn permit_shapes_match_the_generator_only() {
        use ConditionShape::*;
        let p = |s: &str| RemotePrefix(s.parse().unwrap());
        // Generated shapes verify.
        assert!(permit_shape_verified("v4", Some(15), &[p("127.0.0.0/8")]));
        assert!(permit_shape_verified("v6", Some(15), &[p("::1/128")]));
        assert!(permit_shape_verified("v4", Some(15), &[LocalInterface(7)]));
        assert!(permit_shape_verified(
            "v4",
            Some(15),
            &[p("203.0.113.10/32"), RemotePort(443, 443), Protocol(6)]
        ));
        assert!(permit_shape_verified(
            "v4",
            Some(15),
            &[
                Protocol(17),
                LocalPort(68, 68),
                RemotePort(67, 67),
                p("255.255.255.255/32"),
                p("192.168.50.0/24")
            ]
        ));
        assert!(permit_shape_verified(
            "v6",
            Some(15),
            &[
                Protocol(17),
                LocalPort(546, 546),
                RemotePort(547, 547),
                p("ff02::1:2/128"),
                p("fe80::/10")
            ]
        ));
        assert!(permit_shape_verified(
            "v4",
            Some(8),
            &[p("192.168.50.0/24")]
        ));
        assert!(permit_shape_verified("v6", Some(8), &[p("fe80::/10")]));
        // Planted / widened shapes do not.
        for (family, weight, conds) in [
            ("v4", Some(15), vec![]), // unconditional permit
            ("v4", Some(15), vec![p("0.0.0.0/0")]),
            ("v4", Some(15), vec![p("10.0.0.0/8")]),
            ("v4", Some(8), vec![p("0.0.0.0/0")]),
            ("v4", Some(8), vec![p("203.0.113.0/24")]), // public "LAN"
            ("v4", Some(15), vec![p("203.0.113.10/32")]), // first hop, no port
            (
                "v4",
                Some(15),
                vec![p("203.0.113.0/24"), RemotePort(443, 443), Protocol(6)],
            ),
            (
                "v4",
                Some(15),
                vec![p("127.0.0.1/32"), RemotePort(443, 443), Protocol(6)],
            ),
            ("v4", Some(12), vec![p("127.0.0.0/8")]), // wrong tier
            ("v4", None, vec![p("127.0.0.0/8")]),
            ("v6", Some(15), vec![p("127.0.0.0/8")]), // wrong family
            ("v4", Some(15), vec![LocalInterface(0)]),
            ("v4", Some(15), vec![Unknown]),
            (
                "v4",
                Some(15),
                vec![
                    Protocol(17),
                    LocalPort(68, 68),
                    RemotePort(67, 67),
                    p("0.0.0.0/0"),
                ],
            ),
        ] {
            assert!(
                !permit_shape_verified(family, weight, &conds),
                "{family} {weight:?} {conds:?}"
            );
        }
    }
}
