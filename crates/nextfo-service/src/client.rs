//! Client side of the pipe protocol, over any `BufRead` / `Write`.
//! [`connect_pipe`] opens `\\.\pipe\NextfoGuard` on Windows.

use std::fmt;
use std::io::{self, BufRead, Write};
use std::time::Duration;

use crate::protocol::{
    decode_response, encode_request, ProtocolError, Request, RequestLine, Response,
    PROTOCOL_VERSION,
};
use crate::server::{read_line_limited, LineRead};

/// Deadline for opening, hello and short local reads together.
pub const LOCAL_BUDGET: Duration = Duration::from_secs(2);

/// Oldest Hello version this client accepts (I-11). Cross-version upgrade
/// means the installer-side client may meet the previous service build:
/// Hello succeeds for the current and immediately previous protocol
/// versions so owner-stop/health identity checks can proceed, but a
/// downgraded peer is read-only — mutating requests are refused locally
/// rather than spoken in current-version semantics to an older peer.
/// Versions outside this range refuse the handshake. This does not relax
/// pipe-server identity verification, which happens before Hello.
pub const MIN_HELLO_VERSION: u32 = crate::protocol::MIN_PROTOCOL_VERSION;

/// Whether a Hello reply version is inside the accepted range.
pub fn hello_version_accepted(version: u32) -> bool {
    crate::protocol::version_accepted(version)
}
/// Client wait for operations which include sidecar readiness or HTTP.
/// This is not a claim that the service operation was cancelled on timeout.
pub const BUSINESS_BUDGET: Duration = Duration::from_secs(120);

/// A fixed transport stage; never includes a path, address or request body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureStage {
    /// Opening the pipe.
    Open,
    /// Protocol handshake before the business request.
    Hello,
    /// Sending a request.
    Write,
    /// Finishing the request write.
    Flush,
    /// Reading the reply.
    Read,
    /// Validating the reply and its ID.
    Decode,
}

/// Fixed failure classification, independent of OS error strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// All instances remained busy within the opening budget.
    Busy,
    /// No pipe or a broken transport.
    Unreachable,
    /// Deadline expired.
    Timeout,
    /// Bad framing, version, reply ID or reply shape.
    Protocol,
}

/// Safe failure detail for CLI/UI consumption.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClientFailure {
    /// The stage which failed.
    pub stage: FailureStage,
    /// Fixed error class.
    pub kind: FailureKind,
    /// A mutating request may have reached the service; never replay it.
    pub outcome_unknown: bool,
}

/// Whether a request changes state. An active check is read-only but has
/// a longer business deadline and must still satisfy the service's gates.
pub fn mutates(request: &Request) -> bool {
    crate::policy::policy(request).mutates
}

/// Client-side reply budget. Long business work does not inherit 2 seconds.
pub fn request_budget(request: &Request) -> Duration {
    match request {
        Request::Connect { .. }
        | Request::Retry
        | Request::ImportRoutes { .. }
        | Request::SelectRoute { .. }
        | Request::WatchGroup { .. }
        | Request::TestRoute { .. }
        | Request::ImportSubscription { .. }
        | Request::UpdateSubscription { .. }
        | Request::ImportExits { .. }
        | Request::ImportExitContent { .. }
        | Request::CheckFront { .. }
        | Request::WatchFront { .. }
        | Request::Check { egress: true }
        | Request::Disconnect
        | Request::PrepareUninstall { .. }
        | Request::ReleaseProtection { .. }
        | Request::Unlock { .. }
        | Request::ImportLanding { .. } => BUSINESS_BUDGET,
        _ => LOCAL_BUDGET,
    }
}

