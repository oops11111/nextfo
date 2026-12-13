//! Verified setup snapshot. No I/O, serialization, or address-bearing Debug.
use std::net::IpAddr;
use std::sync::{Arc, Mutex};

use nextfo_core::{LandingConfig, ProxyNode};
use nextfo_dataplane::clashrs_config::render_with_tun_runtime;
use nextfo_dataplane::route_exceptions::{
    build_route_exceptions, ExceptionRequest, RouteException,
};
use nextfo_dataplane::{ChainConfig, Inbound};
use nextfo_guard::FirstHopInput;

use crate::hop::{first_hop_input, pin_front, pin_landing};
use crate::lan::LanSelection;

/// Created once by the owning service/backend (or standalone CLI invocation).
/// Generations are advanced by real context changes, never by a plan consumer.
#[derive(Clone, Default)]
pub struct PlanAuthority(Arc<Mutex<Generations>>);
#[derive(Default)]
struct Generations {
    session: u64,
    network: u64,
    exhausted: bool,
}
impl PlanAuthority {
    pub fn session_changed(&self) {
        self.advance(false);
    }
    pub fn network_changed(&self) {
        self.advance(true);
    }
    fn advance(&self, network: bool) {
        match self.0.lock() {
            Ok(mut g) => {
                let value = if network {
                    &mut g.network
                } else {
                    &mut g.session
                };
                if let Some(next) = value.checked_add(1) {
                    *value = next;
                } else {
                    g.exhausted = true;
                }
            }
            Err(poisoned) => {
                poisoned.into_inner().exhausted = true;
            }
        }
    }
    pub fn ticket(&self) -> Result<PlanTicket, PlanError> {
        let g = self.0.lock().map_err(|_| PlanError::Stale)?;
        if g.exhausted {
            return Err(PlanError::Stale);
        }
        Ok(PlanTicket {
            authority: self.clone(),
            session: g.session,
            network: g.network,
        })
    }
}
/// Allocation identity binds the service instance; counters bind session/network.
#[derive(Clone)]
pub struct PlanTicket {
    authority: PlanAuthority,
    session: u64,
    network: u64,
}
impl PlanTicket {
    pub fn network_changed(&self) {
        self.authority.network_changed();
    }
    pub fn for_network_refresh(&self) -> Result<Self, PlanError> {
        let current = self.authority.ticket()?;
        if current.session != self.session {
            return Err(PlanError::Stale);
        }
        Ok(current)
    }
    pub fn validate(&self) -> Result<(), PlanError> {
        let current = self.authority.0.lock().map_err(|_| PlanError::Stale)?;
        if current.exhausted || current.session != self.session || current.network != self.network {
            Err(PlanError::Stale)
        } else {
            Ok(())
        }
    }
}
impl std::fmt::Debug for PlanTicket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PlanTicket(<opaque>)")
    }
}

/// SHA-256 of the actual source bytes, not the parsed node's address-bearing id.
#[derive(Clone, PartialEq, Eq)]
pub struct SourceRevision {
    pub landing: [u8; 32],
    pub subscription: Option<[u8; 32]>,
}
pub type SourceCheck = Box<dyn Fn() -> Result<SourceRevision, String> + Send>;
impl std::fmt::Debug for SourceRevision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SourceRevision(<opaque>)")
    }
}

/// The selected physical adapter, including its non-reusable adapter identity.
#[derive(Clone, PartialEq, Eq)]
pub struct PhysicalEgress {
    pub index: u32,
    pub identity: String,
    pub alias: String,
    pub gateway: Option<IpAddr>,
    pub subnets: Vec<(IpAddr, u8)>,
}
impl std::fmt::Debug for PhysicalEgress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PhysicalEgress(<redacted>)")
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanError {
    Stale,
    SourcesChanged,
    NoPhysicalEgress,
    EgressChanged,
    Unsupported,
    /// The first hop resolved to IPv6 addresses only. IPv6 bypass
    /// routing is unsupported (the IPv6 block route would blackhole the
    /// hop), so the plan is refused before any guard or route change.
    Ipv6OnlyFirstHop,
    PolicyMismatch,
}
impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::Ipv6OnlyFirstHop => write!(
                f,
                "connection plan rejected: the first hop resolved to IPv6 addresses only; \
                 IPv6 bypass routing is unsupported, so the connection is refused before \
                 any guard or route change"
            ),
            other => write!(f, "connection plan rejected: {other:?}"),
        }
    }
}
impl std::error::Error for PlanError {}

