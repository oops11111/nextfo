//! Fail-closed rule generation, audit text, and a pure evaluator.
//!
//! Rules are layered by weight tier (higher first). Within a tier every
//! rule has the same action, so the outcome never depends on how the base
//! filtering engine orders rules inside a tier.
//!
//! 1. permit: loopback, TUN, first hop, DHCP           (tier 15)
//! 2. block: DNS 53, DoT 853, mDNS 5353, LLMNR 5355, NetBIOS 137-139 (tier 12)
//! 3. permit: current LAN subnet, IPv6 link-local      (tier 8)
//! 4. block: public IPv6 `2000::/3`                    (tier 2)
//! 5. block: everything else, IPv4 and IPv6            (tier 1)
//!
//! Because the TUN permit is in the top tier and has a local-interface condition,
//! "block 53 on every non-TUN interface" falls out of the ordering: DNS on
//! the TUN adapter is permitted first, DNS anywhere else hits the block tier before
//! the LAN permit can see it.
//!
//! Direction scope (G-9, explicit limit): every rule sits on the ALE
//! auth-connect (outbound) layers. There are no auth-recv-accept
//! (inbound) or IP-forward rules: unsolicited inbound relies on the
//! Windows Firewall default inbound block, and hotspot/ICS forwarding
//! is not forced through the VPS by this guard. Adding inbound or
//! forward blocks changes LAN-service, WSL/Hyper-V NAT and hotspot
//! behaviour and needs a live-machine decision; until then the
//! fail-closed claim is outbound-only and must be stated that way.
//!
//! LAN permit scope (G-18, explicit trade-off): the tier-8 LAN/link-local
//! permits are all-protocol, all-port, with no interface condition, so
//! LAN services keep working by IP. Name-resolution ports (53/853/5353/
//! 5355/137-139) are blocked above them, but DoH on 443 or a proxy
//! running on a LAN address is indistinguishable from a LAN service and
//! remains reachable off-tunnel. "DNS only through the tunnel" therefore
//! holds for port-53/853 resolvers, not for an adversary-controlled LAN
//! endpoint; tightening further would break LAN access by design.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::ids::{filter_key, Guid, FILTER_NAME_PREFIX};
use crate::policy::{
    GuardPolicy, Prefix, Transport, TunPermit, MAX_FIRST_HOP_ADDRS, MAX_LAN_PREFIXES,
};
use crate::status::{permit_shape_verified, ConditionShape};

/// Filter action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Permit.
    Permit,
    /// Block.
    Block,
}

impl Action {
    /// Lower-case name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Action::Permit => "permit",
            Action::Block => "block",
        }
    }
}

/// Address family / ALE layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// `FWPM_LAYER_ALE_AUTH_CONNECT_V4`.
    V4,
    /// `FWPM_LAYER_ALE_AUTH_CONNECT_V6`.
    V6,
}

impl Family {
    /// Short name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Family::V4 => "v4",
            Family::V6 => "v6",
        }
    }

    fn of(ip: IpAddr) -> Self {
        if ip.is_ipv4() {
            Family::V4
        } else {
            Family::V6
        }
    }
}

/// Weight tier (`FWP_UINT8` weight, 0-15; higher is evaluated first).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// Default block (lowest).
    DefaultBlock,
    /// Public IPv6 block.
    PublicV6Block,
    /// LAN permit.
    Lan,
    /// Name-resolution block on non-TUN interfaces.
    NameResolutionBlock,
    /// Loopback / TUN / first hop / DHCP permits (highest).
    Permit,
}

impl Tier {
    /// The `FWP_UINT8` weight used for this tier.
    pub fn weight(&self) -> u8 {
        match self {
            Tier::Permit => 15,
            Tier::NameResolutionBlock => 12,
            Tier::Lan => 8,
            Tier::PublicV6Block => 2,
            Tier::DefaultBlock => 1,
        }
    }
}

/// Why a rule exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleKind {
    /// Loopback permit.
    Loopback,
    /// TUN adapter permit.
    Tun,
    /// First-hop (landing or front) permit.
    FirstHop,
    /// DHCP / DHCPv6 permit.
    Dhcp,
    /// Name-resolution block (DNS, mDNS, LLMNR, NetBIOS).
    NameResolution,
    /// Current LAN subnet permit.
    Lan,
    /// IPv6 link-local permit (NDP / DHCPv6 neighbours).
    LinkLocal,
    /// Public IPv6 block.
    PublicV6,
    /// Default block.
    Default,
}

impl RuleKind {
    /// Short name.
    pub fn as_str(&self) -> &'static str {
        match self {
            RuleKind::Loopback => "loopback",
            RuleKind::Tun => "tun",
            RuleKind::FirstHop => "first-hop",
            RuleKind::Dhcp => "dhcp",
            RuleKind::NameResolution => "name-resolution",
            RuleKind::Lan => "lan",
            RuleKind::LinkLocal => "link-local",
            RuleKind::PublicV6 => "public-v6",
            RuleKind::Default => "default",
        }
    }
}

