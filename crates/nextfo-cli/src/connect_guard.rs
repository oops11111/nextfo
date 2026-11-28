//! `connect --tun --guard`: wiring the M4 WFP guard into a TUN session.
//!
//! Everything here is platform-independent and driven through small traits
//! ([`GuardOps`], [`LanSource`], [`TunSteps`]) so the unit tests use fakes and
//! never touch WFP, routes, DNS, or a TUN adapter.
//!
//! Order (see `docs/policy/m4-wfp.md`, "connect --tun --guard"):
//!
//! 1. Before any TUN / route / DNS change: build a policy from the first
//!    hop's exact IPs / port / protocol plus the physical NIC's private LAN
//!    prefix(es), **without** a TUN permit, and apply it. Public traffic is
//!    blocked from here on.
//! 2. Start routes + the clash-rs TUN and read the TUN LUID.
//! 3. Re-apply the same policy **with** the TUN permit (one WFP transaction;
//!    a failure keeps the phase-1 block, `GuardError::KeptPrevious`).
//! 4. Point DNS at the hijack target and wait for Ctrl+C.
//! 5. Restore routes / DNS. By default the block is **kept** (fail-closed)
//!    and the unlock command is printed; with `--unlock-on-exit` cleanup runs
//!    only after routes and DNS were restored successfully.
//!
//! Every failure is fail-closed: once phase 1 succeeded, no failure path
//! removes the Nextfo filters; it restores routes / DNS, prints the unlock
//! command, and exits non-zero.

// The Windows TUN path is the only caller outside the unit tests.
#![cfg_attr(not(windows), allow(dead_code))]

use std::net::IpAddr;

use nextfo_core::{LandingConfig, LandingParams, ProxyKind, ProxyNode};
use nextfo_guard::{
    build_policy, ApplyReport, CleanupReport, FirstHopInput, GuardError, GuardInput, GuardPolicy,
    HopRole, Transport,
};

/// The line a user must acknowledge for `connect --tun --guard`.
pub(crate) const CONNECT_GUARD_ACK_LINE: &str =
    "我知道开启后公网只能经隧道；退出后默认保持阻断，需要手动解锁";

/// English hint printed next to [`CONNECT_GUARD_ACK_LINE`].
pub(crate) const CONNECT_GUARD_ACK_HINT: &str = "connect --tun --guard installs persistent fail-closed WFP filters before TUN starts. Public traffic is blocked except the first hop, the current LAN subnet, and (once up) the TUN adapter. On exit the block is KEPT unless --unlock-on-exit is given. Re-run with --guard --i-understand to continue.";

/// Recovery command printed whenever the block is kept.
pub(crate) const UNLOCK_COMMAND: &str = "nextfo-cli guard unlock --i-understand";

/// Flags of `connect` that belong to the guard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct GuardFlags {
    pub guard: bool,
    pub i_understand: bool,
    pub unlock_on_exit: bool,
}

/// Result of the flag / confirmation gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Gate {
    /// No guard: the plain M3 path.
    Off,
    /// Guard requested and acknowledged.
    On { unlock_on_exit: bool },
    /// Refuse with exit code 2 and this message. Nothing was changed.
    Refuse(String),
}

/// Checks the guard flags. Runs before any TUN / route / DNS / WFP action
/// (and before input files are read) on every platform.
pub(crate) fn gate(flags: GuardFlags) -> Gate {
    if !flags.guard {
        if flags.i_understand || flags.unlock_on_exit {
            return Gate::Refuse(
                "--i-understand / --unlock-on-exit only apply with --guard. Nothing was changed."
                    .into(),
            );
        }
        return Gate::Off;
    }
    if !flags.i_understand {
        return Gate::Refuse(format!(
            "{CONNECT_GUARD_ACK_LINE}\n{CONNECT_GUARD_ACK_HINT}\nNothing was changed."
        ));
    }
    Gate::On {
        unlock_on_exit: flags.unlock_on_exit,
    }
}

/// Guard engine operations used by connect (real: `nextfo_guard`).
pub(crate) trait GuardOps {
    fn apply(&mut self, policy: &GuardPolicy) -> Result<ApplyReport, GuardError>;
    fn cleanup(&mut self) -> Result<CleanupReport, GuardError>;
}

/// The real engine.
pub(crate) struct RealGuard;

