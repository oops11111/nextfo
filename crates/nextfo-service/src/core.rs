//! Service-side core: one state machine per service process, driven by
//! decoded requests. Platform-independent; the real WFP / TUN work sits
//! behind [`GuardBackend`] and [`SessionBackend`].
//!
//! Rules:
//!
//! - `hello` (same protocol version) must come first on every connection.
//! - `connect` only from `idle`; `disconnect` only from `connected`.
//! - `disconnect` keeps the WFP block unless the session was started with
//!   `unlock_on_exit`.
//! - `unlock` needs the exact confirmation text (checked again here, after
//!   the decoder) and is refused while a session runs.
//! - `unlock`, a `connect` with `unlock_on_exit`, and a `disconnect` that
//!   would unlock, are only allowed for an elevated Administrators member
//!   ([`crate::authz::authorize`]); others get
//!   `forbidden_not_elevated_admin` and nothing changes.
//! - Every connect / disconnect / unlock is written to the audit sink. A
//!   sink failure never blocks a request; `status` reports it as
//!   `audit_degraded`.
//! - [`ServiceCore::on_network_change`] (debounced interface / address
//!   change or resume from sleep) asks a running session to re-detect the
//!   LAN and re-apply in one transaction. Failure keeps the previous policy;
//!   it never unlocks and never ends the session.
//! - [`ServiceCore::on_stop`] (service stop / shutdown) stops the session but
//!   never unlocks, whatever `unlock_on_exit` says. A crash runs no code at
//!   all, and the persistent WFP filters stay. Both are fail-closed.

use crate::audit::{AuditOp, AuditOutcome, AuditRecord, AuditSink, NullSink};
use crate::authz::{authorize, CallerIdentity, Op};
use crate::protocol::{
    confirm_ok, ConnectParams, ErrorCode, ProtocolError, Request, RequestLine, Response,
    ResponseLine, SessionState, StatusReport, CONFIRM_REQUIRED_MSG, PROTOCOL_VERSION,
};

/// Result of a guard unlock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnlockSummary {
    /// Filters deleted.
    pub filters_deleted: usize,
    /// Nothing was installed.
    pub was_noop: bool,
}

/// Guard operations the service needs. The real one wraps `nextfo-guard`.
pub trait GuardBackend {
    /// Reads the Nextfo WFP objects.
    fn status(&mut self) -> Result<crate::protocol::GuardSummary, String>;
    /// Removes every Nextfo WFP object.
    fn unlock(&mut self) -> Result<UnlockSummary, String>;
}

/// Why a session operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionError {
    /// Not available in this build.
    Unsupported(String),
    /// Failed. Any block that was installed stays installed.
    Failed(String),
}

/// Connect-session operations. Implementations own TUN / routes / DNS and
/// apply the guard; they must never remove the WFP block themselves.
pub trait SessionBackend {
    /// Starts a guarded session for `caller` (the pipe client; files named
    /// in `params` are opened only if the caller may use them). On error the
    /// block (if any) stays.
    fn connect(
        &mut self,
        params: &ConnectParams,
        caller: Option<&CallerIdentity>,
    ) -> Result<(), SessionError>;
    /// Stops the session and restores routes / DNS. Keeps the WFP block.
    fn disconnect(&mut self) -> Result<(), SessionError>;
    /// Network changed (debounced) or the machine resumed: re-detect the
    /// physical NIC LAN and re-apply the whole policy in one transaction
    /// (`nextfo_netwatch::LanReapplier`), first hop and TUN permit unchanged.
    /// On error the previous policy must still be installed. Default: no-op
    /// (no service-side session in this build).
    fn refresh_lan(&mut self) -> Result<LanRefresh, SessionError> {
        Ok(LanRefresh::Unchanged)
    }
}

/// What a LAN refresh did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanRefresh {
    /// Same LAN; nothing applied.
    Unchanged,
    /// New LAN applied (prefix count).
    Applied {
        /// Accepted LAN prefixes now in force.
        prefixes: usize,
    },
}

/// What [`ServiceCore::on_network_change`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetChangeReport {
    /// No session running; nothing to re-apply.
    NoSession,
    /// The session re-detected the LAN.
    Refreshed(LanRefresh),
    /// Re-detect / re-apply failed; the previous policy is still installed
    /// and the session keeps running.
    KeptPrevious(String),
}

/// Session backend that refuses `connect` with `unsupported` (M5 PR-a
/// placeholder; the Windows service uses `ServiceSession` since PR-d2, this
/// remains for tests and non-Windows builds).
#[derive(Debug, Default, Clone, Copy)]
pub struct DeferredSession;