/// IP protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proto {
    /// TCP (6).
    Tcp,
    /// UDP (17).
    Udp,
}

impl Proto {
    /// IANA protocol number.
    pub fn number(&self) -> u8 {
        match self {
            Proto::Tcp => 6,
            Proto::Udp => 17,
        }
    }

    /// Lower-case name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Proto::Tcp => "tcp",
            Proto::Udp => "udp",
        }
    }
}

/// A port or an inclusive port range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortMatch {
    /// One port.
    Single(u16),
    /// Inclusive range.
    Range(u16, u16),
}

impl PortMatch {
    /// Whether `port` matches.
    pub fn matches(&self, port: u16) -> bool {
        match *self {
            PortMatch::Single(p) => p == port,
            PortMatch::Range(lo, hi) => lo <= port && port <= hi,
        }
    }
}

impl fmt::Display for PortMatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PortMatch::Single(p) => write!(f, "{p}"),
            PortMatch::Range(lo, hi) => write!(f, "{lo}-{hi}"),
        }
    }
}

/// One filter condition (all conditions of a rule must match).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Condition {
    /// `FWPM_CONDITION_IP_REMOTE_ADDRESS` in prefix.
    RemotePrefix(Prefix),
    /// `FWPM_CONDITION_IP_REMOTE_PORT`.
    RemotePort(PortMatch),
    /// `FWPM_CONDITION_IP_LOCAL_PORT`.
    LocalPort(PortMatch),
    /// `FWPM_CONDITION_IP_PROTOCOL`.
    Protocol(Proto),
    /// `FWPM_CONDITION_IP_LOCAL_INTERFACE` (interface LUID).
    LocalInterface(u64),
}

/// One generated filter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// Position in the generated list (low 16 bits of the filter key).
    pub index: u16,
    /// Permit or block.
    pub action: Action,
    /// Layer family.
    pub family: Family,
    /// Weight tier.
    pub tier: Tier,
    /// Why the rule exists.
    pub kind: RuleKind,
    /// Short label (never contains an address), e.g. `dns-53`.
    pub label: &'static str,
    /// Conditions.
    pub conditions: Vec<Condition>,
}

impl Rule {
    /// Deterministic Nextfo filter key.
    pub fn key(&self) -> Guid {
        filter_key(self.index)
    }

    /// Display name stored in WFP. Never contains an address.
    pub fn display_name(&self) -> String {
        format!(
            "{FILTER_NAME_PREFIX}{} {} {} ({})",
            self.action.as_str(),
            self.kind.as_str(),
            self.label,
            self.family.as_str()
        )
    }

    /// Whether this rule is a first-hop permit (its address is sensitive).
    pub fn is_first_hop(&self) -> bool {
        self.kind == RuleKind::FirstHop
    }
}

/// Whether audit output shows first-hop addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redaction {
    /// Replace first-hop addresses and ports with `<FIRST-HOP>` /
    /// `<FIRST-HOP-PORT>` (default for output).
    FirstHop,
    /// Print everything (tests with documentation addresses only).
    None,
}

fn prefix(s: &str) -> Prefix {
    s.parse().expect("built-in prefix")
}

/// Hard cap on generated/validated rule count (G-26). A generated set
/// is at most ~68 rules; the cap keeps index arithmetic and WFP
/// enumeration bounded and makes the u16 index conversion total.
pub const MAX_RULES: usize = 256;

struct Builder {
    rules: Vec<Rule>,
}

impl Builder {
    fn push(
        &mut self,
        action: Action,
        family: Family,
        tier: Tier,
        kind: RuleKind,
        label: &'static str,
        conditions: Vec<Condition>,
    ) {
        if self.rules.len() >= MAX_RULES {
            // Unreachable for capped inputs (see generate_rules); a
            // truncated set fails validate_rule_set on the apply path
            // instead of panicking here (G-26).
            return;
        }
        let index = u16::try_from(self.rules.len()).expect("MAX_RULES fits u16");
        self.rules.push(Rule {
            index,
            action,
            family,
            tier,
            kind,
            label,
            conditions,
        });
    }
}

