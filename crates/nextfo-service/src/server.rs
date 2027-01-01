//! Line framing for the service side, over any `BufRead` / `Write`. The
//! Windows pipe glue and the in-memory tests both use [`serve_connection`].

use std::io::{self, BufRead, Read, Write};
use std::sync::Mutex;
#[path = "control.rs"]
mod control;
use crate::protocol::{ErrorCode, ProtocolError, Request, RequestLine, Response, PROTOCOL_VERSION};
pub use control::{Control, Lane};
pub(crate) const BUSY: &str = "service owner busy";

#[cfg(test)]
#[path = "control_tests.rs"]
mod control_tests;
#[cfg(any(windows, test))]
use std::time::{Duration, Instant};

use crate::authz::CallerIdentity;
use crate::core::{Connection, GuardBackend, ServiceCore, SessionBackend};
use crate::protocol::{
    audit_op_of, decode_request, encode_response, Decoded, ResponseLine, MAX_LINE_BYTES,
};

/// One read from [`read_line_limited`].
#[derive(Debug, PartialEq, Eq)]
pub enum LineRead {
    /// End of stream, nothing read.
    Eof,
    /// A line (the newline, if any, is still in the buffer).
    Line,
    /// More than [`MAX_LINE_BYTES`] without a newline.
    TooLong,
}

/// Reads one line into `buf` (cleared first), never buffering more than
/// [`MAX_LINE_BYTES`] + 2 bytes.
pub fn read_line_limited<R: BufRead>(reader: &mut R, buf: &mut Vec<u8>) -> io::Result<LineRead> {
    buf.clear();
    let limit = (MAX_LINE_BYTES + 2) as u64;
    let n = reader.by_ref().take(limit).read_until(b'\n', buf)?;
    if n == 0 {
        return Ok(LineRead::Eof);
    }
    if buf.ends_with(b"\n") || (buf.len() as u64) < limit {
        Ok(LineRead::Line)
    } else {
        Ok(LineRead::TooLong)
    }
}

fn send<W: Write>(writer: &mut W, line: &ResponseLine) -> io::Result<()> {
    writer.write_all(encode_response(line).as_bytes())?;
    writer.flush()
}

/// Consecutive blank (all-whitespace) lines after which the connection is
/// closed without a reply (S-2). Blank lines carry no request; without a
/// cap one client could hold a pipe instance forever.
const MAX_CONSECUTIVE_BLANK_LINES: usize = 100;

/// Absolute lifetime of one served connection (P1-15 / S-2). The sliding
/// idle deadline alone can be held forever by dripping one byte (or one
/// complete request) per idle window, occupying a pipe instance.
/// Production clients are one-shot (hello + one request, business budget
/// 120 s), so 15 minutes is generous for any legitimate exchange while
/// still bounding how long one connection can deny the management plane.
#[cfg(any(windows, test))]
pub(crate) const SERVE_ABSOLUTE_LIFETIME: Duration = Duration::from_secs(900);

/// Total time one partial line may take to arrive (P1-15 / S-2), counted
/// from its first byte. A request line is at most [`MAX_LINE_BYTES`] and
/// production clients write it in one write; dripping it byte by byte
/// cannot extend this deadline.
#[cfg(any(windows, test))]
pub(crate) const SERVE_HALF_LINE_LIMIT: Duration = Duration::from_secs(60);

/// Deadline arithmetic for one served connection: a sliding idle deadline
/// (reset by every transfer carrying data), capped by an absolute
/// connection lifetime and by a half-line limit (P1-15 / S-2). Pure and
/// platform-independent so the arithmetic is unit-tested off Windows; the
/// Windows pipe glue feeds it real transfers and uses [`Self::deadline`]
/// as the overlapped-I/O deadline, so expiry disconnects the client.
#[cfg(any(windows, test))]
#[derive(Debug, Clone)]
pub(crate) struct ServeBudget {
    idle: Duration,
    idle_deadline: Instant,
    absolute_deadline: Instant,
    /// When the current partial (unterminated) line's first byte arrived.
    partial_since: Option<Instant>,
}