impl SessionBackend for DeferredSession {
    fn connect(
        &mut self,
        _params: &ConnectParams,
        _caller: Option<&CallerIdentity>,
    ) -> Result<(), SessionError> {
        Err(SessionError::Unsupported(
            "service-managed connect sessions are not in this build yet; use `nextfo-cli connect --tun --guard --i-understand`".into(),
        ))
    }

    fn disconnect(&mut self) -> Result<(), SessionError> {
        Ok(())
    }
}

/// Per-pipe-client state.
#[derive(Debug, Default, Clone)]
pub struct Connection {
    hello: bool,
    caller: Option<CallerIdentity>,
}

impl Connection {
    /// A fresh connection (no `hello` yet, caller unknown).
    pub fn new() -> Self {
        Self::default()
    }

    /// A fresh connection for a known caller.
    pub fn with_caller(caller: Option<CallerIdentity>) -> Self {
        Self {
            hello: false,
            caller,
        }
    }

    /// Sets the caller once it is known (after the first read).
    pub fn set_caller(&mut self, caller: Option<CallerIdentity>) {
        self.caller = caller;
    }

    /// The caller, if its token could be read.
    pub fn caller(&self) -> Option<&CallerIdentity> {
        self.caller.as_ref()
    }

    /// Whether `hello` succeeded.
    pub fn greeted(&self) -> bool {
        self.hello
    }
}

/// A reply and whether to close the connection after sending it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// The reply line.
    pub line: ResponseLine,
    /// Close after sending.
    pub close: bool,
}

/// What [`ServiceCore::on_stop`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StopReport {
    /// A session was running and `disconnect` was called.
    pub session_stopped: bool,
    /// `disconnect` failed (the block stays either way).
    pub disconnect_error: Option<String>,
    /// Always true: a stop never unlocks.
    pub block_kept: bool,
}

/// The service-side state machine.
pub struct ServiceCore<G, S> {
    guard: G,
    session: S,
    state: SessionState,
    unlock_on_exit: bool,
    audit: Box<dyn AuditSink>,
}

impl<G, S> std::fmt::Debug for ServiceCore<G, S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ServiceCore")
            .field("state", &self.state)
            .field("unlock_on_exit", &self.unlock_on_exit)
            .finish_non_exhaustive()
    }
}

fn audit_op(req: &Request) -> Option<AuditOp> {
    match req {
        Request::Connect { .. } => Some(AuditOp::Connect),
        Request::Disconnect => Some(AuditOp::Disconnect),
        Request::Unlock { .. } => Some(AuditOp::Unlock),
        Request::Hello { .. } | Request::Status => None,
    }
}

fn audit_outcome(line: &ResponseLine) -> AuditOutcome {
    match (&line.result, &line.error) {
        (Some(Response::Connected), _) => AuditOutcome::Connected,
        (Some(Response::Disconnected { block_kept }), _) => AuditOutcome::Disconnected {
            block_kept: *block_kept,
        },
        (
            Some(Response::Unlocked {
                filters_deleted, ..
            }),
            _,
        ) => AuditOutcome::Unlocked {
            filters_deleted: *filters_deleted,
        },
        (_, Some(e)) => AuditOutcome::Error { code: e.code },
        _ => AuditOutcome::Error {
            code: ErrorCode::Failed,
        },
    }
}

impl<G: GuardBackend, S: SessionBackend> ServiceCore<G, S> {
    /// A core with no session and no audit sink.
    pub fn new(guard: G, session: S) -> Self {
        Self {
            guard,
            session,
            state: SessionState::Idle,
            unlock_on_exit: false,
            audit: Box::new(NullSink),
        }
    }

    /// Sets the audit sink.
    pub fn with_audit(mut self, sink: impl AuditSink + 'static) -> Self {
        self.audit = Box::new(sink);
        self
    }

    /// Sets an already boxed audit sink.
    pub fn with_audit_box(mut self, sink: Box<dyn AuditSink>) -> Self {
        self.audit = sink;
        self
    }

    /// Records a connect / disconnect / unlock that was rejected before it
    /// reached [`ServiceCore::handle`] (decoder errors such as a missing
    /// `confirm`).
    pub fn audit_rejected(&mut self, conn: &Connection, op: AuditOp, code: ErrorCode) {
        let sid = conn.caller().map(|c| c.sid.as_str());
        self.audit
            .record(&AuditRecord::now(sid, op, AuditOutcome::Error { code }));
    }

    /// Handles one decoded request for `conn`; connect / disconnect / unlock
    /// are audited whatever the outcome.
    pub fn handle(&mut self, conn: &mut Connection, req: RequestLine) -> Reply {
        let op = audit_op(&req.request);
        let reply = self.handle_inner(conn, req);
        if let Some(op) = op {
            let sid = conn.caller().map(|c| c.sid.as_str());
            let rec = AuditRecord::now(sid, op, audit_outcome(&reply.line));
            self.audit.record(&rec);
        }
        reply
    }

