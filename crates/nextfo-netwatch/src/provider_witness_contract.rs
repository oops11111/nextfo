//! Provider-independent P0-2 witness model, compiled for tests and the offline example.
//!
//! Every value here is a synthetic fixture. The model has no Packet Monitor,
//! ETW, socket, path-evidence, or production conversion dependency.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transport {
    Tcp,
    Udp,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Address {
    V4([u8; 4]),
    V6([u8; 16]),
}

impl Address {
    fn is_unspecified(self) -> bool {
        match self {
            Self::V4(bytes) => bytes == [0; 4],
            Self::V6(bytes) => {
                bytes == [0; 16] || (self.is_ipv4_mapped_v6() && bytes[12..] == [0; 4])
            }
        }
    }

    fn is_ipv4_mapped_v6(self) -> bool {
        matches!(
            self,
            Self::V6(bytes) if bytes[..10] == [0; 10] && bytes[10..12] == [0xff; 2]
        )
    }

    /// S-24: a remote/peer endpoint must be non-local unicast.
    /// Loopback, link-local, multicast, broadcast and unspecified
    /// addresses can never be the intended landing/check target.
    /// Private (RFC 1918 / ULA) addresses remain allowed in the model;
    /// binding the target to the configured landing is a wiring-time
    /// obligation recorded in the review report.
    fn is_non_local_unicast(self) -> bool {
        match self {
            Self::V4([a, b, _, _]) => {
                !self.is_unspecified()
                    && a != 127
                    && !(a == 169 && b == 254)
                    && !(224..=239).contains(&a)
                    && !(a == 255 && b == 255)
            }
            Self::V6(bytes) => {
                if self.is_ipv4_mapped_v6() {
                    return Self::V4([bytes[12], bytes[13], bytes[14], bytes[15]])
                        .is_non_local_unicast();
                }
                let loopback = bytes[..15] == [0; 15] && bytes[15] == 1;
                let link_local = bytes[0] == 0xfe && (bytes[1] & 0xc0) == 0x80;
                let multicast = bytes[0] == 0xff;
                !self.is_unspecified() && !loopback && !link_local && !multicast
            }
        }
    }

    /// G-35: a local endpoint of a physical-link flow must be a real
    /// unicast address. Loopback/multicast/broadcast/unspecified
    /// cannot be the local side of a flow to a non-local remote;
    /// private and link-local remain allowed (LAN/TUN addresses).
    fn is_valid_local_unicast(self) -> bool {
        match self {
            Self::V4([a, b, _, _]) => {
                !self.is_unspecified()
                    && a != 127
                    && !(224..=239).contains(&a)
                    && !(a == 255 && b == 255)
            }
            Self::V6(bytes) => {
                if self.is_ipv4_mapped_v6() {
                    return Self::V4([bytes[12], bytes[13], bytes[14], bytes[15]])
                        .is_valid_local_unicast();
                }
                let loopback = bytes[..15] == [0; 15] && bytes[15] == 1;
                let multicast = bytes[0] == 0xff;
                !self.is_unspecified() && !loopback && !multicast
            }
        }
    }

