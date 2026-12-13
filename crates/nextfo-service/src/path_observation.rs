//! P0-2 C: internal, pure observation policy, never a path detector by itself.
//! No OS/clock reads, wire types, samples, task scheduling or network actions.
//!
//! Producer contract (S-36, wiring gate): `PathEvidence` and
//! `RetryTicket` may only be constructed by a future reviewed
//! in-crate producer that independently establishes the path /
//! explicit user intent. They must never be deserialized from
//! caller, IPC, or file input, and no consumer may treat
//! `Observed(Direct)` as path proof until that producer exists and
//! is reviewed. Corroboration can veto Direct (proxy enabled) but
//! can never create it.
use crate::front_quality::{admit, cooldown_ready, MeasureScope, SessionPhase};
use crate::protocol::front_quality::QualityTier;
use crate::protocol::GuardSummary;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unknown {
    Missing,
    Partial,
    AccessDenied,
    ReadFailed,
    TimedOut,
    Malformed,
    SuppressedError,
    UnsupportedVersion,
    PolicyMissing,
    ClockDomain,
    InvalidTime,
    Stale,
    GenerationChanged,
    GenerationMissing,
    IdentityUnconfirmed,
    CoverageIncomplete,
    PathUnconfirmed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    Identity,
    RouteAmbiguous,
    Observation,
}

#[derive(Clone, Copy)]
pub enum Source<T> {
    Observed(T),
    Unknown(Unknown),
    Conflict(Conflict),
}

impl<T: Copy> Source<T> {
    fn get(self) -> Result<T, Status> {
        match self {
            Self::Observed(value) => Ok(value),
            Self::Unknown(reason) => Err(Status::Unknown(reason)),
            Self::Conflict(reason) => Err(Status::Conflict(reason)),
        }
    }
}

/// Internal opaque producer identity, deliberately not Debug or Serialize.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Identity {
    pub key: u64,
    pub index: u32,
    pub generation: u64,
}