/// Immutable inputs for all three consumers. Only shared references escape.
pub struct ConnectionPlan {
    ticket: PlanTicket,
    revision: SourceRevision,
    egress: PhysicalEgress,
    first_hop: FirstHopInput,
    lan: LanSelection,
    chain: ChainConfig,
    bypass: Vec<RouteException>,
    dns: nextfo_dataplane::TunnelDnsPolicy,
}
impl std::fmt::Debug for ConnectionPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionPlan")
            .field("two_hop", &self.chain.front.is_some())
            .finish_non_exhaustive()
    }
}
impl ConnectionPlan {
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        ticket: PlanTicket,
        revision: SourceRevision,
        egress: PhysicalEgress,
        landing: &LandingConfig,
        front: Option<&ProxyNode>,
        landing_resolved: &[IpAddr],
        front_resolved: &[IpAddr],
        lan: LanSelection,
        control_socks: String,
    ) -> Result<Self, PlanError> {
        ticket.validate()?;
        if egress.index == 0
            || egress.identity.trim().is_empty()
            || egress.alias.trim().is_empty()
            || !egress.gateway.is_some_and(|g| g.is_ipv4())
        {
            return Err(PlanError::NoPhysicalEgress);
        }
        if landing_resolved.is_empty()
            || front.is_some() != revision.subscription.is_some()
            || (front.is_some() && front_resolved.is_empty())
        {
            return Err(PlanError::Unsupported);
        }
        // Fail-safe, before any side effect: an IPv6-only first hop would
        // be blackholed by the IPv6 unreachability route installed later,
        // because IPv6 bypass routes are never installed (see
        // `tun_windows::add_exceptions`). Refuse here, while `build` is
        // still pure and the guard is not yet applied. Dual-stack
        // resolutions proceed: pinning prefers the IPv4 address.
        let first_hop_resolved = if front.is_some() {
            front_resolved
        } else {
            landing_resolved
        };
        if first_hop_resolved.iter().all(|ip| ip.is_ipv6()) {
            return Err(PlanError::Ipv6OnlyFirstHop);
        }
        let physical_lan = nextfo_netwatch::select_lan_prefixes(&egress.subnets).accepted;
        if physical_lan.len() != lan.accepted.len()
            || !physical_lan.iter().all(|p| lan.accepted.contains(p))
        {
            return Err(PlanError::EgressChanged);
        }
        let bypass = build_route_exceptions(ExceptionRequest {
            landing_host: &landing.server,
            landing_resolved,
            front_host: front.map(|f| f.server.as_str()),
            front_resolved,
            lan_subnets: &egress.subnets,
        })
        .map_err(|_| PlanError::Unsupported)?;
        let first_hop = first_hop_input(
            landing,
            landing_resolved,
            front.map(|f| (f, front_resolved)),
        );
        crate::flow::assemble_policy(&first_hop, &lan, None).map_err(|_| PlanError::Unsupported)?;
        let mut pinned_landing = landing.clone();
        pin_landing(&mut pinned_landing, landing_resolved);
        let mut pinned_front = front.cloned();
        if let Some(f) = &mut pinned_front {
            pin_front(f, front_resolved);
        }
        let chain = ChainConfig {
            landing: pinned_landing,
            front: pinned_front,
            inbound: Inbound::Tun { control_socks },
        };
        // One render, before WFP: the pinned chain with the selected
        // egress alias and a placeholder DNS port (1053). This proves that
        // single combination renders with its effective interface binding;
        // it does not validate every render combination. The sidecar
        // renders again at start with the reserved runtime DNS port and
        // the plan DNS policy (`render_with_plan_runtime`), and a failure
        // there is fail-closed with the block kept.
        render_with_tun_runtime(&chain, Some((&egress.alias, 1053)))
            .map_err(|_| PlanError::Unsupported)?;
        Ok(Self {
            ticket,
            revision,
            egress,
            first_hop,
            lan,
            chain,
            bypass,
            dns: Default::default(),
        })
    }
    pub fn validate(
        &self,
        revision: &SourceRevision,
        egress: &PhysicalEgress,
    ) -> Result<(), PlanError> {
        self.ticket.validate()?;
        if &self.revision != revision {
            return Err(PlanError::SourcesChanged);
        }
        if &self.egress != egress {
            return Err(PlanError::EgressChanged);
        }
        Ok(())
    }
    pub fn validate_policy(
        &self,
        hop: &FirstHopInput,
        lan: &LanSelection,
    ) -> Result<(), PlanError> {
        if hop != &self.first_hop || lan != &self.lan {
            return Err(PlanError::PolicyMismatch);
        }
        Ok(())
    }
    pub fn refresh_ticket(&self) -> Result<PlanTicket, PlanError> {
        self.ticket.for_network_refresh()
    }
    pub fn validate_refresh(
        &self,
        revision: &SourceRevision,
        egress: &PhysicalEgress,
        ticket: &PlanTicket,
    ) -> Result<(), PlanError> {
        ticket.validate()?;
        if !Arc::ptr_eq(&self.ticket.authority.0, &ticket.authority.0)
            || self.ticket.session != ticket.session
        {
            return Err(PlanError::Stale);
        }
        if revision != &self.revision {
            return Err(PlanError::SourcesChanged);
        }
        let expected = &self.egress;
        if expected.index != egress.index
            || expected.identity != egress.identity
            || expected.alias != egress.alias
            || expected.gateway != egress.gateway
        {
            return Err(PlanError::EgressChanged);
        }
        Ok(())
    }
    pub fn network_event(&self) {
        self.ticket.network_changed();
    }
    pub fn validate_refreshed_lan(
        &self,
        policy: &nextfo_guard::GuardPolicy,
        current: &PhysicalEgress,
    ) -> Result<(), PlanError> {
        let accepted = nextfo_netwatch::select_lan_prefixes(&current.subnets).accepted;
        if policy.lan.len() != accepted.len()
            || !accepted.iter().all(|prefix| policy.lan.contains(prefix))
        {
            return Err(PlanError::PolicyMismatch);
        }
        Ok(())
    }
    pub fn egress(&self) -> &PhysicalEgress {
        &self.egress
    }
    /// Cleanup may outlive setup generations or a gateway change, but must
    /// never restore DNS/routes onto a different adapter reusing this index.
    pub fn owns_egress(&self, current: &PhysicalEgress) -> bool {
        current.index == self.egress.index && current.identity == self.egress.identity
    }
    pub fn revision(&self) -> &SourceRevision {
        &self.revision
    }
    pub fn first_hop(&self) -> &FirstHopInput {
        &self.first_hop
    }
    pub fn lan(&self) -> &LanSelection {
        &self.lan
    }
    pub fn chain(&self) -> &ChainConfig {
        &self.chain
    }
    pub fn bypass(&self) -> &[RouteException] {
        &self.bypass
    }
    pub fn dns(&self) -> nextfo_dataplane::TunnelDnsPolicy {
        self.dns
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