#[cfg(any(windows, test))]
impl ServeBudget {
    /// A budget starting at `now`: idle deadline `now + idle`, absolute
    /// deadline `now + SERVE_ABSOLUTE_LIFETIME`.
    pub(crate) fn new(now: Instant, idle: Duration) -> Self {
        Self {
            idle,
            idle_deadline: now + idle,
            absolute_deadline: now + SERVE_ABSOLUTE_LIFETIME,
            partial_since: None,
        }
    }

    /// The earliest applicable deadline. Never slides past the absolute
    /// lifetime, and a partial line must complete within
    /// [`SERVE_HALF_LINE_LIMIT`] of its first byte however often bytes
    /// drip in.
    pub(crate) fn deadline(&self) -> Instant {
        let mut deadline = self.idle_deadline.min(self.absolute_deadline);
        if let Some(since) = self.partial_since {
            deadline = deadline.min(since + SERVE_HALF_LINE_LIMIT);
        }
        deadline
    }

    /// Records a read that returned `bytes` at `now`: slides the idle
    /// deadline and updates half-line tracking. Bytes after the last
    /// newline in the chunk start a new partial line at `now`; a chunk
    /// with no newline continues the partial line from its first byte.
    pub(crate) fn note_read(&mut self, bytes: &[u8], now: Instant) {
        if bytes.is_empty() {
            return;
        }
        self.idle_deadline = now + self.idle;
        match bytes.iter().rposition(|b| *b == b'\n') {
            Some(last) if last + 1 == bytes.len() => self.partial_since = None,
            Some(_) => self.partial_since = Some(now),
            None => {
                if self.partial_since.is_none() {
                    self.partial_since = Some(now);
                }
            }
        }
    }

    /// Records a write that carried data at `now`: slides the idle
    /// deadline (still capped by [`Self::deadline`]).
    pub(crate) fn note_write(&mut self, now: Instant) {
        self.idle_deadline = now + self.idle;
    }
}

/// Shared admission point for decoded requests and network refreshes.
/// A caller waiting for the core lock must recheck stop after acquiring it.
pub(crate) fn with_running_core<G, S, T>(
    core: &Mutex<ServiceCore<G, S>>,
    stopping: impl Fn() -> bool,
    action: impl FnOnce(&mut ServiceCore<G, S>) -> T,
) -> io::Result<T>
where
    G: GuardBackend,
    S: SessionBackend,
{
    crate::service_timing::lock_wait();
    let mut core = core.lock().unwrap_or_else(|p| p.into_inner());
    crate::service_timing::lock_acquired();
    if stopping() {
        return Err(io::ErrorKind::ConnectionAborted.into());
    }
    let result = action(&mut core);
    crate::service_timing::handler_end();
    drop(core);
    crate::service_timing::lock_released();
    Ok(result)
}

/// Resolves the caller identity once. On failure the connection is
/// refused (the original error is returned, nothing is served) and a
/// fixed-category audit record is written first (S-10): previously the
/// failure left no log or audit trace at all. No OS error text is
/// recorded. If the service is already stopping, the audit admission
/// may be skipped; the identity error still refuses the connection.
fn resolve_caller_or_audit<G, S, F, C>(
    core: &Mutex<ServiceCore<G, S>>,
    conn: &mut Connection,
    resolve: &mut Option<F>,
    stopping: &C,
) -> io::Result<()>
where
    G: GuardBackend,
    S: SessionBackend,
    F: FnOnce() -> io::Result<Option<CallerIdentity>>,
    C: Fn() -> bool,
{
    let Some(f) = resolve.take() else {
        return Ok(());
    };
    match f() {
        Ok(caller) => {
            conn.set_caller(caller);
            Ok(())
        }
        Err(error) => {
            let _ = with_running_core(core, stopping, |guard| {
                guard.audit_caller_identity_unresolved()
            });
            Err(error)
        }
    }
}