impl Identity {
    fn known(self) -> bool {
        self.key != 0 && self.index != 0 && self.generation != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Epoch {
    pub service: Option<u64>,
    pub network: Option<u64>,
    pub wake: Option<u64>,
}

impl Epoch {
    /// An observed zero is valid; absence is never an observed generation.
    fn known(self) -> bool {
        self.service.is_some() && self.network.is_some() && self.wake.is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Instant {
    pub domain: u64,
    pub ticks_ms: u64,
}

/// S-36 model bounds: a policy asking for more than this is not a
/// freshness policy and is rejected as missing.
pub const MAX_POLICY_AGE_MS: u64 = 5 * 60 * 1_000;
pub const MAX_POLICY_SPAN_MS: u64 = 60 * 1_000;

/// No default age/span, and no reuse of the quality result TTL.
#[derive(Clone, Copy)]
pub struct Policy {
    pub schema: u32,
    pub source_revision: u64,
    pub collector_revision: u64,
    pub max_age_ms: u64,
    pub max_span_ms: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Family {
    V4,
    V6,
    Both,
}

#[derive(Clone, Copy)]
pub struct Adapter {
    pub identity: Identity,
    /// Must be affirmative evidence, never a device label or friendly name.
    pub physical: Option<bool>,
    pub up: bool,
}

#[derive(Clone, Copy)]
pub struct Route {
    pub identity: Identity,
    pub family: Family,
    pub complete: bool,
    /// Includes metric ties, multiple defaults and split-default ambiguity.
    pub unique_selection: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    Direct,
    NonDirect,
    CurrentSession,
}

/// A future reviewed producer must establish this separately from route facts.
/// Public/caller JSON must never be deserialized into this internal type.
#[derive(Clone, Copy)]
pub struct PathEvidence {
    pub collection: u64,
    pub identity: Identity,
    pub family: Family,
    pub revision: u64,
    pub path: Path,
}

/// Proxy flags are optional corroboration only; absent is not false.
#[derive(Clone, Copy, Default)]
pub struct Corroboration {
    pub proxy_enabled: Option<bool>,
    pub autodetect: Option<bool>,
    pub proxy_value_present: Option<bool>,
}

/// Summary inputs only: no names, addresses, routes, raw proxy values or URLs.
pub struct Observation {
    pub schema: u32,
    pub source_revision: u64,
    pub collector_revision: u64,
    pub collection: u64,
    pub instance: u64,
    pub started: Instant,
    pub finished: Instant,
    pub before: Epoch,
    pub after: Epoch,
    pub adapter: Source<Adapter>,
    pub route: Source<Route>,
    pub path: Source<PathEvidence>,
    pub corroboration: Corroboration,
}

pub struct Current {
    pub now: Instant,
    pub instance: u64,
    pub epoch: Epoch,
    pub identity: Identity,
    pub family: Family,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Observed(Path),
    Unknown(Unknown),
    Conflict(Conflict),
    BlockedNoSession,
}

fn fresh(o: &Observation, c: &Current, p: Option<Policy>) -> Result<(), Status> {
    let p = p.ok_or(Status::Unknown(Unknown::PolicyMissing))?;
    if p.schema == 0
        || p.source_revision == 0
        || p.collector_revision == 0
        || p.max_age_ms > MAX_POLICY_AGE_MS
        || p.max_span_ms > MAX_POLICY_SPAN_MS
    {
        return Err(Status::Unknown(Unknown::PolicyMissing));
    }
    if o.schema != p.schema
        || o.source_revision != p.source_revision
        || o.collector_revision != p.collector_revision
    {
        return Err(Status::Unknown(Unknown::UnsupportedVersion));
    }
    if o.collection == 0 || c.instance == 0 || o.instance != c.instance {
        return Err(Status::Unknown(Unknown::GenerationChanged));
    }
    if c.now.domain == 0 || o.started.domain != c.now.domain || o.finished.domain != c.now.domain {
        return Err(Status::Unknown(Unknown::ClockDomain));
    }
    let span = o.finished.ticks_ms.checked_sub(o.started.ticks_ms);
    let age = c.now.ticks_ms.checked_sub(o.finished.ticks_ms);
    let (Some(span), Some(age)) = (span, age) else {
        return Err(Status::Unknown(Unknown::InvalidTime));
    };
    if age > p.max_age_ms || span > p.max_span_ms {
        return Err(Status::Unknown(Unknown::Stale));
    }
    if !o.before.known() || !o.after.known() || !c.epoch.known() {
        return Err(Status::Unknown(Unknown::GenerationMissing));
    }
    if o.before != o.after || o.after != c.epoch {
        return Err(Status::Unknown(Unknown::GenerationChanged));
    }
    if !c.identity.known() {
        return Err(Status::Unknown(Unknown::IdentityUnconfirmed));
    }
    Ok(())
}

fn classify_path(o: &Observation, c: &Current) -> Result<Path, Status> {
    // No IPv6-absence producer exists in C: single-family evidence is partial.
    if c.family != Family::Both {
        return Err(Status::Unknown(Unknown::CoverageIncomplete));
    }
    let adapter = o.adapter.get()?;
    let route = o.route.get()?;
    if !adapter.identity.known() || !route.identity.known() {
        return Err(Status::Unknown(Unknown::IdentityUnconfirmed));
    }
    if adapter.identity != c.identity || route.identity != c.identity {
        return Err(Status::Conflict(Conflict::Identity));
    }
    if !adapter.up {
        return Err(Status::Unknown(Unknown::Partial));
    }
    if !route.complete || route.family != c.family {
        return Err(Status::Unknown(Unknown::CoverageIncomplete));
    }
    if !route.unique_selection {
        return Err(Status::Conflict(Conflict::RouteAmbiguous));
    }
    let evidence = o.path.get()?;
    if evidence.revision != o.source_revision || evidence.collection != o.collection {
        return Err(Status::Unknown(Unknown::PathUnconfirmed));
    }
    if evidence.identity != c.identity {
        return Err(Status::Conflict(Conflict::Identity));
    }
    if evidence.family != c.family {
        return Err(Status::Unknown(Unknown::CoverageIncomplete));
    }
    if evidence.path == Path::Direct {
        match adapter.physical {
            Some(true) => {}
            Some(false) => return Err(Status::Conflict(Conflict::Observation)),
            None => return Err(Status::Unknown(Unknown::IdentityUnconfirmed)),
        }
    }
    // S-36: corroboration can veto but never create a path. An
    // affirmatively enabled system proxy contradicts Direct; absent
    // or weaker flags (autodetect, value present) do not.
    if evidence.path == Path::Direct && o.corroboration.proxy_enabled == Some(true) {
        return Err(Status::Conflict(Conflict::Observation));
    }
    Ok(evidence.path)
}

pub fn classify(o: &Observation, c: &Current, p: Option<Policy>) -> Status {
    match fresh(o, c, p).and_then(|()| classify_path(o, c)) {
        Ok(path) => Status::Observed(path),
        Err(status) => status,
    }
}

/// Old measured tiers are only a stale carrier, never a current sample/score.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StaleHistory {
    pub tier: QualityTier,
    pub previous_tier: QualityTier,
    pub rounds: usize,
}

pub fn stale_history(tier: QualityTier, rounds: usize) -> Option<StaleHistory> {
    match tier {
        QualityTier::Good | QualityTier::Fair | QualityTier::Poor | QualityTier::Failed
            if rounds > 0 =>
        {
            Some(StaleHistory {
                tier: QualityTier::Stale,
                previous_tier: tier,
                rounds,
            })
        }
        _ => None,
    }
}

pub struct Admission<'a> {
    pub guard: Option<&'a GuardSummary>,
    pub guard_error: bool,
    pub session: SessionPhase,
    pub instance: u64,
    pub epoch: Epoch,
    pub observed: Instant,
}

/// Reuses the existing guard/session policy before any path decision.
pub fn measurement_scope(
    o: &Observation,
    c: &Current,
    p: Option<Policy>,
    admission: Admission<'_>,
) -> Result<MeasureScope, Status> {
    let scope = admit(admission.guard, admission.guard_error, admission.session)
        .map_err(|_| Status::BlockedNoSession)?;
    fresh(o, c, p)?;
    if !admission.epoch.known() {
        return Err(Status::Unknown(Unknown::GenerationMissing));
    }
    if admission.instance != c.instance || admission.epoch != c.epoch {
        return Err(Status::Unknown(Unknown::GenerationChanged));
    }
    if admission.observed.domain != c.now.domain {
        return Err(Status::Unknown(Unknown::ClockDomain));
    }
    let age = c
        .now
        .ticks_ms
        .checked_sub(admission.observed.ticks_ms)
        .ok_or(Status::Unknown(Unknown::InvalidTime))?;
    if p.is_none_or(|policy| age > policy.max_age_ms) {
        return Err(Status::Unknown(Unknown::Stale));
    }
    match (scope, classify(o, c, p)) {
        (MeasureScope::All, Status::Observed(Path::Direct)) => Ok(scope),
        (MeasureScope::Current, Status::Observed(Path::CurrentSession)) => Ok(scope),
        (_, status) => Err(status),
    }
}

/// Issued by a future explicit-user-intent producer; no public constructor/RPC.
pub struct RetryTicket {
    pub sequence: u64,
    pub explicit_user_intent: bool,
    pub collection: u64,
    pub instance: u64,
    pub identity: Identity,
    pub epoch: Epoch,
    pub issued: Instant,
}

#[derive(Default)]
pub struct RetryState {
    consumed_sequence: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum RetryDenied {
    MissingIntent,
    Replayed,
    Binding,
    StaleIntent,
    Cooldown,
    Observation(Status),
}

impl RetryState {
    pub fn consume(
        &mut self,
        ticket: Option<&RetryTicket>,
        o: &Observation,
        c: &Current,
        policy: Option<Policy>,
        admission: Admission<'_>,
        last_started: Option<Instant>,
    ) -> Result<MeasureScope, RetryDenied> {
        let ticket = ticket
            .filter(|t| t.explicit_user_intent)
            .ok_or(RetryDenied::MissingIntent)?;
        if ticket.sequence <= self.consumed_sequence {
            return Err(RetryDenied::Replayed);
        }
        // Consume even a denied attempt: no old intent can silently retry.
        self.consumed_sequence = ticket.sequence;
        if !ticket.epoch.known() {
            return Err(RetryDenied::Observation(Status::Unknown(
                Unknown::GenerationMissing,
            )));
        }
        if ticket.collection != o.collection
            || ticket.instance != c.instance
            || ticket.identity != c.identity
            || ticket.epoch != c.epoch
            || ticket.issued.domain == 0
            || ticket.issued.domain != c.now.domain
        {
            return Err(RetryDenied::Binding);
        }
        let scope = measurement_scope(o, c, policy, admission).map_err(RetryDenied::Observation)?;
        let policy = policy.ok_or(RetryDenied::Observation(Status::Unknown(
            Unknown::PolicyMissing,
        )))?;
        if c.now
            .ticks_ms
            .checked_sub(ticket.issued.ticks_ms)
            .is_none_or(|age| age > policy.max_age_ms)
        {
            return Err(RetryDenied::StaleIntent);
        }
        if last_started.is_some_and(|last| last.domain != c.now.domain)
            || !cooldown_ready(c.now.ticks_ms, last_started.map(|last| last.ticks_ms))
        {
            return Err(RetryDenied::Cooldown);
        }
        Ok(scope)
    }
}

#[cfg(test)]
#[path = "path_observation_tests.rs"]
mod tests;