/// Generates the ordered fail-closed rule list for `policy`.
pub fn generate_rules(policy: &GuardPolicy) -> Vec<Rule> {
    use Action::*;
    use Condition::*;
    let mut b = Builder { rules: Vec::new() };

    // Tier: permits that must beat every block.
    b.push(
        Permit,
        Family::V4,
        Tier::Permit,
        RuleKind::Loopback,
        "127.0.0.0/8",
        vec![RemotePrefix(prefix("127.0.0.0/8"))],
    );
    b.push(
        Permit,
        Family::V6,
        Tier::Permit,
        RuleKind::Loopback,
        "::1",
        vec![RemotePrefix(Prefix::host(IpAddr::V6(Ipv6Addr::LOCALHOST)))],
    );
    if let TunPermit::Luid(luid) = policy.tun {
        for family in [Family::V4, Family::V6] {
            b.push(
                Permit,
                family,
                Tier::Permit,
                RuleKind::Tun,
                "tun-interface",
                vec![LocalInterface(luid)],
            );
        }
    }
    let protos: &[Proto] = match policy.transport {
        Transport::Tcp => &[Proto::Tcp],
        Transport::Udp => &[Proto::Udp],
        Transport::TcpUdp => &[Proto::Tcp, Proto::Udp],
    };
    for addr in policy.first_hop_addrs.iter().take(MAX_FIRST_HOP_ADDRS) {
        for proto in protos {
            b.push(
                Permit,
                Family::of(*addr),
                Tier::Permit,
                RuleKind::FirstHop,
                match (policy.role, proto) {
                    (crate::policy::HopRole::Landing, Proto::Tcp) => "landing-tcp",
                    (crate::policy::HopRole::Landing, Proto::Udp) => "landing-udp",
                    (crate::policy::HopRole::Front, Proto::Tcp) => "front-tcp",
                    (crate::policy::HopRole::Front, Proto::Udp) => "front-udp",
                },
                vec![
                    RemotePrefix(Prefix::host(*addr)),
                    RemotePort(PortMatch::Single(policy.port)),
                    Protocol(*proto),
                ],
            );
        }
    }
    // DHCP is restricted to the limited broadcast plus the LAN prefix(es)
    // (renewals go unicast to a server on the NIC subnet). Several
    // RemotePrefix conditions on one filter are OR'ed by WFP (same field
    // key), AND'ed with the port / protocol conditions.
    let mut dhcp4 = vec![
        Protocol(Proto::Udp),
        LocalPort(PortMatch::Single(68)),
        RemotePort(PortMatch::Single(67)),
        RemotePrefix(Prefix::host(IpAddr::V4(Ipv4Addr::BROADCAST))),
    ];
    dhcp4.extend(
        policy
            .lan
            .iter()
            .take(MAX_LAN_PREFIXES)
            .filter(|p| p.is_ipv4())
            .map(|p| RemotePrefix(*p)),
    );
    b.push(
        Permit,
        Family::V4,
        Tier::Permit,
        RuleKind::Dhcp,
        "dhcp-68-67",
        dhcp4,
    );
    // DHCPv6: All_DHCP_Relay_Agents_and_Servers (ff02::1:2), link-local
    // servers, and the IPv6 LAN prefix(es).
    let mut dhcp6 = vec![
        Protocol(Proto::Udp),
        LocalPort(PortMatch::Single(546)),
        RemotePort(PortMatch::Single(547)),
        RemotePrefix(prefix("ff02::1:2/128")),
        RemotePrefix(prefix("fe80::/10")),
    ];
    dhcp6.extend(
        policy
            .lan
            .iter()
            .take(MAX_LAN_PREFIXES)
            .filter(|p| !p.is_ipv4())
            .map(|p| RemotePrefix(*p)),
    );
    b.push(
        Permit,
        Family::V6,
        Tier::Permit,
        RuleKind::Dhcp,
        "dhcpv6-546-547",
        dhcp6,
    );

    // Tier: name resolution off the tunnel is blocked (beats the LAN permit).
    for family in [Family::V4, Family::V6] {
        b.push(
            Block,
            family,
            Tier::NameResolutionBlock,
            RuleKind::NameResolution,
            "dns-53",
            vec![RemotePort(PortMatch::Single(53))],
        );
        b.push(
            Block,
            family,
            Tier::NameResolutionBlock,
            RuleKind::NameResolution,
            "dot-853",
            vec![RemotePort(PortMatch::Single(853))],
        );
        b.push(
            Block,
            family,
            Tier::NameResolutionBlock,
            RuleKind::NameResolution,
            "mdns-5353",
            vec![RemotePort(PortMatch::Single(5353))],
        );
        b.push(
            Block,
            family,
            Tier::NameResolutionBlock,
            RuleKind::NameResolution,
            "llmnr-5355",
            vec![RemotePort(PortMatch::Single(5355))],
        );
        b.push(
            Block,
            family,
            Tier::NameResolutionBlock,
            RuleKind::NameResolution,
            "netbios-137-139",
            vec![RemotePort(PortMatch::Range(137, 139))],
        );
    }

    // Tier: current LAN subnet and IPv6 link-local.
    for lan in policy.lan.iter().take(MAX_LAN_PREFIXES) {
        b.push(
            Permit,
            Family::of(lan.addr()),
            Tier::Lan,
            RuleKind::Lan,
            "nic-subnet",
            vec![RemotePrefix(*lan)],
        );
    }
    b.push(
        Permit,
        Family::V6,
        Tier::Lan,
        RuleKind::LinkLocal,
        "fe80::/10",
        vec![RemotePrefix(prefix("fe80::/10"))],
    );

    // Tier: public IPv6 block, then default block.
    b.push(
        Block,
        Family::V6,
        Tier::PublicV6Block,
        RuleKind::PublicV6,
        "2000::/3",
        vec![RemotePrefix(prefix("2000::/3"))],
    );
    b.push(
        Block,
        Family::V4,
        Tier::DefaultBlock,
        RuleKind::Default,
        "all",
        vec![],
    );
    b.push(
        Block,
        Family::V6,
        Tier::DefaultBlock,
        RuleKind::Default,
        "all",
        vec![],
    );

    b.rules
}