/// Serves one client until it disconnects or a reply asks to close. The core
/// lock is held only while a request is handled, never while waiting for
/// input. An admitted long business operation may still delay shutdown.
///
/// `resolve_caller` is called once, after the first line has been read (a
/// named pipe can only be impersonated after data was read from it). If it
/// returns `None` the caller is treated as unprivileged. If it returns
/// `Err` the connection is refused without serving any request (S-10):
/// an identity that cannot be established is never silently served as
/// unprivileged, and the refusal is audited as a fixed category.
pub fn serve_connection<R, W, G, S, F>(
    core: &Mutex<ServiceCore<G, S>>,
    reader: R,
    writer: W,
    resolve_caller: F,
) -> io::Result<()>
where
    R: BufRead,
    W: Write,
    G: GuardBackend,
    S: SessionBackend,
    F: FnOnce() -> io::Result<Option<CallerIdentity>>,
{
    serve_connection_until(core, reader, writer, resolve_caller, || false)
}

/// Cancellable framing. The transport must wake blocked I/O itself; this
/// gate prevents already-buffered frames from being admitted after stop.
/// A request whose final admission check precedes stop may finish normally.
pub fn serve_connection_until<R, W, G, S, F, C>(
    core: &Mutex<ServiceCore<G, S>>,
    reader: R,
    writer: W,
    resolve_caller: F,
    stopping: C,
) -> io::Result<()>
where
    R: BufRead,
    W: Write,
    G: GuardBackend,
    S: SessionBackend,
    F: FnOnce() -> io::Result<Option<CallerIdentity>>,
    C: Fn() -> bool,
{
    serve_connection_on_lane(
        core,
        reader,
        writer,
        resolve_caller,
        stopping,
        Lane::Normal,
        &Control::new(),
    )
}

/// Separate admission queues share the same authenticated framing.
pub fn serve_connection_on_lane<
    R: BufRead,
    W: Write,
    G: GuardBackend,
    S: SessionBackend,
    F: FnOnce() -> io::Result<Option<CallerIdentity>>,
    C: Fn() -> bool,