    /// Current session state.
    pub fn state(&self) -> SessionState {
        self.state
    }

    /// The guard backend (tests inspect fakes through this).
    pub fn guard(&self) -> &G {
        &self.guard
    }

    /// The session backend.
    pub fn session(&self) -> &S {
        &self.session
    }

    fn handle_inner(&mut self, conn: &mut Connection, req: RequestLine) -> Reply {
        let id = req.id;
        let ok = |r| Reply {
            line: ResponseLine::ok(id, r),
            close: false,
        };
        let err = |code, msg: String| Reply {
            line: ResponseLine::err(id, ProtocolError::new(code, msg)),
            close: false,
        };

        if req.v != PROTOCOL_VERSION {
            return Reply {
                line: ResponseLine::err(
                    id,
                    ProtocolError::new(ErrorCode::VersionMismatch, "unsupported protocol version"),
                ),
                close: true,
            };
        }

        match req.request {
            Request::Hello { version, .. } => {
                if version != PROTOCOL_VERSION {
                    return Reply {
                        line: ResponseLine::err(
                            id,
                            ProtocolError::new(
                                ErrorCode::VersionMismatch,
                                format!(
                                    "client speaks protocol version {version}; server speaks {PROTOCOL_VERSION}"
                                ),
                            ),
                        ),
                        close: true,
                    };
                }
                conn.hello = true;
                ok(Response::Hello {
                    version: PROTOCOL_VERSION,
                    server: format!("nextfo-service {}", env!("CARGO_PKG_VERSION")),
                })
            }
            _ if !conn.hello => err(ErrorCode::HelloRequired, "send hello first".into()),
            Request::Status => {
                let (guard, guard_error) = match self.guard.status() {
                    Ok(g) => (Some(g), None),
                    Err(e) => (None, Some(e)),
                };
                ok(Response::Status {
                    status: StatusReport {
                        session: self.state,
                        guard,
                        guard_error,
                        audit_degraded: self.audit.degraded(),
                    },
                })
            }
            Request::Connect { params } => {
                if self.state == SessionState::Connected {
                    return err(
                        ErrorCode::AlreadyConnected,
                        "a session is already running".into(),
                    );
                }
                let op = Op::Connect {
                    unlock_on_exit: params.unlock_on_exit,
                };
                if let Err(e) = authorize(op, conn.caller()) {
                    return err(e.code, e.message);
                }
                match self.session.connect(&params, conn.caller()) {
                    Ok(()) => {
                        self.state = SessionState::Connected;
                        self.unlock_on_exit = params.unlock_on_exit;
                        ok(Response::Connected)
                    }
                    Err(SessionError::Unsupported(m)) => err(ErrorCode::Unsupported, m),
                    Err(SessionError::Failed(m)) => err(ErrorCode::Failed, m),
                }
            }
            Request::Disconnect => {
                if self.state != SessionState::Connected {
                    return err(ErrorCode::NotConnected, "no session is running".into());
                }
                let op = Op::Disconnect {
                    unlock_effect: self.unlock_on_exit,
                };
                if let Err(e) = authorize(op, conn.caller()) {
                    return err(e.code, e.message);
                }
                match self.session.disconnect() {
                    Ok(()) => {
                        self.state = SessionState::Idle;
                        let unlock = std::mem::take(&mut self.unlock_on_exit);
                        if !unlock {
                            return ok(Response::Disconnected { block_kept: true });
                        }
                        match self.guard.unlock() {
                            Ok(_) => ok(Response::Disconnected { block_kept: false }),
                            Err(e) => err(
                                ErrorCode::Failed,
                                format!("session stopped, but unlock failed (block kept): {e}"),
                            ),
                        }
                    }
                    Err(SessionError::Unsupported(m)) => err(ErrorCode::Unsupported, m),
                    Err(SessionError::Failed(m)) => err(ErrorCode::Failed, m),
                }
            }
            Request::Unlock { confirm } => {
                if !confirm_ok(&confirm) {
                    return err(ErrorCode::ConfirmRequired, CONFIRM_REQUIRED_MSG.into());
                }
                if let Err(e) = authorize(Op::Unlock, conn.caller()) {
                    return err(e.code, e.message);
                }
                if self.state == SessionState::Connected {
                    return err(
                        ErrorCode::DisconnectFirst,
                        "a session is running; disconnect first".into(),
                    );
                }
                match self.guard.unlock() {
                    Ok(u) => ok(Response::Unlocked {
                        filters_deleted: u.filters_deleted,
                        was_noop: u.was_noop,
                    }),
                    Err(e) => err(ErrorCode::Failed, e),
                }
            }
        }
    }

