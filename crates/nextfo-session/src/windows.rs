//! Windows implementations: the real guard engine, the real TUN steps
//! (bypass routes + clash-rs sidecar + DNS), and session preparation
//! (preflight, first-hop resolution with the cache, LAN selection, chain).
//! Moved from `nextfo-cli`'s `main.rs` (M5 PR-d1). Never called by tests.

use std::net::IpAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use nextfo_core::{LandingConfig, ProxyNode};
use nextfo_dataplane::clashrs_config::TUN_ADAPTER_NAME;
use nextfo_dataplane::route_exceptions::{classify_host, HostLiteral};
use nextfo_dataplane::tun_windows::{
    preflight_default_route, resolve_before_tun, tun_adapter_luid, PhysicalNic, WindowsTunGuard,
};
use nextfo_dataplane::{ClashRsSidecar, Dataplane};
use nextfo_guard::{ApplyReport, CleanupReport, FirstHopInput, GuardError, GuardPolicy};

use crate::first_hop_cache::{resolution_failed_hint, resolve_with_cache, BlockPresence, HopCache};
use crate::flow::{GuardOps, TunSteps};
use crate::lan::{
    classify_refresh_failure, select_lan, tun_adapter_present, tun_presence_miss_is_fatal,
    AdapterDetector, AdapterLan, LanSelection, RefreshDisposition, RefreshFailureKind, StaticLan,
    TunPresenceObservation,
};

/// Minimum spacing between live TUN-adapter probes in `check_dataplane`
/// (S-13): callers poll as often as every 250 ms, enumeration must not.
const TUN_PRESENCE_PROBE_INTERVAL: Duration = Duration::from_secs(5);
use crate::plan::{ConnectionPlan, PhysicalEgress, PlanTicket, SourceRevision};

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
    pub plan: ConnectionPlan,
}

pub struct PrepareRequest<'a> {
    pub landing: &'a LandingConfig,
    pub front: Option<&'a ProxyNode>,
    pub control_socks: String,
    pub ticket: PlanTicket,
    pub revision: SourceRevision,
}

fn egress(nic: &PhysicalNic) -> PhysicalEgress {
    PhysicalEgress {
        index: nic.index,
        identity: nic.identity.clone(),
        alias: nic.alias.clone(),
        gateway: nic.gateway_v4,
        subnets: nic.subnets.clone(),
    }
}

/// Preflight + resolution (with the first-hop cache) + LAN selection +
/// pinned chain. Nothing is changed on the system.
pub fn prepare(
    request: PrepareRequest<'_>,
    cache: &mut dyn HopCache,
    block: &dyn BlockPresence,
    say: &mut dyn FnMut(String),
    warn: &mut dyn FnMut(String),
) -> Result<Prepared, String> {
    let PrepareRequest {
        landing,
        front,
        control_socks,
        ticket,
        revision,
    } = request;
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
    let plan = ConnectionPlan::build(
        ticket,
        revision,
        egress(&nic),
        landing,
        front,
        &landing_resolved,
        &front_resolved,
        lan,
        control_socks,
    )
    .map_err(|e| e.to_string())?;
    Ok(Prepared { nic, plan })
}

/// Real TUN steps: bypass routes, clash-rs TUN sidecar, DNS hijack target.
pub struct WindowsTunSteps {
    nic: Option<PhysicalNic>,
    plan: ConnectionPlan,
    source_check: Box<dyn Fn() -> Result<SourceRevision, String> + Send>,
    refresh_ticket: Option<PlanTicket>,
    invalidated: bool,
    /// Consecutive transient LAN-refresh failures (S-7); reset by any
    /// successful refresh validation.
    transient_refresh_failures: u32,
    #[cfg(test)]
    physical_fixture: Option<PhysicalEgress>,
    dataplane: ClashRsSidecar,
    routes: Option<WindowsTunGuard>,
    running: bool,
    recorded_tun_ready: bool,
    recorded_dns_applied: bool,
    /// S-13 live TUN-presence probe throttle / consecutive-miss count.
    last_tun_presence_probe: Option<Instant>,
    tun_presence_misses: u32,
}