fn reply_matches(request: &Request, response: &Response) -> bool {
    if let (Request::SavedLanding, Response::SavedLanding { landing }) = (request, response) {
        return landing.as_ref().is_none_or(|l| {
            l.check_url_present.is_some()
                && matches!(
                    l.protocol.as_str(),
                    "vless-reality" | "ss-aead" | "hysteria2"
                )
        });
    }
    if let (Request::CheckFront { path, .. }, Response::FrontChecked { result }) =
        (request, response)
    {
        use crate::protocol::{FrontCheckPath as Path, FrontCheckResult as Outcome};
        return matches!(
            (path, result),
            (_, Outcome::Unavailable)
                | (
                    Path::Port,
                    Outcome::Reachable
                        | Outcome::Unreachable
                        | Outcome::Unsupported
                        | Outcome::Busy
                )
                | (
                    Path::Protected { .. },
                    Outcome::Protected { .. } | Outcome::NotActive
                )
        );
    }
    if let (Request::FrontObservations, Response::FrontObservations { entries }) =
        (request, response)
    {
        use crate::protocol::{front_quality::QualityFrontRef, MAX_FRONTS_LISTED};
        return entries.len() <= MAX_FRONTS_LISTED
            && entries.iter().enumerate().all(|(i, e)| {
                (1..=crate::protocol::MAX_FRONT_OBSERVATION_SECS).contains(&e.expires_in_secs)
                    && QualityFrontRef::try_from(e.id.clone()).is_ok()
                    && entries[..i].iter().all(|other| other.id != e.id)
            });
    }
    matches!(
        (request, response),
        (Request::Hello { .. }, Response::Hello { .. })
            | (Request::Status, Response::Status { .. })
            | (Request::Diagnose, Response::Diagnosed { .. })
            | (Request::ReadSnapshot, Response::Snapshot { .. })
            | (Request::SubscribeSnapshot, Response::SnapshotChannel { .. })
            | (Request::WaitChange { .. }, Response::Change { .. })
            | (
                Request::Connect { .. } | Request::Retry,
                Response::Connected
            )
            | (Request::Disconnect, Response::Disconnected { .. })
            | (
                Request::PrepareUninstall { .. },
                Response::Disconnected { block_kept: true }
            )
            | (Request::Unlock { .. }, Response::Unlocked { .. })
            | (
                Request::ReleaseProtection { .. },
                Response::Unlocked {
                    was_noop: false,
                    ..
                } | Response::Unlocked {
                    was_noop: true,
                    filters_deleted: 0
                }
            )
            | (Request::ImportLanding { .. }, Response::Imported { .. })
            | (Request::Check { .. }, Response::Check { .. })
            | (Request::OpenLogDir, Response::LogDir { .. })
            | (
                Request::UpdateSubscription { .. } | Request::ImportSubscription { .. },
                Response::SubscriptionUpdated { .. }
            )
            | (
                Request::WatchGroup { .. } | Request::WatchFront { .. },
                Response::FrontWatch { .. }
            )
            | (Request::TestRoute { .. }, Response::RouteTested { .. })
            | (
                Request::ImportRoutes { .. },
                Response::SubscriptionUpdated { .. }
            )
            | (Request::SelectRoute { .. }, Response::Exits { .. })
            | (Request::ListFronts, Response::Fronts { .. })
            | (
                Request::ImportExits { .. } | Request::ImportExitContent { .. },
                Response::Exits { .. }
            )
            | (
                Request::ListExits | Request::SelectExit { .. } | Request::RemoveExit { .. },
                Response::Exits { .. }
            )
    )
}

impl ClientFailure {
    /// Classifies an OS error without retaining its message.
    pub fn from_io(stage: FailureStage, error: &io::Error, outcome_unknown: bool) -> Self {
        let kind = if stage == FailureStage::Open && matches!(error.raw_os_error(), Some(231 | 121))
        {
            FailureKind::Busy
        } else if error.kind() == io::ErrorKind::TimedOut {
            FailureKind::Timeout
        } else {
            FailureKind::Unreachable
        };
        Self {
            stage,
            kind,
            outcome_unknown,
        }
    }
}

/// Client errors. Transport details are fixed enums, never OS/codec text.
#[derive(Debug)]
pub enum ClientError {
    /// The request failed or its result could not be confirmed.
    Failed(ClientFailure),
    /// The service answered with an error.
    Rejected(ProtocolError),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::Failed(e) => write!(
                f,
                "pipe {:?}: {:?}{}",
                e.stage,
                e.kind,
                if e.outcome_unknown {
                    "; operation result unknown; do not repeat the operation"
                } else {
                    ""
                }
            ),
            ClientError::Rejected(e) => write!(f, "service refused: {e}"),
        }
    }
}

impl std::error::Error for ClientError {}

/// A protocol client.
#[derive(Debug)]
pub struct Client<R, W> {
    reader: R,
    writer: W,
    next_id: u64,
    usable: bool,
    negotiated_version: Option<u32>,
    receipts: bool,
}

impl<R: BufRead, W: Write> Client<R, W> {
    /// Wraps a transport. Call [`Client::hello`] first.
    pub fn new(reader: R, writer: W) -> Self {
        Self::with_initial_id(reader, writer, 1).expect("the default request id is valid")
    }

    /// Creates a client with an explicit first request id for a dedicated
    /// protocol exchange. Zero is reserved for malformed/unreadable frames.
    pub(crate) fn with_initial_id(reader: R, writer: W, initial_id: u64) -> Option<Self> {
        if initial_id == 0 {
            return None;
        }
        Some(Self {
            reader,
            writer,
            next_id: initial_id,
            usable: true,
            negotiated_version: None,
            receipts: false,
        })
    }

    /// The Hello version negotiated with the peer, once [`Client::hello`]
    /// has succeeded.
    pub fn negotiated_version(&self) -> Option<u32> {
        self.negotiated_version
    }

    /// Sends one request and reads its reply.
    pub fn call(&mut self, request: Request) -> Result<Response, ClientError> {
        self.call_with_receipt(request, |_| {})
    }