impl GuardOps for RealGuard {
    fn apply(&mut self, policy: &GuardPolicy) -> Result<ApplyReport, GuardError> {
        // The connect-level acknowledgement was already checked by `gate`.
        nextfo_guard::apply_acknowledged(policy, true)
    }
    fn cleanup(&mut self) -> Result<CleanupReport, GuardError> {
        nextfo_guard::cleanup()
    }
}

/// Source of the current physical NIC's subnets (real: preflight snapshot).
pub(crate) trait LanSource {
    fn nic_subnets(&self) -> Vec<(IpAddr, u8)>;
}

/// LAN data from a list (the Windows preflight `PhysicalNic::subnets`, or
/// fake data in tests).
pub(crate) struct StaticLan(pub Vec<(IpAddr, u8)>);

impl LanSource for StaticLan {
    fn nic_subnets(&self) -> Vec<(IpAddr, u8)> {
        self.0.clone()
    }
}

/// LAN data from `GetAdaptersAddresses` (M5 PR-c): the physical adapters
/// that pass `nextfo_netwatch::lan::classify` (up, Ethernet / Wi-Fi, not a
/// tunnel, not the Nextfo TUN, not a known virtual adapter), optionally
/// restricted to the default-route interface. Their actual on-link prefixes
/// are used instead of the preflight snapshot.
pub(crate) struct AdapterLan {
    pub adapters: Vec<nextfo_netwatch::AdapterInfo>,
    pub tun_name: String,
    pub only_if_index: Option<u32>,
}

impl LanSource for AdapterLan {
    fn nic_subnets(&self) -> Vec<(IpAddr, u8)> {
        nextfo_netwatch::physical_subnets(&self.adapters, &self.tun_name, self.only_if_index)
    }
}

/// LAN prefixes accepted for the guard, plus how many NIC subnets were
/// skipped (not private / too broad / invalid).
pub(crate) type LanSelection = nextfo_netwatch::LanSelection;

/// Picks the NIC subnets that pass the PR-b `--lan` checks (private /
/// CGNAT / link-local IPv4, ULA / link-local IPv6, and not broader than
/// /16 or /48). Everything else is dropped, never widened. The logic lives
/// in `nextfo_netwatch::select_lan_prefixes` so the service re-detect path
/// uses the same filter.
pub(crate) fn select_lan(source: &dyn LanSource) -> LanSelection {
    nextfo_netwatch::select_lan_prefixes(&source.nic_subnets())
}

/// Transport of a landing as the first hop.
pub(crate) fn landing_transport(params: &LandingParams) -> Transport {
    match params {
        LandingParams::Hysteria2 { .. } => Transport::Udp,
        LandingParams::VlessReality { .. } | LandingParams::SsAead { .. } => Transport::Tcp,
    }
}

/// Transport of a front as the first hop.
pub(crate) fn front_transport(kind: &ProxyKind) -> Transport {
    match kind {
        ProxyKind::Hysteria2 { .. } => Transport::Udp,
        _ => Transport::Tcp,
    }
}

/// The first hop the guard permits: the landing in single-hop, the front
/// (only) in two-hop. `resolved` are the addresses resolved once before
/// apply (or the literal).
pub(crate) fn first_hop_input(
    landing: &LandingConfig,
    landing_resolved: &[IpAddr],
    front: Option<(&ProxyNode, &[IpAddr])>,
) -> FirstHopInput {
    match front {
        Some((node, resolved)) => FirstHopInput {
            role: HopRole::Front,
            host: node.server.clone(),
            resolved: resolved.to_vec(),
            port: node.port,
            transport: front_transport(&node.kind),
        },
        None => FirstHopInput {
            role: HopRole::Landing,
            host: landing.server.clone(),
            resolved: landing_resolved.to_vec(),
            port: landing.port,
            transport: landing_transport(&landing.params),
        },
    }
}

/// Builds the guard policy (`tun_luid = None` for phase 1).
pub(crate) fn assemble_policy(
    first_hop: &FirstHopInput,
    lan: &LanSelection,
    tun_luid: Option<u64>,
) -> Result<GuardPolicy, GuardError> {
    build_policy(&GuardInput {
        first_hop: first_hop.clone(),
        tun_luid,
        lan: lan.accepted.clone(),
        extra_lan: Vec::new(),
    })
    .map_err(GuardError::from)
}

