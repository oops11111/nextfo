//! Pure Rust fakes for the proposed P0-2 packet-observation contract.
//!
//! This module is compiled only for tests. Its values are synthetic fixtures,
//! not Packet Monitor ABI declarations, OS observations, or production path
//! evidence. No FFI, pointers, unsafe code, or native APIs are used here.

use std::ops::Range;

use super::pktmon_capability::{
    classify_initialize_lookup, LookupResult, ModuleOperations, OwnedModule, PktmonCapability,
    INITIALIZE_EXPORT,
};

const MAX_FAKE_BUFFER_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportName {
    PacketMonitorInitialize,
    LegacyStart,
    LegacyStop,
}

impl ExportName {
    fn exact_name(self) -> &'static str {
        match self {
            Self::PacketMonitorInitialize => INITIALIZE_EXPORT
                .to_str()
                .expect("fixed symbol is valid UTF-8"),
            Self::LegacyStart => "PktmonStart",
            Self::LegacyStop => "PktmonStop",
        }
    }
}

#[derive(Clone, Copy)]
enum FakeLookup {
    Present,
    Missing,
    ModuleUnavailable,
    Unknown,
}

trait FakeExportResolver {
    fn lookup_by_name(&mut self, name: ExportName) -> FakeLookup;
}

fn probe_pktmon_capability(resolver: &mut impl FakeExportResolver) -> PktmonCapability {
    let result = match resolver.lookup_by_name(ExportName::PacketMonitorInitialize) {
        FakeLookup::Present => LookupResult::Present,
        FakeLookup::Missing => LookupResult::Missing,
        FakeLookup::ModuleUnavailable => LookupResult::ModuleUnavailable,
        FakeLookup::Unknown => LookupResult::Unknown,
    };
    classify_initialize_lookup(result)
}

#[cfg(test)]
mod capability_tests {
    use super::*;

    struct Resolver {
        initialize: FakeLookup,
        legacy_exports: Vec<ExportName>,
        calls: Vec<ExportName>,
    }

    impl FakeExportResolver for Resolver {
        fn lookup_by_name(&mut self, name: ExportName) -> FakeLookup {
            self.calls.push(name);
            match name {
                ExportName::PacketMonitorInitialize => self.initialize,
                ExportName::LegacyStart | ExportName::LegacyStop => {
                    if self.legacy_exports.contains(&name) {
                        FakeLookup::Present
                    } else {
                        FakeLookup::Missing
                    }
                }
            }
        }
    }

    fn resolver(initialize: FakeLookup) -> Resolver {
        Resolver {
            initialize,
            legacy_exports: Vec::new(),
            calls: Vec::new(),
        }
    }

    #[test]
    fn missing_initialize_rejects_without_legacy_fallback_or_later_calls() {
        let mut resolver = resolver(FakeLookup::Missing);
        resolver.legacy_exports = vec![ExportName::LegacyStart, ExportName::LegacyStop];

        let result = probe_pktmon_capability(&mut resolver);

        assert_eq!(result, PktmonCapability::PktmonNewApiUnavailable);
        assert_eq!(resolver.calls, [ExportName::PacketMonitorInitialize]);
        assert!(resolver.legacy_exports.contains(&ExportName::LegacyStart));
        assert!(resolver.legacy_exports.contains(&ExportName::LegacyStop));
        assert_eq!(resolver.calls[0].exact_name(), "PacketMonitorInitialize");
    }

    #[test]
    fn present_initialize_is_only_an_export_observation() {
        let mut resolver = resolver(FakeLookup::Present);

        assert_eq!(
            probe_pktmon_capability(&mut resolver),
            PktmonCapability::ExportObservedOnly
        );
        assert_eq!(resolver.calls, [ExportName::PacketMonitorInitialize]);
    }

    #[test]
    fn unavailable_module_and_unknown_resolution_fail_closed() {
        let mut unavailable = resolver(FakeLookup::ModuleUnavailable);
        assert_eq!(
            probe_pktmon_capability(&mut unavailable),
            PktmonCapability::PktmonNewApiUnavailable
        );
        assert_eq!(unavailable.calls, [ExportName::PacketMonitorInitialize]);

        let mut unknown = resolver(FakeLookup::Unknown);
        assert_eq!(
            probe_pktmon_capability(&mut unknown),
            PktmonCapability::Unknown
        );
        assert_eq!(unknown.calls, [ExportName::PacketMonitorInitialize]);
    }
}