>(
    core: &Mutex<ServiceCore<G, S>>,
    mut reader: R,
    mut writer: W,
    resolve_caller: F,
    stopping: C,
    lane: Lane,
    control: &Control,
) -> io::Result<()> {
    let mut receipts = false;
    let check_stop = || {
        if stopping() {
            Err(io::Error::from(io::ErrorKind::ConnectionAborted))
        } else {
            Ok(())
        }
    };
    let mut conn = Connection::new();
    let mut timing_tag = crate::service_timing::ConnectionTag::default();
    let mut resolve = Some(resolve_caller);
    let mut buf = Vec::new();
    // A client that sends only blank lines forever must not hold a
    // pipe instance (S-2). The cap counts consecutive blank lines; any
    // real line resets it.
    let mut blank_lines = 0usize;
    loop {
        check_stop()?;
        match read_line_limited(&mut reader, &mut buf)? {
            LineRead::Eof => return Ok(()),
            LineRead::TooLong => {
                check_stop()?;
                // S-4: resolve the caller before rejecting, so a rejected
                // over-long privilege attempt is audited with its SID
                // instead of leaving no record at all.
                resolve_caller_or_audit(core, &mut conn, &mut resolve, &stopping)?;
                let d = decode_request(&buf);
                if let Decoded::Reject { id, error, .. } = d {
                    // S-4 residual: when the request type is not in the
                    // first 512 bytes, audit_op_of finds nothing and the
                    // rejection used to leave zero audit records. Audit
                    // the fixed OversizedLine category instead (no line
                    // content is recorded).
                    let op = audit_op_of(&buf).unwrap_or(crate::audit::AuditOp::OversizedLine);
                    with_running_core(core, &stopping, |guard| {
                        guard.audit_rejected(&conn, op, error.code)
                    })?;
                    send(&mut writer, &ResponseLine::err(id, error))?;
                }
                return Ok(());
            }
            LineRead::Line => {}
        }
        check_stop()?;
        resolve_caller_or_audit(core, &mut conn, &mut resolve, &stopping)?;
        if buf.iter().all(|b| b.is_ascii_whitespace()) {
            blank_lines += 1;
            if blank_lines > MAX_CONSECUTIVE_BLANK_LINES {
                return Ok(());
            }
            continue;
        }
        blank_lines = 0;
        let mut timing_scope = None;
        let (line, close) = match decode_request(&buf) {
            Decoded::Reject { id, error, close } => {
                if let Some(op) = audit_op_of(&buf) {
                    with_running_core(core, &stopping, |guard| {
                        guard.audit_rejected(&conn, op, error.code)
                    })?;
                }
                (ResponseLine::err(id, error), close)
            }
            Decoded::Request(req) => {
                if matches!(req.request, Request::ImportExitContent { .. }) {
                    drop(nextfo_core::secret::SecretBytes::from(std::mem::take(
                        &mut buf,
                    )));
                }
                let hello_role = timing_tag.hello_candidate(&req.request, conn.caller());
                timing_scope = timing_tag.status(&req.request);
                let reply = if let Request::Hello { client, version } = &req.request {
                    receipts = client.ends_with(" +tasks/1")
                        && *version == PROTOCOL_VERSION
                        && req.v == PROTOCOL_VERSION;
                    conn.fast_hello(&req)
                } else {
                    let mut dispatch = control::Dispatch {
                        core,
                        conn: &mut conn,
                        lane,
                        stopping: &stopping,
                    };
                    control.dispatch(&mut dispatch, req, |id, task_id| {
                        if receipts {
                            send(
                                &mut writer,
                                &ResponseLine::ok(id, Response::TaskAccepted { task_id }),
                            )?;
                        }
                        Ok(())
                    })?
                };
                timing_tag.after_hello(hello_role, &reply.line);
                (reply.line, reply.close)
            }
        };
        check_stop()?;
        if let Some(scope) = &timing_scope {
            scope.sending();
        }
        let sent = send(&mut writer, &line);
        if let Some(scope) = timing_scope {
            scope.finish(sent.is_ok());
        }
        sent?;
        if close {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::{contains_ip_like, AuditOp, AuditOutcome, MemorySink};
    use crate::authz::fakes::{elevated_admin, standard_user};
    use crate::core::fakes::{FakeGuard, FakeSession};
    use crate::protocol::{
        decode_response, encode_request, ErrorCode, Request, RequestLine, Response,
        PROTOCOL_VERSION, UNLOCK_CONFIRM,
    };
    use std::io::Cursor;
    include!("server_snapshot_tests.rs");

    fn core() -> Mutex<ServiceCore<FakeGuard, FakeSession>> {
        Mutex::new(ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            FakeSession::default(),
        ))
    }

    fn run(core: &Mutex<ServiceCore<FakeGuard, FakeSession>>, input: &[u8]) -> Vec<ResponseLine> {
        run_as(core, input, Some(elevated_admin()))
    }

    fn run_as(
        core: &Mutex<ServiceCore<FakeGuard, FakeSession>>,
        input: &[u8],
        caller: Option<CallerIdentity>,
    ) -> Vec<ResponseLine> {
        let mut out = Vec::new();
        serve_connection(core, Cursor::new(input.to_vec()), &mut out, move || {
            Ok(caller)
        })
        .unwrap();
        out.split(|b| *b == b'\n')
            .filter(|l| !l.is_empty())
            .map(|l| decode_response(l).unwrap())
            .collect()
    }

    fn hello_line() -> String {
        encode_request(&RequestLine::new(
            1,
            Request::Hello {
                version: PROTOCOL_VERSION,
                client: "t".into(),
            },
        ))
    }

    #[test]
    fn stop_after_read_rejects_a_buffered_frame_before_identity_or_dispatch() {
        use std::cell::Cell;
        struct StopOnRead<'a> {
            bytes: Cursor<Vec<u8>>,
            stop: &'a Cell<bool>,
        }
        impl Read for StopOnRead<'_> {
            fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
                self.bytes.read(bytes)
            }
        }
        impl BufRead for StopOnRead<'_> {
            fn fill_buf(&mut self) -> io::Result<&[u8]> {
                self.stop.set(true);
                self.bytes.fill_buf()
            }
            fn consume(&mut self, amount: usize) {
                self.bytes.consume(amount);
            }
        }
        let stop = Cell::new(false);
        let c = core();
        let mut out = Vec::new();
        let result = serve_connection_until(
            &c,
            StopOnRead {
                bytes: Cursor::new(hello_line().into_bytes()),
                stop: &stop,
            },
            &mut out,
            || panic!("stopped frame must not resolve a caller"),
            || stop.get(),
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
        assert!(out.is_empty());
    }

    #[test]
    fn stop_while_waiting_for_core_lock_prevents_late_admission() {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            mpsc, Arc,
        };
        let c = Arc::new(core());
        let held = c.lock().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let (read_tx, read_rx) = mpsc::channel();
        let (go_tx, go_rx) = mpsc::channel::<()>();
        let worker = {
            let c = Arc::clone(&c);
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut out = Vec::new();
                let result = serve_connection_until(
                    &c,
                    Cursor::new(hello_line().into_bytes()),
                    &mut out,
                    move || {
                        read_tx.send(()).unwrap();
                        // Hold admission until the test has set stop, so
                        // the race is deterministic: stop lands while this
                        // connection is still being admitted.
                        let _ = go_rx.recv();
                        Ok(Some(standard_user()))
                    },
                    || stop.load(Ordering::SeqCst),
                );
                (result, out)
            })
        };
        read_rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .unwrap();
        stop.store(true, Ordering::SeqCst);
        go_tx.send(()).unwrap();
        drop(held);
        let (result, out) = worker.join().unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::ConnectionAborted);
        assert!(out.is_empty());
    }

    #[test]
    fn blank_line_flood_closes_the_connection_before_any_request() {
        let mut input = vec![b'\n'; MAX_CONSECUTIVE_BLANK_LINES + 1];
        input.extend_from_slice(hello_line().as_bytes());
        input.extend_from_slice(encode_request(&RequestLine::new(2, Request::Status)).as_bytes());
        let out = run(&core(), &input);
        assert!(
            out.is_empty(),
            "blank-line flood must close the connection, not reach hello/status"
        );
    }

    #[test]
    fn serves_a_session_of_lines() {
        let c = core();
        let mut input = hello_line();
        input.push('\n'); // blank lines are skipped
        input += &encode_request(&RequestLine::new(2, Request::Status));
        input += "{\"v\":2,\"id\":3,\"request\":{\"type\":\"unlock\"}}\n";
        input += &encode_request(&RequestLine::new(
            4,
            Request::Unlock {
                confirm: UNLOCK_CONFIRM.into(),
            },
        ));
        let out = run(&c, input.as_bytes());
        assert_eq!(out.len(), 4);
        assert_eq!(out.iter().map(|r| r.id).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert!(matches!(out[0].result, Some(Response::Hello { .. })));
        assert!(matches!(out[1].result, Some(Response::Status { .. })));
        assert_eq!(
            out[2].error.as_ref().unwrap().code,
            ErrorCode::ConfirmRequired
        );
        assert!(matches!(out[3].result, Some(Response::Unlocked { .. })));
        assert_eq!(c.lock().unwrap().guard().unlock_calls, 1);
    }

    #[test]
    fn caller_is_resolved_once_after_the_first_read() {
        let c = core();
        let mut calls = 0;
        let mut out = Vec::new();
        let mut input = hello_line();
        input += &encode_request(&RequestLine::new(2, Request::Status));
        serve_connection(&c, Cursor::new(input.into_bytes()), &mut out, || {
            calls += 1;
            Ok(Some(standard_user()))
        })
        .unwrap();
        assert_eq!(calls, 1);
        // No input at all: never resolved.
        let mut calls = 0;
        serve_connection(&c, Cursor::new(Vec::new()), &mut Vec::new(), || {
            calls += 1;
            Ok(None)
        })
        .unwrap();
        assert_eq!(calls, 0);
    }

    #[test]
    fn identity_resolution_failure_refuses_the_connection_without_serving() {
        let sink = MemorySink::default();
        let c = Mutex::new(
            ServiceCore::new(
                FakeGuard {
                    installed: true,
                    ..Default::default()
                },
                FakeSession::default(),
            )
            .with_audit(sink.clone()),
        );
        let mut out = Vec::new();
        let mut input = hello_line();
        input += &encode_request(&RequestLine::new(2, Request::Status));
        let result = serve_connection(&c, Cursor::new(input.into_bytes()), &mut out, || {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "no token for 203.0.113.9",
            ))
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(out.is_empty(), "nothing is served without an identity");
        // S-10: the refusal leaves exactly one fixed-category audit
        // record, with no OS error text or other sensitive content.
        let recs = sink.records();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].op, AuditOp::CallerIdentity);
        assert_eq!(recs[0].sid, "unknown");
        assert_eq!(recs[0].outcome, AuditOutcome::CallerIdentityUnresolved);
        let line = recs[0].to_line();
        assert!(line.contains("\"op\":\"caller_identity\""), "{line}");
        assert!(
            line.contains("\"outcome\":\"caller_identity_unresolved\""),
            "{line}"
        );
        assert!(!line.contains("no token"), "{line}");
        assert!(!contains_ip_like(&line), "{line}");
    }

    #[test]
    fn identity_failure_on_overlong_first_line_audits_identity_not_oversized() {
        let sink = MemorySink::default();
        let c = Mutex::new(
            ServiceCore::new(
                FakeGuard {
                    installed: true,
                    ..Default::default()
                },
                FakeSession::default(),
            )
            .with_audit(sink.clone()),
        );
        let mut input = vec![b'x'; MAX_LINE_BYTES + 10];
        input.push(b'\n');
        let mut out = Vec::new();
        let result = serve_connection(&c, Cursor::new(input), &mut out, || {
            Err(io::Error::new(io::ErrorKind::PermissionDenied, "no token"))
        });
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(out.is_empty());
        let recs = sink.records();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].op, AuditOp::CallerIdentity);
        assert_eq!(recs[0].outcome, AuditOutcome::CallerIdentityUnresolved);
    }

    #[test]
    fn overlong_unlock_line_is_rejected_and_audited_with_the_caller_sid() {
        let sink = MemorySink::default();
        let c = Mutex::new(
            ServiceCore::new(
                FakeGuard {
                    installed: true,
                    ..Default::default()
                },
                FakeSession::default(),
            )
            .with_audit(sink.clone()),
        );
        let mut input = br#"{"v":2,"id":1,"request":{"type":"unlock","confirm":"#.to_vec();
        input.extend(std::iter::repeat_n(b'x', MAX_LINE_BYTES));
        input.extend_from_slice(b"\"}}\n");
        let out = run_as(&c, &input, Some(standard_user()));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].error.as_ref().unwrap().code, ErrorCode::LineTooLong);
        let recs = sink.records();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].op, AuditOp::Unlock);
        assert_eq!(recs[0].sid, standard_user().sid);
        assert_eq!(
            recs[0].outcome,
            AuditOutcome::Error {
                code: ErrorCode::LineTooLong
            }
        );
    }

    #[test]
    fn overlong_line_with_type_beyond_prefix_is_audited_as_fixed_category() {
        let sink = MemorySink::default();
        let c = Mutex::new(
            ServiceCore::new(
                FakeGuard {
                    installed: true,
                    ..Default::default()
                },
                FakeSession::default(),
            )
            .with_audit(sink.clone()),
        );
        // The request type sits past the 512-byte audit prefix, behind a
        // padding field; the line is over-long, so it is rejected before
        // decoding. Previously this left zero audit records (S-4).
        let mut input = br#"{"v":2,"id":1,"pad":""#.to_vec();
        input.extend(std::iter::repeat_n(b'p', 600));
        input.extend_from_slice(br#"","request":{"type":"unlock","confirm":""#);
        input.extend(std::iter::repeat_n(b'x', MAX_LINE_BYTES));
        input.extend_from_slice(b"\"}}\n");
        assert_eq!(
            crate::protocol::audit_op_of(&input[..MAX_LINE_BYTES + 2]),
            None,
            "precondition: type is not recoverable from the prefix"
        );
        let out = run_as(&c, &input, Some(standard_user()));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].error.as_ref().unwrap().code, ErrorCode::LineTooLong);
        let recs = sink.records();
        assert_eq!(recs.len(), 1, "over-long rejection must be audited");
        assert_eq!(recs[0].op, AuditOp::OversizedLine);
        assert_eq!(recs[0].sid, standard_user().sid);
        assert_eq!(
            recs[0].outcome,
            AuditOutcome::Error {
                code: ErrorCode::LineTooLong
            }
        );
        // Fixed category only: no line content reaches the record.
        let line = recs[0].to_line();
        assert!(line.contains("\"op\":\"oversized_line\""), "{line}");
        assert!(!line.contains("unlock"), "{line}");
        assert!(!line.contains("pppp"), "{line}");
        assert_eq!(c.lock().unwrap().guard().unlock_calls, 0);
    }

    #[test]
    fn standard_user_unlock_is_forbidden_over_the_wire_and_audited() {
        let sink = MemorySink::default();
        let c = Mutex::new(
            ServiceCore::new(
                FakeGuard {
                    installed: true,
                    ..Default::default()
                },
                FakeSession::default(),
            )
            .with_audit(sink.clone()),
        );
        let mut input = hello_line();
        input += &encode_request(&RequestLine::new(
            2,
            Request::Unlock {
                confirm: UNLOCK_CONFIRM.into(),
            },
        ));
        // Rejected by the decoder (no confirm) is audited as well.
        input += "{\"v\":2,\"id\":3,\"request\":{\"type\":\"unlock\"}}\n";
        input += "{\"v\":2,\"id\":4,\"request\":{\"type\":\"connect\",\"params\":{\"exit_file\":\"\\\\\\\\203.0.113.5\\\\x.yaml\",\"bogus\":\"2001:db8::5\"}}}\n";
        let out = run_as(&c, input.as_bytes(), Some(standard_user()));
        assert_eq!(
            out[1].error.as_ref().unwrap().code,
            ErrorCode::ForbiddenNotElevatedAdmin
        );
        assert_eq!(
            out[2].error.as_ref().unwrap().code,
            ErrorCode::ConfirmRequired
        );
        assert_eq!(out[3].error.as_ref().unwrap().code, ErrorCode::BadRequest);
        assert_eq!(c.lock().unwrap().guard().unlock_calls, 0);
        let recs = sink.records();
        let got: Vec<(AuditOp, AuditOutcome)> = recs.iter().map(|r| (r.op, r.outcome)).collect();
        assert_eq!(
            got,
            vec![
                (
                    AuditOp::Unlock,
                    AuditOutcome::Error {
                        code: ErrorCode::ForbiddenNotElevatedAdmin
                    }
                ),
                (
                    AuditOp::Unlock,
                    AuditOutcome::Error {
                        code: ErrorCode::ConfirmRequired
                    }
                ),
                (
                    AuditOp::Connect,
                    AuditOutcome::Error {
                        code: ErrorCode::BadRequest
                    }
                ),
            ]
        );
        assert!(recs.iter().all(|r| r.sid == standard_user().sid));
        let text: String = recs.iter().map(|r| r.to_line()).collect();
        assert!(!contains_ip_like(&text), "{text}");
    }

    #[test]
    fn version_mismatch_closes_the_connection() {
        let c = core();
        let mut input = "{\"v\":99,\"id\":1,\"request\":{\"type\":\"status\"}}\n".to_string();
        input += &hello_line();
        let out = run(&c, input.as_bytes());
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0].error.as_ref().unwrap().code,
            ErrorCode::VersionMismatch
        );
    }

    #[test]
    fn overlong_line_closes_the_connection() {
        let c = core();
        let mut input = vec![b'x'; MAX_LINE_BYTES + 10];
        input.push(b'\n');
        input.extend_from_slice(hello_line().as_bytes());
        let out = run(&c, &input);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].error.as_ref().unwrap().code, ErrorCode::LineTooLong);
    }

    #[test]
    fn last_line_without_newline_is_served() {
        let c = core();
        let input = hello_line().trim_end().to_string();
        let out = run(&c, input.as_bytes());
        assert_eq!(out.len(), 1);
        assert!(out[0].result.is_some());
    }

    #[test]
    fn serve_budget_dripped_partial_line_cannot_extend_the_half_line_limit() {
        let t0 = Instant::now();
        let idle = Duration::from_secs(300);
        let mut budget = ServeBudget::new(t0, idle);
        assert_eq!(budget.deadline(), t0 + idle);
        // First byte of a partial line at t0+10s.
        budget.note_read(b"{", t0 + Duration::from_secs(10));
        assert_eq!(
            budget.deadline(),
            t0 + Duration::from_secs(10) + SERVE_HALF_LINE_LIMIT
        );
        // Dripping more bytes just before each idle expiry slides the
        // idle deadline but never the half-line deadline.
        for drip in [60, 65, 69] {
            budget.note_read(b"x", t0 + Duration::from_secs(drip));
            assert_eq!(
                budget.deadline(),
                t0 + Duration::from_secs(10) + SERVE_HALF_LINE_LIMIT,
                "drip at {drip}s must not extend the half-line limit"
            );
        }
        // Completing the line clears the half-line limit; the idle
        // deadline (slid by the completing read) governs again.
        budget.note_read(b"}\n", t0 + Duration::from_secs(69));
        assert_eq!(budget.deadline(), t0 + Duration::from_secs(69) + idle);
        // A chunk ending mid-line starts a fresh half-line window for
        // the tail, counted from that chunk.
        budget.note_read(b"{}\n{\"v\"", t0 + Duration::from_secs(100));
        assert_eq!(
            budget.deadline(),
            t0 + Duration::from_secs(100) + SERVE_HALF_LINE_LIMIT
        );
    }

    #[test]
    fn serve_budget_absolute_lifetime_caps_sliding_idle_and_writes() {
        let t0 = Instant::now();
        let idle = Duration::from_secs(300);
        let mut budget = ServeBudget::new(t0, idle);
        // Complete lines (and writes) every 200 s keep sliding the idle
        // deadline, but the absolute lifetime never moves.
        let mut t = 0;
        while t < 800 {
            t += 200;
            budget.note_read(b"{}\n", t0 + Duration::from_secs(t));
            budget.note_write(t0 + Duration::from_secs(t));
            assert_eq!(
                budget.deadline(),
                (t0 + Duration::from_secs(t) + idle).min(t0 + SERVE_ABSOLUTE_LIFETIME),
                "at {t}s"
            );
        }
        assert_eq!(budget.deadline(), t0 + SERVE_ABSOLUTE_LIFETIME);
        // Activity after the absolute deadline does not revive it.
        budget.note_read(
            b"{}\n",
            t0 + SERVE_ABSOLUTE_LIFETIME + Duration::from_secs(10),
        );
        assert_eq!(budget.deadline(), t0 + SERVE_ABSOLUTE_LIFETIME);
    }

    #[test]
    fn read_line_limited_bounds() {
        let mut buf = Vec::new();
        let mut r = Cursor::new(b"ab\ncd".to_vec());
        assert_eq!(read_line_limited(&mut r, &mut buf).unwrap(), LineRead::Line);
        assert_eq!(buf, b"ab\n");
        assert_eq!(read_line_limited(&mut r, &mut buf).unwrap(), LineRead::Line);
        assert_eq!(buf, b"cd");
        assert_eq!(read_line_limited(&mut r, &mut buf).unwrap(), LineRead::Eof);
        let mut r = Cursor::new(vec![b'a'; MAX_LINE_BYTES * 2]);
        assert_eq!(
            read_line_limited(&mut r, &mut buf).unwrap(),
            LineRead::TooLong
        );
        assert_eq!(buf.len(), MAX_LINE_BYTES + 2);
    }
}