/// With the guard on, clash-rs must not need system DNS for the hops (DNS
/// off the tunnel is blocked). Domains are replaced by the address resolved
/// once before apply; TLS names default to the original domain so SNI /
/// Host do not change. Literal hosts are left alone.
pub(crate) fn pin_host(server: &mut String, resolved: &[IpAddr]) -> Option<String> {
    if server.trim().parse::<IpAddr>().is_ok()
        || server
            .trim()
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .is_some_and(|s| s.parse::<IpAddr>().is_ok())
    {
        return None;
    }
    let pick = resolved
        .iter()
        .find(|ip| ip.is_ipv4())
        .or_else(|| resolved.first())?;
    let original = std::mem::replace(server, pick.to_string());
    Some(original)
}

fn empty(v: &Option<String>) -> bool {
    v.as_deref().map(str::trim).is_none_or(str::is_empty)
}

/// Pins the landing host. VLESS-REALITY carries its own server name and
/// SS has none, so only `server` changes.
pub(crate) fn pin_landing(landing: &mut LandingConfig, resolved: &[IpAddr]) {
    let _ = pin_host(&mut landing.server, resolved);
}

/// Pins a front host and keeps its TLS name / ws Host on the original
/// domain.
pub(crate) fn pin_front(front: &mut ProxyNode, resolved: &[IpAddr]) {
    let Some(domain) = pin_host(&mut front.server, resolved) else {
        return;
    };
    match &mut front.kind {
        ProxyKind::Vless {
            tls,
            reality,
            server_name,
            ws,
            ..
        } => {
            if (*tls || reality.is_some()) && empty(server_name) {
                *server_name = Some(domain.clone());
            }
            if let Some(ws) = ws {
                if !ws.headers.keys().any(|k| k.eq_ignore_ascii_case("host")) {
                    ws.headers.insert("Host".into(), domain);
                }
            }
        }
        ProxyKind::Hysteria2 { sni, .. } | ProxyKind::Anytls { sni, .. } if empty(sni) => {
            *sni = Some(domain);
        }
        _ => {}
    }
}

/// TUN session steps (real: routes + clash-rs + DNS on Windows).
pub(crate) trait TunSteps {
    /// Adds bypass routes, starts the clash-rs TUN, returns the TUN LUID.
    fn start_tun(&mut self) -> Result<u64, String>;
    /// Points the physical NIC DNS at the hijack target.
    fn finish_setup(&mut self) -> Result<(), String>;
    /// Blocks until Ctrl+C.
    fn wait(&mut self) -> Result<(), String>;
    /// Stops clash-rs and restores routes / DNS. Idempotent.
    fn restore(&mut self) -> Result<(), String>;
}

/// What happened, for the caller and the tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Phase 1 failed: TUN never started, routes / DNS untouched. `kept`
    /// says whether a previous Nextfo policy is still installed.
    Phase1Failed { kept_previous: bool },
    /// A later step failed: routes / DNS restored (or restore error
    /// reported), Nextfo block kept.
    FailedBlockKept { step: &'static str },
    /// Normal exit; block kept (default).
    StoppedBlockKept,
    /// Normal exit with --unlock-on-exit; cleanup ran.
    StoppedUnlocked,
    /// Normal exit, but restore failed: block kept even with
    /// --unlock-on-exit.
    RestoreFailedBlockKept,
    /// Normal exit, restore ok, --unlock-on-exit cleanup failed.
    UnlockFailed,
    /// The wait step failed, but `--unlock-on-exit` cleanup then succeeded.
    /// Exit 1 (the wait failed); the Nextfo block is gone.
    WaitFailedUnlocked,
}

impl Outcome {
    pub(crate) fn exit_code(&self) -> u8 {
        match self {
            Outcome::StoppedBlockKept | Outcome::StoppedUnlocked => 0,
            _ => 1,
        }
    }
}

