//! Windows implementations: the real guard engine, the real TUN steps
//! (bypass routes + clash-rs sidecar + DNS), and session preparation
//! (preflight, first-hop resolution with the cache, LAN selection, chain).
//! Moved from `nextfo-cli`'s `main.rs` (M5 PR-d1). Never called by tests.

use std::net::IpAddr;
use std::path::PathBuf;
use std::time::Duration;

use nextfo_core::{LandingConfig, ProxyNode};
use nextfo_dataplane::clashrs_config::TUN_ADAPTER_NAME;
use nextfo_dataplane::route_exceptions::{classify_host, HostLiteral};
use nextfo_dataplane::tun_windows::{
    preflight_default_route, resolve_before_tun, tun_adapter_luid, PhysicalNic, WindowsTunGuard,
};
use nextfo_dataplane::{ChainConfig, ClashRsSidecar, Dataplane, Inbound};
use nextfo_guard::{ApplyReport, CleanupReport, FirstHopInput, GuardError, GuardPolicy};

use crate::first_hop_cache::{resolution_failed_hint, resolve_with_cache, BlockPresence, HopCache};
use crate::flow::{GuardOps, TunSteps};
use crate::hop::{first_hop_input, pin_front, pin_landing};
use crate::lan::{select_lan, AdapterDetector, AdapterLan, LanSelection, StaticLan};

/// The real engine.
pub struct RealGuard;

impl GuardOps for RealGuard {
    fn apply(&mut self, policy: &GuardPolicy) -> Result<ApplyReport, GuardError> {
        // The caller's acknowledgement (CLI flags, or the service's
        // authorized connect request) was already checked.
        nextfo_guard::apply_acknowledged(policy, true)
    }
    fn cleanup(&mut self) -> Result<CleanupReport, GuardError> {
        nextfo_guard::cleanup()
    }
}

/// The live LAN detector for the adapter chosen at connect time.
pub fn adapter_detector(if_index: u32) -> AdapterDetector {
    AdapterDetector {
        enumerate: Box::new(|| {
            nextfo_netwatch::windows::enumerate_adapters().map_err(|e| e.to_string())
        }),
        tun_name: TUN_ADAPTER_NAME.to_string(),
        only_if_index: Some(if_index),
    }
}

/// Resolves a landing / front host before TUN is up. Literals are returned
/// as-is; the address is never printed.
pub fn resolve_host_quietly(
    host: &str,
    say: &mut dyn FnMut(String),
) -> Result<Vec<IpAddr>, String> {
    match classify_host(host) {
        HostLiteral::Literal(ip) => Ok(vec![ip]),
        HostLiteral::Domain(_) => {
            say("resolving a landing or front host before TUN is up (address not printed).".into());
            resolve_before_tun(host).map_err(|e| e.to_string())
        }
    }
}

/// Everything a guarded session needs, computed before the guard goes on.
pub struct Prepared {
    /// The default-route physical NIC.
    pub nic: PhysicalNic,
    /// The first hop the guard permits.
    pub first_hop: FirstHopInput,
    /// LAN exception.
    pub lan: LanSelection,
    /// Landing addresses resolved before the guard.
    pub landing_resolved: Vec<IpAddr>,
    /// Front addresses resolved before the guard (empty in single-hop).
    pub front_resolved: Vec<IpAddr>,
    /// clash-rs chain with hop hosts pinned to the resolved addresses.
    pub chain: ChainConfig,
}