    pub fn call_with_receipt(
        &mut self,
        request: Request,
        receipt: impl FnOnce(u64),
    ) -> Result<Response, ClientError> {
        // I-11: a downgraded (previous-version) peer is read-only. Refuse
        // mutating requests locally, before any byte is written; the
        // connection stays usable for read-only requests.
        let rules = crate::policy::policy(&request);
        let requires_v2 = rules.needs_negotiated_v2;
        if (requires_v2 && self.negotiated_version != Some(PROTOCOL_VERSION))
            || (rules.refused_below_v2
                && self
                    .negotiated_version
                    .is_some_and(|version| version < PROTOCOL_VERSION))
        {
            return Err(ClientError::Failed(ClientFailure {
                stage: FailureStage::Hello,
                kind: FailureKind::Protocol,
                outcome_unknown: false,
            }));
        }
        if !self.usable {
            return Err(ClientError::Failed(ClientFailure {
                stage: FailureStage::Open,
                kind: FailureKind::Protocol,
                outcome_unknown: false,
            }));
        }
        let id = self.next_id;
        let Some(next_id) = id.checked_add(1) else {
            // Do not wrap an id or send a request whose reply could be
            // confused with a prior line. This failure occurs before I/O.
            self.usable = false;
            return Err(ClientError::Failed(ClientFailure {
                stage: FailureStage::Write,
                kind: FailureKind::Protocol,
                outcome_unknown: false,
            }));
        };
        let unknown = mutates(&request);
        // A failed/partial exchange poisons this stream. A late reply must
        // never be accepted as the response to a later request.
        self.usable = false;
        let protocol = |stage| {
            ClientError::Failed(ClientFailure {
                stage,
                kind: FailureKind::Protocol,
                outcome_unknown: unknown,
            })
        };
        self.next_id = next_id;
        let line = RequestLine::new(id, request);
        let encoded = nextfo_core::secret::Secret::new(encode_request(&line));
        self.writer
            .write_all(encoded.expose().as_bytes())
            .map_err(|e| {
                ClientError::Failed(ClientFailure::from_io(FailureStage::Write, &e, unknown))
            })?;
        self.writer.flush().map_err(|e| {
            ClientError::Failed(ClientFailure::from_io(FailureStage::Flush, &e, unknown))
        })?;
        let mut receipt = Some(receipt);
        let resp = loop {
            let mut buf = Vec::new();
            match read_line_limited(&mut self.reader, &mut buf).map_err(|e| {
                ClientError::Failed(ClientFailure::from_io(FailureStage::Read, &e, unknown))
            })? {
                LineRead::Eof => return Err(protocol(FailureStage::Read)),
                LineRead::TooLong => return Err(protocol(FailureStage::Decode)),
                LineRead::Line => {}
            }
            let resp = decode_response(&buf).map_err(|_| protocol(FailureStage::Decode))?;
            if resp.id != id || (requires_v2 && resp.v != PROTOCOL_VERSION) {
                return Err(protocol(FailureStage::Decode));
            }
            if let Some(Response::TaskAccepted { task_id }) = &resp.result {
                if !self.receipts
                    || resp.error.is_some()
                    || resp.v != PROTOCOL_VERSION
                    || *task_id == 0
                    || !matches!(
                        line.request,
                        Request::Connect { .. } | Request::Retry | Request::Disconnect
                    )
                {
                    return Err(protocol(FailureStage::Decode));
                }
                receipt
                    .take()
                    .ok_or_else(|| protocol(FailureStage::Decode))?(*task_id);
                continue;
            }
            break resp;
        };
        match (resp.result, resp.error) {
            (Some(r), None) if reply_matches(&line.request, &r) => {
                self.usable = true;
                Ok(r)
            }
            (None, Some(e)) => {
                self.usable = true;
                if e.code == crate::protocol::ErrorCode::Failed && e.message == crate::server::BUSY
                {
                    return Err(ClientError::Failed(ClientFailure {
                        stage: FailureStage::Read,
                        kind: FailureKind::Busy,
                        outcome_unknown: false,
                    }));
                }
                Err(ClientError::Rejected(e))
            }
            _ => Err(protocol(FailureStage::Decode)),
        }
    }

    /// Sends `hello`; returns the server name.
    pub fn hello(&mut self, client: &str) -> Result<String, ClientError> {
        self.receipts = client.ends_with(" +tasks/1");
        let result = self
            .call(Request::Hello {
                version: PROTOCOL_VERSION,
                client: client.into(),
            })
            .map_err(|e| match e {
                ClientError::Failed(mut f) => {
                    f.stage = FailureStage::Hello;
                    f.outcome_unknown = false;
                    ClientError::Failed(f)
                }
                other => other,
            })?;
        match result {
            Response::Hello { server, version } if hello_version_accepted(version) => {
                self.negotiated_version = Some(version);
                Ok(server)
            }
            _ => {
                self.usable = false;
                Err(ClientError::Failed(ClientFailure {
                    stage: FailureStage::Hello,
                    kind: FailureKind::Protocol,
                    outcome_unknown: false,
                }))
            }
        }
    }
}