/// Reduces a generated condition to its read-back shape (G-22/G-25).
pub(crate) fn condition_shape(c: &Condition) -> ConditionShape {
    match *c {
        Condition::RemotePrefix(p) => ConditionShape::RemotePrefix(p),
        Condition::RemotePort(PortMatch::Single(p)) => ConditionShape::RemotePort(p, p),
        Condition::RemotePort(PortMatch::Range(lo, hi)) => ConditionShape::RemotePort(lo, hi),
        Condition::LocalPort(PortMatch::Single(p)) => ConditionShape::LocalPort(p, p),
        Condition::LocalPort(PortMatch::Range(lo, hi)) => ConditionShape::LocalPort(lo, hi),
        Condition::Protocol(p) => ConditionShape::Protocol(p.number()),
        Condition::LocalInterface(luid) => ConditionShape::LocalInterface(luid),
    }
}

/// Validates an explicit rule list before it may replace the installed
/// policy (G-25). The public apply path must never install an empty or
/// partial set: both unconditional default blocks are required, indices
/// are sequential, every permit is a generated shape (G-22), and blocks
/// are the generated name-resolution / public-v6 / default shapes.
/// Returns a static reason on failure.
pub(crate) fn validate_rule_set(rules: &[Rule]) -> Result<(), &'static str> {
    if rules.is_empty() {
        return Err("empty rule set would replace the guard with no filters");
    }
    if rules.len() > MAX_RULES {
        return Err("rule set exceeds the maximum rule count");
    }
    for (i, rule) in rules.iter().enumerate() {
        if usize::from(rule.index) != i {
            return Err("rule indices must be sequential from 0");
        }
        let shapes: Vec<ConditionShape> = rule.conditions.iter().map(condition_shape).collect();
        match rule.action {
            Action::Permit => {
                if !permit_shape_verified(rule.family.as_str(), Some(rule.tier.weight()), &shapes) {
                    return Err("permit rule is not a generated fail-closed shape");
                }
            }
            Action::Block => match rule.kind {
                RuleKind::Default => {
                    if rule.tier != Tier::DefaultBlock || !rule.conditions.is_empty() {
                        return Err("default block must be unconditional at the default tier");
                    }
                }
                RuleKind::NameResolution => {
                    let ok = rule.tier == Tier::NameResolutionBlock
                        && matches!(
                            shapes.as_slice(),
                            [ConditionShape::RemotePort(53, 53)
                                | ConditionShape::RemotePort(853, 853)
                                | ConditionShape::RemotePort(5353, 5353)
                                | ConditionShape::RemotePort(5355, 5355)
                                | ConditionShape::RemotePort(137, 139)]
                        );
                    if !ok {
                        return Err("name-resolution block is not a generated shape");
                    }
                }
                RuleKind::PublicV6 => {
                    let ok = rule.tier == Tier::PublicV6Block
                        && rule.family == Family::V6
                        && matches!(
                            shapes.as_slice(),
                            [ConditionShape::RemotePrefix(p)] if p.to_string() == "2000::/3"
                        );
                    if !ok {
                        return Err("public-v6 block is not a generated shape");
                    }
                }
                _ => return Err("block rule kind is not a generated block kind"),
            },
        }
    }
    for family in [Family::V4, Family::V6] {
        if !rules
            .iter()
            .any(|r| r.family == family && r.kind == RuleKind::Default && r.action == Action::Block)
        {
            return Err("rule set is missing an unconditional default block");
        }
    }
    Ok(())
}

/// One audit line per rule, stable enough to assert on.
///
/// Format: `<action> <family> w=<weight> <kind> <label> [conditions...]`.
pub fn audit_lines(rules: &[Rule], redaction: Redaction) -> Vec<String> {
    rules
        .iter()
        .map(|r| {
            let mut line = format!(
                "{} {} w={} {} {}",
                r.action.as_str(),
                r.family.as_str(),
                r.tier.weight(),
                r.kind.as_str(),
                r.label
            );
            for c in &r.conditions {
                line.push(' ');
                match c {
                    Condition::RemotePrefix(p) => {
                        if r.is_first_hop() && redaction == Redaction::FirstHop {
                            line.push_str("remote=<FIRST-HOP>");
                        } else {
                            line.push_str(&format!("remote={p}"));
                        }
                    }
                    Condition::RemotePort(p) => {
                        if r.is_first_hop() && redaction == Redaction::FirstHop {
                            line.push_str("rport=<FIRST-HOP-PORT>");
                        } else {
                            line.push_str(&format!("rport={p}"));
                        }
                    }
                    Condition::LocalPort(p) => line.push_str(&format!("lport={p}")),
                    Condition::Protocol(p) => line.push_str(&format!("proto={}", p.as_str())),
                    Condition::LocalInterface(_) => line.push_str("if=tun"),
                }
            }
            line
        })
        .collect()
}