/// Preflight + resolution (with the first-hop cache) + LAN selection +
/// pinned chain. Nothing is changed on the system.
pub fn prepare(
    landing: &LandingConfig,
    front: Option<&ProxyNode>,
    control_socks: String,
    cache: &mut dyn HopCache,
    block: &dyn BlockPresence,
    say: &mut dyn FnMut(String),
    warn: &mut dyn FnMut(String),
) -> Result<Prepared, String> {
    let nic = preflight_default_route().map_err(|e| e.to_string())?;

    let resolve_one = |host: &str,
                       cache: &mut dyn HopCache,
                       say: &mut dyn FnMut(String),
                       warn: &mut dyn FnMut(String)|
     -> Result<Vec<IpAddr>, String> {
        let mut quiet_say = Vec::new();
        let r = resolve_with_cache(
            host,
            &mut |h| resolve_host_quietly(h, &mut |l| quiet_say.push(l)),
            cache,
            block,
            say,
            warn,
        );
        for l in quiet_say {
            say(l);
        }
        r.map(|hop| hop.addrs)
            .map_err(|e| format!("{e}\n{}", resolution_failed_hint()))
    };
    let landing_resolved = resolve_one(&landing.server, cache, say, warn)?;
    let front_resolved = match front {
        Some(node) => resolve_one(&node.server, cache, say, warn)?,
        None => Vec::new(),
    };

    // M5 PR-c: the actual prefixes of the default-route physical adapter;
    // the preflight snapshot is the fallback.
    let lan = match nextfo_netwatch::windows::enumerate_adapters() {
        Ok(adapters) => select_lan(&AdapterLan {
            adapters,
            tun_name: TUN_ADAPTER_NAME.to_string(),
            only_if_index: Some(nic.index),
        }),
        Err(e) => {
            warn(format!(
                "adapter enumeration failed ({e}); using the preflight NIC subnets"
            ));
            select_lan(&StaticLan(nic.subnets.clone()))
        }
    };
    say(format!(
        "guard: LAN exception from the physical NIC: {} prefix(es) accepted, {} skipped (not private or too broad)",
        lan.accepted.len(),
        lan.skipped
    ));
    let first_hop = first_hop_input(
        landing,
        &landing_resolved,
        front.map(|f| (f, front_resolved.as_slice())),
    );

    // clash-rs must not need system DNS for the hops once the guard is on.
    let mut pinned_landing = landing.clone();
    pin_landing(&mut pinned_landing, &landing_resolved);
    let mut pinned_front = front.cloned();
    if let Some(f) = pinned_front.as_mut() {
        pin_front(f, &front_resolved);
    }
    let chain = ChainConfig {
        landing: pinned_landing,
        front: pinned_front,
        inbound: Inbound::Tun { control_socks },
    };
    Ok(Prepared {
        nic,
        first_hop,
        lan,
        landing_resolved,
        front_resolved,
        chain,
    })
}

/// Real TUN steps: bypass routes, clash-rs TUN sidecar, DNS hijack target.
pub struct WindowsTunSteps {
    nic: Option<PhysicalNic>,
    landing_host: String,
    front_host: Option<String>,
    landing_resolved: Vec<IpAddr>,
    front_resolved: Vec<IpAddr>,
    chain: ChainConfig,
    dataplane: ClashRsSidecar,
    routes: Option<WindowsTunGuard>,
    running: bool,
    recorded_tun_ready: bool,
    recorded_dns_applied: bool,
}

/// Passive facts from the owned process and recovery ledger.
pub struct PassiveTunObservation {
    pub child: nextfo_dataplane::clashrs_sidecar::ChildObservation,
    pub tun_ready: bool,
    pub dns_applied: bool,
    pub tun_cleanup: bool,
    pub dns_cleanup: bool,
}

impl WindowsTunSteps {
    /// Steps for `prepared`. `landing_host` / `front_host` are the original
    /// (unpinned) hosts, used for the bypass routes. `clash_bin` must already
    /// have passed the caller's binary policy.
    pub fn new(
        prepared: Prepared,
        landing_host: String,
        front_host: Option<String>,
        clash_bin: PathBuf,
        wintun_dll: PathBuf,
    ) -> (Self, FirstHopInput, LanSelection, u32) {
        let mut dataplane = ClashRsSidecar::new(clash_bin);
        dataplane.set_wintun_dll(wintun_dll);
        dataplane.set_outbound_interface(prepared.nic.alias.clone());
        let if_index = prepared.nic.index;
        (
            Self {
                nic: Some(prepared.nic),
                landing_host,
                front_host,
                landing_resolved: prepared.landing_resolved,
                front_resolved: prepared.front_resolved,
                chain: prepared.chain,
                dataplane,
                routes: None,
                running: false,
                recorded_tun_ready: false,
                recorded_dns_applied: false,
            },
            prepared.first_hop,
            prepared.lan,
            if_index,
        )
    }
}

impl WindowsTunSteps {
    /// Recorded completion and dirty ledger only; never live NIC/DNS health.
    pub fn passive_observation(&mut self) -> PassiveTunObservation {
        use nextfo_dataplane::clashrs_sidecar::ChildObservation as C;
        let (routes, dns) = self
            .routes
            .as_ref()
            .map(WindowsTunGuard::pending_steps)
            .unwrap_or_default();
        let child = self.dataplane.passive_child();
        PassiveTunObservation {
            child,
            tun_ready: self.recorded_tun_ready,
            dns_applied: self.recorded_dns_applied,
            tun_cleanup: routes || matches!(child, C::Running | C::Unknown),
            dns_cleanup: dns,
        }
    }
    /// Puts the clash-rs session directory under `base`, an existing
    /// SYSTEM / Administrators-only directory (the service's
    /// `%ProgramData%\Nextfo\run`), instead of `%TEMP%`.
    pub fn set_protected_base(&mut self, base: PathBuf) {
        self.dataplane.set_protected_base(base);
    }