#[cfg(test)]
mod module_owner_lifecycle_tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Event {
        Acquire,
        LookupInitialize,
        Release { succeeded: bool },
    }

    struct FakeModule {
        trace: Rc<RefCell<Vec<Event>>>,
        lookup: LookupResult,
        release_succeeds: bool,
    }

    impl ModuleOperations for FakeModule {
        fn lookup_initialize(&self) -> LookupResult {
            self.trace.borrow_mut().push(Event::LookupInitialize);
            self.lookup
        }

        fn release_reference(&mut self) -> bool {
            self.trace.borrow_mut().push(Event::Release {
                succeeded: self.release_succeeds,
            });
            self.release_succeeds
        }
    }

    fn acquire_fake(
        trace: Rc<RefCell<Vec<Event>>>,
        available: bool,
        lookup: LookupResult,
        release_succeeds: bool,
    ) -> Result<OwnedModule<FakeModule>, PktmonCapability> {
        trace.borrow_mut().push(Event::Acquire);
        if !available {
            return Err(classify_initialize_lookup(LookupResult::ModuleUnavailable));
        }
        Ok(OwnedModule::new(FakeModule {
            trace,
            lookup,
            release_succeeds,
        }))
    }

    #[test]
    fn acquisition_failure_has_no_lookup_or_release() {
        let trace = Rc::new(RefCell::new(Vec::new()));
        assert!(matches!(
            acquire_fake(trace.clone(), false, LookupResult::Present, true),
            Err(PktmonCapability::PktmonNewApiUnavailable)
        ));
        assert_eq!(*trace.borrow(), [Event::Acquire]);
    }

    #[test]
    fn explicit_success_releases_one_owned_reference() {
        let trace = Rc::new(RefCell::new(Vec::new()));
        let owner = acquire_fake(trace.clone(), true, LookupResult::Present, true)
            .expect("fake acquisition succeeds");
        {
            let borrow = owner.borrow();
            assert_eq!(
                borrow.observe_initialize(),
                PktmonCapability::ExportObservedOnly
            );
        }

        assert!(owner.try_release().is_ok());
        assert_eq!(
            *trace.borrow(),
            [
                Event::Acquire,
                Event::LookupInitialize,
                Event::Release { succeeded: true }
            ]
        );
    }

    #[test]
    fn explicit_release_failure_stays_pending_without_drop_retry() {
        let trace = Rc::new(RefCell::new(Vec::new()));
        let owner = acquire_fake(trace.clone(), true, LookupResult::Missing, false)
            .expect("fake acquisition succeeds");
        let pending = match owner.try_release() {
            Ok(()) => panic!("failed release must remain pending"),
            Err(pending) => pending,
        };
        assert_eq!(
            *trace.borrow(),
            [Event::Acquire, Event::Release { succeeded: false }]
        );

        drop(pending);
        assert_eq!(
            *trace.borrow(),
            [Event::Acquire, Event::Release { succeeded: false }]
        );
    }

    #[test]
    fn ordinary_scope_drop_is_one_best_effort_attempt_without_receipt() {
        let trace = Rc::new(RefCell::new(Vec::new()));
        let owner = acquire_fake(trace.clone(), true, LookupResult::Unknown, false)
            .expect("fake acquisition succeeds");
        drop(owner);
        assert_eq!(
            *trace.borrow(),
            [Event::Acquire, Event::Release { succeeded: false }]
        );
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid([u8; 16]);

#[derive(Clone, Copy, PartialEq, Eq)]
struct DataSource {
    id: u32,
    secondary_id: u32,
    parent_id: u32,
    guid: Option<Guid>,
}

struct SourceLayout {
    id: u32,
    secondary_id: u32,
    parent_id: u32,
    guid_range: Option<Range<usize>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApiError {
    AccessDenied,
    Unsupported,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayoutError {
    CapacityTooSmall,
    CapacityOverCap,
    UnexpectedBytesNeeded,
    NoRows,
    InvalidGuidRange,
}

enum EnumReply {
    BytesNeeded(usize),
    Rows {
        bytes_needed: usize,
        filled_bytes: usize,
        rows: Vec<SourceLayout>,
    },
    Error(ApiError),
}

/// Owned data only; raw reply buffers/layouts never escape the projection.
struct EnumResult {
    sources: Vec<DataSource>,
}

trait EnumApi {
    fn enumerate(&mut self, buffer: Option<&mut [u8]>) -> EnumReply;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnumerationError {
    Api(ApiError),
    Layout(LayoutError),
}

fn project_rows(
    buffer: &[u8],
    bytes_needed: usize,
    filled_bytes: usize,
    rows: Vec<SourceLayout>,
) -> Result<EnumResult, LayoutError> {
    if bytes_needed > buffer.len() || filled_bytes > buffer.len() {
        return Err(LayoutError::CapacityTooSmall);
    }
    if rows.is_empty() {
        return Err(LayoutError::NoRows);
    }
    rows.into_iter()
        .map(|row| {
            let guid = match row.guid_range {
                None => None,
                Some(range) => {
                    if range.start > range.end
                        || range.end > bytes_needed
                        || range.end > filled_bytes
                        || range.len() != 16
                    {
                        return Err(LayoutError::InvalidGuidRange);
                    }
                    let bytes: [u8; 16] = buffer[range]
                        .try_into()
                        .map_err(|_| LayoutError::InvalidGuidRange)?;
                    Some(Guid(bytes))
                }
            };
            Ok(DataSource {
                id: row.id,
                secondary_id: row.secondary_id,
                parent_id: row.parent_id,
                guid,
            })
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|sources| EnumResult { sources })
}

fn enumerate_owned(api: &mut impl EnumApi) -> Result<EnumResult, EnumerationError> {
    let needed = match api.enumerate(None) {
        EnumReply::BytesNeeded(needed) if needed > 0 => needed,
        EnumReply::BytesNeeded(_) => {
            return Err(EnumerationError::Layout(LayoutError::UnexpectedBytesNeeded));
        }
        EnumReply::Rows { .. } => {
            return Err(EnumerationError::Layout(LayoutError::UnexpectedBytesNeeded));
        }
        EnumReply::Error(error) => return Err(EnumerationError::Api(error)),
    };
    if needed > MAX_FAKE_BUFFER_BYTES {
        return Err(EnumerationError::Layout(LayoutError::CapacityOverCap));
    }

    let mut buffer = vec![0_u8; needed];
    match api.enumerate(Some(&mut buffer)) {
        EnumReply::BytesNeeded(_) => {
            Err(EnumerationError::Layout(LayoutError::UnexpectedBytesNeeded))
        }
        EnumReply::Rows {
            bytes_needed,
            filled_bytes,
            rows,
        } => project_rows(&buffer, bytes_needed, filled_bytes, rows)
            .map_err(EnumerationError::Layout),
        EnumReply::Error(error) => Err(EnumerationError::Api(error)),
    }
}

struct ScriptedEnumApi {
    first: Option<EnumReply>,
    second: Option<EnumReply>,
    response_bytes: Vec<u8>,
}

impl EnumApi for ScriptedEnumApi {
    fn enumerate(&mut self, buffer: Option<&mut [u8]>) -> EnumReply {
        if let Some(buffer) = buffer {
            let count = buffer.len().min(self.response_bytes.len());
            buffer[..count].copy_from_slice(&self.response_bytes[..count]);
            match self
                .second
                .take()
                .unwrap_or(EnumReply::Error(ApiError::Failed))
            {
                EnumReply::Rows {
                    bytes_needed, rows, ..
                } => EnumReply::Rows {
                    bytes_needed,
                    filled_bytes: count,
                    rows,
                },
                other => other,
            }
        } else {
            self.first
                .take()
                .unwrap_or(EnumReply::Error(ApiError::Failed))
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GuidMapResult {
    Converted(u64),
    Partial,
    Failed(ApiError),
}

trait GuidMapper {
    fn convert(&mut self, guid: Guid) -> GuidMapResult;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathObservation {
    LuidConversionObserved(u64),
    Unknown,
}

fn observe_guid_conversion(source: &DataSource, mapper: &mut impl GuidMapper) -> PathObservation {
    match source.guid.map(|guid| mapper.convert(guid)) {
        Some(GuidMapResult::Converted(luid)) if luid != 0 => {
            PathObservation::LuidConversionObserved(luid)
        }
        Some(GuidMapResult::Converted(_) | GuidMapResult::Partial | GuidMapResult::Failed(_))
        | None => PathObservation::Unknown,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ChannelId(u64);

#[derive(Clone, Copy, PartialEq, Eq)]
struct EvidenceSourceId(u64);

#[derive(Clone, Copy, PartialEq, Eq)]
struct AttemptId(u64);

#[derive(Clone, Copy, PartialEq, Eq)]
struct SocketId(u64);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Address {
    V4([u8; 4]),
    V6([u8; 16]),
}

impl Address {
    // S-19: same address judgement as provider_witness_contract::Address.
    // An IPv4-mapped IPv6 wildcard (::ffff:0.0.0.0) is unspecified, and a
    // mapped address never pairs with a native IPv6 address.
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transport {
    Tcp,
    Udp,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SocketTuple {
    transport: Transport,
    local: Endpoint,
    remote: Endpoint,
}

impl SocketTuple {
    fn reversed(self) -> Self {
        Self {
            transport: self.transport,
            local: self.remote,
            remote: self.local,
        }
    }

    fn concrete(self) -> bool {
        self.local.port != 0
            && self.remote.port != 0
            && !self.local.address.is_unspecified()
            && !self.remote.address.is_unspecified()
            && self.local.address.same_family(self.remote.address)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SocketResult {
    Connected,
    Failed(ApiError),
    Incomplete,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SocketMessage {
    source: EvidenceSourceId,
    attempt: AttemptId,
    socket: SocketId,
    tuple: SocketTuple,
    result: SocketResult,
}

enum ChannelOutput {
    Missing,
    Received {
        channel: ChannelId,
        message: SocketMessage,
    },
    Multiple,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChannelError {
    MissingOutput,
    DuplicateOutput,
    ChannelFailed,
    ExitUnknown,
    NonzeroExit,
    WrongSource,
    InvalidAttempt,
    WrongAttempt,
    WrongChannel,
    MissingSocket,
    InvalidTuple,
    IncompleteSocket,
    SocketFailed,
}

struct SocketObservation {
    source: EvidenceSourceId,
    channel: ChannelId,
    attempt: AttemptId,
    socket: SocketId,
    tuple: SocketTuple,
}

fn validate_channel_output(
    expected_source: EvidenceSourceId,
    expected_channel: ChannelId,
    expected_attempt: AttemptId,
    output: ChannelOutput,
    waited_exit: Option<i32>,
) -> Result<SocketObservation, ChannelError> {
    match waited_exit {
        Some(0) => {}
        Some(_) => return Err(ChannelError::NonzeroExit),
        None => return Err(ChannelError::ExitUnknown),
    }
    let message = match output {
        ChannelOutput::Missing => return Err(ChannelError::MissingOutput),
        ChannelOutput::Multiple => return Err(ChannelError::DuplicateOutput),
        ChannelOutput::Failed => return Err(ChannelError::ChannelFailed),
        ChannelOutput::Received { channel, message } => {
            if channel != expected_channel || channel.0 == 0 {
                return Err(ChannelError::WrongChannel);
            }
            message
        }
    };
    if message.source != expected_source {
        return Err(ChannelError::WrongSource);
    }
    if expected_attempt.0 == 0 || message.attempt.0 == 0 {
        return Err(ChannelError::InvalidAttempt);
    }
    if message.attempt != expected_attempt {
        return Err(ChannelError::WrongAttempt);
    }
    if message.socket.0 == 0 {
        return Err(ChannelError::MissingSocket);
    }
    if message.source.0 == 0 || !message.tuple.concrete() {
        return Err(ChannelError::InvalidTuple);
    }
    match message.result {
        SocketResult::Connected => {}
        SocketResult::Failed(_) => return Err(ChannelError::SocketFailed),
        SocketResult::Incomplete => return Err(ChannelError::IncompleteSocket),
    }
    Ok(SocketObservation {
        source: message.source,
        channel: expected_channel,
        attempt: message.attempt,
        socket: message.socket,
        tuple: message.tuple,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PacketDirection {
    Outbound,
    Inbound,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathBoundary {
    PhysicalLink,
    OtherProxy,
    Tunnel,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PacketEvent {
    attempt: AttemptId,
    socket: SocketId,
    tuple: SocketTuple,
    direction: PacketDirection,
    boundary: PathBoundary,
}

struct PacketEvidence {
    source: EvidenceSourceId,
    attempt: AttemptId,
    socket: SocketId,
    events: Vec<PacketEvent>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ReceiptStatus {
    Accepted,
    Rejected,
    Incomplete,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ServiceReceipt {
    source: EvidenceSourceId,
    receipt_id: u64,
    attempt: AttemptId,
    tuple: SocketTuple,
    status: ReceiptStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WitnessRejection {
    MissingSocket,
    SocketAttemptMismatch,
    InvalidSocketTuple,
    MissingPacketEvents,
    PacketAttemptMismatch,
    PacketSocketMismatch,
    PacketTupleMismatch,
    PacketDirectionTupleMismatch,
    NonPhysicalOrUnknownBoundary,
    DirectionCoverageIncomplete,
    ObservationSourcesNotIndependent,
    ReceiptMissing,
    ReceiptSourceNotIndependent,
    ReceiptAttemptMismatch,
    ReceiptTupleMismatch,
    ReceiptNotAccepted,
}

/// The only positive result is explicitly synthetic and has no production conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WitnessResult {
    CompleteSyntheticWitness,
    Rejected(WitnessRejection),
}

struct PathWitness<'a> {
    expected_attempt: AttemptId,
    socket: Option<&'a SocketObservation>,
    packets: Option<&'a PacketEvidence>,
    receipt: Option<&'a ServiceReceipt>,
}

impl PathWitness<'_> {
    fn evaluate(&self) -> WitnessResult {
        evaluate_witness_inputs(
            self.expected_attempt,
            self.socket,
            self.packets,
            self.receipt,
        )
    }
}

fn evaluate_witness(
    expected_attempt: AttemptId,
    socket: Option<&SocketObservation>,
    packets: Option<&PacketEvidence>,
    receipt: Option<&ServiceReceipt>,
) -> WitnessResult {
    PathWitness {
        expected_attempt,
        socket,
        packets,
        receipt,
    }
    .evaluate()
}

fn evaluate_witness_inputs(
    expected_attempt: AttemptId,
    socket: Option<&SocketObservation>,
    packets: Option<&PacketEvidence>,
    receipt: Option<&ServiceReceipt>,
) -> WitnessResult {
    let Some(socket) = socket else {
        return WitnessResult::Rejected(WitnessRejection::MissingSocket);
    };
    if expected_attempt.0 == 0 || socket.attempt.0 == 0 || socket.attempt != expected_attempt {
        return WitnessResult::Rejected(WitnessRejection::SocketAttemptMismatch);
    }
    if socket.source.0 == 0 || socket.channel.0 == 0 || socket.socket.0 == 0 {
        return WitnessResult::Rejected(WitnessRejection::MissingSocket);
    }
    if !socket.tuple.concrete() {
        return WitnessResult::Rejected(WitnessRejection::InvalidSocketTuple);
    }
    let Some(packets) = packets else {
        return WitnessResult::Rejected(WitnessRejection::MissingPacketEvents);
    };
    if packets.events.is_empty() {
        return WitnessResult::Rejected(WitnessRejection::MissingPacketEvents);
    }
    if packets.source.0 == 0 || packets.source == socket.source {
        return WitnessResult::Rejected(WitnessRejection::ObservationSourcesNotIndependent);
    }
    if packets.attempt != expected_attempt
        || packets
            .events
            .iter()
            .any(|event| event.attempt != expected_attempt)
    {
        return WitnessResult::Rejected(WitnessRejection::PacketAttemptMismatch);
    }
    if packets.socket != socket.socket
        || packets
            .events
            .iter()
            .any(|event| event.socket != socket.socket)
    {
        return WitnessResult::Rejected(WitnessRejection::PacketSocketMismatch);
    }
    if packets
        .events
        .iter()
        .any(|event| event.tuple != socket.tuple && event.tuple != socket.tuple.reversed())
    {
        return WitnessResult::Rejected(WitnessRejection::PacketTupleMismatch);
    }
    if packets.events.iter().any(|event| match event.direction {
        PacketDirection::Outbound => event.tuple != socket.tuple,
        PacketDirection::Inbound => event.tuple != socket.tuple.reversed(),
    }) {
        return WitnessResult::Rejected(WitnessRejection::PacketDirectionTupleMismatch);
    }
    if packets
        .events
        .iter()
        .any(|event| event.boundary != PathBoundary::PhysicalLink)
    {
        return WitnessResult::Rejected(WitnessRejection::NonPhysicalOrUnknownBoundary);
    }
    let outbound = packets
        .events
        .iter()
        .any(|event| event.direction == PacketDirection::Outbound && event.tuple == socket.tuple);
    let inbound = packets.events.iter().any(|event| {
        event.direction == PacketDirection::Inbound && event.tuple == socket.tuple.reversed()
    });
    if !outbound || !inbound {
        return WitnessResult::Rejected(WitnessRejection::DirectionCoverageIncomplete);
    }
    let Some(receipt) = receipt else {
        return WitnessResult::Rejected(WitnessRejection::ReceiptMissing);
    };
    if receipt.receipt_id == 0
        || receipt.source == socket.source
        || receipt.source == packets.source
        || receipt.source.0 == 0
    {
        return WitnessResult::Rejected(WitnessRejection::ReceiptSourceNotIndependent);
    }
    if receipt.attempt != expected_attempt {
        return WitnessResult::Rejected(WitnessRejection::ReceiptAttemptMismatch);
    }
    if receipt.tuple != socket.tuple {
        return WitnessResult::Rejected(WitnessRejection::ReceiptTupleMismatch);
    }
    if receipt.status != ReceiptStatus::Accepted {
        return WitnessResult::Rejected(WitnessRejection::ReceiptNotAccepted);
    }
    WitnessResult::CompleteSyntheticWitness
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CloseObservation {
    NotRequested,
    Returned,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobObservation {
    NonEmpty,
    Empty,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResourceObservation {
    Complete,
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HelperEvent {
    CloseReturned,
    CloseFailed,
    CallbackEntered,
    CallbackLeft,
    WaitReaped(i32),
    JobObserved(JobObservation),
    StreamObserved(ResourceObservation),
    SessionObserved(ResourceObservation),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LifecycleError {
    DuplicateCloseReturn,
    CallbackAfterReap,
    CallbackCountUnderflow,
    CallbackCountOverflow,
    DuplicateWait,
}

struct HelperLifecycle {
    close: CloseObservation,
    waited_exit: Option<i32>,
    job: JobObservation,
    stream: ResourceObservation,
    session: ResourceObservation,
    callbacks_in_flight: u32,
    invalid_observation: Option<LifecycleError>,
}

impl HelperLifecycle {
    fn new() -> Self {
        Self {
            close: CloseObservation::NotRequested,
            waited_exit: None,
            job: JobObservation::Unknown,
            stream: ResourceObservation::Unknown,
            session: ResourceObservation::Unknown,
            callbacks_in_flight: 0,
            invalid_observation: None,
        }
    }

    fn observe(&mut self, event: HelperEvent) -> Result<(), LifecycleError> {
        let result: Result<(), LifecycleError> = (|| {
            match event {
                HelperEvent::CloseReturned => {
                    if self.close != CloseObservation::NotRequested {
                        return Err(LifecycleError::DuplicateCloseReturn);
                    }
                    self.close = CloseObservation::Returned;
                }
                HelperEvent::CloseFailed => {
                    if self.close != CloseObservation::NotRequested {
                        return Err(LifecycleError::DuplicateCloseReturn);
                    }
                    self.close = CloseObservation::Failed;
                }
                HelperEvent::CallbackEntered => {
                    if self.waited_exit.is_some() {
                        return Err(LifecycleError::CallbackAfterReap);
                    }
                    self.callbacks_in_flight = self
                        .callbacks_in_flight
                        .checked_add(1)
                        .ok_or(LifecycleError::CallbackCountOverflow)?;
                }
                HelperEvent::CallbackLeft => {
                    self.callbacks_in_flight = self
                        .callbacks_in_flight
                        .checked_sub(1)
                        .ok_or(LifecycleError::CallbackCountUnderflow)?;
                }
                HelperEvent::WaitReaped(code) => {
                    if self.waited_exit.is_some() {
                        return Err(LifecycleError::DuplicateWait);
                    }
                    self.waited_exit = Some(code);
                }
                HelperEvent::JobObserved(value) => self.job = value,
                HelperEvent::StreamObserved(value) => self.stream = value,
                HelperEvent::SessionObserved(value) => self.session = value,
            }
            Ok(())
        })();
        match result {
            Ok(()) => Ok(()),
            Err(error) => {
                self.invalid_observation.get_or_insert(error);
                Err(error)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LifecycleDecision {
    RetainContext,
    ReleaseContextButCleanupUnknown,
    CompleteSyntheticCleanup,
    HelperFailedCleanupUnknown,
    HelperFailedCleanupComplete,
    InvalidObservation(LifecycleError),
}

fn lifecycle_decision(facts: &HelperLifecycle) -> LifecycleDecision {
    if let Some(error) = facts.invalid_observation {
        return LifecycleDecision::InvalidObservation(error);
    }
    let Some(exit_code) = facts.waited_exit else {
        return LifecycleDecision::RetainContext;
    };
    if facts.job != JobObservation::Empty || facts.callbacks_in_flight != 0 {
        return LifecycleDecision::RetainContext;
    }
    if exit_code != 0 {
        return if facts.close == CloseObservation::Returned
            && facts.stream == ResourceObservation::Complete
            && facts.session == ResourceObservation::Complete
        {
            LifecycleDecision::HelperFailedCleanupComplete
        } else {
            LifecycleDecision::HelperFailedCleanupUnknown
        };
    }
    if facts.close == CloseObservation::Returned
        && facts.stream == ResourceObservation::Complete
        && facts.session == ResourceObservation::Complete
    {
        LifecycleDecision::CompleteSyntheticCleanup
    } else {
        LifecycleDecision::ReleaseContextButCleanupUnknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUID_BYTES: [u8; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];

    fn source_layout(guid_range: Option<Range<usize>>) -> SourceLayout {
        SourceLayout {
            id: 7,
            secondary_id: 8,
            parent_id: 9,
            guid_range,
        }
    }

    fn scripted_api(needed: usize, bytes: Vec<u8>, rows: Vec<SourceLayout>) -> ScriptedEnumApi {
        ScriptedEnumApi {
            first: Some(EnumReply::BytesNeeded(needed)),
            second: Some(EnumReply::Rows {
                bytes_needed: needed,
                filled_bytes: 0,
                rows,
            }),
            response_bytes: bytes,
        }
    }

    #[test]
    fn f1_bytes_needed_then_rows_projects_all_source_ids() {
        let mut api = scripted_api(
            GUID_BYTES.len(),
            GUID_BYTES.to_vec(),
            vec![source_layout(Some(0..16))],
        );
        let rows = enumerate_owned(&mut api).unwrap().sources;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, 7);
        assert_eq!(rows[0].secondary_id, 8);
        assert_eq!(rows[0].parent_id, 9);
        assert!(rows[0].guid == Some(Guid(GUID_BYTES)));
    }

    #[test]
    fn f2_api_failures_are_preserved() {
        let mut first_call = ScriptedEnumApi {
            first: Some(EnumReply::Error(ApiError::AccessDenied)),
            second: None,
            response_bytes: Vec::new(),
        };
        assert!(matches!(
            enumerate_owned(&mut first_call),
            Err(EnumerationError::Api(ApiError::AccessDenied))
        ));

        let mut second_call = ScriptedEnumApi {
            first: Some(EnumReply::BytesNeeded(16)),
            second: Some(EnumReply::Error(ApiError::Unsupported)),
            response_bytes: GUID_BYTES.to_vec(),
        };
        assert!(matches!(
            enumerate_owned(&mut second_call),
            Err(EnumerationError::Api(ApiError::Unsupported))
        ));
    }

    #[test]
    fn f3_empty_or_over_cap_capacity_is_rejected_before_allocation() {
        for (needed, expected) in [
            (0, LayoutError::UnexpectedBytesNeeded),
            (MAX_FAKE_BUFFER_BYTES + 1, LayoutError::CapacityOverCap),
        ] {
            let mut api = ScriptedEnumApi {
                first: Some(EnumReply::BytesNeeded(needed)),
                second: None,
                response_bytes: Vec::new(),
            };
            assert!(matches!(
                enumerate_owned(&mut api),
                Err(EnumerationError::Layout(error)) if error == expected
            ));
        }
    }

    #[test]
    fn f4_missing_guid_and_partial_conversion_remain_unknown() {
        struct PartialMapper;
        impl GuidMapper for PartialMapper {
            fn convert(&mut self, _guid: Guid) -> GuidMapResult {
                GuidMapResult::Partial
            }
        }

        struct FailedMapper;
        impl GuidMapper for FailedMapper {
            fn convert(&mut self, _guid: Guid) -> GuidMapResult {
                GuidMapResult::Failed(ApiError::AccessDenied)
            }
        }

        let mut no_guid_api = scripted_api(1, vec![0], vec![source_layout(None)]);
        let no_guid = enumerate_owned(&mut no_guid_api).unwrap().sources.remove(0);
        assert!(matches!(
            observe_guid_conversion(&no_guid, &mut PartialMapper),
            PathObservation::Unknown
        ));

        let mut partial_api =
            scripted_api(16, GUID_BYTES.to_vec(), vec![source_layout(Some(0..16))]);
        let partial = enumerate_owned(&mut partial_api).unwrap().sources.remove(0);
        assert!(matches!(
            observe_guid_conversion(&partial, &mut PartialMapper),
            PathObservation::Unknown
        ));
        assert!(matches!(
            observe_guid_conversion(&partial, &mut FailedMapper),
            PathObservation::Unknown
        ));
    }

    #[test]
    fn f5_owned_projection_survives_buffer_overwrite_and_drop() {
        let mut buffer = GUID_BYTES;
        let owned = project_rows(&buffer, 16, 16, vec![source_layout(Some(0..16))])
            .unwrap()
            .sources;
        buffer.fill(0);
        assert!(owned[0].guid == Some(Guid(GUID_BYTES)));
        assert_eq!(owned[0].id, 7);
        // `buffer` drops at scope end; the projected row owns its GUID bytes.
    }

    #[test]
    fn f6_only_luid_conversion_is_observed_not_path_confirmation() {
        struct Mapping;
        impl GuidMapper for Mapping {
            fn convert(&mut self, _guid: Guid) -> GuidMapResult {
                GuidMapResult::Converted(41)
            }
        }

        let mut api = scripted_api(16, GUID_BYTES.to_vec(), vec![source_layout(Some(0..16))]);
        let source = enumerate_owned(&mut api).unwrap().sources.remove(0);
        assert!(matches!(
            observe_guid_conversion(&source, &mut Mapping),
            PathObservation::LuidConversionObserved(_)
        ));
    }

    #[test]
    fn f7_close_or_zero_callbacks_do_not_release_before_wait_and_job_empty() {
        let mut late_callback = HelperLifecycle::new();
        late_callback.observe(HelperEvent::CloseReturned).unwrap();
        late_callback.observe(HelperEvent::CallbackEntered).unwrap();
        assert_eq!(
            lifecycle_decision(&late_callback),
            LifecycleDecision::RetainContext
        );
        late_callback.observe(HelperEvent::CallbackLeft).unwrap();
        late_callback.observe(HelperEvent::WaitReaped(0)).unwrap();
        late_callback
            .observe(HelperEvent::JobObserved(JobObservation::NonEmpty))
            .unwrap();
        assert_eq!(
            lifecycle_decision(&late_callback),
            LifecycleDecision::RetainContext
        );
        late_callback
            .observe(HelperEvent::JobObserved(JobObservation::Empty))
            .unwrap();
        assert_eq!(
            lifecycle_decision(&late_callback),
            LifecycleDecision::ReleaseContextButCleanupUnknown
        );

        late_callback
            .observe(HelperEvent::StreamObserved(ResourceObservation::Complete))
            .unwrap();
        late_callback
            .observe(HelperEvent::SessionObserved(ResourceObservation::Complete))
            .unwrap();
        assert_eq!(
            lifecycle_decision(&late_callback),
            LifecycleDecision::CompleteSyntheticCleanup
        );

        assert_eq!(
            late_callback.observe(HelperEvent::CallbackEntered),
            Err(LifecycleError::CallbackAfterReap)
        );
        assert_eq!(
            lifecycle_decision(&late_callback),
            LifecycleDecision::InvalidObservation(LifecycleError::CallbackAfterReap)
        );

        let mut repeated_wait = HelperLifecycle::new();
        repeated_wait.observe(HelperEvent::WaitReaped(7)).unwrap();
        assert_eq!(
            repeated_wait.observe(HelperEvent::WaitReaped(0)),
            Err(LifecycleError::DuplicateWait)
        );
        assert_eq!(repeated_wait.waited_exit, Some(7));
        assert_eq!(
            lifecycle_decision(&repeated_wait),
            LifecycleDecision::InvalidObservation(LifecycleError::DuplicateWait)
        );

        let mut callback_underflow = HelperLifecycle::new();
        assert_eq!(
            callback_underflow.observe(HelperEvent::CallbackLeft),
            Err(LifecycleError::CallbackCountUnderflow)
        );
        assert_eq!(
            lifecycle_decision(&callback_underflow),
            LifecycleDecision::InvalidObservation(LifecycleError::CallbackCountUnderflow)
        );

        let mut close_failed = HelperLifecycle::new();
        close_failed.observe(HelperEvent::CloseFailed).unwrap();
        close_failed.observe(HelperEvent::WaitReaped(0)).unwrap();
        close_failed
            .observe(HelperEvent::JobObserved(JobObservation::Empty))
            .unwrap();
        close_failed
            .observe(HelperEvent::StreamObserved(ResourceObservation::Complete))
            .unwrap();
        close_failed
            .observe(HelperEvent::SessionObserved(ResourceObservation::Complete))
            .unwrap();
        assert_eq!(
            lifecycle_decision(&close_failed),
            LifecycleDecision::ReleaseContextButCleanupUnknown
        );

        let mut failed_helper = HelperLifecycle::new();
        failed_helper.observe(HelperEvent::CloseReturned).unwrap();
        failed_helper.observe(HelperEvent::WaitReaped(7)).unwrap();
        failed_helper
            .observe(HelperEvent::JobObserved(JobObservation::Empty))
            .unwrap();
        assert_eq!(
            lifecycle_decision(&failed_helper),
            LifecycleDecision::HelperFailedCleanupUnknown
        );
        failed_helper
            .observe(HelperEvent::StreamObserved(ResourceObservation::Complete))
            .unwrap();
        failed_helper
            .observe(HelperEvent::SessionObserved(ResourceObservation::Complete))
            .unwrap();
        assert_eq!(
            lifecycle_decision(&failed_helper),
            LifecycleDecision::HelperFailedCleanupComplete
        );
    }

    fn tuple() -> SocketTuple {
        SocketTuple {
            transport: Transport::Tcp,
            local: Endpoint {
                address: Address::V4([192, 0, 2, 10]),
                port: 41000,
            },
            remote: Endpoint {
                address: Address::V4([198, 51, 100, 20]),
                port: 443,
            },
        }
    }

    fn connected_message(attempt: AttemptId, socket: SocketId) -> SocketMessage {
        SocketMessage {
            source: EvidenceSourceId(11),
            attempt,
            socket,
            tuple: tuple(),
            result: SocketResult::Connected,
        }
    }

    fn validated_socket(attempt: AttemptId, socket: SocketId) -> SocketObservation {
        validate_channel_output(
            EvidenceSourceId(11),
            ChannelId(12),
            attempt,
            ChannelOutput::Received {
                channel: ChannelId(12),
                message: connected_message(attempt, socket),
            },
            Some(0),
        )
        .unwrap()
    }

    fn physical_events(attempt: AttemptId, socket: SocketId) -> Vec<PacketEvent> {
        vec![
            PacketEvent {
                attempt,
                socket,
                tuple: tuple(),
                direction: PacketDirection::Outbound,
                boundary: PathBoundary::PhysicalLink,
            },
            PacketEvent {
                attempt,
                socket,
                tuple: tuple().reversed(),
                direction: PacketDirection::Inbound,
                boundary: PathBoundary::PhysicalLink,
            },
        ]
    }

    fn packets(attempt: AttemptId, socket: SocketId) -> PacketEvidence {
        PacketEvidence {
            source: EvidenceSourceId(21),
            attempt,
            socket,
            events: physical_events(attempt, socket),
        }
    }

    fn receipt(attempt: AttemptId) -> ServiceReceipt {
        ServiceReceipt {
            source: EvidenceSourceId(31),
            receipt_id: 32,
            attempt,
            tuple: tuple(),
            status: ReceiptStatus::Accepted,
        }
    }

    #[test]
    fn f8_channel_requires_one_complete_matching_message_and_successful_exit() {
        let attempt = AttemptId(1);
        let message = connected_message(attempt, SocketId(2));
        let good = validate_channel_output(
            EvidenceSourceId(11),
            ChannelId(12),
            attempt,
            ChannelOutput::Received {
                channel: ChannelId(12),
                message,
            },
            Some(0),
        );
        assert!(good.is_ok());

        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(12),
                attempt,
                ChannelOutput::Missing,
                Some(0),
            ),
            Err(ChannelError::MissingOutput)
        ));
        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(12),
                attempt,
                ChannelOutput::Multiple,
                Some(0),
            ),
            Err(ChannelError::DuplicateOutput)
        ));
        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(12),
                attempt,
                ChannelOutput::Received {
                    channel: ChannelId(12),
                    message
                },
                Some(7),
            ),
            Err(ChannelError::NonzeroExit)
        ));
        let wrong_attempt = connected_message(AttemptId(3), SocketId(2));
        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(12),
                attempt,
                ChannelOutput::Received {
                    channel: ChannelId(12),
                    message: wrong_attempt,
                },
                Some(0),
            ),
            Err(ChannelError::WrongAttempt)
        ));

        let wrong_source = connected_message(attempt, SocketId(2));
        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(99),
                ChannelId(12),
                attempt,
                ChannelOutput::Received {
                    channel: ChannelId(12),
                    message: wrong_source,
                },
                Some(0),
            ),
            Err(ChannelError::WrongSource)
        ));

        let zero_socket = connected_message(attempt, SocketId(0));
        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(12),
                attempt,
                ChannelOutput::Received {
                    channel: ChannelId(12),
                    message: zero_socket,
                },
                Some(0),
            ),
            Err(ChannelError::MissingSocket)
        ));

        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(12),
                attempt,
                ChannelOutput::Received {
                    channel: ChannelId(99),
                    message,
                },
                Some(0),
            ),
            Err(ChannelError::WrongChannel)
        ));

        let mut zero_source = message;
        zero_source.source = EvidenceSourceId(0);
        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(0),
                ChannelId(12),
                attempt,
                ChannelOutput::Received {
                    channel: ChannelId(12),
                    message: zero_source,
                },
                Some(0),
            ),
            Err(ChannelError::InvalidTuple)
        ));

        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(12),
                attempt,
                ChannelOutput::Received {
                    channel: ChannelId(12),
                    message,
                },
                None,
            ),
            Err(ChannelError::ExitUnknown)
        ));

        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(12),
                AttemptId(0),
                ChannelOutput::Received {
                    channel: ChannelId(12),
                    message,
                },
                Some(0),
            ),
            Err(ChannelError::InvalidAttempt)
        ));

        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(0),
                attempt,
                ChannelOutput::Received {
                    channel: ChannelId(0),
                    message,
                },
                Some(0),
            ),
            Err(ChannelError::WrongChannel)
        ));

        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(12),
                attempt,
                ChannelOutput::Failed,
                Some(0),
            ),
            Err(ChannelError::ChannelFailed)
        ));

        let mut failed_socket = message;
        failed_socket.result = SocketResult::Failed(ApiError::Failed);
        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(12),
                attempt,
                ChannelOutput::Received {
                    channel: ChannelId(12),
                    message: failed_socket,
                },
                Some(0),
            ),
            Err(ChannelError::SocketFailed)
        ));
        let mut incomplete_socket = message;
        incomplete_socket.result = SocketResult::Incomplete;
        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(12),
                attempt,
                ChannelOutput::Received {
                    channel: ChannelId(12),
                    message: incomplete_socket,
                },
                Some(0),
            ),
            Err(ChannelError::IncompleteSocket)
        ));
    }

    #[test]
    fn f9_capacity_does_not_validate_malformed_layout() {
        let error = project_rows(
            &GUID_BYTES,
            GUID_BYTES.len(),
            GUID_BYTES.len(),
            vec![source_layout(Some(16..32))],
        );
        assert!(matches!(error, Err(LayoutError::InvalidGuidRange)));

        let mut short_buffer_api = scripted_api(
            GUID_BYTES.len(),
            GUID_BYTES[..8].to_vec(),
            vec![source_layout(Some(0..16))],
        );
        assert!(matches!(
            enumerate_owned(&mut short_buffer_api),
            Err(EnumerationError::Layout(LayoutError::InvalidGuidRange))
        ));
    }

    #[test]
    fn f10_three_correlated_synthetic_inputs_are_required() {
        let attempt = AttemptId(1);
        let socket = validated_socket(attempt, SocketId(2));
        let packet_events = packets(attempt, SocketId(2));
        let server_receipt = receipt(attempt);
        assert_eq!(
            evaluate_witness(
                attempt,
                Some(&socket),
                Some(&packet_events),
                Some(&server_receipt)
            ),
            WitnessResult::CompleteSyntheticWitness
        );
        assert_eq!(
            evaluate_witness(attempt, Some(&socket), Some(&packet_events), None),
            WitnessResult::Rejected(WitnessRejection::ReceiptMissing)
        );
        assert_eq!(
            evaluate_witness(attempt, Some(&socket), None, Some(&server_receipt)),
            WitnessResult::Rejected(WitnessRejection::MissingPacketEvents)
        );
        assert_eq!(
            evaluate_witness(attempt, None, Some(&packet_events), Some(&server_receipt)),
            WitnessResult::Rejected(WitnessRejection::MissingSocket)
        );
    }

    #[test]
    fn f11_attempt_socket_tuple_and_receipt_mismatches_reject() {
        let attempt = AttemptId(1);
        let socket = validated_socket(attempt, SocketId(2));
        let mut packet_events = packets(attempt, SocketId(2));
        packet_events.events[0].socket = SocketId(3);
        assert_eq!(
            evaluate_witness(
                attempt,
                Some(&socket),
                Some(&packet_events),
                Some(&receipt(attempt))
            ),
            WitnessResult::Rejected(WitnessRejection::PacketSocketMismatch)
        );

        let mut packet_events = packets(attempt, SocketId(2));
        packet_events.events[0].tuple.remote.port += 1;
        assert_eq!(
            evaluate_witness(
                attempt,
                Some(&socket),
                Some(&packet_events),
                Some(&receipt(attempt))
            ),
            WitnessResult::Rejected(WitnessRejection::PacketTupleMismatch)
        );

        let mut wrong_receipt = receipt(attempt);
        wrong_receipt.attempt = AttemptId(9);
        assert_eq!(
            evaluate_witness(
                attempt,
                Some(&socket),
                Some(&packets(attempt, SocketId(2))),
                Some(&wrong_receipt)
            ),
            WitnessResult::Rejected(WitnessRejection::ReceiptAttemptMismatch)
        );

        for invalid in [
            SocketTuple {
                local: Endpoint {
                    port: 0,
                    ..tuple().local
                },
                ..tuple()
            },
            SocketTuple {
                remote: Endpoint {
                    port: 0,
                    ..tuple().remote
                },
                ..tuple()
            },
            SocketTuple {
                local: Endpoint {
                    address: Address::V4([0; 4]),
                    ..tuple().local
                },
                ..tuple()
            },
            SocketTuple {
                local: Endpoint {
                    address: Address::V6([0; 16]),
                    ..tuple().local
                },
                ..tuple()
            },
        ] {
            let mut invalid_message = connected_message(attempt, SocketId(2));
            invalid_message.tuple = invalid;
            assert!(matches!(
                validate_channel_output(
                    EvidenceSourceId(11),
                    ChannelId(12),
                    attempt,
                    ChannelOutput::Received {
                        channel: ChannelId(12),
                        message: invalid_message,
                    },
                    Some(0),
                ),
                Err(ChannelError::InvalidTuple)
            ));
        }

        let invalid_socket = SocketObservation {
            source: EvidenceSourceId(11),
            channel: ChannelId(12),
            attempt,
            socket: SocketId(2),
            tuple: SocketTuple {
                local: Endpoint {
                    port: 0,
                    ..tuple().local
                },
                ..tuple()
            },
        };
        assert_eq!(
            evaluate_witness(
                attempt,
                Some(&invalid_socket),
                Some(&packets(attempt, SocketId(2))),
                Some(&receipt(attempt))
            ),
            WitnessResult::Rejected(WitnessRejection::InvalidSocketTuple)
        );

        let mut udp_v6_message = connected_message(attempt, SocketId(2));
        udp_v6_message.tuple = SocketTuple {
            transport: Transport::Udp,
            local: Endpoint {
                address: Address::V6([0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]),
                port: 43000,
            },
            remote: Endpoint {
                address: Address::V6([0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]),
                port: 53,
            },
        };
        assert!(validate_channel_output(
            EvidenceSourceId(11),
            ChannelId(12),
            attempt,
            ChannelOutput::Received {
                channel: ChannelId(12),
                message: udp_v6_message,
            },
            Some(0),
        )
        .is_ok());

        let mut family_mismatch = connected_message(attempt, SocketId(2));
        family_mismatch.tuple.remote.address = Address::V6([1; 16]);
        assert!(matches!(
            validate_channel_output(
                EvidenceSourceId(11),
                ChannelId(12),
                attempt,
                ChannelOutput::Received {
                    channel: ChannelId(12),
                    message: family_mismatch,
                },
                Some(0),
            ),
            Err(ChannelError::InvalidTuple)
        ));
    }

    #[test]
    fn s19_mapped_wildcard_and_mixed_mapped_native_tuples_reject() {
        // S-19: mirror the provider witness contract. ::ffff:0.0.0.0 is a
        // wildcard, and mapped/native IPv6 endpoints never pair.
        let attempt = AttemptId(1);
        let mapped = |last: [u8; 4]| {
            let mut bytes = [0u8; 16];
            bytes[10] = 0xff;
            bytes[11] = 0xff;
            bytes[12..].copy_from_slice(&last);
            Address::V6(bytes)
        };
        let native = Address::V6([0x20, 1, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        let cases = [
            // Mapped wildcard on either side.
            (mapped([0, 0, 0, 0]), mapped([192, 0, 2, 1])),
            (mapped([192, 0, 2, 1]), mapped([0, 0, 0, 0])),
            // Mixed mapped/native in both orders.
            (mapped([192, 0, 2, 1]), native),
            (native, mapped([192, 0, 2, 1])),
        ];
        for (local, remote) in cases {
            let mut message = connected_message(attempt, SocketId(2));
            message.tuple.local.address = local;
            message.tuple.remote.address = remote;
            assert!(matches!(
                validate_channel_output(
                    EvidenceSourceId(11),
                    ChannelId(12),
                    attempt,
                    ChannelOutput::Received {
                        channel: ChannelId(12),
                        message,
                    },
                    Some(0),
                ),
                Err(ChannelError::InvalidTuple)
            ));
        }
        // A concrete mapped pair stays concrete.
        let mut message = connected_message(attempt, SocketId(2));
        message.tuple.local.address = mapped([192, 0, 2, 10]);
        message.tuple.remote.address = mapped([198, 51, 100, 20]);
        assert!(validate_channel_output(
            EvidenceSourceId(11),
            ChannelId(12),
            attempt,
            ChannelOutput::Received {
                channel: ChannelId(12),
                message,
            },
            Some(0),
        )
        .is_ok());
    }

    #[test]
    fn f12_other_proxy_tunnel_and_unknown_boundaries_reject() {
        for boundary in [
            PathBoundary::OtherProxy,
            PathBoundary::Tunnel,
            PathBoundary::Unknown,
        ] {
            let attempt = AttemptId(1);
            let socket = validated_socket(attempt, SocketId(2));
            let mut packet_events = packets(attempt, SocketId(2));
            packet_events.events[0].boundary = boundary;
            assert_eq!(
                evaluate_witness(
                    attempt,
                    Some(&socket),
                    Some(&packet_events),
                    Some(&receipt(attempt))
                ),
                WitnessResult::Rejected(WitnessRejection::NonPhysicalOrUnknownBoundary)
            );
        }
    }

    #[test]
    fn f13_duplicate_source_ids_incomplete_direction_and_receipt_conflicts_reject() {
        let attempt = AttemptId(1);
        let socket = validated_socket(attempt, SocketId(2));

        let mut contradictory_direction = packets(attempt, SocketId(2));
        contradictory_direction.events.push(PacketEvent {
            attempt,
            socket: SocketId(2),
            tuple: tuple(),
            direction: PacketDirection::Inbound,
            boundary: PathBoundary::PhysicalLink,
        });
        assert_eq!(
            evaluate_witness(
                attempt,
                Some(&socket),
                Some(&contradictory_direction),
                Some(&receipt(attempt))
            ),
            WitnessResult::Rejected(WitnessRejection::PacketDirectionTupleMismatch)
        );

        let mut packet_events = packets(attempt, SocketId(2));
        packet_events.events.pop();
        assert_eq!(
            evaluate_witness(
                attempt,
                Some(&socket),
                Some(&packet_events),
                Some(&receipt(attempt))
            ),
            WitnessResult::Rejected(WitnessRejection::DirectionCoverageIncomplete)
        );

        let mut duplicate_source_receipt = receipt(attempt);
        duplicate_source_receipt.source = packet_events.source;
        assert_eq!(
            evaluate_witness(
                attempt,
                Some(&socket),
                Some(&packets(attempt, SocketId(2))),
                Some(&duplicate_source_receipt)
            ),
            WitnessResult::Rejected(WitnessRejection::ReceiptSourceNotIndependent)
        );

        let mut duplicate_observation_source = packets(attempt, SocketId(2));
        duplicate_observation_source.source = EvidenceSourceId(11);
        assert_eq!(
            evaluate_witness(
                attempt,
                Some(&socket),
                Some(&duplicate_observation_source),
                Some(&receipt(attempt))
            ),
            WitnessResult::Rejected(WitnessRejection::ObservationSourcesNotIndependent)
        );

        let mut rejected_receipt = receipt(attempt);
        rejected_receipt.status = ReceiptStatus::Rejected;
        assert_eq!(
            evaluate_witness(
                attempt,
                Some(&socket),
                Some(&packets(attempt, SocketId(2))),
                Some(&rejected_receipt)
            ),
            WitnessResult::Rejected(WitnessRejection::ReceiptNotAccepted)
        );

        let mut incomplete_receipt = receipt(attempt);
        incomplete_receipt.status = ReceiptStatus::Incomplete;
        assert_eq!(
            evaluate_witness(
                attempt,
                Some(&socket),
                Some(&packets(attempt, SocketId(2))),
                Some(&incomplete_receipt)
            ),
            WitnessResult::Rejected(WitnessRejection::ReceiptNotAccepted)
        );
    }
}