/// A simulated outbound connection for [`evaluate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Probe {
    /// Remote address.
    pub remote: IpAddr,
    /// Remote port.
    pub remote_port: u16,
    /// Local port.
    pub local_port: u16,
    /// Protocol.
    pub proto: Proto,
    /// Local interface LUID.
    pub interface: u64,
}

impl Probe {
    /// A probe with an ephemeral local port.
    pub fn new(remote: IpAddr, remote_port: u16, proto: Proto, interface: u64) -> Self {
        Self {
            remote,
            remote_port,
            local_port: 50000,
            proto,
            interface,
        }
    }
}

/// Whether every condition of `rule` matches, with WFP semantics:
/// conditions on the same field (here: several `RemotePrefix`) are OR'ed,
/// different fields are AND'ed.
fn rule_matches(rule: &Rule, p: &Probe) -> bool {
    let mut any_prefix = false;
    let mut prefix_hit = false;
    for c in &rule.conditions {
        if let Condition::RemotePrefix(prefix) = c {
            any_prefix = true;
            prefix_hit |= prefix.contains(p.remote);
        } else if !condition_matches(c, p) {
            return false;
        }
    }
    !any_prefix || prefix_hit
}

fn condition_matches(c: &Condition, p: &Probe) -> bool {
    match c {
        Condition::RemotePrefix(prefix) => prefix.contains(p.remote),
        Condition::RemotePort(m) => m.matches(p.remote_port),
        Condition::LocalPort(m) => m.matches(p.local_port),
        Condition::Protocol(proto) => *proto == p.proto,
        Condition::LocalInterface(luid) => *luid == p.interface,
    }
}

/// Pure model of the engine: the highest-tier matching rule decides.
/// Returns `None` when no Nextfo rule matches (never happens with a
/// generated set because of the default blocks).
pub fn evaluate<'a>(rules: &'a [Rule], probe: &Probe) -> Option<&'a Rule> {
    let family = Family::of(probe.remote);
    rules
        .iter()
        .filter(|r| r.family == family)
        .filter(|r| rule_matches(r, probe))
        .max_by(|a, b| a.tier.cmp(&b.tier).then(b.index.cmp(&a.index)))
}