/// Passive facts from the owned process and recovery ledger. Degraded
/// evidence by design (S-13): `tun_ready` / `dns_applied` are recorded
/// setup completion, never live TUN/DNS health, and must only ever be
/// reported as recorded state. Live evidence is limited to the throttled
/// TUN-adapter presence probe in `check_dataplane`; TUN forwarding, DNS
/// hijacking, and a deadlocked-but-alive dataplane are not measured.
pub struct PassiveTunObservation {
    pub child: nextfo_dataplane::clashrs_sidecar::ChildObservation,
    /// Recorded setup completion only; not a live TUN measurement.
    pub tun_ready: bool,
    /// Recorded setup completion only; not a live DNS measurement.
    pub dns_applied: bool,
    pub tun_cleanup: bool,
    pub dns_cleanup: bool,
}

impl WindowsTunSteps {
    fn validate_refresh_input(&mut self, policy: Option<&GuardPolicy>) -> Result<(), String> {
        // S-7: a failure to *observe* (NIC snapshot / source re-read) or a
        // detector-vs-validation snapshot disagreement keeps the session
        // and the previously installed policy for a bounded retry; only an
        // observed mismatch against the plan invalidates. Either way the
        // candidate policy is refused here, so an unvalidated plan is
        // never applied while the session is kept.
        let result: Result<(), (RefreshFailureKind, String)> = (|| {
            let selected = self.plan.egress();
            let current = nextfo_dataplane::tun_windows::read_selected_physical_nic(
                selected.index,
                &selected.alias,
            )
            .map_err(|_| {
                (
                    RefreshFailureKind::SnapshotUnavailable,
                    "connection plan physical adapter unavailable".to_string(),
                )
            })?;
            let revision =
                (self.source_check)().map_err(|e| (RefreshFailureKind::SourceUnavailable, e))?;
            let ticket = self.refresh_ticket.as_ref().ok_or((
                RefreshFailureKind::MissingTicket,
                "connection plan refresh unavailable".to_string(),
            ))?;
            self.plan
                .validate_refresh(&revision, &egress(&current), ticket)
                .map_err(|e| (RefreshFailureKind::Plan(e), e.to_string()))?;
            if let Some(policy) = policy {
                self.plan
                    .validate_refreshed_lan(policy, &egress(&current))
                    .map_err(|e| (RefreshFailureKind::Plan(e), e.to_string()))?;
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                self.transient_refresh_failures = 0;
                Ok(())
            }
            Err((kind, message)) => {
                self.transient_refresh_failures = self.transient_refresh_failures.saturating_add(1);
                match classify_refresh_failure(kind, self.transient_refresh_failures) {
                    RefreshDisposition::RetryKeepingSession => Err(format!(
                        "{message}; previous policy kept, refresh will retry on the next network change"
                    )),
                    RefreshDisposition::InvalidateSession => {
                        self.invalidated = true;
                        Err(message)
                    }
                }
            }
        }
    }
    /// Same route/sidecar owner for the explicitly unguarded CLI mode.
    /// Does not apply WFP or invent a TUN permit/LUID.
    pub fn start_unguarded(&mut self) -> Result<(), String> {
        self.start_dataplane()?;
        self.recorded_tun_ready = true;
        Ok(())
    }
    fn start_dataplane(&mut self) -> Result<(), String> {
        self.validate_current()?;
        let nic = self
            .nic
            .take()
            .ok_or_else(|| "TUN session already started".to_string())?;
        self.routes = Some(WindowsTunGuard::new(nic));
        self.routes
            .as_mut()
            .expect("route owner")
            .apply_planned_routes(self.plan.bypass())
            .map_err(|e| e.to_string())?;
        self.validate_current()?;
        self.dataplane
            .start(self.plan.chain())
            .map_err(|e| e.to_string())?;
        self.running = true;
        Ok(())
    }
    /// Steps for `prepared`. `landing_host` / `front_host` are the original
    /// (unpinned) hosts, used for the bypass routes. `clash_bin` must already
    /// have passed the caller's binary policy.
    pub fn new(
        prepared: Prepared,
        clash_bin: PathBuf,
        wintun_dll: PathBuf,
        source_check: Box<dyn Fn() -> Result<SourceRevision, String> + Send>,
    ) -> (Self, FirstHopInput, LanSelection, u32) {
        let mut dataplane = ClashRsSidecar::new(clash_bin);
        dataplane.set_wintun_dll(wintun_dll);
        dataplane.set_outbound_interface(prepared.plan.egress().alias.clone());
        dataplane.set_dns_policy(prepared.plan.dns());
        let if_index = prepared.nic.index;
        let hop = prepared.plan.first_hop().clone();
        let lan = prepared.plan.lan().clone();
        (
            Self {
                nic: Some(prepared.nic),
                source_check,
                refresh_ticket: None,
                invalidated: false,
                transient_refresh_failures: 0,
                #[cfg(test)]
                physical_fixture: None,
                plan: prepared.plan,
                dataplane,
                routes: None,
                running: false,
                recorded_tun_ready: false,
                recorded_dns_applied: false,
                last_tun_presence_probe: None,
                tun_presence_misses: 0,
            },
            hop,
            lan,
            if_index,
        )
    }
}

impl WindowsTunSteps {
    pub fn invalidated(&self) -> bool {
        self.invalidated
    }
    fn validate_current(&self) -> Result<(), String> {
        let selected = self.plan.egress();
        #[cfg(test)]
        if let Some(current) = &self.physical_fixture {
            return self
                .plan
                .validate(&(self.source_check)()?, current)
                .map_err(|e| e.to_string());
        }
        let current = nextfo_dataplane::tun_windows::read_selected_physical_nic(
            selected.index,
            &selected.alias,
        )
        .map_err(|_| "connection plan physical adapter unavailable".to_string())?;
        self.plan
            .validate(&(self.source_check)()?, &egress(&current))
            .map_err(|e| e.to_string())
    }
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
    fn network_event(&mut self) {
        self.plan.network_event();
    }
    fn begin_refresh(&mut self) -> Result<(), String> {
        // A ticket that cannot be minted means the session generation moved
        // on (or is exhausted): a definite plan mismatch, not a transient
        // observation failure, so invalidate rather than retry (S-7).
        self.refresh_ticket = Some(self.plan.refresh_ticket().map_err(|e| {
            self.invalidated = true;
            e.to_string()
        })?);
        self.validate_refresh()
    }
    fn validate_refresh(&mut self) -> Result<(), String> {
        self.validate_refresh_input(None)
    }
    fn validate_refresh_policy(&mut self, policy: &GuardPolicy) -> Result<(), String> {
        self.validate_refresh_input(Some(policy))
    }
    fn validate_plan(&mut self, hop: &FirstHopInput, lan: &LanSelection) -> Result<(), String> {
        self.plan
            .validate_policy(hop, lan)
            .map_err(|e| e.to_string())?;
        self.validate_current()
    }
    fn start_tun(&mut self) -> Result<u64, String> {
        self.start_dataplane()?;
        let luid = tun_adapter_luid(TUN_ADAPTER_NAME, Duration::from_secs(15))
            .map_err(|e| e.to_string())?;
        self.recorded_tun_ready = true;
        Ok(luid)
    }