    /// Conservative in-memory ownership check, not a health probe.
    pub fn has_cleanup_resources(&self) -> bool {
        self.dataplane.has_cleanup_resources()
            || self
                .routes
                .as_ref()
                .is_some_and(WindowsTunGuard::has_cleanup_resources)
    }
}

impl TunSteps for WindowsTunSteps {
    fn start_tun(&mut self) -> Result<u64, String> {
        let nic = self
            .nic
            .take()
            .ok_or_else(|| "TUN session already started".to_string())?;
        self.routes = Some(WindowsTunGuard::new(nic));
        self.routes
            .as_mut()
            .expect("route owner")
            .apply_routes(
                &self.landing_host,
                &self.landing_resolved,
                self.front_host.as_deref(),
                &self.front_resolved,
            )
            .map_err(|e| e.to_string())?;
        self.dataplane
            .start(&self.chain)
            .map_err(|e| e.to_string())?;
        self.running = true;
        let luid = tun_adapter_luid(TUN_ADAPTER_NAME, Duration::from_secs(15))
            .map_err(|e| e.to_string())?;
        self.recorded_tun_ready = true;
        Ok(luid)
    }

    fn check_dataplane(&mut self) -> Result<(), String> {
        self.dataplane.check_running()
    }

    fn finish_setup(&mut self) -> Result<(), String> {
        let result = match self.routes.as_mut() {
            Some(r) => r
                .apply_physical_dns_hijack_target()
                .map_err(|e| e.to_string()),
            None => Err("routes were not set up".into()),
        };
        if result.is_ok() {
            self.recorded_dns_applied = true;
        }
        result
    }

    fn restore(&mut self) -> Result<(), String> {
        self.recorded_tun_ready = false;
        self.recorded_dns_applied = false;
        let _cleanup = nextfo_dataplane::windows_helper::enter_cleanup();
        let mut errors = Vec::new();
        // stop is idempotent and must also retry a retained profile from a
        // failed start/stop; the old running bit was cleared too early.
        match self.dataplane.stop() {
            Ok(()) => self.running = false,
            Err(e) => errors.push(e.to_string()),
        }
        if let Some(routes) = self.routes.as_mut() {
            if let Err(e) = routes.restore() {
                errors.push(e.to_string());
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_one_failure_does_not_create_a_cleanup_owner_or_touch_tun_steps() {
        struct Reject;
        impl GuardOps for Reject {
            fn apply(&mut self, _: &GuardPolicy) -> Result<ApplyReport, GuardError> {
                Err(GuardError::Injected)
            }
            fn cleanup(&mut self) -> Result<CleanupReport, GuardError> {
                panic!("startup never unlocks")
            }
        }
        let landing = crate::hop::fixtures::landing("fixture.invalid");
        let addresses = vec![IpAddr::from([192, 0, 2, 9])];
        let hop = first_hop_input(&landing, &addresses, None);
        let lan = select_lan(&StaticLan(Vec::new()));
        let prepared = Prepared {
            nic: PhysicalNic {
                index: 12,
                alias: "fixture".into(),
                gateway_v4: None,
                subnets: Vec::new(),
                dns_v4: Vec::new(),
                dns_v4_dhcp: true,
            },
            first_hop: hop.clone(),
            lan: lan.clone(),
            landing_resolved: addresses,
            front_resolved: Vec::new(),
            chain: ChainConfig {
                landing,
                front: None,
                inbound: Inbound::tun_default(),
            },
        };
        let (mut steps, hop, lan, _) = WindowsTunSteps::new(
            prepared,
            "fixture.invalid".into(),
            None,
            PathBuf::from("must-not-execute"),
            PathBuf::from("must-not-read"),
        );
        let outcome = crate::start(
            &mut Reject,
            &mut steps,
            &hop,
            &lan,
            nextfo_netwatch::Debouncer::default(),
            &mut |_| {},
            &mut |_| {},
        )
        .unwrap_err();
        assert!(matches!(outcome, crate::Outcome::Phase1Failed { .. }));
        assert!(steps.routes.is_none() && steps.nic.is_some());
        assert!(!steps.has_cleanup_resources());
        let facts = steps.passive_observation();
        assert_eq!(
            facts.child,
            nextfo_dataplane::clashrs_sidecar::ChildObservation::NotStarted
        );
        assert!(!facts.tun_ready && !facts.dns_applied && !facts.tun_cleanup && !facts.dns_cleanup);
        // Missing route owner must not record DNS completion.
        assert!(steps.finish_setup().is_err());
        assert!(!steps.passive_observation().dns_applied);
    }
}