/// A client on the real pipe.
#[cfg(not(windows))]
pub type PipeClient = Client<io::BufReader<std::fs::File>, std::fs::File>;

/// Opens `\\.\pipe\NextfoGuard` with the minimal access the pipe DACL grants
/// to the interactive user (read + write data; no pipe-instance creation).
#[cfg(windows)]
pub use crate::windows::pipe_client::{connect_pipe, PipeClient};

/// A bounded read-only status refresh, including open and hello. Used by
/// finite recovery loops so their last attempt cannot exceed the budget.
pub fn call_status(name: &str, budget: Duration) -> Result<Response, ClientError> {
    #[cfg(windows)]
    let connection = crate::windows::pipe_client::connect_status_until(
        std::time::Instant::now() + budget.min(LOCAL_BUDGET),
    );
    #[cfg(not(windows))]
    let connection = {
        let _ = budget;
        connect_pipe()
    };
    let mut client = connection
        .map_err(|e| ClientError::Failed(ClientFailure::from_io(FailureStage::Open, &e, false)))?;
    client.hello(name)?;
    client.call(Request::Status)
}

// Only a missing endpoint, before Hello or any business bytes, permits
// a bounded service start. Never retry peer validation or a sent command.
fn open_for_request<T>(
    request: &Request,
    mut open: impl FnMut() -> io::Result<T>,
    start: impl FnOnce() -> bool,
) -> io::Result<T> {
    let first = open();
    if matches!(request, Request::Unlock { confirm } | Request::ReleaseProtection { confirm }
        if crate::protocol::confirm_ok(confirm))
        && first.as_ref().is_err_and(|e| e.raw_os_error() == Some(2))
        && start()
    {
        return open();
    }
    first
}

/// One connection, hello, request and reply. No request is replayed.
pub fn call_pipe(request: Request, name: &str) -> Result<Response, ClientError> {
    call_pipe_observed(request, name, |_| {})
}

pub fn call_pipe_observed(
    request: Request,
    name: &str,
    receipt: impl FnOnce(u64),
) -> Result<Response, ClientError> {
    #[cfg(windows)]
    let open = || crate::windows::pipe_client::connect_request(&request);
    #[cfg(not(windows))]
    let open = connect_pipe;
    let mut client = open_for_request(&request, open, || {
        #[cfg(windows)]
        {
            crate::windows::scm::start_for_unlock().unwrap_or(false)
        }
        #[cfg(not(windows))]
        {
            false
        }
    })
    .map_err(|e| ClientError::Failed(ClientFailure::from_io(FailureStage::Open, &e, false)))?;
    if matches!(
        request,
        Request::Connect { .. } | Request::Retry | Request::Disconnect
    ) {
        client.hello(&format!("{name} +tasks/1"))?;
    } else {
        client.hello(name)?;
    }
    client.call_with_receipt(request, receipt)
}

#[test]
fn unlock_start_only_before_open_with_confirmation() {
    let confirm = crate::protocol::UNLOCK_CONFIRM.to_owned();
    for req in [
        Request::Unlock {
            confirm: confirm.clone(),
        },
        Request::ReleaseProtection { confirm },
    ] {
        let mut opens = 0;
        let result = open_for_request(
            &req,
            || {
                opens += 1;
                if opens == 1 {
                    Err(io::Error::from_raw_os_error(2))
                } else {
                    Ok(())
                }
            },
            || true,
        );
        assert!(result.is_ok());
        assert_eq!(opens, 2);
        for code in [5, 231] {
            assert!(open_for_request::<()>(
                &req,
                || Err(io::Error::from_raw_os_error(code)),
                || panic!()
            )
            .is_err());
        }
        assert!(
            open_for_request::<()>(&req, || Err(io::Error::from_raw_os_error(2)), || false)
                .is_err()
        );
    }
    for req in [
        Request::Status,
        Request::Unlock {
            confirm: String::new(),
        },
    ] {
        assert!(
            open_for_request::<()>(&req, || Err(io::Error::from_raw_os_error(2)), || panic!())
                .is_err()
        );
    }
}