    fn check_dataplane(&mut self) -> Result<(), String> {
        if self.invalidated {
            return Err("connection plan invalidated; cleanup required".into());
        }
        // Process existence alone was the old verdict (S-13). Add live
        // TUN-adapter presence as measured evidence, throttled and with
        // a consecutive-miss bound so enumeration churn cannot tear the
        // session down on one sample. This still does not prove TUN
        // forwarding or DNS hijacking, and a deadlocked dataplane whose
        // adapter stays up still passes: degraded evidence, labelled as
        // such, never recorded state dressed up as measurement.
        self.dataplane.check_running()?;
        if !self.recorded_tun_ready {
            return Ok(());
        }
        let now = Instant::now();
        if self
            .last_tun_presence_probe
            .is_some_and(|last| now.duration_since(last) < TUN_PRESENCE_PROBE_INTERVAL)
        {
            return Ok(());
        }
        self.last_tun_presence_probe = Some(now);
        let observation = match nextfo_netwatch::windows::enumerate_adapters() {
            Ok(adapters) if tun_adapter_present(&adapters, TUN_ADAPTER_NAME) => {
                TunPresenceObservation::Present
            }
            Ok(_) => TunPresenceObservation::Absent,
            Err(_) => TunPresenceObservation::Unobservable,
        };
        match observation {
            TunPresenceObservation::Present => {
                self.tun_presence_misses = 0;
                Ok(())
            }
            TunPresenceObservation::Absent | TunPresenceObservation::Unobservable => {
                self.tun_presence_misses = self.tun_presence_misses.saturating_add(1);
                if tun_presence_miss_is_fatal(self.tun_presence_misses) {
                    Err(
                        "TUN adapter not observed up while the dataplane process runs; restoring routes and DNS"
                            .into(),
                    )
                } else {
                    Ok(())
                }
            }
        }
    }

