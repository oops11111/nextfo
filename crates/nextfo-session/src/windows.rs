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
    preflight_default_route, probe_tun_path, resolve_before_tun, tun_adapter_luid, PhysicalNic,
    TunPathObservation, TunSessionError, WindowsTunGuard,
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
    fn previous_block_present(&mut self) -> bool {
        // Conservative: an unreadable status cannot disprove a block.
        nextfo_guard::status().map_or(true, |s| !s.is_clean())
    }
}

/// The live LAN detector for the adapter chosen at connect time.
pub fn adapter_detector(if_index: u32) -> AdapterDetector {
    AdapterDetector {
        enumerate: Box::new(|| {
            nextfo_netwatch::windows::enumerate_adapters()
                .map(session_adapters)
                .map_err(|e| e.to_string())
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
    prepare_checked(request, cache, block, say, warn).map_err(|err| match err {
        PreparationError::Route(e) => e.to_string(),
        PreparationError::Other(message) => message,
    })
}

/// Keep the typed route failure until the service can choose a safe public category.
pub enum PreparationError {
    Route(TunSessionError),
    Other(String),
}
impl From<String> for PreparationError {
    fn from(value: String) -> Self {
        Self::Other(value)
    }
}
pub fn prepare_checked(
    request: PrepareRequest<'_>,
    cache: &mut dyn HopCache,
    block: &dyn BlockPresence,
    say: &mut dyn FnMut(String),
    warn: &mut dyn FnMut(String),
) -> Result<Prepared, PreparationError> {
    let PrepareRequest {
        landing,
        front,
        control_socks,
        ticket,
        revision,
    } = request;
    let nic = preflight_default_route().map_err(PreparationError::Route)?;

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
            adapters: session_adapters(adapters),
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
    /// fully successful event, never by its initial validation alone.
    transient_refresh_failures: u32,
    #[cfg(test)]
    physical_fixture: Option<PhysicalEgress>,
    dataplane: ClashRsSidecar,
    routes: Option<WindowsTunGuard>,
    recovery: Option<nextfo_dataplane::tun_windows::RecoveryWriter>,
    running: bool,
    recorded_tun_ready: bool,
    recorded_dns_applied: bool,
    /// S-13 live TUN-presence probe throttle / consecutive-miss count.
    last_tun_presence_probe: Option<Instant>,
    tun_presence_misses: u32,
    fatal_path: Option<TunPathObservation>,
    /// G-17: LUID observed at setup; the live probe must match it, not
    /// merely find some up adapter with the TUN name.
    tun_luid: Option<u64>,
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
            let current = self.refresh_egress().map_err(|err| {
                let kind = match err {
                    TunSessionError::AdapterChanged => {
                        RefreshFailureKind::Plan(crate::plan::PlanError::EgressChanged)
                    }
                    _ => RefreshFailureKind::SnapshotUnavailable,
                };
                (
                    kind,
                    "connection plan physical adapter unavailable".to_string(),
                )
            })?;
            // A definite replacement must not be hidden by an unreadable source.
            if !self.plan.owns_egress(&current) {
                return Err((
                    RefreshFailureKind::Plan(crate::plan::PlanError::EgressChanged),
                    "connection plan physical adapter changed".into(),
                ));
            }
            let revision =
                (self.source_check)().map_err(|e| (RefreshFailureKind::SourceUnavailable, e))?;
            let ticket = self.refresh_ticket.as_ref().ok_or((
                RefreshFailureKind::MissingTicket,
                "connection plan refresh unavailable".to_string(),
            ))?;
            self.plan
                .validate_refresh(&revision, &current, ticket)
                .map_err(|e| (RefreshFailureKind::Plan(e), e.to_string()))?;
            if let Some(policy) = policy {
                self.plan
                    .validate_refreshed_lan(policy, &current)
                    .map_err(|e| (RefreshFailureKind::Plan(e), e.to_string()))?;
            }
            Ok(())
        })();
        result.map_err(|(kind, message)| self.refresh_error(kind, message))
    }

    fn refresh_egress(&self) -> Result<PhysicalEgress, TunSessionError> {
        #[cfg(test)]
        if let Some(current) = &self.physical_fixture {
            return Ok(current.clone());
        }
        let selected = self.plan.egress();
        nextfo_dataplane::tun_windows::read_selected_physical_nic(selected.index, &selected.alias)
            .map(|nic| egress(&nic))
    }

    fn refresh_error(&mut self, kind: RefreshFailureKind, message: String) -> String {
        self.transient_refresh_failures = self.transient_refresh_failures.saturating_add(1);
        match classify_refresh_failure(kind, self.transient_refresh_failures) {
            RefreshDisposition::RetryKeepingSession => format!(
                "{message}; previous policy kept, refresh will retry on the next network change"
            ),
            RefreshDisposition::InvalidateSession => {
                self.invalidated = true;
                message
            }
        }
    }

    fn begin_refresh_with(
        &mut self,
        check_child: impl FnOnce(&mut ClashRsSidecar) -> Result<(), String>,
        refresh_dns: impl FnOnce(
            &mut WindowsTunGuard,
            nextfo_dataplane::TunnelDnsPolicy,
        ) -> Result<(), TunSessionError>,
    ) -> Result<(), String> {
        if self.invalidated
            || !self.running
            || !self.recorded_tun_ready
            || !self.recorded_dns_applied
            || self.routes.is_none()
        {
            self.invalidated = true;
            return Err("active TUN and DNS owner required for refresh".into());
        }
        self.refresh_ticket = Some(self.plan.refresh_ticket().map_err(|e| {
            self.invalidated = true;
            e.to_string()
        })?);
        self.validate_refresh()?;
        // Recorded setup cannot establish liveness. Check again at handoff
        // to the DNS owner; the child may still exit during inventory/write.
        if let Err(reason) = check_child(&mut self.dataplane) {
            self.invalidated = true;
            return Err(reason);
        }
        match refresh_dns(
            self.routes.as_mut().expect("checked owner"),
            self.plan.dns(),
        ) {
            Ok(()) => Ok(()),
            Err(TunSessionError::DnsSnapshotUnavailable) => Err(self.refresh_error(
                RefreshFailureKind::SnapshotUnavailable,
                "DNS adapter snapshot unavailable".into(),
            )),
            // Identity mismatches and ambiguous writes require the same owner
            // to restore its ledger. Never proceed to a candidate LAN policy.
            Err(_) => {
                self.recorded_dns_applied = false;
                self.invalidated = true;
                Err("DNS refresh failed; cleanup required".into())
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
        if !ClashRsSidecar::tun_build_pinned() {
            return Err("TUN requires the embedded Wintun build pin".into());
        }
        self.validate_current()?;
        let nic = self
            .nic
            .take()
            .ok_or_else(|| "TUN session already started".to_string())?;
        let mut routes = WindowsTunGuard::new(nic);
        if let Some(writer) = self.recovery.take() {
            routes = routes.with_recovery_writer(writer);
        }
        self.routes = Some(routes);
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
    /// Steps for `prepared`. The caller vets the source binary. The sidecar
    /// checks the staged executable against its embedded-Wintun build pin.
    pub fn new(
        prepared: Prepared,
        clash_bin: PathBuf,
        source_check: Box<dyn Fn() -> Result<SourceRevision, String> + Send>,
    ) -> (Self, FirstHopInput, LanSelection, u32) {
        let mut dataplane = ClashRsSidecar::new(clash_bin);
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
                recovery: None,
                running: false,
                recorded_tun_ready: false,
                recorded_dns_applied: false,
                last_tun_presence_probe: None,
                tun_presence_misses: 0,
                fatal_path: None,
                tun_luid: None,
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
    /// Compare with the landing actually pinned into this generation's chain,
    /// including when the first hop is an experimental front.
    pub fn pinned_landing(&self) -> Option<IpAddr> {
        let host = self.plan.chain().landing.server.trim();
        host.strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(host)
            .parse()
            .ok()
    }

    pub fn child_handle(&self) -> Option<std::os::windows::io::OwnedHandle> {
        self.dataplane.child_handle()
    }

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

    /// The service supplies persistence before the first route operation.
    /// G-31: a late or repeated set used to be stored silently and
    /// never reach the already-built route guard, so checkpoints
    /// quietly never happened. Refuse instead: the writer must be set
    /// exactly once, before start creates the route owner.
    pub fn set_recovery_writer(
        &mut self,
        writer: nextfo_dataplane::tun_windows::RecoveryWriter,
    ) -> Result<(), String> {
        if self.routes.is_some() || self.running {
            return Err("recovery writer must be set before the TUN session starts".into());
        }
        if self.recovery.is_some() {
            return Err("recovery writer is already set".into());
        }
        self.recovery = Some(writer);
        Ok(())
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

/// Fixed categories captured before the process and network owner are retired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealthFailure {
    Plan,
    Exited,
    ProcessUnknown,
    TunUnknown,
    Tun,
    Dns,
}

impl WindowsTunSteps {
    /// Only the failed sample, never a previous successful observation.
    pub fn fatal_path(&self) -> Option<TunPathObservation> {
        self.fatal_path
    }

    pub fn check_health(&mut self) -> Result<(), HealthFailure> {
        self.fatal_path = None;
        if self.invalidated {
            return Err(HealthFailure::Plan);
        }
        // Process existence alone was the old verdict (S-13). Add live
        // TUN-adapter presence as measured evidence, throttled and with
        // a consecutive-miss bound so enumeration churn cannot tear the
        // session down on one sample. This still does not prove TUN
        // forwarding or DNS hijacking, and a deadlocked dataplane whose
        // adapter stays up still passes: degraded evidence, labelled as
        // such, never recorded state dressed up as measurement.
        self.dataplane
            .check_running()
            .map_err(|_| match self.dataplane.passive_child() {
                nextfo_dataplane::clashrs_sidecar::ChildObservation::Exited => {
                    HealthFailure::Exited
                }
                _ => HealthFailure::ProcessUnknown,
            })?;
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
        // G-17: presence means the unique adapter with the TUN name is
        // up AND its LUID equals the one permitted at setup. A same-name
        // replacement adapter is Absent, not healthy. Presence alone is
        // not enough: the gateway address, both split routes, and (once
        // applied) the DNS hijack pair must also still be intact, or
        // the probe counts as a miss under the same fatal bound.
        let observation = match self.tun_luid {
            Some(expected) => match tun_adapter_luid(TUN_ADAPTER_NAME, Duration::from_secs(2)) {
                Ok(luid) if luid == expected => TunPresenceObservation::Present,
                Ok(_) => TunPresenceObservation::Absent,
                Err(_) => TunPresenceObservation::Unobservable,
            },
            None => match nextfo_netwatch::windows::enumerate_adapters() {
                Ok(adapters) if tun_adapter_present(&adapters, TUN_ADAPTER_NAME) => {
                    TunPresenceObservation::Present
                }
                Ok(_) => TunPresenceObservation::Absent,
                Err(_) => TunPresenceObservation::Unobservable,
            },
        };
        let path = match observation {
            TunPresenceObservation::Present => probe_tun_path(self.plan.egress().index).ok(),
            _ => None,
        };
        let Some(failure) = path_failure(observation, path, self.recorded_dns_applied) else {
            self.tun_presence_misses = 0;
            return Ok(());
        };
        self.tun_presence_misses = self.tun_presence_misses.saturating_add(1);
        if tun_presence_miss_is_fatal(self.tun_presence_misses) {
            self.fatal_path = path;
            Err(failure)
        } else {
            Ok(())
        }
    }
}

fn path_failure(
    adapter: TunPresenceObservation,
    path: Option<TunPathObservation>,
    dns_applied: bool,
) -> Option<HealthFailure> {
    use TunPresenceObservation::*;
    match (adapter, path) {
        (Absent, _) => Some(HealthFailure::Tun),
        (Unobservable, _) | (Present, None) => Some(HealthFailure::TunUnknown),
        (Present, Some(path)) if !path.intact(false) => Some(HealthFailure::Tun),
        (Present, Some(path)) if !path.intact(dns_applied) => Some(HealthFailure::Dns),
        _ => None,
    }
}

impl TunSteps for WindowsTunSteps {
    fn network_event(&mut self) {
        self.plan.network_event();
    }
    fn begin_refresh(&mut self) -> Result<(), String> {
        self.begin_refresh_with(
            ClashRsSidecar::check_running,
            WindowsTunGuard::apply_planned_dns,
        )
    }
    fn refresh_retryable(&self) -> bool {
        !self.invalidated
    }
    fn invalidate_refresh(&mut self) {
        self.invalidated = true;
    }
    fn refresh_succeeded(&mut self) {
        self.transient_refresh_failures = 0;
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
        self.tun_luid = Some(luid);
        self.recorded_tun_ready = true;
        Ok(luid)
    }

    fn check_setup_process(&mut self) -> Result<(), String> {
        self.dataplane.check_running()
    }

    fn check_dataplane(&mut self) -> Result<(), String> {
        self.check_health().map_err(|failure| match failure {
            HealthFailure::Plan => "connection plan invalidated; cleanup required",
            HealthFailure::Exited => "clash-rs dataplane exited; restoring routes and DNS",
            HealthFailure::ProcessUnknown => "cannot inspect clash-rs dataplane; restoring routes and DNS",
            HealthFailure::Tun | HealthFailure::TunUnknown | HealthFailure::Dns => "TUN adapter/path not observed intact while the dataplane process runs; restoring routes and DNS",
        }.into())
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
        self.fatal_path = None;
        self.tun_luid = None;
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
    fn path_failure_separates_unavailable_evidence_routes_and_dns() {
        use TunPresenceObservation::*;
        let path = TunPathObservation {
            adapter_up: true,
            gateway_address: true,
            lower_split: true,
            upper_split: true,
            dns_hijack_intact: false,
        };
        assert_eq!(path_failure(Present, Some(path), false), None);
        assert_eq!(
            path_failure(Present, Some(path), true),
            Some(HealthFailure::Dns)
        );
        assert_eq!(
            path_failure(
                Present,
                Some(TunPathObservation {
                    upper_split: false,
                    ..path
                }),
                true
            ),
            Some(HealthFailure::Tun)
        );
        assert_eq!(
            path_failure(Present, None, true),
            Some(HealthFailure::TunUnknown)
        );
        assert_eq!(path_failure(Absent, None, true), Some(HealthFailure::Tun));
    }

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
            fn previous_block_present(&mut self) -> bool {
                false
            }
        }
        let (mut steps, hop, lan, _) = fixture_steps();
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

    fn fixture_steps() -> (
        WindowsTunSteps,
        FirstHopInput,
        LanSelection,
        crate::plan::PlanAuthority,
    ) {
        let authority = crate::plan::PlanAuthority::default();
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
            authority.ticket().unwrap(),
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
            Box::new(move || Ok(revision.clone())),
        );
        steps.physical_fixture = Some(physical);

        (steps, hop, lan, authority)
    }

    #[test]
    fn recovery_writer_late_or_repeated_set_is_refused() {
        // G-31: silently storing a late writer meant checkpoints
        // never reached the route guard.
        let writer = || {
            std::sync::Arc::new(|_: &[u8]| Ok(())) as nextfo_dataplane::tun_windows::RecoveryWriter
        };
        let (mut steps, _, _, _) = fixture_steps();
        steps.set_recovery_writer(writer()).unwrap();
        assert!(steps.set_recovery_writer(writer()).is_err());
        let (mut active, _) = active_fixture();
        assert!(active.set_recovery_writer(writer()).is_err());
        assert!(active.recovery.is_none());
    }

    #[test]
    fn probe_target_is_the_domain_address_pinned_before_tun() {
        let (steps, _) = active_fixture();
        assert_eq!(steps.pinned_landing(), Some(IpAddr::from([192, 0, 2, 9])));
    }

    #[test]
    fn unpinned_tun_stops_before_route_ownership_or_source_read() {
        if option_env!("NEXTFO_BUILD_CLASH_RS_SHA256").is_some() {
            return;
        }
        let (mut steps, _, _, _) = fixture_steps();
        steps.source_check = Box::new(|| panic!("must not read sources"));
        assert!(steps.start_unguarded().unwrap_err().contains("build pin"));
        assert!(steps.routes.is_none() && steps.nic.is_some());
        assert!(!steps.has_cleanup_resources());
    }

    fn active_fixture() -> (WindowsTunSteps, crate::plan::PlanAuthority) {
        let (mut steps, _, _, authority) = fixture_steps();
        steps.routes = Some(WindowsTunGuard::new(steps.nic.take().unwrap()));
        steps.running = true;
        steps.recorded_tun_ready = true;
        steps.recorded_dns_applied = true;
        (steps, authority)
    }

    #[test]
    fn refresh_requires_active_owner_valid_ticket_and_unchanged_plan_before_dns() {
        let (mut idle, _, _, _) = fixture_steps();
        assert!(idle
            .begin_refresh_with(|_| Ok(()), |_, _| panic!("inactive"))
            .is_err());
        let (mut stale, authority) = active_fixture();
        authority.session_changed();
        assert!(stale
            .begin_refresh_with(|_| Ok(()), |_, _| panic!("stale ticket"))
            .is_err());
        assert!(stale.invalidated());
        let (mut changed, _) = active_fixture();
        changed.physical_fixture.as_mut().unwrap().identity = "replacement".into();
        changed.source_check = Box::new(|| Err("temporarily unavailable".into()));
        assert!(changed
            .begin_refresh_with(|_| Ok(()), |_, _| panic!("changed NIC"))
            .is_err());
        assert!(changed.invalidated());
        let (mut changed, _) = active_fixture();
        changed.source_check = Box::new(|| {
            Ok(SourceRevision {
                landing: [2; 32],
                subscription: None,
            })
        });
        assert!(changed
            .begin_refresh_with(|_| Ok(()), |_, _| panic!("changed source"))
            .is_err());
        assert!(changed.invalidated());
    }

    #[test]
    fn recorded_active_state_without_a_child_never_reaches_dns() {
        let (mut steps, _) = active_fixture();
        assert!(steps
            .begin_refresh_with(ClashRsSidecar::check_running, |_, _| panic!(
                "cannot write DNS without a child"
            ),)
            .is_err());
        assert!(steps.invalidated());
        assert!(steps.routes.is_some());
    }

    #[test]
    fn refresh_shares_the_transient_budget_across_dns_and_policy_checks() {
        let (mut steps, authority) = active_fixture();
        let changed_lan = select_lan(&StaticLan(vec![(IpAddr::from([192, 168, 1, 9]), 24)]));
        let (_, hop, _, _) = fixture_steps();
        let candidate = crate::flow::assemble_policy(&hop, &changed_lan, Some(7)).unwrap();
        for pass in 1..=4 {
            authority.network_changed();
            if pass % 2 == 1 {
                assert!(steps
                    .begin_refresh_with(
                        |_| Ok(()),
                        |_, _| Err(TunSessionError::DnsSnapshotUnavailable)
                    )
                    .is_err());
            } else {
                steps.begin_refresh_with(|_| Ok(()), |_, _| Ok(())).unwrap();
                assert!(steps.validate_refresh_policy(&candidate).is_err());
            }
            assert_eq!(steps.transient_refresh_failures, pass);
            assert_eq!(steps.invalidated(), pass == 4);
        }
        assert!(steps
            .begin_refresh_with(|_| Ok(()), |_, _| panic!("invalidated"))
            .is_err());
    }

    #[test]
    fn successful_refresh_resets_budget_but_uncertain_dns_write_invalidates_immediately() {
        let (mut steps, _) = active_fixture();
        assert!(steps
            .begin_refresh_with(
                |_| Ok(()),
                |_, _| Err(TunSessionError::DnsSnapshotUnavailable)
            )
            .is_err());
        let owner = std::ptr::from_ref(steps.routes.as_ref().unwrap());
        steps
            .begin_refresh_with(
                |_| Ok(()),
                |routes, _| {
                    assert!(std::ptr::eq(owner, routes));
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(steps.transient_refresh_failures, 1);
        steps.refresh_succeeded();
        assert_eq!(steps.transient_refresh_failures, 0);
        let err = steps
            .begin_refresh_with(
                |_| Ok(()),
                |_, _| Err(TunSessionError::Command("private".into())),
            )
            .unwrap_err();
        assert!(!err.contains("private"));
        assert!(steps.invalidated());
        assert!(!steps.recorded_dns_applied);
        assert!(steps.routes.is_some());
        assert!(steps.check_dataplane().is_err());
    }
}

/// Match the physical NIC snapshot in tun_windows::parse_nic_json.
/// Drop IPv6 link-local addresses before masking, for both setup and refresh.
/// Leave every other prefix and all adapter eligibility checks intact.
pub fn session_adapters(
    mut adapters: Vec<nextfo_netwatch::AdapterInfo>,
) -> Vec<nextfo_netwatch::AdapterInfo> {
    for adapter in &mut adapters {
        adapter
            .addresses
            .retain(|(ip, _)| !matches!(ip, IpAddr::V6(v) if v.is_unicast_link_local()));
    }
    adapters
}
#[cfg(test)]
mod r10_tests {
    use super::*;
    fn adapter() -> nextfo_netwatch::AdapterInfo {
        nextfo_netwatch::AdapterInfo {
            if_index: 3,
            friendly_name: "fixture".into(),
            description: "Ethernet".into(),
            if_type: 6,
            oper_up: true,
            tunnel_type: 0,
            addresses: vec![
                (IpAddr::from([192, 168, 1, 2]), 24),
                ("fe80::1".parse().unwrap(), 64),
                ("fd00::1".parse().unwrap(), 64),
            ],
        }
    }
    #[test]
    fn r10_link_local_does_not_change_lan_but_real_drift_does() {
        let mut a = adapter();
        let expected = select_lan(&StaticLan(vec![a.addresses[0], a.addresses[2]])).accepted;
        let observe = |a| {
            select_lan(&AdapterLan {
                adapters: session_adapters(vec![a]),
                tun_name: TUN_ADAPTER_NAME.into(),
                only_if_index: Some(3),
            })
            .accepted
        };
        assert_eq!(observe(a.clone()), expected);
        a.addresses[0].1 = 25;
        assert_ne!(observe(a.clone()), expected);
        a.addresses.remove(0);
        assert_ne!(observe(a), expected);
    }
    #[test]
    fn r10_preserves_other_scopes_and_adapter_filter() {
        let mut a = adapter();
        a.addresses.push((IpAddr::from([169, 254, 1, 1]), 16));
        let mut expected = a.clone();
        expected.addresses.remove(1);
        assert_eq!(session_adapters(vec![a.clone()]), vec![expected]);
        a.oper_up = false;
        assert!(select_lan(&AdapterLan {
            adapters: session_adapters(vec![a]),
            tun_name: TUN_ADAPTER_NAME.into(),
            only_if_index: Some(3)
        })
        .accepted
        .is_empty());
    }
}