/// Not available off Windows.
#[cfg(not(windows))]
pub fn connect_pipe() -> io::Result<PipeClient> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "the Nextfo Guard service pipe is Windows only",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::fakes::{FakeGuard, FakeSession};
    use crate::core::{Connection, ServiceCore};
    use crate::protocol::{
        decode_request, encode_response, ConnectParams, Decoded, ErrorCode, ResponseLine,
        SessionState, UNLOCK_CONFIRM,
    };
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::io::{BufReader, Read};
    use std::rc::Rc;

    /// In-memory duplex: every line the client writes is handled by a core
    /// immediately, and the reply is queued for the client to read.
    struct Loopback {
        core: ServiceCore<FakeGuard, FakeSession>,
        conn: Connection,
        pending: Vec<u8>,
        out: VecDeque<u8>,
        request_ids: Vec<u64>,
        closed: bool,
    }

    #[derive(Clone)]
    struct Shared(Rc<RefCell<Loopback>>);

    impl Write for Shared {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            let mut lb = self.0.borrow_mut();
            if lb.closed {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            lb.pending.extend_from_slice(data);
            while let Some(pos) = lb.pending.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = lb.pending.drain(..=pos).collect();
                let (resp, close) = match decode_request(&line) {
                    Decoded::Reject { id, error, close } => {
                        lb.request_ids.push(id);
                        (ResponseLine::err(id, error), close)
                    }
                    Decoded::Request(req) => {
                        let lb = &mut *lb;
                        lb.request_ids.push(req.id);
                        let r = lb.core.handle(&mut lb.conn, req);
                        (r.line, r.close)
                    }
                };
                lb.out.extend(encode_response(&resp).bytes());
                lb.closed |= close;
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Read for Shared {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut lb = self.0.borrow_mut();
            let n = buf.len().min(lb.out.len());
            for b in buf.iter_mut().take(n) {
                *b = lb.out.pop_front().unwrap();
            }
            Ok(n)
        }
    }

    fn client(guard: FakeGuard) -> (Client<BufReader<Shared>, Shared>, Shared) {
        let shared = Shared(Rc::new(RefCell::new(Loopback {
            core: ServiceCore::new(guard, FakeSession::default()),
            conn: Connection::with_caller(Some(crate::authz::fakes::elevated_admin())),
            pending: Vec::new(),
            out: VecDeque::new(),
            request_ids: Vec::new(),
            closed: false,
        })));
        (
            Client::new(BufReader::new(shared.clone()), shared.clone()),
            shared,
        )
    }

    #[test]
    fn full_round_trip_through_codec_and_core() {
        let (mut c, shared) = client(FakeGuard {
            installed: true,
            ..Default::default()
        });
        assert!(c.hello("test").unwrap().starts_with("nextfo-service "));
        match c.call(Request::Status).unwrap() {
            Response::Status { status } => {
                assert_eq!(status.session, SessionState::Idle);
                assert!(!status.guard.unwrap().is_clean());
            }
            other => panic!("{other:?}"),
        }
        c.call(Request::Connect {
            params: ConnectParams {
                exit_file: r"C:\nextfo\exit.yaml".into(),
                sub_file: None,
                front_id: None,
                front_name: None,
                front_ref: None,
                unlock_on_exit: false,
                clash_bin: None,
                wintun_dll: None,
                imported_landing: false,
                stored_subscription: false,
            },
        })
        .unwrap();
        match c.call(Request::Unlock {
            confirm: UNLOCK_CONFIRM.into(),
        }) {
            Err(ClientError::Rejected(e)) => assert_eq!(e.code, ErrorCode::DisconnectFirst),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            c.call(Request::Disconnect).unwrap(),
            Response::Disconnected { block_kept: true }
        );
        assert!(matches!(
            c.call(Request::Unlock {
                confirm: UNLOCK_CONFIRM.into()
            })
            .unwrap(),
            Response::Unlocked {
                filters_deleted: 5,
                ..
            }
        ));
        assert_eq!(shared.0.borrow().core.guard().unlock_calls, 1);
    }

    #[test]
    fn explicit_initial_id_is_correlated_and_zero_is_rejected() {
        assert!(
            Client::<std::io::Cursor<Vec<u8>>, Vec<u8>>::with_initial_id(
                std::io::Cursor::new(Vec::new()),
                Vec::new(),
                0
            )
            .is_none()
        );

        let shared = Shared(Rc::new(RefCell::new(Loopback {
            core: ServiceCore::new(FakeGuard::default(), FakeSession::default()),
            conn: Connection::with_caller(Some(crate::authz::fakes::elevated_admin())),
            pending: Vec::new(),
            out: VecDeque::new(),
            request_ids: Vec::new(),
            closed: false,
        })));
        let request_id = 0x4a37_91c2_d801_5e62;
        let mut client =
            Client::with_initial_id(BufReader::new(shared.clone()), shared.clone(), request_id)
                .unwrap();
        assert!(client
            .hello("maintenance-peer")
            .unwrap()
            .starts_with("nextfo-service "));
        assert_eq!(shared.0.borrow().request_ids, [request_id]);
        assert!(shared.0.borrow().pending.is_empty());
    }

    #[test]
    fn an_old_hello_reply_id_is_rejected() {
        let request_id = 0x4a37_91c2_d801_5e62;
        let response = encode_response(&ResponseLine::ok(
            request_id - 1,
            Response::Hello {
                version: PROTOCOL_VERSION,
                server: "nextfo-service test".into(),
            },
        ));
        let mut client = Client::with_initial_id(
            BufReader::new(std::io::Cursor::new(response.into_bytes())),
            Vec::new(),
            request_id,
        )
        .unwrap();
        assert!(matches!(
            client.hello("maintenance-peer"),
            Err(ClientError::Failed(ClientFailure {
                stage: FailureStage::Hello,
                kind: FailureKind::Protocol,
                ..
            }))
        ));
    }

    #[test]
    fn request_id_overflow_refuses_before_writing_and_poisons_client() {
        let shared = Shared(Rc::new(RefCell::new(Loopback {
            core: ServiceCore::new(FakeGuard::default(), FakeSession::default()),
            conn: Connection::with_caller(Some(crate::authz::fakes::elevated_admin())),
            pending: Vec::new(),
            out: VecDeque::new(),
            request_ids: Vec::new(),
            closed: false,
        })));
        let mut client =
            Client::with_initial_id(BufReader::new(shared.clone()), shared.clone(), u64::MAX)
                .unwrap();
        assert!(matches!(
            client.call(Request::Status),
            Err(ClientError::Failed(ClientFailure {
                stage: FailureStage::Write,
                kind: FailureKind::Protocol,
                outcome_unknown: false,
            }))
        ));
        assert!(shared.0.borrow().request_ids.is_empty());
        assert!(shared.0.borrow().pending.is_empty());
        assert!(client.call(Request::Status).is_err());
        assert!(shared.0.borrow().request_ids.is_empty());
        assert!(shared.0.borrow().pending.is_empty());
    }

    #[test]
    fn calls_before_hello_are_rejected() {
        let (mut c, _) = client(FakeGuard::default());
        match c.call(Request::Status) {
            Err(ClientError::Rejected(e)) => assert_eq!(e.code, ErrorCode::HelloRequired),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn closed_connection_is_a_protocol_error() {
        let (mut c, shared) = client(FakeGuard::default());
        c.hello("t").unwrap();
        shared.0.borrow_mut().closed = true;
        assert!(c.call(Request::Status).is_err());
    }

    #[test]
    fn mismatched_reply_id_is_detected() {
        let reply = encode_response(&ResponseLine::ok(99, Response::Connected));
        let mut c = Client::new(io::Cursor::new(reply.into_bytes()), Vec::new());
        match c.call(Request::Status) {
            Err(ClientError::Failed(f)) => assert_eq!(
                f,
                ClientFailure {
                    stage: FailureStage::Decode,
                    kind: FailureKind::Protocol,
                    outcome_unknown: false
                }
            ),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn mutation_bad_replies_are_unknown_and_poison_the_stream() {
        let replies = [
            Vec::new(),
            b"not-json with synthetic-private-input\n".to_vec(),
            encode_response(&ResponseLine::ok(99, Response::Connected)).into_bytes(),
            encode_response(&ResponseLine::ok(1, Response::Connected)).into_bytes(),
        ];
        for reply in replies {
            let mut c = Client::new(io::Cursor::new(reply), Vec::new());
            let error = c
                .call(Request::Unlock {
                    confirm: UNLOCK_CONFIRM.into(),
                })
                .unwrap_err();
            assert!(matches!(&error, ClientError::Failed(f) if f.outcome_unknown));
            assert!(!format!("{error:?} {error}").contains("synthetic-private-input"));
            let written = c.writer.len();
            assert!(
                matches!(c.call(Request::Unlock { confirm: UNLOCK_CONFIRM.into() }),
                Err(ClientError::Failed(f)) if !f.outcome_unknown && f.stage == FailureStage::Open)
            );
            assert_eq!(
                written,
                c.writer.len(),
                "a poisoned connection must never send another request"
            );
        }
    }

    struct FaultWriter {
        written: Vec<u8>,
        fail_flush: bool,
    }

    impl Write for FaultWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if !self.fail_flush && !self.written.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "synthetic-private-input",
                ));
            }
            let n = if self.fail_flush {
                bytes.len()
            } else {
                bytes.len().min(3)
            };
            self.written.extend_from_slice(&bytes[..n]);
            Ok(n)
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::ErrorKind::TimedOut.into())
        }
    }

    #[test]
    fn partial_write_and_flush_failure_do_not_claim_not_executed() {
        for fail_flush in [false, true] {
            let writer = FaultWriter {
                written: Vec::new(),
                fail_flush,
            };
            let mut c = Client::new(io::Cursor::new(Vec::new()), writer);
            let error = c.call(Request::Disconnect).unwrap_err();
            assert!(
                matches!(&error, ClientError::Failed(f) if f.outcome_unknown && f.stage ==
                if fail_flush { FailureStage::Flush } else { FailureStage::Write })
            );
            assert!(!format!("{error:?} {error}").contains("synthetic-private-input"));
        }
    }

    #[test]
    fn execution_with_lost_reply_is_never_replayed() {
        struct DropReply(Shared);
        impl Write for DropReply {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                let n = self.0.write(bytes)?;
                self.0 .0.borrow_mut().out.clear();
                Ok(n)
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let (mut original, shared) = client(FakeGuard {
            installed: true,
            ..Default::default()
        });
        original.hello("test").unwrap();
        let mut c = Client::new(BufReader::new(shared.clone()), DropReply(shared.clone()));
        for attempt in 0..2 {
            assert!(
                matches!(c.call(Request::Unlock { confirm: UNLOCK_CONFIRM.into() }),
                Err(ClientError::Failed(f)) if f.outcome_unknown == (attempt == 0))
            );
        }
        assert_eq!(shared.0.borrow().core.guard().unlock_calls, 1);
    }

    #[test]
    fn lost_list_exits_reply_is_not_reported_as_an_unknown_mutation() {
        let mut c = Client::new(io::Cursor::new(Vec::<u8>::new()), Vec::new());
        c.negotiated_version = Some(PROTOCOL_VERSION);
        c.usable = true;
        let result = c.call(Request::ListExits);
        assert!(
            matches!(&result, Err(ClientError::Failed(f)) if !f.outcome_unknown),
            "{result:?}"
        );
    }

    #[test]
    fn saved_landing_requires_v2_and_an_explicit_safe_summary_or_null() {
        let valid = ResponseLine::ok(1, Response::SavedLanding { landing: None });
        let wire = encode_response(&valid);
        for version in [None, Some(MIN_HELLO_VERSION)] {
            let mut client = Client::new(io::Cursor::new(wire.as_bytes()), Vec::new());
            client.negotiated_version = version;
            assert!(client.call(Request::SavedLanding).is_err());
            assert!(client.writer.is_empty());
        }
        let mut client = Client::new(io::Cursor::new(wire.as_bytes()), Vec::new());
        client.negotiated_version = Some(PROTOCOL_VERSION);
        assert_eq!(
            client.call(Request::SavedLanding).unwrap(),
            Response::SavedLanding { landing: None }
        );
        let mut old = valid;
        old.v = MIN_HELLO_VERSION;
        for malformed in [
            encode_response(&old),
            wire.replace(r#","landing":null"#, ""),
            wire.replace(
                "null",
                r#"{"protocol":"other","connect_ready":true,"check_url_present":true}"#,
            ),
            wire.replace("null", r#"{"protocol":"ss-aead","connect_ready":true}"#),
        ] {
            let mut client = Client::new(io::Cursor::new(malformed.as_bytes()), Vec::new());
            client.negotiated_version = Some(PROTOCOL_VERSION);
            assert!(client.call(Request::SavedLanding).is_err());
            let written = client.writer.len();
            assert!(written > 0);
            assert!(client.call(Request::SavedLanding).is_err());
            assert_eq!(written, client.writer.len());
        }
    }

    #[test]
    fn front_check_forbids_unnegotiated_downgraded_or_mismatched_replies() {
        use crate::protocol::{EgressCheck, FrontCheckPath, FrontCheckResult};
        let request = Request::CheckFront {
            front_ref: "0a1b2c3d4e5f-0".into(),
            path: FrontCheckPath::Port,
        };
        for scenario in 0..4 {
            let mut reply = ResponseLine::ok(
                1,
                Response::FrontChecked {
                    result: if scenario == 3 {
                        FrontCheckResult::Protected {
                            egress: EgressCheck::MatchesLanding,
                        }
                    } else {
                        FrontCheckResult::Reachable
                    },
                },
            );
            if scenario == 2 {
                reply.v = MIN_HELLO_VERSION;
            }
            let mut c = Client::new(
                io::Cursor::new(encode_response(&reply).into_bytes()),
                Vec::new(),
            );
            c.negotiated_version = match scenario {
                0 => None,
                1 => Some(MIN_HELLO_VERSION),
                _ => Some(PROTOCOL_VERSION),
            };
            assert!(
                matches!(c.call(request.clone()), Err(ClientError::Failed(f)) if f.outcome_unknown==(scenario>=2))
            );
            let written = c.writer.len();
            assert_eq!(written == 0, scenario < 2);
            assert!(c.call(request.clone()).is_err());
            assert_eq!(c.writer.len(), written);
        }
    }

    #[test]
    fn previous_version_hello_is_read_only_and_out_of_range_refuses() {
        // Previous version: hello succeeds, negotiated version recorded,
        // mutating requests refused locally without writing, read-only
        // requests still go through.
        let mut wire = encode_response(&ResponseLine::ok(
            1,
            Response::Hello {
                version: MIN_HELLO_VERSION,
                server: "nextfo-service old".into(),
            },
        ));
        wire += &encode_response(&ResponseLine::ok(
            2,
            Response::Disconnected { block_kept: true },
        ));
        let mut c = Client::new(io::Cursor::new(wire.into_bytes()), Vec::new());
        assert_eq!(c.negotiated_version(), None);
        c.hello("installer").unwrap();
        assert_eq!(c.negotiated_version(), Some(MIN_HELLO_VERSION));
        let written = c.writer.len();
        assert!(matches!(
            c.call(Request::Unlock {
                confirm: UNLOCK_CONFIRM.into()
            }),
            Err(ClientError::Failed(f)) if f.stage == FailureStage::Hello && !f.outcome_unknown
        ));
        assert_eq!(c.writer.len(), written, "refusal must not write");
        // Disconnect is mutating too; Status is the read-only probe. The
        // queued second reply is shaped for id 2 either way.
        assert!(c.call(Request::Disconnect).is_err());
        assert_eq!(c.writer.len(), written);

        assert!(!mutates(&Request::ListExits));
        assert!(mutates(&Request::SelectExit { exit: "e1".into() }));
        for request in [
            Request::ListExits,
            Request::SelectExit { exit: "e1".into() },
        ] {
            assert!(matches!(
                c.call(request),
                Err(ClientError::Failed(f))
                    if f.stage == FailureStage::Hello && !f.outcome_unknown
            ));
            assert_eq!(c.writer.len(), written, "v2 request must not be written");
        }

        // Out-of-range versions refuse the handshake entirely.
        for version in [0, PROTOCOL_VERSION + 1] {
            let wire = encode_response(&ResponseLine::ok(
                1,
                Response::Hello {
                    version,
                    server: "nextfo-service other".into(),
                },
            ));
            let mut c = Client::new(io::Cursor::new(wire.into_bytes()), Vec::new());
            assert!(matches!(
                c.hello("installer"),
                Err(ClientError::Failed(f)) if f.stage == FailureStage::Hello
            ));
            assert_eq!(c.negotiated_version(), None);
        }
        assert!(hello_version_accepted(PROTOCOL_VERSION));
        assert!(hello_version_accepted(MIN_HELLO_VERSION));
        assert!(!hello_version_accepted(PROTOCOL_VERSION + 1));
    }

    #[test]
    fn handshake_failure_is_not_a_business_outcome() {
        let mut c = Client::new(io::Cursor::new(b"bad reply\n"), Vec::new());
        assert!(matches!(c.hello("test"), Err(ClientError::Failed(f))
            if f.stage == FailureStage::Hello && !f.outcome_unknown));
    }

    #[test]
    fn local_and_business_budgets_are_separate() {
        assert_eq!(request_budget(&Request::Status), LOCAL_BUDGET);
        assert_eq!(
            request_budget(&Request::Check { egress: false }),
            LOCAL_BUDGET
        );
        for request in [
            Request::Retry,
            Request::UpdateSubscription { url: None },
            Request::Check { egress: true },
        ] {
            assert_eq!(request_budget(&request), BUSINESS_BUDGET);
        }
        for code in [231, 121] {
            let f = ClientFailure::from_io(
                FailureStage::Open,
                &io::Error::from_raw_os_error(code),
                false,
            );
            assert_eq!(f.kind, FailureKind::Busy);
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn pipe_is_windows_only() {
        assert_eq!(
            connect_pipe().unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }
    #[test]
    fn snapshot_actual_client_codec_core_and_cursor_keep_readonly_contract() {
        assert!(!mutates(&Request::ReadSnapshot));
        assert_eq!(
            request_budget(&Request::ReadSnapshot),
            Duration::from_secs(2)
        );
        let (mut c, shared) = client(FakeGuard::default());
        c.hello("fixture").unwrap();
        let snapshot = c.call(Request::ReadSnapshot).unwrap();
        assert!(matches!(snapshot, Response::Snapshot { .. }));
        assert_eq!(shared.0.borrow().core.guard().status_calls, 1);
        // Real Client<R,W> parsing, not a fake PassiveFactory returning Response.
        let mut wire = encode_response(&ResponseLine::ok(
            1,
            Response::Hello {
                version: PROTOCOL_VERSION,
                server: "fixture".into(),
            },
        ));
        wire += &encode_response(&ResponseLine::ok(2, snapshot));
        let mut cursor = Client::new(io::Cursor::new(wire.into_bytes()), Vec::new());
        cursor.hello("fixture").unwrap();
        assert!(matches!(
            cursor.call(Request::ReadSnapshot).unwrap(),
            Response::Snapshot { .. }
        ));
        for wire in [
            Vec::new(),
            encode_response(&ResponseLine::ok(1, Response::Connected)).into_bytes(),
        ] {
            let mut cursor = Client::new(io::Cursor::new(wire), Vec::new());
            let error = cursor.call(Request::ReadSnapshot).unwrap_err();
            assert!(matches!(error,ClientError::Failed(f) if !f.outcome_unknown));
        }
    }
}