    fn finish_setup(&mut self) -> Result<(), String> {
        self.validate_current()?;
        let result = match self.routes.as_mut() {
            Some(r) => r
                .apply_planned_dns(self.plan.dns())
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
        self.last_tun_presence_probe = None;
        self.tun_presence_misses = 0;
        let _cleanup = nextfo_dataplane::windows_helper::enter_cleanup();
        let mut errors = Vec::new();
        // stop is idempotent and must also retry a retained profile from a
        // failed start/stop; the old running bit was cleared too early.
        match self.dataplane.stop() {
            Ok(()) => self.running = false,
            Err(e) => errors.push(e.to_string()),
        }
        if let Some(routes) = self.routes.as_mut() {
            let selected = self.plan.egress();
            let same_owner =
                nextfo_dataplane::tun_windows::read_physical_nic(selected.index, &selected.alias)
                    .is_ok_and(|current| self.plan.owns_egress(&egress(&current)));
            if !same_owner {
                errors.push(
                    "physical adapter cleanup identity unconfirmed; resources retained".into(),
                );
            } else if let Err(e) = routes.restore() {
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
        let lan = select_lan(&StaticLan(Vec::new()));
        let nic = PhysicalNic {
            index: 12,
            identity: "fixture-guid".into(),
            alias: "fixture".into(),
            gateway_v4: Some(IpAddr::from([192, 168, 1, 1])),
            subnets: Vec::new(),
            dns_v4: Vec::new(),
            dns_v4_dhcp: true,
            dns_v6: Vec::new(),
            dns_v6_dhcp: true,
        };
        let revision = SourceRevision {
            landing: [1; 32],
            subscription: None,
        };
        let plan = ConnectionPlan::build(
            crate::plan::PlanAuthority::default().ticket().unwrap(),
            revision.clone(),
            egress(&nic),
            &landing,
            None,
            &addresses,
            &[],
            lan,
            "127.0.0.1:17890".into(),
        )
        .unwrap();
        let physical = egress(&nic);
        let prepared = Prepared { nic, plan };
        let (mut steps, hop, lan, _) = WindowsTunSteps::new(
            prepared,
            PathBuf::from("must-not-execute"),
            PathBuf::from("must-not-read"),
            Box::new(move || Ok(revision.clone())),
        );
        steps.physical_fixture = Some(physical);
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