    fn same_family(self, other: Self) -> bool {
        match (self, other) {
            (Self::V4(_), Self::V4(_)) => true,
            (Self::V6(_), Self::V6(_)) => self.is_ipv4_mapped_v6() == other.is_ipv4_mapped_v6(),
            _ => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Endpoint {
    address: Address,
    port: u16,
}

impl Endpoint {
    fn concrete(self) -> bool {
        self.port != 0 && !self.address.is_unspecified()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FlowTuple {
    transport: Transport,
    local: Endpoint,
    remote: Endpoint,
}

impl FlowTuple {
    fn reversed(self) -> Self {
        Self {
            transport: self.transport,
            local: self.remote,
            remote: self.local,
        }
    }

    fn concrete(self) -> bool {
        self.local.concrete()
            && self.remote.concrete()
            && self.local.address.same_family(self.remote.address)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct AttemptId(u64);

#[derive(Clone, Copy, PartialEq, Eq)]
struct SocketId(u64);

#[derive(Clone, Copy, PartialEq, Eq)]
struct ChallengeId(u64);

#[derive(Clone, Copy, PartialEq, Eq)]
struct SourceId(u64);

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReservationOwnership {
    OwnedExclusive,
    Shared,
    Unknown,
    NotOwned,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Epoch(u64);

#[derive(Clone, Copy, PartialEq, Eq)]
enum AttemptStatus {
    Active,
    Cancelled,
    TimedOut,
    Unknown,
}

struct CurrentContext {
    attempt: AttemptId,
    challenge: ChallengeId,
    epoch: Epoch,
    status: AttemptStatus,
    /// S-24: evidence freshness window. Observations carry monotonic
    /// ticks; anything older than `max_evidence_age_ticks` relative to
    /// `now_tick` (or from the future) is stale and cannot witness.
    now_tick: u64,
    max_evidence_age_ticks: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GateEvent {
    SocketReserved,
    AttemptAnnounced,
    ReadyAcknowledged,
    FirstIoIssued,
    Cancelled,
    TimedOut,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TraceTerminal {
    Failed,
    Cancelled,
    TimedOut,
    IoIssued,
}

struct AttemptTrace {
    attempt: AttemptId,
    challenge: ChallengeId,
    epoch: Epoch,
    events: Vec<GateEvent>,
    io_count: u8,
    reservation: Option<SocketReservation>,
    ready: Option<ReadyAcknowledgement>,
    terminal: TraceTerminal,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GatePhase {
    New,
    Reserved,
    Announced,
    Ready,
    Failed,
    Issued,
    Cancelled,
    TimedOut,
}

struct FakeSocketGate {
    context: CurrentContext,
    trace: AttemptTrace,
    phase: GatePhase,
    reservation: Option<SocketReservation>,
    ready: Option<ReadyAcknowledgement>,
}

impl FakeSocketGate {
    fn new(context: CurrentContext) -> Self {
        Self {
            trace: AttemptTrace {
                attempt: context.attempt,
                challenge: context.challenge,
                epoch: context.epoch,
                events: Vec::new(),
                io_count: 0,
                reservation: None,
                ready: None,
                terminal: TraceTerminal::Failed,
            },
            context,
            phase: GatePhase::New,
            reservation: None,
            ready: None,
        }
    }

    fn reserve(&mut self, reservation: SocketReservation) -> bool {
        if self.phase != GatePhase::New
            || reservation.ownership != ReservationOwnership::OwnedExclusive
            || reservation.attempt != self.trace.attempt
            || reservation.challenge != self.trace.challenge
            || reservation.epoch != self.trace.epoch
            || !valid_reservation(&reservation)
        {
            if !matches!(
                self.phase,
                GatePhase::Cancelled | GatePhase::TimedOut | GatePhase::Failed
            ) {
                self.phase = GatePhase::Failed;
            }
            return false;
        }
        self.reservation = Some(reservation);
        self.phase = GatePhase::Reserved;
        self.trace.events.push(GateEvent::SocketReserved);
        true
    }

    fn announce(&mut self) -> bool {
        if self.phase != GatePhase::Reserved {
            if !matches!(
                self.phase,
                GatePhase::Cancelled | GatePhase::TimedOut | GatePhase::Failed
            ) {
                self.phase = GatePhase::Failed;
            }
            return false;
        }
        self.phase = GatePhase::Announced;
        self.trace.events.push(GateEvent::AttemptAnnounced);
        true
    }

    fn acknowledge_readiness(&mut self, ready: ReadyAcknowledgement) -> bool {
        let Some(reservation) = self.reservation else {
            if !matches!(
                self.phase,
                GatePhase::Cancelled | GatePhase::TimedOut | GatePhase::Failed
            ) {
                self.phase = GatePhase::Failed;
            }
            return false;
        };
        if self.phase != GatePhase::Announced
            || self.context.status != AttemptStatus::Active
            || !evidence_fresh(&self.context, ready.observed_tick)
            || !ready_matches_reservation(&ready, &reservation)
        {
            if !matches!(
                self.phase,
                GatePhase::Cancelled | GatePhase::TimedOut | GatePhase::Failed
            ) {
                self.phase = GatePhase::Failed;
            }
            return false;
        }
        self.ready = Some(ready);
        self.phase = GatePhase::Ready;
        self.trace.events.push(GateEvent::ReadyAcknowledged);
        true
    }

    fn cancel(&mut self) {
        if matches!(
            self.phase,
            GatePhase::Cancelled | GatePhase::TimedOut | GatePhase::Failed
        ) {
            return;
        }
        self.phase = GatePhase::Cancelled;
        self.trace.events.push(GateEvent::Cancelled);
    }

    fn timeout(&mut self) {
        if matches!(
            self.phase,
            GatePhase::Cancelled | GatePhase::TimedOut | GatePhase::Failed
        ) {
            return;
        }
        self.phase = GatePhase::TimedOut;
        self.trace.events.push(GateEvent::TimedOut);
    }

    fn first_io(&mut self) -> bool {
        if self.phase != GatePhase::Ready {
            if !matches!(
                self.phase,
                GatePhase::Cancelled | GatePhase::TimedOut | GatePhase::Failed
            ) {
                self.phase = GatePhase::Failed;
            }
            return false;
        }
        self.phase = GatePhase::Issued;
        self.trace.io_count = 1;
        self.trace.events.push(GateEvent::FirstIoIssued);
        true
    }

    fn finish(mut self) -> AttemptTrace {
        self.trace.reservation = self.reservation;
        self.trace.ready = self.ready;
        self.trace.terminal = match self.phase {
            GatePhase::Issued => TraceTerminal::IoIssued,
            GatePhase::Cancelled => TraceTerminal::Cancelled,
            GatePhase::TimedOut => TraceTerminal::TimedOut,
            GatePhase::New
            | GatePhase::Reserved
            | GatePhase::Announced
            | GatePhase::Ready
            | GatePhase::Failed => TraceTerminal::Failed,
        };
        self.trace
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SocketReservation {
    source: SourceId,
    attempt: AttemptId,
    socket: SocketId,
    challenge: ChallengeId,
    epoch: Epoch,
    ownership: ReservationOwnership,
    transport: Transport,
    reserved_local_port: u16,
    intended_remote: Endpoint,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FlowFilter {
    transport: Transport,
    local_address: Option<Address>,
    local_port: u16,
    remote: Endpoint,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StreamReadiness {
    Ready,
    Missing,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ReadyAcknowledgement {
    attempt: AttemptId,
    socket: SocketId,
    epoch: Epoch,
    filter: FlowFilter,
    stream: StreamReadiness,
    observed_tick: u64,
}

fn valid_reservation(reservation: &SocketReservation) -> bool {
    reservation.source.0 != 0
        && reservation.socket.0 != 0
        && reservation.reserved_local_port != 0
        && reservation.intended_remote.concrete()
        && reservation.intended_remote.address.is_non_local_unicast()
}

fn ready_matches_reservation(
    ready: &ReadyAcknowledgement,
    reservation: &SocketReservation,
) -> bool {
    ready.attempt == reservation.attempt
        && ready.socket == reservation.socket
        && ready.epoch == reservation.epoch
        && ready.filter.transport == reservation.transport
        && ready.filter.local_address.is_none()
        && ready.filter.local_port == reservation.reserved_local_port
        && ready.filter.remote == reservation.intended_remote
        && ready.stream == StreamReadiness::Ready
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PostIoSocketObservation {
    source: SourceId,
    attempt: AttemptId,
    socket: SocketId,
    challenge: ChallengeId,
    epoch: Epoch,
    flow: FlowTuple,
    observed_tick: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReceiptStatus {
    Accepted,
    Rejected,
    Incomplete,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct IndependentServerReceipt {
    source: SourceId,
    attempt: AttemptId,
    challenge: ChallengeId,
    intended_transport: Transport,
    intended_remote: Endpoint,
    server_observed_peer: Endpoint,
    status: ReceiptStatus,
    observed_tick: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Outbound,
    Inbound,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObservationLoss {
    NoneObserved,
    LossObserved,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FlowCounterSample {
    direction: Direction,
    tuple: FlowTuple,
    packet_interval: CounterInterval,
    byte_interval: CounterInterval,
    loss: ObservationLoss,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CounterInterval {
    before: Option<u64>,
    after: Option<u64>,
    continuity: CounterContinuity,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CounterContinuity {
    SameGenerationNoReset,
    Reset,
    Wrap,
    Unknown,
}

impl CounterInterval {
    fn positive_delta(self) -> Option<u64> {
        if self.continuity != CounterContinuity::SameGenerationNoReset {
            return None;
        }
        self.after?.checked_sub(self.before?)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BoundaryKind {
    PhysicalLink,
    VirtualAdapter,
    OtherComponent,
    Unknown,
}

struct CorrelatedFlowBoundary {
    source: SourceId,
    attempt: AttemptId,
    socket: SocketId,
    epoch: Epoch,
    flow: FlowTuple,
    boundary: BoundaryKind,
    samples: Vec<FlowCounterSample>,
    observed_tick: u64,
}

enum BoundaryObservation {
    CorrelatedFlow(CorrelatedFlowBoundary),
    InterfaceAggregate {
        source: SourceId,
        tx_packets: u64,
        tx_bytes: u64,
    },
    EtwOnly,
    RouteOnly,
    GuidOnly,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WitnessRejection {
    MissingReservation,
    InvalidReservation,
    ReservationNotExclusive,
    MissingReadyAcknowledgement,
    ReadyAcknowledgementMismatch,
    StreamNotReady,
    MissingPostIoSocket,
    PostIoSocketMismatch,
    InvalidPostIoFlow,
    MissingServerReceipt,
    ServerReceiptMismatch,
    ServerReceiptNotIndependent,
    ServerReceiptNotAccepted,
    MissingBoundary,
    AggregateOnly,
    EtwOnly,
    BoundaryUnknown,
    ContextMissing,
    ContextNotActive,
    ContextMismatch,
    TraceOrderInvalid,
    BoundaryMismatch,
    BoundaryNotIndependent,
    BoundaryNotPhysical,
    ObservationLoss,
    DirectionCoverageIncomplete,
    InvalidCounter,
    EvidenceStale,
    EvidenceOutOfOrder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WitnessResult {
    CompleteSyntheticWitness,
    Rejected(WitnessRejection),
}

struct PathWitness<'a> {
    context: Option<&'a CurrentContext>,
    trace: Option<&'a AttemptTrace>,
    reservation: Option<&'a SocketReservation>,
    ready: Option<&'a ReadyAcknowledgement>,
    post_io: Option<&'a PostIoSocketObservation>,
    receipt: Option<&'a IndependentServerReceipt>,
    boundary: Option<&'a BoundaryObservation>,
}

fn evidence_fresh(context: &CurrentContext, observed_tick: u64) -> bool {
    observed_tick <= context.now_tick
        && context.now_tick - observed_tick <= context.max_evidence_age_ticks
}

impl PathWitness<'_> {
    fn evaluate(&self) -> WitnessResult {
        let Some(context) = self.context else {
            return WitnessResult::Rejected(WitnessRejection::ContextMissing);
        };
        if context.status != AttemptStatus::Active {
            return WitnessResult::Rejected(WitnessRejection::ContextNotActive);
        }
        if context.attempt.0 == 0 || context.challenge.0 == 0 || context.epoch.0 == 0 {
            return WitnessResult::Rejected(WitnessRejection::ContextMismatch);
        }
        let Some(reservation) = self.reservation else {
            return WitnessResult::Rejected(WitnessRejection::MissingReservation);
        };
        if !valid_reservation(reservation) {
            return WitnessResult::Rejected(WitnessRejection::InvalidReservation);
        }
        if reservation.ownership != ReservationOwnership::OwnedExclusive {
            return WitnessResult::Rejected(WitnessRejection::ReservationNotExclusive);
        }
        if reservation.attempt != context.attempt
            || reservation.challenge != context.challenge
            || reservation.epoch != context.epoch
        {
            return WitnessResult::Rejected(WitnessRejection::ContextMismatch);
        }

        let Some(trace) = self.trace else {
            return WitnessResult::Rejected(WitnessRejection::TraceOrderInvalid);
        };
        if trace.attempt != context.attempt
            || trace.challenge != context.challenge
            || trace.epoch != context.epoch
            || trace.io_count != 1
            || trace.events
                != [
                    GateEvent::SocketReserved,
                    GateEvent::AttemptAnnounced,
                    GateEvent::ReadyAcknowledged,
                    GateEvent::FirstIoIssued,
                ]
            || trace.terminal != TraceTerminal::IoIssued
        {
            return WitnessResult::Rejected(WitnessRejection::TraceOrderInvalid);
        }
        if trace.reservation != Some(*reservation) {
            return WitnessResult::Rejected(WitnessRejection::TraceOrderInvalid);
        }

        let Some(ready) = self.ready else {
            return WitnessResult::Rejected(WitnessRejection::MissingReadyAcknowledgement);
        };
        if ready.stream != StreamReadiness::Ready {
            return WitnessResult::Rejected(WitnessRejection::StreamNotReady);
        }
        if !evidence_fresh(context, ready.observed_tick) {
            return WitnessResult::Rejected(WitnessRejection::EvidenceStale);
        }
        if !ready_matches_reservation(ready, reservation) || trace.ready != Some(*ready) {
            return WitnessResult::Rejected(WitnessRejection::ReadyAcknowledgementMismatch);
        }

        let Some(post_io) = self.post_io else {
            return WitnessResult::Rejected(WitnessRejection::MissingPostIoSocket);
        };
        if post_io.source != reservation.source
            || post_io.attempt != reservation.attempt
            || post_io.socket != reservation.socket
            || post_io.challenge != reservation.challenge
            || post_io.epoch != reservation.epoch
        {
            return WitnessResult::Rejected(WitnessRejection::PostIoSocketMismatch);
        }
        if !evidence_fresh(context, post_io.observed_tick) {
            return WitnessResult::Rejected(WitnessRejection::EvidenceStale);
        }
        // G-35: freshness alone let evidence from before the I/O
        // witness it. Ticks must also be causally ordered:
        // ready <= post-I/O <= receipt / boundary.
        if post_io.observed_tick < ready.observed_tick {
            return WitnessResult::Rejected(WitnessRejection::EvidenceOutOfOrder);
        }
        if !post_io.flow.concrete()
            || !post_io.flow.local.address.is_valid_local_unicast()
            || post_io.flow.transport != reservation.transport
            || post_io.flow.local.port != reservation.reserved_local_port
            || post_io.flow.remote != reservation.intended_remote
        {
            return WitnessResult::Rejected(WitnessRejection::InvalidPostIoFlow);
        }

        let Some(receipt) = self.receipt else {
            return WitnessResult::Rejected(WitnessRejection::MissingServerReceipt);
        };
        if receipt.source.0 == 0 || receipt.source == reservation.source {
            return WitnessResult::Rejected(WitnessRejection::ServerReceiptNotIndependent);
        }
        if receipt.attempt != reservation.attempt
            || receipt.challenge != reservation.challenge
            || receipt.intended_transport != reservation.transport
            || receipt.intended_remote != reservation.intended_remote
            || !receipt.server_observed_peer.concrete()
            || !receipt.server_observed_peer.address.is_non_local_unicast()
        {
            return WitnessResult::Rejected(WitnessRejection::ServerReceiptMismatch);
        }
        if !evidence_fresh(context, receipt.observed_tick) {
            return WitnessResult::Rejected(WitnessRejection::EvidenceStale);
        }
        if receipt.observed_tick < post_io.observed_tick {
            return WitnessResult::Rejected(WitnessRejection::EvidenceOutOfOrder);
        }
        if receipt.status != ReceiptStatus::Accepted {
            return WitnessResult::Rejected(WitnessRejection::ServerReceiptNotAccepted);
        }

        let Some(boundary) = self.boundary else {
            return WitnessResult::Rejected(WitnessRejection::MissingBoundary);
        };
        match boundary {
            BoundaryObservation::InterfaceAggregate {
                source,
                tx_packets,
                tx_bytes,
            } => {
                let _unbound_delta = (*source, *tx_packets, *tx_bytes);
                WitnessResult::Rejected(WitnessRejection::AggregateOnly)
            }
            BoundaryObservation::EtwOnly => WitnessResult::Rejected(WitnessRejection::EtwOnly),
            BoundaryObservation::RouteOnly | BoundaryObservation::GuidOnly => {
                WitnessResult::Rejected(WitnessRejection::BoundaryUnknown)
            }
            BoundaryObservation::Unknown => {
                WitnessResult::Rejected(WitnessRejection::BoundaryUnknown)
            }
            BoundaryObservation::CorrelatedFlow(flow) => {
                if flow.source.0 == 0 || flow.source == reservation.source {
                    return WitnessResult::Rejected(WitnessRejection::BoundaryNotIndependent);
                }
                if flow.source == receipt.source {
                    return WitnessResult::Rejected(WitnessRejection::BoundaryNotIndependent);
                }
                if flow.attempt != reservation.attempt
                    || flow.socket != reservation.socket
                    || flow.epoch != reservation.epoch
                    || flow.flow != post_io.flow
                {
                    return WitnessResult::Rejected(WitnessRejection::BoundaryMismatch);
                }
                if !evidence_fresh(context, flow.observed_tick) {
                    return WitnessResult::Rejected(WitnessRejection::EvidenceStale);
                }
                if flow.observed_tick < post_io.observed_tick {
                    return WitnessResult::Rejected(WitnessRejection::EvidenceOutOfOrder);
                }
                if flow.boundary != BoundaryKind::PhysicalLink {
                    return WitnessResult::Rejected(WitnessRejection::BoundaryNotPhysical);
                }
                let mut outbound = false;
                let mut inbound = false;
                for sample in &flow.samples {
                    if sample.loss != ObservationLoss::NoneObserved {
                        return WitnessResult::Rejected(WitnessRejection::ObservationLoss);
                    }
                    if !matches!(sample.packet_interval.positive_delta(), Some(delta) if delta > 0)
                        || !matches!(sample.byte_interval.positive_delta(), Some(delta) if delta > 0)
                    {
                        return WitnessResult::Rejected(WitnessRejection::InvalidCounter);
                    }
                    match sample.direction {
                        Direction::Outbound => {
                            if outbound || sample.tuple != flow.flow {
                                return WitnessResult::Rejected(
                                    WitnessRejection::DirectionCoverageIncomplete,
                                );
                            }
                            outbound = true;
                        }
                        Direction::Inbound => {
                            if inbound || sample.tuple != flow.flow.reversed() {
                                return WitnessResult::Rejected(
                                    WitnessRejection::DirectionCoverageIncomplete,
                                );
                            }
                            inbound = true;
                        }
                    }
                }
                if flow.samples.len() != 2 || !outbound || !inbound {
                    return WitnessResult::Rejected(WitnessRejection::DirectionCoverageIncomplete);
                }
                WitnessResult::CompleteSyntheticWitness
            }
        }
    }
}

pub(crate) mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn local() -> Endpoint {
        Endpoint {
            address: Address::V4([192, 0, 2, 10]),
            port: 43_210,
        }
    }

    fn remote() -> Endpoint {
        Endpoint {
            address: Address::V4([198, 51, 100, 20]),
            port: 443,
        }
    }

    fn mapped_v4(octets: [u8; 4]) -> Address {
        Address::V6(Ipv4Addr::from(octets).to_ipv6_mapped().octets())
    }

    fn attempt() -> AttemptId {
        AttemptId(7)
    }

    fn socket() -> SocketId {
        SocketId(11)
    }

    fn challenge() -> ChallengeId {
        ChallengeId(17)
    }

    fn epoch() -> Epoch {
        Epoch(23)
    }

    fn context() -> CurrentContext {
        CurrentContext {
            attempt: attempt(),
            challenge: challenge(),
            epoch: epoch(),
            status: AttemptStatus::Active,
            now_tick: 1_000,
            max_evidence_age_ticks: 100,
        }
    }

    fn successful_trace() -> AttemptTrace {
        successful_trace_for(attempt(), challenge(), epoch())
    }

    fn successful_trace_for(
        attempt: AttemptId,
        challenge: ChallengeId,
        epoch: Epoch,
    ) -> AttemptTrace {
        let mut gate = FakeSocketGate::new(CurrentContext {
            attempt,
            challenge,
            epoch,
            ..context()
        });
        assert!(gate.reserve(reservation_for(attempt, challenge, epoch, socket())));
        assert!(gate.announce());
        assert!(gate.acknowledge_readiness(ready_for(attempt, challenge, epoch, socket())));
        assert!(gate.first_io());
        gate.finish()
    }

    fn reservation() -> SocketReservation {
        reservation_for(attempt(), challenge(), epoch(), socket())
    }

    fn reservation_for(
        attempt: AttemptId,
        challenge: ChallengeId,
        epoch: Epoch,
        socket: SocketId,
    ) -> SocketReservation {
        SocketReservation {
            source: SourceId(1),
            attempt,
            socket,
            challenge,
            epoch,
            ownership: ReservationOwnership::OwnedExclusive,
            transport: Transport::Tcp,
            reserved_local_port: local().port,
            intended_remote: remote(),
        }
    }

    fn ready() -> ReadyAcknowledgement {
        ready_for(attempt(), challenge(), epoch(), socket())
    }

    fn ready_for(
        attempt: AttemptId,
        _challenge: ChallengeId,
        epoch: Epoch,
        socket: SocketId,
    ) -> ReadyAcknowledgement {
        ReadyAcknowledgement {
            attempt,
            socket,
            epoch,
            filter: FlowFilter {
                transport: Transport::Tcp,
                local_address: None,
                local_port: local().port,
                remote: remote(),
            },
            stream: StreamReadiness::Ready,
            observed_tick: 950,
        }
    }

    fn post_io() -> PostIoSocketObservation {
        PostIoSocketObservation {
            source: SourceId(1),
            attempt: attempt(),
            socket: socket(),
            challenge: challenge(),
            epoch: epoch(),
            flow: FlowTuple {
                transport: Transport::Tcp,
                local: local(),
                remote: remote(),
            },
            observed_tick: 960,
        }
    }

    fn receipt() -> IndependentServerReceipt {
        IndependentServerReceipt {
            source: SourceId(2),
            attempt: attempt(),
            challenge: challenge(),
            intended_transport: Transport::Tcp,
            intended_remote: remote(),
            server_observed_peer: Endpoint {
                address: Address::V4([203, 0, 113, 90]),
                port: 60_001,
            },
            status: ReceiptStatus::Accepted,
            observed_tick: 970,
        }
    }

    fn boundary() -> BoundaryObservation {
        let flow = post_io().flow;
        BoundaryObservation::CorrelatedFlow(CorrelatedFlowBoundary {
            source: SourceId(3),
            attempt: attempt(),
            socket: socket(),
            epoch: epoch(),
            flow,
            boundary: BoundaryKind::PhysicalLink,
            samples: vec![
                FlowCounterSample {
                    direction: Direction::Outbound,
                    tuple: flow,
                    packet_interval: CounterInterval {
                        before: Some(100),
                        after: Some(101),
                        continuity: CounterContinuity::SameGenerationNoReset,
                    },
                    byte_interval: CounterInterval {
                        before: Some(1_000),
                        after: Some(1_072),
                        continuity: CounterContinuity::SameGenerationNoReset,
                    },
                    loss: ObservationLoss::NoneObserved,
                },
                FlowCounterSample {
                    direction: Direction::Inbound,
                    tuple: flow.reversed(),
                    packet_interval: CounterInterval {
                        before: Some(200),
                        after: Some(201),
                        continuity: CounterContinuity::SameGenerationNoReset,
                    },
                    byte_interval: CounterInterval {
                        before: Some(2_000),
                        after: Some(2_084),
                        continuity: CounterContinuity::SameGenerationNoReset,
                    },
                    loss: ObservationLoss::NoneObserved,
                },
            ],
            observed_tick: 980,
        })
    }

    #[cfg_attr(test, test)]
    pub(crate) fn s24_local_remote_peer_and_stale_evidence_are_rejected() {
        for address in [
            Address::V4([127, 0, 0, 1]),
            Address::V4([169, 254, 1, 1]),
            Address::V4([224, 0, 0, 1]),
            Address::V4([255, 255, 255, 255]),
            mapped_v4([127, 0, 0, 1]),
        ] {
            let bad = SocketReservation {
                intended_remote: Endpoint { address, port: 443 },
                ..reservation()
            };
            assert_eq!(
                evaluate_parts(
                    Some(&bad),
                    Some(&ready()),
                    Some(&post_io()),
                    Some(&receipt()),
                    Some(&boundary()),
                ),
                WitnessResult::Rejected(WitnessRejection::InvalidReservation),
            );
        }
        let bad_peer = IndependentServerReceipt {
            server_observed_peer: Endpoint {
                address: Address::V4([127, 0, 0, 1]),
                port: 60_001,
            },
            ..receipt()
        };
        assert_eq!(
            evaluate_parts(
                Some(&reservation()),
                Some(&ready()),
                Some(&post_io()),
                Some(&bad_peer),
                Some(&boundary()),
            ),
            WitnessResult::Rejected(WitnessRejection::ServerReceiptMismatch),
        );
        let stale = IndependentServerReceipt {
            observed_tick: 100,
            ..receipt()
        };
        assert_eq!(
            evaluate_parts(
                Some(&reservation()),
                Some(&ready()),
                Some(&post_io()),
                Some(&stale),
                Some(&boundary()),
            ),
            WitnessResult::Rejected(WitnessRejection::EvidenceStale),
        );
    }

    fn evaluate_parts(
        reservation: Option<&SocketReservation>,
        ready: Option<&ReadyAcknowledgement>,
        post_io: Option<&PostIoSocketObservation>,
        receipt: Option<&IndependentServerReceipt>,
        boundary: Option<&BoundaryObservation>,
    ) -> WitnessResult {
        let context = context();
        let trace = successful_trace();
        evaluate_with_context(
            &context,
            &trace,
            reservation,
            ready,
            post_io,
            receipt,
            boundary,
        )
    }

    fn evaluate_with_context(
        context: &CurrentContext,
        trace: &AttemptTrace,
        reservation: Option<&SocketReservation>,
        ready: Option<&ReadyAcknowledgement>,
        post_io: Option<&PostIoSocketObservation>,
        receipt: Option<&IndependentServerReceipt>,
        boundary: Option<&BoundaryObservation>,
    ) -> WitnessResult {
        PathWitness {
            context: Some(context),
            trace: Some(trace),
            reservation,
            ready,
            post_io,
            receipt,
            boundary,
        }
        .evaluate()
    }

    fn complete_result(
        reservation: &SocketReservation,
        ready: &ReadyAcknowledgement,
        post_io: &PostIoSocketObservation,
        receipt: &IndependentServerReceipt,
        boundary: &BoundaryObservation,
    ) -> WitnessResult {
        evaluate_parts(
            Some(reservation),
            Some(ready),
            Some(post_io),
            Some(receipt),
            Some(boundary),
        )
    }

    fn complete_result_for_network_flow(
        transport: Transport,
        local_address: Address,
        remote_address: Address,
        peer_address: Address,
    ) -> WitnessResult {
        let mut reservation = reservation();
        reservation.transport = transport;
        reservation.intended_remote = Endpoint {
            address: remote_address,
            port: remote().port,
        };
        let mut ready = ready();
        ready.filter.transport = transport;
        ready.filter.remote = reservation.intended_remote;
        let mut post_io = post_io();
        post_io.flow = FlowTuple {
            transport,
            local: Endpoint {
                address: local_address,
                port: local().port,
            },
            remote: reservation.intended_remote,
        };
        let mut receipt = receipt();
        receipt.intended_transport = transport;
        receipt.intended_remote = reservation.intended_remote;
        receipt.server_observed_peer = Endpoint {
            address: peer_address,
            port: 60_001,
        };
        let mut boundary = boundary();
        let BoundaryObservation::CorrelatedFlow(flow) = &mut boundary else {
            unreachable!();
        };
        flow.flow = post_io.flow;
        flow.samples[0].tuple = post_io.flow;
        flow.samples[1].tuple = post_io.flow.reversed();

        let mut gate = FakeSocketGate::new(context());
        assert!(gate.reserve(reservation));
        assert!(gate.announce());
        assert!(gate.acknowledge_readiness(ready));
        assert!(gate.first_io());
        let trace = gate.finish();
        evaluate_with_context(
            &context(),
            &trace,
            Some(&reservation),
            Some(&ready),
            Some(&post_io),
            Some(&receipt),
            Some(&boundary),
        )
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w1_provider_independent_socket_receipt_and_boundary_complete() {
        let reservation = reservation();
        let ready = ready();
        let post_io = post_io();
        let receipt = receipt();
        let boundary = boundary();

        assert_eq!(
            complete_result(&reservation, &ready, &post_io, &receipt, &boundary),
            WitnessResult::CompleteSyntheticWitness
        );
        assert!(receipt.server_observed_peer != post_io.flow.local);
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w1b_tcp_udp_native_families_and_mapped_v4_witnesses_complete() {
        let address_sets = [
            (
                Address::V4([192, 0, 2, 10]),
                Address::V4([198, 51, 100, 20]),
                Address::V4([203, 0, 113, 90]),
            ),
            (
                Address::V6([0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 10]),
                Address::V6([0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 20]),
                Address::V6([0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 30]),
            ),
            (
                mapped_v4([192, 0, 2, 10]),
                mapped_v4([198, 51, 100, 20]),
                mapped_v4([203, 0, 113, 90]),
            ),
        ];

        for transport in [Transport::Tcp, Transport::Udp] {
            for (local, remote, peer) in address_sets {
                assert_eq!(
                    complete_result_for_network_flow(transport, local, remote, peer),
                    WitnessResult::CompleteSyntheticWitness
                );
            }
        }
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w1c_mapped_wildcard_and_mixed_address_families_are_rejected() {
        assert!(!Endpoint {
            address: mapped_v4([0, 0, 0, 0]),
            port: 443,
        }
        .concrete());

        let native_v6 = Address::V6([0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 10]);
        let native_v4 = Address::V4([192, 0, 2, 10]);
        let mapped_remote = mapped_v4([198, 51, 100, 20]);
        let native_v6_remote =
            Address::V6([0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 20]);

        assert_eq!(
            complete_result_for_network_flow(
                Transport::Tcp,
                native_v6,
                mapped_remote,
                mapped_remote
            ),
            WitnessResult::Rejected(WitnessRejection::InvalidPostIoFlow)
        );
        assert_eq!(
            complete_result_for_network_flow(
                Transport::Udp,
                native_v4,
                mapped_remote,
                mapped_remote
            ),
            WitnessResult::Rejected(WitnessRejection::InvalidPostIoFlow)
        );
        assert_eq!(
            complete_result_for_network_flow(
                Transport::Tcp,
                mapped_remote,
                native_v6_remote,
                native_v6_remote
            ),
            WitnessResult::Rejected(WitnessRejection::InvalidPostIoFlow)
        );
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w2_each_missing_leg_stays_incomplete() {
        let reservation = reservation();
        let ready = ready();
        let post_io = post_io();
        let receipt = receipt();
        let boundary = boundary();

        assert_eq!(
            evaluate_parts(
                None,
                Some(&ready),
                Some(&post_io),
                Some(&receipt),
                Some(&boundary)
            ),
            WitnessResult::Rejected(WitnessRejection::MissingReservation)
        );
        assert_eq!(
            evaluate_parts(
                Some(&reservation),
                None,
                Some(&post_io),
                Some(&receipt),
                Some(&boundary)
            ),
            WitnessResult::Rejected(WitnessRejection::MissingReadyAcknowledgement)
        );
        assert_eq!(
            evaluate_parts(
                Some(&reservation),
                Some(&ready),
                None,
                Some(&receipt),
                Some(&boundary)
            ),
            WitnessResult::Rejected(WitnessRejection::MissingPostIoSocket)
        );
        assert_eq!(
            evaluate_parts(
                Some(&reservation),
                Some(&ready),
                Some(&post_io),
                None,
                Some(&boundary)
            ),
            WitnessResult::Rejected(WitnessRejection::MissingServerReceipt)
        );
        assert_eq!(
            evaluate_parts(
                Some(&reservation),
                Some(&ready),
                Some(&post_io),
                Some(&receipt),
                None
            ),
            WitnessResult::Rejected(WitnessRejection::MissingBoundary)
        );
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w2b_stale_replay_and_inactive_attempt_context_never_complete() {
        let reservation = reservation();
        let ready = ready();
        let post_io = post_io();
        let receipt = receipt();
        let boundary = boundary();
        let old_trace = successful_trace();

        let mut newer_context = CurrentContext {
            attempt: AttemptId(8),
            challenge: ChallengeId(18),
            epoch: Epoch(24),
            status: AttemptStatus::Active,
            now_tick: 1_000,
            max_evidence_age_ticks: 100,
        };
        let new_trace = successful_trace_for(
            newer_context.attempt,
            newer_context.challenge,
            newer_context.epoch,
        );
        assert_eq!(
            evaluate_with_context(
                &newer_context,
                &new_trace,
                Some(&reservation),
                Some(&ready),
                Some(&post_io),
                Some(&receipt),
                Some(&boundary),
            ),
            WitnessResult::Rejected(WitnessRejection::ContextMismatch)
        );

        let newer_epoch_context = CurrentContext {
            epoch: Epoch(24),
            ..context()
        };
        let new_epoch_trace = successful_trace_for(
            newer_epoch_context.attempt,
            newer_epoch_context.challenge,
            newer_epoch_context.epoch,
        );
        assert_eq!(
            evaluate_with_context(
                &newer_epoch_context,
                &new_epoch_trace,
                Some(&reservation),
                Some(&ready),
                Some(&post_io),
                Some(&receipt),
                Some(&boundary),
            ),
            WitnessResult::Rejected(WitnessRejection::ContextMismatch)
        );

        for inactive in [
            AttemptStatus::Cancelled,
            AttemptStatus::TimedOut,
            AttemptStatus::Unknown,
        ] {
            newer_context = CurrentContext {
                status: inactive,
                ..context()
            };
            assert_eq!(
                evaluate_with_context(
                    &newer_context,
                    &old_trace,
                    Some(&reservation),
                    Some(&ready),
                    Some(&post_io),
                    Some(&receipt),
                    Some(&boundary),
                ),
                WitnessResult::Rejected(WitnessRejection::ContextNotActive)
            );
        }
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w2c_unordered_or_stale_trace_cannot_complete_a_candidate() {
        let reservation = reservation();
        let ready = ready();
        let post_io = post_io();
        let receipt = receipt();
        let boundary = boundary();
        let mut trace = successful_trace();
        trace.events.swap(1, 2);
        assert_eq!(
            evaluate_with_context(
                &context(),
                &trace,
                Some(&reservation),
                Some(&ready),
                Some(&post_io),
                Some(&receipt),
                Some(&boundary),
            ),
            WitnessResult::Rejected(WitnessRejection::TraceOrderInvalid)
        );
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w2d_a_trace_for_another_socket_cannot_back_a_complete_candidate() {
        let context = context();
        let trace_for_a = successful_trace();
        let mut reservation_for_b = reservation();
        reservation_for_b.socket = SocketId(12);
        let mut ready_for_b = ready();
        ready_for_b.socket = reservation_for_b.socket;
        let mut post_io_for_b = post_io();
        post_io_for_b.socket = reservation_for_b.socket;
        let receipt = receipt();
        let mut boundary_for_b = boundary();
        if let BoundaryObservation::CorrelatedFlow(flow) = &mut boundary_for_b {
            flow.socket = reservation_for_b.socket;
        }

        assert_eq!(
            evaluate_with_context(
                &context,
                &trace_for_a,
                Some(&reservation_for_b),
                Some(&ready_for_b),
                Some(&post_io_for_b),
                Some(&receipt),
                Some(&boundary_for_b),
            ),
            WitnessResult::Rejected(WitnessRejection::TraceOrderInvalid)
        );
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w2e_cancel_after_first_io_remains_in_the_trace() {
        let mut gate = FakeSocketGate::new(context());
        assert!(gate.reserve(reservation()));
        assert!(gate.announce());
        assert!(gate.acknowledge_readiness(ready()));
        assert!(gate.first_io());
        gate.cancel();
        assert!(!gate.first_io());
        let cancelled_trace = gate.finish();
        assert!(cancelled_trace.terminal == TraceTerminal::Cancelled);
        let reservation = reservation();
        let ready = ready();
        let post_io = post_io();
        let receipt = receipt();
        let boundary = boundary();

        assert_eq!(
            evaluate_with_context(
                &context(),
                &cancelled_trace,
                Some(&reservation),
                Some(&ready),
                Some(&post_io),
                Some(&receipt),
                Some(&boundary),
            ),
            WitnessResult::Rejected(WitnessRejection::TraceOrderInvalid)
        );
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w2c_fake_gate_refuses_io_until_ready_and_after_cancel_or_timeout() {
        for failed_readiness in [StreamReadiness::Missing, StreamReadiness::Unknown] {
            let mut gate = FakeSocketGate::new(context());
            assert!(gate.reserve(reservation()));
            assert!(gate.announce());
            assert!(!gate.acknowledge_readiness(ReadyAcknowledgement {
                stream: failed_readiness,
                ..ready()
            }));
            assert!(!gate.first_io());
            assert_eq!(gate.trace.io_count, 0);
        }

        for cancel in [true, false] {
            let mut gate = FakeSocketGate::new(context());
            assert!(gate.reserve(reservation()));
            assert!(gate.announce());
            assert!(gate.acknowledge_readiness(ready()));
            if cancel {
                gate.cancel();
            } else {
                gate.timeout();
            }
            assert!(!gate.first_io());
            assert_eq!(gate.trace.io_count, 0);
        }

        for ownership in [
            ReservationOwnership::Shared,
            ReservationOwnership::Unknown,
            ReservationOwnership::NotOwned,
        ] {
            let mut gate = FakeSocketGate::new(context());
            assert!(!gate.reserve(SocketReservation {
                ownership,
                ..reservation()
            }));
            assert!(!gate.reserve(reservation()));
            assert!(!gate.first_io());
            assert_eq!(gate.trace.io_count, 0);
        }

        for bad_ack in [
            ReadyAcknowledgement {
                observed_tick: 899,
                ..ready()
            },
            ReadyAcknowledgement {
                observed_tick: 1_001,
                ..ready()
            },
            ReadyAcknowledgement {
                attempt: AttemptId(99),
                ..ready()
            },
            ReadyAcknowledgement {
                socket: SocketId(99),
                ..ready()
            },
            ReadyAcknowledgement {
                epoch: Epoch(99),
                ..ready()
            },
            ReadyAcknowledgement {
                filter: FlowFilter {
                    local_port: local().port + 1,
                    ..ready().filter
                },
                ..ready()
            },
            ReadyAcknowledgement {
                filter: FlowFilter {
                    remote: Endpoint {
                        port: remote().port - 1,
                        ..remote()
                    },
                    ..ready().filter
                },
                ..ready()
            },
        ] {
            let mut wrong_ack_gate = FakeSocketGate::new(context());
            assert!(wrong_ack_gate.reserve(reservation()));
            assert!(wrong_ack_gate.announce());
            assert!(!wrong_ack_gate.acknowledge_readiness(bad_ack));
            assert!(!wrong_ack_gate.acknowledge_readiness(ready()));
            assert!(!wrong_ack_gate.first_io());
            assert_eq!(wrong_ack_gate.trace.io_count, 0);
        }
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w3_ready_ack_must_match_reserved_filter_before_post_io() {
        let reservation = reservation();
        let post_io = post_io();
        let receipt = receipt();
        let boundary = boundary();

        for ownership in [
            ReservationOwnership::Shared,
            ReservationOwnership::Unknown,
            ReservationOwnership::NotOwned,
        ] {
            let nonexclusive = SocketReservation {
                ownership,
                ..reservation
            };
            assert_eq!(
                complete_result(&nonexclusive, &ready(), &post_io, &receipt, &boundary),
                WitnessResult::Rejected(WitnessRejection::ReservationNotExclusive)
            );
        }

        for bad in [
            ReadyAcknowledgement {
                stream: StreamReadiness::Missing,
                ..ready()
            },
            ReadyAcknowledgement {
                stream: StreamReadiness::Unknown,
                ..ready()
            },
            ReadyAcknowledgement {
                attempt: AttemptId(8),
                ..ready()
            },
            ReadyAcknowledgement {
                socket: SocketId(12),
                ..ready()
            },
            ReadyAcknowledgement {
                filter: FlowFilter {
                    local_port: 43_211,
                    ..ready().filter
                },
                ..ready()
            },
            ReadyAcknowledgement {
                filter: FlowFilter {
                    local_address: Some(Address::V4([192, 0, 2, 10])),
                    ..ready().filter
                },
                ..ready()
            },
        ] {
            let expected = if bad.stream != StreamReadiness::Ready {
                WitnessRejection::StreamNotReady
            } else {
                WitnessRejection::ReadyAcknowledgementMismatch
            };
            assert_eq!(
                complete_result(&reservation, &bad, &post_io, &receipt, &boundary),
                WitnessResult::Rejected(expected)
            );
        }
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w4_post_io_observation_must_be_same_socket_and_actual_concrete_flow() {
        let reservation = reservation();
        let ready = ready();
        let receipt = receipt();
        let boundary = boundary();

        for (bad, expected) in [
            (
                PostIoSocketObservation {
                    socket: SocketId(99),
                    ..post_io()
                },
                WitnessRejection::PostIoSocketMismatch,
            ),
            (
                PostIoSocketObservation {
                    attempt: AttemptId(99),
                    ..post_io()
                },
                WitnessRejection::PostIoSocketMismatch,
            ),
            (
                PostIoSocketObservation {
                    flow: FlowTuple {
                        local: Endpoint {
                            port: reservation.reserved_local_port + 1,
                            ..local()
                        },
                        ..post_io().flow
                    },
                    ..post_io()
                },
                WitnessRejection::InvalidPostIoFlow,
            ),
            (
                PostIoSocketObservation {
                    flow: FlowTuple {
                        local: Endpoint {
                            address: Address::V4([0; 4]),
                            ..local()
                        },
                        ..post_io().flow
                    },
                    ..post_io()
                },
                WitnessRejection::InvalidPostIoFlow,
            ),
            (
                PostIoSocketObservation {
                    flow: FlowTuple {
                        local: Endpoint {
                            address: Address::V6([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]),
                            ..local()
                        },
                        ..post_io().flow
                    },
                    ..post_io()
                },
                WitnessRejection::InvalidPostIoFlow,
            ),
            (
                PostIoSocketObservation {
                    flow: FlowTuple {
                        remote: Endpoint {
                            port: 444,
                            ..remote()
                        },
                        ..post_io().flow
                    },
                    ..post_io()
                },
                WitnessRejection::InvalidPostIoFlow,
            ),
        ] {
            assert_eq!(
                complete_result(&reservation, &ready, &bad, &receipt, &boundary),
                WitnessResult::Rejected(expected)
            );
        }
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w5_receipt_binds_attempt_challenge_target_transport_and_independent_source() {
        let reservation = reservation();
        let ready = ready();
        let post_io = post_io();
        let boundary = boundary();

        for (bad, expected) in [
            (
                IndependentServerReceipt {
                    server_observed_peer: Endpoint {
                        address: mapped_v4([0, 0, 0, 0]),
                        port: 60_001,
                    },
                    ..receipt()
                },
                WitnessRejection::ServerReceiptMismatch,
            ),
            (
                IndependentServerReceipt {
                    challenge: ChallengeId(99),
                    ..receipt()
                },
                WitnessRejection::ServerReceiptMismatch,
            ),
            (
                IndependentServerReceipt {
                    intended_remote: Endpoint {
                        port: 444,
                        ..remote()
                    },
                    ..receipt()
                },
                WitnessRejection::ServerReceiptMismatch,
            ),
            (
                IndependentServerReceipt {
                    intended_transport: Transport::Udp,
                    ..receipt()
                },
                WitnessRejection::ServerReceiptMismatch,
            ),
            (
                IndependentServerReceipt {
                    source: SourceId(1),
                    ..receipt()
                },
                WitnessRejection::ServerReceiptNotIndependent,
            ),
            (
                IndependentServerReceipt {
                    status: ReceiptStatus::Rejected,
                    ..receipt()
                },
                WitnessRejection::ServerReceiptNotAccepted,
            ),
            (
                IndependentServerReceipt {
                    status: ReceiptStatus::Incomplete,
                    ..receipt()
                },
                WitnessRejection::ServerReceiptNotAccepted,
            ),
        ] {
            assert_eq!(
                complete_result(&reservation, &ready, &post_io, &bad, &boundary),
                WitnessResult::Rejected(expected)
            );
        }

        let nat_receipt = IndependentServerReceipt {
            server_observed_peer: Endpoint {
                address: Address::V4([203, 0, 113, 91]),
                port: 54_321,
            },
            ..receipt()
        };
        assert!(nat_receipt.server_observed_peer != post_io.flow.local);
        assert_eq!(
            complete_result(&reservation, &ready, &post_io, &nat_receipt, &boundary),
            WitnessResult::CompleteSyntheticWitness
        );
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w6_aggregate_etw_or_unknown_are_not_same_flow_boundary_evidence() {
        let reservation = reservation();
        let ready = ready();
        let post_io = post_io();
        let receipt = receipt();
        for (boundary, expected) in [
            (
                BoundaryObservation::InterfaceAggregate {
                    source: SourceId(3),
                    tx_packets: 1,
                    tx_bytes: 72,
                },
                WitnessRejection::AggregateOnly,
            ),
            (BoundaryObservation::EtwOnly, WitnessRejection::EtwOnly),
            (
                BoundaryObservation::RouteOnly,
                WitnessRejection::BoundaryUnknown,
            ),
            (
                BoundaryObservation::GuidOnly,
                WitnessRejection::BoundaryUnknown,
            ),
            (
                BoundaryObservation::Unknown,
                WitnessRejection::BoundaryUnknown,
            ),
        ] {
            assert_eq!(
                complete_result(&reservation, &ready, &post_io, &receipt, &boundary),
                WitnessResult::Rejected(expected)
            );
        }
    }

    #[cfg_attr(test, test)]
    pub(crate) fn proxy_upstream_cannot_witness_client_even_when_endpoint_accepts() {
        let BoundaryObservation::CorrelatedFlow(mut upstream) = boundary() else {
            unreachable!()
        };
        // A fixture proxy completed the challenge on a different socket.
        // Its physical counters agree with each other, but not the client.
        upstream.socket = SocketId(socket().0 + 1);
        upstream.flow.local.port += 1;
        upstream.samples[0].tuple = upstream.flow;
        upstream.samples[1].tuple = upstream.flow.reversed();
        let accepted = receipt();
        assert!(accepted.status == ReceiptStatus::Accepted);
        assert_eq!(
            complete_result(
                &reservation(),
                &ready(),
                &post_io(),
                &accepted,
                &BoundaryObservation::CorrelatedFlow(upstream),
            ),
            WitnessResult::Rejected(WitnessRejection::BoundaryMismatch),
        );
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w7_flow_boundary_requires_independent_same_socket_bidirectional_no_loss_samples()
    {
        let reservation = reservation();
        let ready = ready();
        let post_io = post_io();
        let receipt = receipt();

        let mut cases = Vec::new();
        let mut wrong_attempt = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        wrong_attempt.attempt = AttemptId(99);
        cases.push((wrong_attempt, WitnessRejection::BoundaryMismatch));

        let mut wrong_socket = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        wrong_socket.socket = SocketId(99);
        cases.push((wrong_socket, WitnessRejection::BoundaryMismatch));

        let mut same_as_socket_source = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        same_as_socket_source.source = reservation.source;
        cases.push((
            same_as_socket_source,
            WitnessRejection::BoundaryNotIndependent,
        ));

        let mut same_source = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        same_source.source = receipt.source;
        cases.push((same_source, WitnessRejection::BoundaryNotIndependent));

        let mut virtual_boundary = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        virtual_boundary.boundary = BoundaryKind::VirtualAdapter;
        cases.push((virtual_boundary, WitnessRejection::BoundaryNotPhysical));

        let mut other_boundary = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        other_boundary.boundary = BoundaryKind::OtherComponent;
        cases.push((other_boundary, WitnessRejection::BoundaryNotPhysical));

        let mut unknown_boundary = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        unknown_boundary.boundary = BoundaryKind::Unknown;
        cases.push((unknown_boundary, WitnessRejection::BoundaryNotPhysical));

        let mut stale_epoch = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        stale_epoch.epoch = Epoch(24);
        cases.push((stale_epoch, WitnessRejection::BoundaryMismatch));

        let mut lost = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        lost.samples[0].loss = ObservationLoss::LossObserved;
        cases.push((lost, WitnessRejection::ObservationLoss));

        let mut unknown_loss = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        unknown_loss.samples[0].loss = ObservationLoss::Unknown;
        cases.push((unknown_loss, WitnessRejection::ObservationLoss));

        let mut wrong_tuple = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        wrong_tuple.samples[1].tuple = wrong_tuple.flow;
        cases.push((wrong_tuple, WitnessRejection::DirectionCoverageIncomplete));

        let mut missing_direction = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        missing_direction.samples.pop();
        cases.push((
            missing_direction,
            WitnessRejection::DirectionCoverageIncomplete,
        ));

        let mut zero_count = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        zero_count.samples[0].packet_interval.after = Some(100);
        cases.push((zero_count, WitnessRejection::InvalidCounter));

        let mut decreasing_counter = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        decreasing_counter.samples[0].byte_interval = CounterInterval {
            before: Some(500),
            after: Some(10),
            continuity: CounterContinuity::SameGenerationNoReset,
        };
        cases.push((decreasing_counter, WitnessRejection::InvalidCounter));

        for continuity in [
            CounterContinuity::Reset,
            CounterContinuity::Wrap,
            CounterContinuity::Unknown,
        ] {
            let mut discontinuous_counter = match boundary() {
                BoundaryObservation::CorrelatedFlow(flow) => flow,
                _ => unreachable!(),
            };
            discontinuous_counter.samples[0].byte_interval = CounterInterval {
                before: Some(10),
                after: Some(500),
                continuity,
            };
            cases.push((discontinuous_counter, WitnessRejection::InvalidCounter));
        }

        let mut unknown_counter = match boundary() {
            BoundaryObservation::CorrelatedFlow(flow) => flow,
            _ => unreachable!(),
        };
        unknown_counter.samples[0].packet_interval.after = None;
        cases.push((unknown_counter, WitnessRejection::InvalidCounter));

        for (flow, expected) in cases {
            let boundary = BoundaryObservation::CorrelatedFlow(flow);
            assert_eq!(
                complete_result(&reservation, &ready, &post_io, &receipt, &boundary),
                WitnessResult::Rejected(expected)
            );
        }
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w8_aggregate_matching_payload_bytes_still_cannot_replace_flow_correlation() {
        let reservation = reservation();
        let ready = ready();
        let post_io = post_io();
        let receipt = receipt();
        let mut aggregate = BoundaryObservation::InterfaceAggregate {
            source: SourceId(3),
            tx_packets: 1,
            // Matches the fixture's outbound flow sample byte delta, but has
            // no socket/attempt/flow binding.
            tx_bytes: 72,
        };

        assert_eq!(
            complete_result(&reservation, &ready, &post_io, &receipt, &aggregate),
            WitnessResult::Rejected(WitnessRejection::AggregateOnly)
        );
        aggregate = BoundaryObservation::Unknown;
        assert_eq!(
            complete_result(&reservation, &ready, &post_io, &receipt, &aggregate),
            WitnessResult::Rejected(WitnessRejection::BoundaryUnknown)
        );
    }

    #[cfg_attr(test, test)]
    pub(crate) fn w9_evidence_must_be_causally_ordered_and_local_unicast() {
        // G-35: fresh-but-earlier evidence cannot witness the I/O.
        let early_post_io = PostIoSocketObservation {
            observed_tick: ready().observed_tick - 1,
            ..post_io()
        };
        assert_eq!(
            evaluate_parts(
                Some(&reservation()),
                Some(&ready()),
                Some(&early_post_io),
                Some(&receipt()),
                Some(&boundary()),
            ),
            WitnessResult::Rejected(WitnessRejection::EvidenceOutOfOrder),
        );
        let early_receipt = IndependentServerReceipt {
            observed_tick: post_io().observed_tick - 1,
            ..receipt()
        };
        assert_eq!(
            evaluate_parts(
                Some(&reservation()),
                Some(&ready()),
                Some(&post_io()),
                Some(&early_receipt),
                Some(&boundary()),
            ),
            WitnessResult::Rejected(WitnessRejection::EvidenceOutOfOrder),
        );
        let early_boundary = match boundary() {
            BoundaryObservation::CorrelatedFlow(mut flow) => {
                flow.observed_tick = post_io().observed_tick - 1;
                BoundaryObservation::CorrelatedFlow(flow)
            }
            _ => unreachable!(),
        };
        assert_eq!(
            evaluate_parts(
                Some(&reservation()),
                Some(&ready()),
                Some(&post_io()),
                Some(&receipt()),
                Some(&early_boundary),
            ),
            WitnessResult::Rejected(WitnessRejection::EvidenceOutOfOrder),
        );
        // A loopback/multicast local side is not a physical-link flow.
        for address in [
            Address::V4([127, 0, 0, 1]),
            Address::V4([224, 0, 0, 1]),
            mapped_v4([127, 0, 0, 1]),
        ] {
            let mut bad = post_io();
            bad.flow.local.address = address;
            assert_eq!(
                evaluate_parts(
                    Some(&reservation()),
                    Some(&ready()),
                    Some(&bad),
                    Some(&receipt()),
                    Some(&boundary()),
                ),
                WitnessResult::Rejected(WitnessRejection::InvalidPostIoFlow),
            );
        }
    }
}