/// IPv4 loopback, for tests and callers.
pub const LOOPBACK_V4: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::{build_policy, FirstHopInput, GuardInput, HopRole};

    const TUN: u64 = 0x0011_2233;
    const NIC: u64 = 0x0044_5566;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn policy(role: HopRole, host: &str, transport: Transport, tun: Option<u64>) -> GuardPolicy {
        build_policy(&GuardInput {
            first_hop: FirstHopInput {
                role,
                host: host.into(),
                resolved: vec![],
                port: 443,
                transport,
            },
            tun_luid: tun,
            lan: vec!["192.168.50.0/24".parse().unwrap()],
            extra_lan: vec![],
        })
        .unwrap()
    }

    fn single_hop() -> Vec<Rule> {
        generate_rules(&policy(
            HopRole::Landing,
            "203.0.113.10",
            Transport::Tcp,
            Some(TUN),
        ))
    }

    fn decide(rules: &[Rule], probe: Probe) -> Action {
        evaluate(rules, &probe)
            .expect("default block always matches")
            .action
    }

    #[test]
    fn single_hop_audit_is_stable() {
        let lines = audit_lines(&single_hop(), Redaction::None);
        let expected = vec![
            "permit v4 w=15 loopback 127.0.0.0/8 remote=127.0.0.0/8",
            "permit v6 w=15 loopback ::1 remote=::1/128",
            "permit v4 w=15 tun tun-interface if=tun",
            "permit v6 w=15 tun tun-interface if=tun",
            "permit v4 w=15 first-hop landing-tcp remote=203.0.113.10/32 rport=443 proto=tcp",
            "permit v4 w=15 dhcp dhcp-68-67 proto=udp lport=68 rport=67 remote=255.255.255.255/32 remote=192.168.50.0/24",
            "permit v6 w=15 dhcp dhcpv6-546-547 proto=udp lport=546 rport=547 remote=ff02::1:2/128 remote=fe80::/10",
            "block v4 w=12 name-resolution dns-53 rport=53",
            "block v4 w=12 name-resolution dot-853 rport=853",
            "block v4 w=12 name-resolution mdns-5353 rport=5353",
            "block v4 w=12 name-resolution llmnr-5355 rport=5355",
            "block v4 w=12 name-resolution netbios-137-139 rport=137-139",
            "block v6 w=12 name-resolution dns-53 rport=53",
            "block v6 w=12 name-resolution dot-853 rport=853",
            "block v6 w=12 name-resolution mdns-5353 rport=5353",
            "block v6 w=12 name-resolution llmnr-5355 rport=5355",
            "block v6 w=12 name-resolution netbios-137-139 rport=137-139",
            "permit v4 w=8 lan nic-subnet remote=192.168.50.0/24",
            "permit v6 w=8 link-local fe80::/10 remote=fe80::/10",
            "block v6 w=2 public-v6 2000::/3 remote=2000::/3",
            "block v4 w=1 default all",
            "block v6 w=1 default all",
        ];
        assert_eq!(lines, expected);
    }

    #[test]
    fn audit_redacts_first_hop_by_default() {
        let lines = audit_lines(&single_hop(), Redaction::FirstHop);
        let joined = lines.join("\n");
        assert!(!joined.contains("203.0.113.10"));
        assert!(joined
            .contains("first-hop landing-tcp remote=<FIRST-HOP> rport=<FIRST-HOP-PORT> proto=tcp"));
        // Name-resolution ports are not first-hop ports and stay visible.
        assert!(joined.contains("dns-53 rport=53"));
        // Non-sensitive prefixes are still shown.
        assert!(joined.contains("remote=192.168.50.0/24"));
    }

    #[test]
    fn display_names_never_contain_addresses() {
        for r in single_hop() {
            let name = r.display_name();
            assert!(name.starts_with("Nextfo: "), "{name}");
            assert!(!name.contains("203.0.113"), "{name}");
            assert!(!name.contains("192.168"), "{name}");
        }
    }

    #[test]
    fn indices_and_keys_are_sequential_and_unique() {
        let rules = single_hop();
        for (i, r) in rules.iter().enumerate() {
            assert_eq!(usize::from(r.index), i);
            assert!(crate::ids::is_nextfo_filter_key(r.key()));
        }
        let mut keys: Vec<_> = rules.iter().map(Rule::key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), rules.len());
    }

    #[test]
    fn tiers_are_ordered_and_homogeneous() {
        assert!(Tier::Permit.weight() > Tier::NameResolutionBlock.weight());
        assert!(Tier::NameResolutionBlock.weight() > Tier::Lan.weight());
        assert!(Tier::Lan.weight() > Tier::PublicV6Block.weight());
        assert!(Tier::PublicV6Block.weight() > Tier::DefaultBlock.weight());
        assert!(Tier::Permit.weight() <= 15);
        for r in single_hop() {
            let expected = match r.tier {
                Tier::Permit | Tier::Lan => Action::Permit,
                _ => Action::Block,
            };
            assert_eq!(r.action, expected, "{}", r.display_name());
        }
        // Generated list is already in descending tier order.
        let rules = single_hop();
        assert!(rules.windows(2).all(|w| w[0].tier >= w[1].tier));
    }

    #[test]
    fn first_hop_is_permitted_only_on_its_port_and_protocol() {
        let rules = single_hop();
        let hop = ip("203.0.113.10");
        assert_eq!(
            decide(&rules, Probe::new(hop, 443, Proto::Tcp, NIC)),
            Action::Permit
        );
        assert_eq!(
            decide(&rules, Probe::new(hop, 80, Proto::Tcp, NIC)),
            Action::Block
        );
        assert_eq!(
            decide(&rules, Probe::new(hop, 443, Proto::Udp, NIC)),
            Action::Block
        );
        assert_eq!(
            decide(&rules, Probe::new(ip("203.0.113.11"), 443, Proto::Tcp, NIC)),
            Action::Block
        );
    }

    #[test]
    fn public_traffic_off_tunnel_is_blocked() {
        let rules = single_hop();
        assert_eq!(
            decide(&rules, Probe::new(ip("203.0.113.77"), 443, Proto::Tcp, NIC)),
            Action::Block
        );
        assert_eq!(
            decide(&rules, Probe::new(ip("203.0.113.77"), 443, Proto::Udp, NIC)),
            Action::Block
        );
        // Through the TUN adapter it is permitted.
        assert_eq!(
            decide(&rules, Probe::new(ip("203.0.113.77"), 443, Proto::Tcp, TUN)),
            Action::Permit
        );
    }

    #[test]
    fn dns_and_name_services_are_blocked_off_tunnel_even_on_lan() {
        let rules = single_hop();
        let router = ip("192.168.50.1");
        for (port, proto) in [
            (53, Proto::Udp),
            (53, Proto::Tcp),
            (853, Proto::Tcp),
            (853, Proto::Udp),
            (5353, Proto::Udp),
            (5355, Proto::Udp),
            (137, Proto::Udp),
            (138, Proto::Udp),
            (139, Proto::Tcp),
        ] {
            let hit = evaluate(&rules, &Probe::new(router, port, proto, NIC)).unwrap();
            assert_eq!(hit.action, Action::Block, "port {port}");
            assert_eq!(hit.kind, RuleKind::NameResolution, "port {port}");
            // Multicast name services, too.
            let mc = if port == 5353 {
                ip("224.0.0.251")
            } else {
                ip("224.0.0.252")
            };
            assert_eq!(
                decide(&rules, Probe::new(mc, port, proto, NIC)),
                Action::Block
            );
        }
        for resolver in ["fe80::1", "2001:db8::53"] {
            assert_eq!(
                decide(&rules, Probe::new(ip(resolver), 53, Proto::Udp, NIC)),
                Action::Block,
                "{resolver}"
            );
        }
        // DNS via the tunnel is permitted.
        assert_eq!(
            decide(&rules, Probe::new(ip("203.0.113.53"), 53, Proto::Udp, TUN)),
            Action::Permit
        );
    }

    #[test]
    fn lan_by_ip_still_works() {
        let rules = single_hop();
        let hit = evaluate(
            &rules,
            &Probe::new(ip("192.168.50.20"), 445, Proto::Tcp, NIC),
        )
        .unwrap();
        assert_eq!(hit.action, Action::Permit);
        assert_eq!(hit.kind, RuleKind::Lan);
        // Other private ranges are not the current subnet.
        for other in ["192.168.51.20", "10.0.0.5", "172.16.0.5"] {
            assert_eq!(
                decide(&rules, Probe::new(ip(other), 445, Proto::Tcp, NIC)),
                Action::Block,
                "{other}"
            );
        }
    }

    #[test]
    fn dhcp_and_loopback_are_permitted() {
        let rules = single_hop();
        let dhcp = Probe {
            remote: ip("255.255.255.255"),
            remote_port: 67,
            local_port: 68,
            proto: Proto::Udp,
            interface: NIC,
        };
        assert_eq!(decide(&rules, dhcp), Action::Permit);
        let dhcp6 = Probe {
            remote: ip("ff02::1:2"),
            remote_port: 547,
            local_port: 546,
            proto: Proto::Udp,
            interface: NIC,
        };
        assert_eq!(decide(&rules, dhcp6), Action::Permit);
        // Unicast renewal to a server on the LAN subnet.
        let renew = Probe {
            remote: ip("192.168.50.1"),
            ..dhcp
        };
        assert_eq!(decide(&rules, renew), Action::Permit);
        let renew6 = Probe {
            remote: ip("fe80::1"),
            ..dhcp6
        };
        assert_eq!(decide(&rules, renew6), Action::Permit);
        assert_eq!(
            decide(&rules, Probe::new(LOOPBACK_V4, 17890, Proto::Tcp, 1)),
            Action::Permit
        );
        assert_eq!(
            decide(&rules, Probe::new(ip("::1"), 17890, Proto::Tcp, 1)),
            Action::Permit
        );
    }

    #[test]
    fn public_ipv6_is_blocked_and_link_local_is_permitted() {
        let rules = single_hop();
        let hit = evaluate(
            &rules,
            &Probe::new(ip("2001:db8::80"), 443, Proto::Tcp, NIC),
        )
        .unwrap();
        assert_eq!(hit.action, Action::Block);
        assert_eq!(hit.kind, RuleKind::PublicV6);
        assert_eq!(
            decide(&rules, Probe::new(ip("fe80::1234"), 445, Proto::Tcp, NIC)),
            Action::Permit
        );
        // ULA is not a LAN exception unless it is the NIC subnet.
        assert_eq!(
            decide(&rules, Probe::new(ip("fd00::1"), 445, Proto::Tcp, NIC)),
            Action::Block
        );
    }

    #[test]
    fn pending_tun_keeps_public_blocked_but_first_hop_open() {
        let rules = generate_rules(&policy(
            HopRole::Landing,
            "203.0.113.10",
            Transport::Tcp,
            None,
        ));
        assert!(rules.iter().all(|r| r.kind != RuleKind::Tun));
        assert_eq!(
            decide(&rules, Probe::new(ip("203.0.113.77"), 443, Proto::Tcp, TUN)),
            Action::Block
        );
        assert_eq!(
            decide(&rules, Probe::new(ip("203.0.113.10"), 443, Proto::Tcp, NIC)),
            Action::Permit
        );
    }

    #[test]
    fn two_hop_permits_the_front_not_the_landing() {
        let rules = generate_rules(&policy(
            HopRole::Front,
            "2001:db8::443",
            Transport::Udp,
            Some(TUN),
        ));
        let lines = audit_lines(&rules, Redaction::None);
        assert!(lines.contains(
            &"permit v6 w=15 first-hop front-udp remote=2001:db8::443/128 rport=443 proto=udp"
                .to_string()
        ));
        assert!(!lines.iter().any(|l| l.contains("landing-")));
        let front = ip("2001:db8::443");
        let hit = evaluate(&rules, &Probe::new(front, 443, Proto::Udp, NIC)).unwrap();
        assert_eq!(hit.action, Action::Permit);
        assert_eq!(hit.kind, RuleKind::FirstHop);
        // The landing is reached only through the front, never directly.
        assert_eq!(
            decide(&rules, Probe::new(ip("203.0.113.10"), 443, Proto::Tcp, NIC)),
            Action::Block
        );
    }

    #[test]
    fn tcp_udp_transport_emits_both_protocols() {
        let rules = generate_rules(&policy(
            HopRole::Landing,
            "203.0.113.10",
            Transport::TcpUdp,
            Some(TUN),
        ));
        let first: Vec<_> = rules.iter().filter(|r| r.is_first_hop()).collect();
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].label, "landing-tcp");
        assert_eq!(first[1].label, "landing-udp");
    }

    /// Review item 5: the DHCP permit is not a public UDP 68 -> 67 hole.
    #[test]
    fn dhcp_permit_is_restricted_to_broadcast_and_lan() {
        let rules = single_hop();
        let dhcp = rules.iter().find(|r| r.label == "dhcp-68-67").unwrap();
        assert!(dhcp.conditions.contains(&Condition::RemotePrefix(
            "255.255.255.255/32".parse().unwrap()
        )));
        assert!(dhcp
            .conditions
            .contains(&Condition::RemotePrefix("192.168.50.0/24".parse().unwrap())));
        for public in ["203.0.113.67", "203.0.113.200", "192.168.51.1"] {
            let probe = Probe {
                remote: ip(public),
                remote_port: 67,
                local_port: 68,
                proto: Proto::Udp,
                interface: NIC,
            };
            assert_eq!(decide(&rules, probe), Action::Block, "{public}");
        }
        let probe6 = Probe {
            remote: ip("2001:db8::67"),
            remote_port: 547,
            local_port: 546,
            proto: Proto::Udp,
            interface: NIC,
        };
        assert_eq!(decide(&rules, probe6), Action::Block);
    }

    #[test]
    fn dhcp_without_lan_is_broadcast_only() {
        let p = build_policy(&GuardInput {
            first_hop: FirstHopInput {
                role: HopRole::Landing,
                host: "203.0.113.10".into(),
                resolved: vec![],
                port: 443,
                transport: Transport::Tcp,
            },
            tun_luid: Some(TUN),
            lan: vec![],
            extra_lan: vec![],
        })
        .unwrap();
        let rules = generate_rules(&p);
        let dhcp = rules.iter().find(|r| r.label == "dhcp-68-67").unwrap();
        let prefixes: Vec<_> = dhcp
            .conditions
            .iter()
            .filter(|c| matches!(c, Condition::RemotePrefix(_)))
            .collect();
        assert_eq!(prefixes.len(), 1);
        let unicast = Probe {
            remote: ip("192.168.50.1"),
            remote_port: 67,
            local_port: 68,
            proto: Proto::Udp,
            interface: NIC,
        };
        assert_eq!(decide(&rules, unicast), Action::Block);
    }

    #[test]
    fn validate_rule_set_accepts_generated_and_rejects_partial() {
        // G-25: the generated set passes; empty, block-less, widened,
        // and mis-indexed sets do not.
        assert!(validate_rule_set(&single_hop()).is_ok());
        assert!(validate_rule_set(&[]).is_err());
        let mut no_blocks = single_hop();
        no_blocks.retain(|r| r.kind != RuleKind::Default);
        for (i, r) in no_blocks.iter_mut().enumerate() {
            r.index = i as u16;
        }
        assert!(validate_rule_set(&no_blocks).is_err());
        let mut widened = single_hop();
        widened[4].conditions.clear(); // first-hop permit, unconditional
        assert!(validate_rule_set(&widened).is_err());
        let mut misindexed = single_hop();
        misindexed[0].index = 9;
        assert!(validate_rule_set(&misindexed).is_err());
        let mut one_family = single_hop();
        one_family.retain(|r| !(r.kind == RuleKind::Default && r.family == Family::V6));
        for (i, r) in one_family.iter_mut().enumerate() {
            r.index = i as u16;
        }
        assert!(validate_rule_set(&one_family).is_err());
    }

    #[test]
    fn generate_rules_never_panics_on_oversized_policy() {
        // G-26: a hand-built policy far beyond the caps generates a
        // bounded set instead of panicking on the u16 index.
        let mut p = policy(
            HopRole::Landing,
            "203.0.113.10",
            Transport::TcpUdp,
            Some(TUN),
        );
        p.first_hop_addrs = (0..5000)
            .map(|i| IpAddr::from([203, 0, (i / 250) as u8, (i % 250) as u8]))
            .collect();
        p.lan = (0..5000)
            .map(|_| "192.168.50.0/24".parse().unwrap())
            .collect();
        let rules = generate_rules(&p);
        assert!(rules.len() <= MAX_RULES, "{}", rules.len());
        assert!(validate_rule_set(&rules).is_ok());
    }
}