    /// Debounced network change or resume: re-detect and re-apply through the
    /// session. Never unlocks, never changes the session state.
    pub fn on_network_change(&mut self) -> NetChangeReport {
        if self.state != SessionState::Connected {
            return NetChangeReport::NoSession;
        }
        match self.session.refresh_lan() {
            Ok(r) => NetChangeReport::Refreshed(r),
            Err(SessionError::Failed(m) | SessionError::Unsupported(m)) => {
                NetChangeReport::KeptPrevious(m)
            }
        }
    }

    /// Whether the audit sink reported a failure.
    pub fn audit_degraded(&self) -> bool {
        self.audit.degraded()
    }

    /// Service stop / shutdown: stop the session, keep the block. Never calls
    /// [`GuardBackend::unlock`].
    pub fn on_stop(&mut self) -> StopReport {
        let mut report = StopReport {
            session_stopped: false,
            disconnect_error: None,
            block_kept: true,
        };
        if self.state == SessionState::Connected {
            report.session_stopped = true;
            if let Err(SessionError::Failed(m) | SessionError::Unsupported(m)) =
                self.session.disconnect()
            {
                report.disconnect_error = Some(m);
            }
            self.state = SessionState::Idle;
            self.unlock_on_exit = false;
        }
        report
    }
}

#[cfg(test)]
pub(crate) mod fakes {
    use super::*;
    use crate::protocol::GuardSummary;

    #[derive(Debug, Default)]
    pub struct FakeGuard {
        pub installed: bool,
        pub unlock_calls: usize,
        pub status_calls: usize,
        pub fail_status: bool,
        pub fail_unlock: bool,
    }

    impl GuardBackend for FakeGuard {
        fn status(&mut self) -> Result<GuardSummary, String> {
            self.status_calls += 1;
            if self.fail_status {
                return Err("access denied".into());
            }
            Ok(if self.installed {
                GuardSummary {
                    provider_present: true,
                    sublayer_present: true,
                    permit_filters: 3,
                    block_filters: 2,
                }
            } else {
                GuardSummary::default()
            })
        }

        fn unlock(&mut self) -> Result<UnlockSummary, String> {
            self.unlock_calls += 1;
            if self.fail_unlock {
                return Err("wfp error".into());
            }
            let was = self.installed;
            self.installed = false;
            Ok(UnlockSummary {
                filters_deleted: if was { 5 } else { 0 },
                was_noop: !was,
            })
        }
    }

    #[derive(Debug, Default)]
    pub struct FakeSession {
        pub connects: Vec<ConnectParams>,
        pub disconnects: usize,
        pub fail_connect: bool,
        pub fail_disconnect: bool,
        /// Set by connect (the real backend installs the guard).
        pub guard_installed_by_connect: bool,
        pub refreshes: usize,
        pub fail_refresh: bool,
        /// Caller SIDs passed to connect.
        pub callers: Vec<Option<String>>,
    }

    impl SessionBackend for FakeSession {
        fn connect(
            &mut self,
            params: &ConnectParams,
            caller: Option<&CallerIdentity>,
        ) -> Result<(), SessionError> {
            self.connects.push(params.clone());
            self.callers.push(caller.map(|c| c.sid.clone()));
            if self.fail_connect {
                return Err(SessionError::Failed("sidecar did not start".into()));
            }
            self.guard_installed_by_connect = true;
            Ok(())
        }

        fn disconnect(&mut self) -> Result<(), SessionError> {
            self.disconnects += 1;
            if self.fail_disconnect {
                return Err(SessionError::Failed("route restore failed".into()));
            }
            Ok(())
        }

        fn refresh_lan(&mut self) -> Result<LanRefresh, SessionError> {
            self.refreshes += 1;
            if self.fail_refresh {
                return Err(SessionError::Failed(
                    "re-apply failed; previous policy kept".into(),
                ));
            }
            Ok(LanRefresh::Applied { prefixes: 1 })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fakes::{FakeGuard, FakeSession};
    use super::*;
    use crate::audit::{contains_ip_like, MemorySink};
    use crate::authz::fakes::{elevated_admin, filtered_admin, standard_user};
    use crate::protocol::{GuardSummary, UNLOCK_CONFIRM};

    type Core = ServiceCore<FakeGuard, FakeSession>;

    fn core_with_block() -> Core {
        ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            FakeSession::default(),
        )
    }

    fn params(unlock_on_exit: bool) -> ConnectParams {
        ConnectParams {
            exit_file: r"C:\nextfo\exit.yaml".into(),
            sub_file: None,
            front_id: None,
            front_name: None,
            unlock_on_exit,
            clash_bin: None,
            wintun_dll: None,
        }
    }

    fn send(core: &mut Core, conn: &mut Connection, r: Request) -> Reply {
        core.handle(conn, RequestLine::new(1, r))
    }

    fn hello(core: &mut Core) -> Connection {
        hello_as(core, Some(elevated_admin()))
    }