/// Runs the guarded session. `say` receives user-facing lines (stdout for
/// progress, the caller decides); `warn` receives errors.
pub(crate) fn run_guarded(
    guard: &mut dyn GuardOps,
    steps: &mut dyn TunSteps,
    first_hop: &FirstHopInput,
    lan: &LanSelection,
    unlock_on_exit: bool,
    say: &mut dyn FnMut(String),
    warn: &mut dyn FnMut(String),
) -> Outcome {
    // Phase 1: block before any TUN / route / DNS change.
    let phase1 = match assemble_policy(first_hop, lan, None) {
        Ok(p) => p,
        Err(e) => {
            warn(format!("guard policy rejected; TUN not started: {e}"));
            return Outcome::Phase1Failed {
                kept_previous: false,
            };
        }
    };
    match guard.apply(&phase1) {
        Ok(report) => say(format!(
            "guard phase 1: {} filter(s) installed (first hop, LAN, DHCP; no TUN permit yet; public traffic blocked)",
            report.filters_added
        )),
        Err(e) => {
            let kept_previous = matches!(e, GuardError::KeptPrevious { .. });
            warn(format!("guard phase 1 failed; TUN not started: {e}"));
            if kept_previous {
                warn(format!(
                    "a previous Nextfo block is still installed. Remove it with: {UNLOCK_COMMAND}"
                ));
            }
            return Outcome::Phase1Failed { kept_previous };
        }
    }

    let fail = |steps: &mut dyn TunSteps,
                warn: &mut dyn FnMut(String),
                step: &'static str,
                why: String| {
        warn(format!("{step} failed: {why}"));
        if let Err(rest) = steps.restore() {
            warn(format!("failed to restore routes/DNS: {rest}"));
        }
        warn(format!(
            "the Nextfo WFP block is KEPT (fail-closed). Remove it with: {UNLOCK_COMMAND}"
        ));
        Outcome::FailedBlockKept { step }
    };

    let luid = match steps.start_tun() {
        Ok(luid) => luid,
        Err(why) => return fail(steps, warn, "TUN start", why),
    };

    // Phase 2: same policy plus the TUN permit, one transaction.
    let phase2 = match assemble_policy(first_hop, lan, Some(luid)) {
        Ok(p) => p,
        Err(e) => return fail(steps, warn, "guard phase 2", e.to_string()),
    };
    match guard.apply(&phase2) {
        Ok(report) => say(format!(
            "guard phase 2: {} filter(s) installed (TUN permitted by LUID)",
            report.filters_added
        )),
        Err(e) => return fail(steps, warn, "guard phase 2", e.to_string()),
    }

    if let Err(why) = steps.finish_setup() {
        return fail(steps, warn, "DNS setup", why);
    }

    let waited = steps.wait();
    if let Err(why) = &waited {
        warn(why.clone());
    }
    if let Err(why) = steps.restore() {
        warn(format!("failed to restore routes and DNS: {why}"));
        warn(format!(
            "the Nextfo WFP block is KEPT (fail-closed). Remove it with: {UNLOCK_COMMAND}"
        ));
        return Outcome::RestoreFailedBlockKept;
    }
    say("stopped; TUN, routes, and DNS restored; temporary clash-rs profile deleted.".into());

    if unlock_on_exit {
        match guard.cleanup() {
            Ok(report) => {
                say(format!(
                    "--unlock-on-exit: {report}. Protection is OFF: public traffic is no longer blocked."
                ));
                if waited.is_err() {
                    say("the wait step failed, but the Nextfo WFP block was unlocked.".into());
                    Outcome::WaitFailedUnlocked
                } else {
                    Outcome::StoppedUnlocked
                }
            }
            Err(e) => {
                warn(format!(
                    "--unlock-on-exit cleanup failed: {e}. The block may still be installed; run: {UNLOCK_COMMAND}"
                ));
                Outcome::UnlockFailed
            }
        }
    } else {
        say(format!(
            "the Nextfo WFP block is KEPT (fail-closed): public traffic stays blocked. Remove it with: {UNLOCK_COMMAND}"
        ));
        if waited.is_err() {
            Outcome::FailedBlockKept { step: "wait" }
        } else {
            Outcome::StoppedBlockKept
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nextfo_core::{LandingSupport, Secret};
    use nextfo_guard::rules::{generate_rules, RuleKind};
    use nextfo_guard::TunPermit;

    const TUN: u64 = 0x0011_2233;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    // ---------- gate ----------

    #[test]
    fn gate_requires_ack_and_guard() {
        assert_eq!(gate(GuardFlags::default()), Gate::Off);
        let no_ack = gate(GuardFlags {
            guard: true,
            ..Default::default()
        });
        match no_ack {
            Gate::Refuse(msg) => {
                assert!(msg.contains(CONNECT_GUARD_ACK_LINE));
                assert!(msg.contains("--i-understand"));
                assert!(msg.contains("Nothing was changed"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            gate(GuardFlags {
                guard: true,
                i_understand: true,
                unlock_on_exit: false
            }),
            Gate::On {
                unlock_on_exit: false
            }
        );
        assert_eq!(
            gate(GuardFlags {
                guard: true,
                i_understand: true,
                unlock_on_exit: true
            }),
            Gate::On {
                unlock_on_exit: true
            }
        );
        for stray in [
            GuardFlags {
                i_understand: true,
                ..Default::default()
            },
            GuardFlags {
                unlock_on_exit: true,
                ..Default::default()
            },
        ] {
            assert!(matches!(gate(stray), Gate::Refuse(_)));
        }
    }

    // ---------- LAN ----------

    #[test]
    fn lan_autodetect_keeps_only_private_prefixes() {
        let fake = StaticLan(vec![
            (ip("192.168.50.23"), 24),
            (ip("10.20.30.40"), 8),        // too broad
            (ip("203.0.113.5"), 24),       // public
            (ip("fe80::1234"), 64),        // link-local v6
            (ip("2001:db8:1::5"), 64),     // public v6
            (ip("fd12:3456:789a::1"), 64), // ULA
            (ip("192.168.50.99"), 24),     // duplicate after masking
            (ip("100.64.1.2"), 16),        // CGNAT
            (ip("192.168.1.1"), 40),       // invalid length
        ]);
        let sel = select_lan(&fake);
        let got: Vec<String> = sel.accepted.iter().map(|p| p.to_string()).collect();
        assert_eq!(
            got,
            vec![
                "192.168.50.0/24",
                "fe80::/64",
                "fd12:3456:789a::/64",
                "100.64.0.0/16"
            ]
        );
        assert_eq!(sel.skipped, 4);
    }

    #[test]
    fn adapter_lan_uses_physical_adapter_prefixes_only() {
        use nextfo_netwatch::AdapterInfo;
        let a =
            |index: u32, name: &str, desc: &str, if_type: u32, addrs: &[(&str, u8)]| AdapterInfo {
                if_index: index,
                friendly_name: name.into(),
                description: desc.into(),
                if_type,
                oper_up: true,
                tunnel_type: 0,
                addresses: addrs.iter().map(|(s, l)| (ip(s), *l)).collect(),
            };
        let src = AdapterLan {
            adapters: vec![
                a(
                    3,
                    "Ethernet",
                    "Intel(R) Ethernet",
                    6,
                    &[("192.168.50.23", 24), ("fe80::1", 64)],
                ),
                a(4, "Wi-Fi", "Intel(R) Wi-Fi 6", 71, &[("10.20.30.40", 24)]),
                a(20, "nextfo", "Nextfo Tunnel", 53, &[("192.168.200.1", 30)]),
                a(
                    21,
                    "NEXTFO",
                    "Looks like Ethernet",
                    6,
                    &[("172.19.0.1", 30)],
                ),
                a(
                    1,
                    "Loopback",
                    "Software Loopback Interface 1",
                    24,
                    &[("127.0.0.1", 8)],
                ),
                a(
                    22,
                    "vEthernet",
                    "Hyper-V Virtual Ethernet Adapter",
                    6,
                    &[("172.30.16.1", 20)],
                ),
            ],
            tun_name: "nextfo".into(),
            only_if_index: Some(3),
        };
        let got: Vec<String> = select_lan(&src)
            .accepted
            .iter()
            .map(|p| p.to_string())
            .collect();
        assert_eq!(got, vec!["192.168.50.0/24", "fe80::/64"]);
        let all = AdapterLan {
            only_if_index: None,
            ..src
        };
        let got: Vec<String> = select_lan(&all)
            .accepted
            .iter()
            .map(|p| p.to_string())
            .collect();
        assert_eq!(got, vec!["192.168.50.0/24", "fe80::/64", "10.20.30.0/24"]);
    }

    // ---------- policy assembly ----------

    fn landing(server: &str) -> LandingConfig {
        LandingConfig {
            name: "fixture".into(),
            server: server.into(),
            port: 443,
            params: LandingParams::SsAead {
                method: nextfo_core::SsMethod::Aes256Gcm,
                password: Secret::new("fixture-password"),
            },
            support: LandingSupport::ConnectReady,
        }
    }

    fn hy2_front(server: &str, sni: Option<&str>) -> ProxyNode {
        ProxyNode {
            id: nextfo_core::NodeId::from_hex("0123456789abcdef0123456789abcdef"),
            name: "front".into(),
            server: server.into(),
            port: 8443,
            kind: ProxyKind::Hysteria2 {
                password: Secret::new("fixture-password"),
                sni: sni.map(str::to_string),
                skip_cert_verify: None,
                obfs: None,
                obfs_password: None,
                ports: None,
                hop_interval: None,
                up: None,
                down: None,
            },
        }
    }

    fn lan() -> LanSelection {
        select_lan(&StaticLan(vec![(ip("192.168.50.23"), 24)]))
    }

    #[test]
    fn single_hop_policy_permits_only_the_landing() {
        let l = landing("example.com");
        let hop = first_hop_input(&l, &[ip("203.0.113.10"), ip("203.0.113.11")], None);
        assert_eq!(hop.role, HopRole::Landing);
        let p = assemble_policy(&hop, &lan(), None).unwrap();
        assert_eq!(
            p.first_hop_addrs,
            vec![ip("203.0.113.10"), ip("203.0.113.11")]
        );
        assert_eq!(p.port, 443);
        assert_eq!(p.transport, Transport::Tcp);
        assert_eq!(p.tun, TunPermit::Pending);
        assert_eq!(p.lan.len(), 1);
        let p2 = assemble_policy(&hop, &lan(), Some(TUN)).unwrap();
        assert_eq!(p2.tun, TunPermit::Luid(TUN));
    }

    #[test]
    fn two_hop_policy_permits_only_the_front() {
        let l = landing("203.0.113.20");
        let f = hy2_front("example.com", None);
        let front_ips = [ip("203.0.113.30")];
        let hop = first_hop_input(&l, &[ip("203.0.113.20")], Some((&f, &front_ips)));
        assert_eq!(hop.role, HopRole::Front);
        let p = assemble_policy(&hop, &lan(), Some(TUN)).unwrap();
        assert_eq!(p.first_hop_addrs, vec![ip("203.0.113.30")]);
        assert_eq!(p.port, 8443);
        assert_eq!(p.transport, Transport::Udp);
        let rules = generate_rules(&p);
        let first_hop: Vec<_> = rules
            .iter()
            .filter(|r| r.kind == RuleKind::FirstHop)
            .collect();
        assert!(!first_hop.is_empty());
        for r in &first_hop {
            assert!(r.label.starts_with("front-"), "{}", r.label);
        }
        // The landing address is never permitted directly.
        let text = nextfo_guard::audit_lines(&rules, nextfo_guard::Redaction::None).join("\n");
        assert!(!text.contains("203.0.113.20"), "{text}");
    }

    #[test]
    fn unresolved_domain_is_rejected() {
        let l = landing("example.com");
        let hop = first_hop_input(&l, &[], None);
        assert!(matches!(
            assemble_policy(&hop, &lan(), None),
            Err(GuardError::Policy(
                nextfo_guard::PolicyError::UnresolvedDomain
            ))
        ));
    }

    // ---------- pinning ----------

    #[test]
    fn pin_replaces_domain_and_keeps_tls_name() {
        let mut l = landing("example.com");
        pin_landing(&mut l, &[ip("2001:db8::1"), ip("203.0.113.10")]);
        assert_eq!(l.server, "203.0.113.10");

        let mut lit = landing("203.0.113.9");
        pin_landing(&mut lit, &[ip("203.0.113.10")]);
        assert_eq!(lit.server, "203.0.113.9");

        let mut f = hy2_front("front.example.com", None);
        pin_front(&mut f, &[ip("203.0.113.30")]);
        assert_eq!(f.server, "203.0.113.30");
        match &f.kind {
            ProxyKind::Hysteria2 { sni, .. } => {
                assert_eq!(sni.as_deref(), Some("front.example.com"))
            }
            _ => unreachable!(),
        }
        let mut f = hy2_front("front.example.com", Some("sni.example.com"));
        pin_front(&mut f, &[ip("203.0.113.30")]);
        match &f.kind {
            ProxyKind::Hysteria2 { sni, .. } => {
                assert_eq!(sni.as_deref(), Some("sni.example.com"))
            }
            _ => unreachable!(),
        }
    }

    // ---------- two-phase flow ----------

    #[derive(Default)]
    struct FakeGuard {
        applied: Vec<TunPermit>,
        installed: bool,
        fail_apply_at: Option<usize>,
        fail_kept_previous: bool,
        fail_cleanup: bool,
        cleanups: usize,
        log: Vec<&'static str>,
    }

    impl GuardOps for FakeGuard {
        fn apply(&mut self, policy: &GuardPolicy) -> Result<ApplyReport, GuardError> {
            self.log.push("apply");
            let n = self.applied.len();
            self.applied.push(policy.tun);
            if self.fail_apply_at == Some(n) {
                let cause = Box::new(GuardError::Injected);
                return Err(if self.installed || self.fail_kept_previous {
                    GuardError::KeptPrevious { cause }
                } else {
                    GuardError::RolledBack {
                        cause,
                        cleanup: Ok(CleanupReport::default()),
                    }
                });
            }
            self.installed = true;
            Ok(ApplyReport {
                replaced: CleanupReport::default(),
                filters_added: 10,
            })
        }
        fn cleanup(&mut self) -> Result<CleanupReport, GuardError> {
            self.log.push("cleanup");
            self.cleanups += 1;
            if self.fail_cleanup {
                return Err(GuardError::Injected);
            }
            self.installed = false;
            Ok(CleanupReport::default())
        }
    }

    #[derive(Default)]
    struct FakeSteps {
        fail: Option<&'static str>,
        log: Vec<&'static str>,
        tun_up: bool,
    }

    impl FakeSteps {
        fn step(&mut self, name: &'static str) -> Result<(), String> {
            self.log.push(name);
            if self.fail == Some(name) {
                Err(format!("{name} broke"))
            } else {
                Ok(())
            }
        }
    }

    impl TunSteps for FakeSteps {
        fn start_tun(&mut self) -> Result<u64, String> {
            self.step("start_tun")?;
            self.tun_up = true;
            Ok(TUN)
        }
        fn finish_setup(&mut self) -> Result<(), String> {
            self.step("finish_setup")
        }
        fn wait(&mut self) -> Result<(), String> {
            self.step("wait")
        }
        fn restore(&mut self) -> Result<(), String> {
            self.tun_up = false;
            self.step("restore")
        }
    }

    fn run(guard: &mut FakeGuard, steps: &mut FakeSteps, unlock: bool) -> (Outcome, Vec<String>) {
        let l = landing("203.0.113.10");
        let hop = first_hop_input(&l, &[ip("203.0.113.10")], None);
        let mut lines = Vec::new();
        let mut errs = Vec::new();
        let out = run_guarded(
            guard,
            steps,
            &hop,
            &lan(),
            unlock,
            &mut |s| lines.push(s),
            &mut |s| errs.push(s),
        );
        lines.extend(errs);
        (out, lines)
    }

    #[test]
    fn happy_path_applies_block_before_tun_then_tun_permit() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps::default();
        let (out, lines) = run(&mut g, &mut s, false);
        assert_eq!(out, Outcome::StoppedBlockKept);
        assert_eq!(out.exit_code(), 0);
        assert_eq!(g.applied, vec![TunPermit::Pending, TunPermit::Luid(TUN)]);
        assert_eq!(s.log, vec!["start_tun", "finish_setup", "wait", "restore"]);
        assert_eq!(g.cleanups, 0, "default exit keeps the block");
        assert!(g.installed);
        let text = lines.join("\n");
        assert!(text.contains(UNLOCK_COMMAND), "{text}");
        assert!(text.contains("KEPT"), "{text}");
    }

    #[test]
    fn unlock_on_exit_cleans_up_only_after_restore() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps::default();
        let (out, _) = run(&mut g, &mut s, true);
        assert_eq!(out, Outcome::StoppedUnlocked);
        assert_eq!(out.exit_code(), 0);
        assert_eq!(g.cleanups, 1);
        assert!(!g.installed);
        assert_eq!(s.log.last(), Some(&"restore"));
        assert!(!s.tun_up);
    }

    #[test]
    fn unlock_on_exit_is_skipped_when_restore_fails() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps {
            fail: Some("restore"),
            ..Default::default()
        };
        let (out, lines) = run(&mut g, &mut s, true);
        assert_eq!(out, Outcome::RestoreFailedBlockKept);
        assert_eq!(out.exit_code(), 1);
        assert_eq!(g.cleanups, 0);
        assert!(g.installed);
        assert!(lines.join("\n").contains(UNLOCK_COMMAND));
    }

    #[test]
    fn unlock_on_exit_cleanup_failure_exits_non_zero() {
        let mut g = FakeGuard {
            fail_cleanup: true,
            ..Default::default()
        };
        let mut s = FakeSteps::default();
        let (out, _) = run(&mut g, &mut s, true);
        assert_eq!(out, Outcome::UnlockFailed);
        assert_eq!(out.exit_code(), 1);
    }

    #[test]
    fn phase1_failure_never_starts_tun() {
        for kept in [false, true] {
            let mut g = FakeGuard {
                fail_apply_at: Some(0),
                fail_kept_previous: kept,
                ..Default::default()
            };
            let mut s = FakeSteps::default();
            let (out, lines) = run(&mut g, &mut s, true);
            assert_eq!(
                out,
                Outcome::Phase1Failed {
                    kept_previous: kept
                }
            );
            assert_eq!(out.exit_code(), 1);
            assert!(s.log.is_empty(), "no TUN / route / DNS step: {:?}", s.log);
            assert_eq!(g.cleanups, 0);
            assert_eq!(lines.join("\n").contains(UNLOCK_COMMAND), kept);
        }
    }

    #[test]
    fn tun_start_failure_restores_and_keeps_block() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps {
            fail: Some("start_tun"),
            ..Default::default()
        };
        let (out, lines) = run(&mut g, &mut s, true);
        assert_eq!(out, Outcome::FailedBlockKept { step: "TUN start" });
        assert_eq!(s.log, vec!["start_tun", "restore"]);
        assert_eq!(g.applied, vec![TunPermit::Pending]);
        assert_eq!(
            g.cleanups, 0,
            "failure never unlocks, even with --unlock-on-exit"
        );
        assert!(g.installed);
        assert!(lines.join("\n").contains(UNLOCK_COMMAND));
    }

    #[test]
    fn phase2_failure_keeps_phase1_block_and_restores() {
        let mut g = FakeGuard {
            fail_apply_at: Some(1),
            ..Default::default()
        };
        let mut s = FakeSteps::default();
        let (out, lines) = run(&mut g, &mut s, true);
        assert_eq!(
            out,
            Outcome::FailedBlockKept {
                step: "guard phase 2"
            }
        );
        assert_eq!(s.log, vec!["start_tun", "restore"]);
        assert_eq!(g.cleanups, 0);
        assert!(g.installed);
        let text = lines.join("\n");
        assert!(text.contains("previous Nextfo policy"), "{text}");
    }

    #[test]
    fn dns_setup_failure_restores_and_keeps_block() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps {
            fail: Some("finish_setup"),
            ..Default::default()
        };
        let (out, _) = run(&mut g, &mut s, true);
        assert_eq!(out, Outcome::FailedBlockKept { step: "DNS setup" });
        assert_eq!(s.log, vec!["start_tun", "finish_setup", "restore"]);
        assert_eq!(g.cleanups, 0);
    }

    #[test]
    fn wait_error_without_unlock_keeps_block() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps {
            fail: Some("wait"),
            ..Default::default()
        };
        let (out, lines) = run(&mut g, &mut s, false);
        assert_eq!(out, Outcome::FailedBlockKept { step: "wait" });
        assert_eq!(out.exit_code(), 1);
        assert_eq!(s.log, vec!["start_tun", "finish_setup", "wait", "restore"]);
        assert!(g.installed);
        let text = lines.join("\n");
        assert!(text.contains("KEPT"), "{text}");
        assert!(text.contains(UNLOCK_COMMAND), "{text}");
    }

    #[test]
    fn wait_error_with_unlock_success_reports_unlocked() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps {
            fail: Some("wait"),
            ..Default::default()
        };
        let (out, lines) = run(&mut g, &mut s, true);
        assert_eq!(out, Outcome::WaitFailedUnlocked);
        assert_eq!(out.exit_code(), 1);
        assert_eq!(g.cleanups, 1);
        assert!(!g.installed, "cleanup succeeded; the block must be gone");
        let text = lines.join("\n");
        assert!(text.contains("Protection is OFF"), "{text}");
        assert!(text.contains("block was unlocked"), "{text}");
        assert!(!text.contains("block is KEPT"), "{text}");
        assert!(!text.contains("stays blocked"), "{text}");
    }

    #[test]
    fn wait_error_with_unlock_failure_keeps_block() {
        let mut g = FakeGuard {
            fail_cleanup: true,
            ..Default::default()
        };
        let mut s = FakeSteps {
            fail: Some("wait"),
            ..Default::default()
        };
        let (out, lines) = run(&mut g, &mut s, true);
        // Cleanup also failed, so UnlockFailed (the block may still be
        // installed) rather than WaitFailedUnlocked or a success code.
        assert_eq!(out, Outcome::UnlockFailed);
        assert_eq!(out.exit_code(), 1);
        assert!(g.installed);
        let text = lines.join("\n");
        assert!(text.contains("cleanup failed"), "{text}");
        assert!(text.contains(UNLOCK_COMMAND), "{text}");
        assert!(!text.contains("Protection is OFF"), "{text}");
    }
}