    fn hello_as(core: &mut Core, caller: Option<CallerIdentity>) -> Connection {
        let mut conn = Connection::with_caller(caller);
        let r = send(
            core,
            &mut conn,
            Request::Hello {
                version: PROTOCOL_VERSION,
                client: "test".into(),
            },
        );
        assert!(r.line.result.is_some(), "{r:?}");
        assert!(conn.greeted());
        conn
    }

    fn code(r: &Reply) -> ErrorCode {
        r.line.error.as_ref().expect("error reply").code
    }

    fn unlock() -> Request {
        Request::Unlock {
            confirm: UNLOCK_CONFIRM.into(),
        }
    }

    #[test]
    fn connect_passes_the_pipe_caller_to_the_session() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        let r = send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(false),
            },
        );
        assert!(r.line.result.is_some(), "{r:?}");
        assert_eq!(core.session().callers, vec![Some(elevated_admin().sid)]);
    }

    #[test]
    fn hello_is_required_first() {
        let mut core = core_with_block();
        let mut conn = Connection::new();
        for r in [
            Request::Status,
            Request::Connect {
                params: params(false),
            },
            Request::Disconnect,
            unlock(),
        ] {
            let reply = send(&mut core, &mut conn, r);
            assert_eq!(code(&reply), ErrorCode::HelloRequired);
            assert!(!reply.close);
        }
        assert_eq!(core.guard().unlock_calls, 0);
        assert_eq!(core.guard().status_calls, 0);
        assert!(core.session().connects.is_empty());
    }

    #[test]
    fn hello_with_other_version_closes() {
        let mut core = core_with_block();
        let mut conn = Connection::new();
        let r = send(
            &mut core,
            &mut conn,
            Request::Hello {
                version: 99,
                client: "x".into(),
            },
        );
        assert_eq!(code(&r), ErrorCode::VersionMismatch);
        assert!(r.close);
        assert!(!conn.greeted());
    }

    #[test]
    fn hello_is_per_connection() {
        let mut core = core_with_block();
        let _a = hello(&mut core);
        let mut b = Connection::new();
        assert_eq!(
            code(&send(&mut core, &mut b, Request::Status)),
            ErrorCode::HelloRequired
        );
    }

    #[test]
    fn status_reports_session_and_guard() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        let r = send(&mut core, &mut conn, Request::Status);
        match r.line.result {
            Some(Response::Status { status }) => {
                assert_eq!(status.session, SessionState::Idle);
                assert_eq!(status.guard.map(|g| g.block_filters), Some(2));
                assert_eq!(status.guard_error, None);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn status_survives_guard_read_error() {
        let mut core = ServiceCore::new(
            FakeGuard {
                fail_status: true,
                ..Default::default()
            },
            FakeSession::default(),
        );
        let mut conn = hello(&mut core);
        match send(&mut core, &mut conn, Request::Status).line.result {
            Some(Response::Status { status }) => {
                assert_eq!(status.guard, None);
                assert!(status.guard_error.is_some());
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn connect_then_disconnect_keeps_block() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        let r = send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(false),
            },
        );
        assert_eq!(r.line.result, Some(Response::Connected));
        assert_eq!(core.state(), SessionState::Connected);
        assert_eq!(
            code(&send(
                &mut core,
                &mut conn,
                Request::Connect {
                    params: params(false)
                }
            )),
            ErrorCode::AlreadyConnected
        );
        let r = send(&mut core, &mut conn, Request::Disconnect);
        assert_eq!(
            r.line.result,
            Some(Response::Disconnected { block_kept: true })
        );
        assert_eq!(core.state(), SessionState::Idle);
        assert_eq!(core.session().disconnects, 1);
        assert_eq!(core.guard().unlock_calls, 0);
        assert!(core.guard().installed);
    }

    #[test]
    fn disconnect_with_unlock_on_exit_unlocks() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(true),
            },
        );
        let r = send(&mut core, &mut conn, Request::Disconnect);
        assert_eq!(
            r.line.result,
            Some(Response::Disconnected { block_kept: false })
        );
        assert_eq!(core.guard().unlock_calls, 1);
        // unlock_on_exit is per session.
        send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(false),
            },
        );
        send(&mut core, &mut conn, Request::Disconnect);
        assert_eq!(core.guard().unlock_calls, 1);
    }

    #[test]
    fn disconnect_unlock_failure_reports_block_kept() {
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                fail_unlock: true,
                ..Default::default()
            },
            FakeSession::default(),
        );
        let mut conn = hello(&mut core);
        send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(true),
            },
        );
        let r = send(&mut core, &mut conn, Request::Disconnect);
        assert_eq!(code(&r), ErrorCode::Failed);
        assert!(r.line.error.unwrap().message.contains("block kept"));
        assert_eq!(core.state(), SessionState::Idle);
    }

    #[test]
    fn disconnect_when_idle_is_rejected() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        assert_eq!(
            code(&send(&mut core, &mut conn, Request::Disconnect)),
            ErrorCode::NotConnected
        );
        assert_eq!(core.session().disconnects, 0);
    }

    #[test]
    fn failed_connect_stays_idle_and_does_not_unlock() {
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            FakeSession {
                fail_connect: true,
                ..Default::default()
            },
        );
        let mut conn = hello(&mut core);
        let r = send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(true),
            },
        );
        assert_eq!(code(&r), ErrorCode::Failed);
        assert_eq!(core.state(), SessionState::Idle);
        assert_eq!(core.guard().unlock_calls, 0);
    }

    #[test]
    fn failed_disconnect_stays_connected() {
        let mut core = ServiceCore::new(
            FakeGuard::default(),
            FakeSession {
                fail_disconnect: true,
                ..Default::default()
            },
        );
        let mut conn = hello(&mut core);
        send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(true),
            },
        );
        assert_eq!(
            code(&send(&mut core, &mut conn, Request::Disconnect)),
            ErrorCode::Failed
        );
        assert_eq!(core.state(), SessionState::Connected);
        assert_eq!(core.guard().unlock_calls, 0);
    }

    #[test]
    fn deferred_session_refuses_connect() {
        let mut core = ServiceCore::new(FakeGuard::default(), DeferredSession);
        let mut conn = Connection::new();
        core.handle(
            &mut conn,
            RequestLine::new(
                1,
                Request::Hello {
                    version: PROTOCOL_VERSION,
                    client: "t".into(),
                },
            ),
        );
        let r = core.handle(
            &mut conn,
            RequestLine::new(
                2,
                Request::Connect {
                    params: params(false),
                },
            ),
        );
        assert_eq!(r.line.error.unwrap().code, ErrorCode::Unsupported);
        assert_eq!(core.state(), SessionState::Idle);
    }

    #[test]
    fn unlock_requires_confirm_even_past_the_decoder() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        for c in ["", "yes", "i-understand"] {
            let r = send(&mut core, &mut conn, Request::Unlock { confirm: c.into() });
            assert_eq!(code(&r), ErrorCode::ConfirmRequired);
        }
        assert_eq!(core.guard().unlock_calls, 0);
        assert!(core.guard().installed);
    }

    #[test]
    fn unlock_refused_while_connected() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(false),
            },
        );
        assert_eq!(
            code(&send(&mut core, &mut conn, unlock())),
            ErrorCode::DisconnectFirst
        );
        assert_eq!(core.guard().unlock_calls, 0);
    }

    #[test]
    fn unlock_with_confirm_removes_block_and_is_idempotent() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        assert_eq!(
            send(&mut core, &mut conn, unlock()).line.result,
            Some(Response::Unlocked {
                filters_deleted: 5,
                was_noop: false
            })
        );
        assert_eq!(
            send(&mut core, &mut conn, unlock()).line.result,
            Some(Response::Unlocked {
                filters_deleted: 0,
                was_noop: true
            })
        );
        match send(&mut core, &mut conn, Request::Status).line.result {
            Some(Response::Status { status }) => {
                assert_eq!(status.guard, Some(GuardSummary::default()))
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn unlock_failure_is_reported() {
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                fail_unlock: true,
                ..Default::default()
            },
            FakeSession::default(),
        );
        let mut conn = hello(&mut core);
        assert_eq!(
            code(&send(&mut core, &mut conn, unlock())),
            ErrorCode::Failed
        );
    }

    #[test]
    fn stop_never_unlocks_even_with_unlock_on_exit() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(true),
            },
        );
        let report = core.on_stop();
        assert_eq!(
            report,
            StopReport {
                session_stopped: true,
                disconnect_error: None,
                block_kept: true
            }
        );
        assert_eq!(core.session().disconnects, 1);
        assert_eq!(core.guard().unlock_calls, 0);
        assert!(core.guard().installed);
        assert_eq!(core.state(), SessionState::Idle);
    }

    #[test]
    fn stop_when_idle_touches_nothing() {
        let mut core = core_with_block();
        let report = core.on_stop();
        assert!(!report.session_stopped);
        assert!(report.block_kept);
        assert_eq!(core.session().disconnects, 0);
        assert_eq!(core.guard().unlock_calls, 0);
    }

    #[test]
    fn stop_with_failed_disconnect_still_keeps_block() {
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            FakeSession {
                fail_disconnect: true,
                ..Default::default()
            },
        );
        let mut conn = hello(&mut core);
        send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(true),
            },
        );
        let report = core.on_stop();
        assert!(report.disconnect_error.is_some());
        assert!(report.block_kept);
        assert_eq!(core.guard().unlock_calls, 0);
    }

    #[test]
    fn reply_echoes_request_id() {
        let mut core = core_with_block();
        let mut conn = Connection::new();
        let r = core.handle(&mut conn, RequestLine::new(42, Request::Status));
        assert_eq!(r.line.id, 42);
    }

    #[test]
    fn unlock_forbidden_for_non_elevated_callers() {
        for caller in [None, Some(standard_user()), Some(filtered_admin())] {
            let mut core = core_with_block();
            let mut conn = hello_as(&mut core, caller.clone());
            let r = send(&mut core, &mut conn, unlock());
            assert_eq!(code(&r), ErrorCode::ForbiddenNotElevatedAdmin, "{caller:?}");
            assert_eq!(core.guard().unlock_calls, 0);
            assert!(core.guard().installed);
        }
    }

    #[test]
    fn status_and_connect_allowed_for_standard_user() {
        let mut core = core_with_block();
        let mut conn = hello_as(&mut core, Some(standard_user()));
        assert!(send(&mut core, &mut conn, Request::Status)
            .line
            .result
            .is_some());
        let r = send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(false),
            },
        );
        assert_eq!(r.line.result, Some(Response::Connected));
        // Plain disconnect (no unlock effect) is allowed too.
        assert_eq!(
            send(&mut core, &mut conn, Request::Disconnect).line.result,
            Some(Response::Disconnected { block_kept: true })
        );
    }

    #[test]
    fn disconnect_with_unlock_effect_needs_elevated_admin() {
        let mut core = core_with_block();
        let mut admin = hello(&mut core);
        send(
            &mut core,
            &mut admin,
            Request::Connect {
                params: params(true),
            },
        );
        let mut user = hello_as(&mut core, Some(standard_user()));
        let r = send(&mut core, &mut user, Request::Disconnect);
        assert_eq!(code(&r), ErrorCode::ForbiddenNotElevatedAdmin);
        // Nothing changed: still connected, session not stopped, no unlock.
        assert_eq!(core.state(), SessionState::Connected);
        assert_eq!(core.session().disconnects, 0);
        assert_eq!(core.guard().unlock_calls, 0);
        // The elevated admin may.
        assert_eq!(
            send(&mut core, &mut admin, Request::Disconnect).line.result,
            Some(Response::Disconnected { block_kept: false })
        );
        assert_eq!(core.guard().unlock_calls, 1);
    }

    #[test]
    fn connect_with_unlock_on_exit_needs_elevated_admin() {
        for caller in [None, Some(standard_user()), Some(filtered_admin())] {
            let mut core = core_with_block();
            let mut conn = hello_as(&mut core, caller.clone());
            let r = send(
                &mut core,
                &mut conn,
                Request::Connect {
                    params: params(true),
                },
            );
            assert_eq!(code(&r), ErrorCode::ForbiddenNotElevatedAdmin, "{caller:?}");
            // Refused before the session backend was touched.
            assert!(core.session().connects.is_empty());
            assert_eq!(core.state(), SessionState::Idle);
            // The same caller may start a keep-block session.
            let r = send(
                &mut core,
                &mut conn,
                Request::Connect {
                    params: params(false),
                },
            );
            assert_eq!(r.line.result, Some(Response::Connected), "{caller:?}");
        }
        let mut core = core_with_block();
        let mut admin = hello(&mut core);
        let r = send(
            &mut core,
            &mut admin,
            Request::Connect {
                params: params(true),
            },
        );
        assert_eq!(r.line.result, Some(Response::Connected));
    }

    #[test]
    fn forbidden_unlock_session_connect_is_audited() {
        let sink = MemorySink::default();
        let mut core = core_with_block().with_audit(sink.clone());
        let mut user = hello_as(&mut core, Some(standard_user()));
        send(
            &mut core,
            &mut user,
            Request::Connect {
                params: params(true),
            },
        );
        let recs = sink.records();
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].op, AuditOp::Connect);
        assert_eq!(
            recs[0].outcome,
            AuditOutcome::Error {
                code: ErrorCode::ForbiddenNotElevatedAdmin
            }
        );
    }

    // ---------- network change ----------

    #[test]
    fn network_change_without_session_does_nothing() {
        let mut core = core_with_block();
        assert_eq!(core.on_network_change(), NetChangeReport::NoSession);
        assert_eq!(core.session().refreshes, 0);
        assert_eq!(core.guard().unlock_calls, 0);
    }

    #[test]
    fn network_change_refreshes_running_session() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(false),
            },
        );
        assert_eq!(
            core.on_network_change(),
            NetChangeReport::Refreshed(LanRefresh::Applied { prefixes: 1 })
        );
        assert_eq!(core.session().refreshes, 1);
        assert_eq!(core.state(), SessionState::Connected);
    }

    #[test]
    fn failed_refresh_keeps_previous_never_unlocks_even_with_unlock_on_exit() {
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            FakeSession {
                fail_refresh: true,
                ..Default::default()
            },
        );
        let mut conn = hello(&mut core);
        send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(true),
            },
        );
        let r = core.on_network_change();
        assert!(matches!(r, NetChangeReport::KeptPrevious(_)), "{r:?}");
        assert_eq!(core.state(), SessionState::Connected);
        assert_eq!(core.session().disconnects, 0);
        assert_eq!(core.guard().unlock_calls, 0);
        assert!(core.guard().installed);
    }

    #[test]
    fn deferred_session_refresh_is_a_noop() {
        let mut s = DeferredSession;
        assert_eq!(s.refresh_lan(), Ok(LanRefresh::Unchanged));
    }

    // ---------- audit_degraded ----------

    #[test]
    fn status_reports_audit_degraded_and_requests_still_succeed() {
        let sink = MemorySink::default();
        let mut core = core_with_block().with_audit(sink.clone());
        let mut conn = hello(&mut core);
        let status =
            |core: &mut Core, conn: &mut Connection| match send(core, conn, Request::Status)
                .line
                .result
            {
                Some(Response::Status { status }) => status,
                other => panic!("{other:?}"),
            };
        assert!(!status(&mut core, &mut conn).audit_degraded);
        sink.set_failing(true);
        let r = send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(false),
            },
        );
        assert_eq!(r.line.result, Some(Response::Connected));
        assert!(status(&mut core, &mut conn).audit_degraded);
        assert!(core.audit_degraded());
        assert_eq!(
            send(&mut core, &mut conn, Request::Disconnect).line.result,
            Some(Response::Disconnected { block_kept: true })
        );
    }

    #[test]
    fn every_state_change_request_is_audited() {
        let sink = MemorySink::default();
        let mut core = core_with_block().with_audit(sink.clone());
        let mut user = hello_as(&mut core, Some(standard_user()));
        send(&mut core, &mut user, Request::Status);
        send(&mut core, &mut user, unlock());
        send(
            &mut core,
            &mut user,
            Request::Connect {
                params: params(false),
            },
        );
        send(&mut core, &mut user, Request::Disconnect);
        let mut admin = hello(&mut core);
        send(&mut core, &mut admin, unlock());
        let mut anon = Connection::new();
        send(&mut core, &mut anon, Request::Disconnect);

        let recs = sink.records();
        let summary: Vec<(String, AuditOp, AuditOutcome)> = recs
            .iter()
            .map(|r| (r.sid.clone(), r.op, r.outcome))
            .collect();
        let user_sid = standard_user().sid;
        let admin_sid = elevated_admin().sid;
        assert_eq!(
            summary,
            vec![
                (
                    user_sid.clone(),
                    AuditOp::Unlock,
                    AuditOutcome::Error {
                        code: ErrorCode::ForbiddenNotElevatedAdmin
                    }
                ),
                (user_sid.clone(), AuditOp::Connect, AuditOutcome::Connected),
                (
                    user_sid,
                    AuditOp::Disconnect,
                    AuditOutcome::Disconnected { block_kept: true }
                ),
                (
                    admin_sid,
                    AuditOp::Unlock,
                    AuditOutcome::Unlocked { filters_deleted: 5 }
                ),
                (
                    "unknown".to_string(),
                    AuditOp::Disconnect,
                    AuditOutcome::Error {
                        code: ErrorCode::HelloRequired
                    }
                ),
            ]
        );
        assert!(recs.iter().all(|r| r.ts.ends_with('Z')));
    }

    #[test]
    fn audit_never_contains_request_payload() {
        let sink = MemorySink::default();
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            FakeSession {
                fail_connect: true,
                ..Default::default()
            },
        )
        .with_audit(sink.clone());
        let mut conn = hello(&mut core);
        let payload = ConnectParams {
            exit_file: r"C:\\203.0.113.7\share\landing-example.com.yaml".into(),
            sub_file: Some(r"\\2001:db8::7\sub\nodes.yaml".into()),
            front_id: Some("0123456789abcdef0123456789abcdef".into()),
            front_name: Some("front 203.0.113.23 example.com".into()),
            unlock_on_exit: true,
            clash_bin: None,
            wintun_dll: None,
        };
        send(&mut core, &mut conn, Request::Connect { params: payload });
        let text: String = sink.records().iter().map(|r| r.to_line()).collect();
        assert!(!text.is_empty());
        assert!(!contains_ip_like(&text), "{text}");
        for needle in [
            "example.com",
            "landing",
            "nodes",
            "front",
            "0123456789abcdef",
            "yaml",
        ] {
            assert!(!text.contains(needle), "{needle} leaked: {text}");
        }
    }
}
