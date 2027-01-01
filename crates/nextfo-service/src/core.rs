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
//! - Protocol v2 (M5 PR-e1): `retry` reconnects (from `idle`) with the
//!   parameters of the last authorized `connect`, files read again as the
//!   retrying caller, and is authorized like that `connect`
//!   (`unlock_on_exit = true` needs an elevated admin). `import_landing`,
//!   `check` and `open_log_dir` are open to the interactive user. All four
//!   are audited (enums only).
//! - `status` carries the resident [`UiState`] and a `revision` that grows on
//!   every session / block change; UIs poll it (see `docs/policy/m5-service.md`).

use crate::audit::{AuditOp, AuditOutcome, AuditRecord, AuditSink, NullSink};
use crate::authz::{authorize, sanitize_sid, CallerIdentity, Op};
use crate::diagnostics as d;
use crate::exit_list::{ExitId, ExitList};
use crate::policy::{policy, Gate, Precondition};
#[cfg(test)]
use crate::protocol::request_mutates;
use crate::protocol::FrontHealth;
use nextfo_session::plan::SourceRevision;
/// Opaque references, never caller-supplied addresses.
pub enum PortTarget {
    Front(crate::protocol::front_quality::QualityFrontRef),
    Exit(ExitId),
}
#[path = "front_check.rs"]
mod front_check;
#[path = "front_observations.rs"]
mod front_observations;
#[path = "front_watch.rs"]
mod front_watch;
#[cfg(any(windows, test))]
#[path = "process_supervisor.rs"]
mod process_supervisor;
use crate::protocol::{
    confirm_ok, version_accepted, BlockReason, CheckReport, ConnectParams, CountryCode,
    EgressCheck, ErrorCode, ExitInfo, FirstHopCheck, FrontEntry, GuardCheck, GuardSummary,
    LandingSummary, ProtocolError, Request, RequestLine, Response, ResponseLine, SecretUrl,
    ServiceCheck, SessionState, StatusReport, UiState, CONFIRM_REQUIRED_MSG, PROTOCOL_VERSION,
};

/// Counts from a subscription update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubscriptionSummary {
    /// Fronts usable for connect.
    pub usable_fronts: usize,
    /// Skipped entries.
    pub skipped: usize,
}

/// Result of `list_fronts`: display names, opaque ids and protocols only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontList {
    /// Usable fronts, in subscription order (capped).
    pub fronts: Vec<FrontEntry>,
    /// Skipped entries.
    pub skipped: usize,
    /// Usable fronts not listed because of the cap.
    pub unlisted: usize,
}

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
    /// Returns a verified v2 summary. Native implementations must reject
    /// incomplete policies before discarding the identity of each rule.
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
    /// Reparse only the authenticated user's stored copy. Absence and errors differ.
    fn saved_landing(
        &mut self,
        _caller: &CallerIdentity,
    ) -> Result<Option<LandingSummary>, SessionError> {
        Err(SessionError::Unsupported(
            "saved landing unavailable".into(),
        ))
    }
    /// Caller-provided references never supply a host or port. Recheck WFP
    /// via the callback while the service's serialized owner is held.
    fn check_front_port(
        &mut self,
        _caller: &CallerIdentity,
        _id: &PortTarget,
        _clean: &mut dyn FnMut() -> bool,
        _ms: &mut Option<u32>,
    ) -> crate::protocol::FrontCheckResult {
        crate::protocol::FrontCheckResult::Unavailable
    }
    /// Invalidate old observations; stamp only future captures. Never relabel
    /// previously recorded readiness as a fresh observation. No system I/O.
    fn set_diagnostic_generation(&mut self, _stamp: Option<d::SnapshotStamp>) {}
    fn set_observation_context(&mut self, context: d::ObservationContext) {
        self.set_diagnostic_generation(context.stamp);
    }
    fn fatal_tun_evidence(&self) -> Option<crate::audit::TunEvidence> {
        None
    }
    /// Refresh callbacks only check plan invalidation. Status ticks also probe health.
    fn supervision_failure(&mut self, _refresh_only: bool) -> Option<d::DiagnosticFailure> {
        None
    }
    /// No fetch, reconnect, restore or WFP changes. Missing sources are unknown.
    fn passive_observation(&mut self) -> d::BackendObservation {
        d::BackendObservation::default()
    }
    /// Frozen inputs of the last successful start, kept through a replacement.
    fn watch_revision(&self) -> Option<SourceRevision> {
        None
    }
    /// Compare both local source files for the caller without fetching.
    fn sources_match(
        &mut self,
        _caller: Option<&CallerIdentity>,
        _revision: &SourceRevision,
    ) -> bool {
        false
    }
    fn watch_sources_current(&mut self, caller: Option<&CallerIdentity>) -> bool {
        self.watch_revision()
            .is_some_and(|r| self.sources_match(caller, &r))
    }
    /// Full guarded start, additionally tied to the previous source digests.
    fn connect_replacement(
        &mut self,
        _params: &ConnectParams,
        _caller: Option<&CallerIdentity>,
    ) -> Result<(), SessionError> {
        Err(SessionError::Unsupported(
            "automatic front replacement unavailable".into(),
        ))
    }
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
    /// The backend retains failed recovery resources, not a usable session.
    /// Read-only snapshots may expose Idle without dropping the owner.
    fn cleanup_pending(&self) -> bool {
        false
    }
    /// Network changed (debounced) or the machine resumed: re-detect the
    /// physical NIC LAN and re-apply the whole policy in one transaction
    /// (`nextfo_netwatch::LanReapplier`), first hop and TUN permit unchanged.
    /// On error the previous policy must still be installed. Default: no-op
    /// (no service-side session in this build).
    fn refresh_lan(&mut self) -> Result<LanRefresh, SessionError> {
        Ok(LanRefresh::Unchanged)
    }
    /// Validates the caller's exit file at `path` (opened as the caller,
    /// with the usual owner / reparse checks) and stores a copy in the
    /// caller's protected config. It must be an exit file, never a
    /// subscription. Default: unsupported.
    fn import_landing(
        &mut self,
        _path: &str,
        _caller: Option<&CallerIdentity>,
    ) -> Result<LandingSummary, SessionError> {
        Err(SessionError::Unsupported(
            "landing import is not available in this build".into(),
        ))
    }
    /// First-hop state for `check`. Default: unknown.
    fn first_hop_check(&mut self, _connected: bool) -> FirstHopCheck {
        FirstHopCheck::Unknown
    }
    fn import_subscription(
        &mut self,
        _path: &str,
        _caller: Option<&CallerIdentity>,
    ) -> Result<SubscriptionSummary, SessionError> {
        Err(SessionError::Unsupported(
            "local subscription import unavailable".into(),
        ))
    }
    /// Fetches the caller's front subscription (`url`, or the stored one),
    /// validates it as a subscription and stores it. Error texts never
    /// contain the URL. Called only when a path out exists (see
    /// [`ServiceCore`]). Default: unsupported.
    fn update_subscription(
        &mut self,
        _url: Option<&SecretUrl>,
        _caller: Option<&CallerIdentity>,
    ) -> Result<SubscriptionSummary, SessionError> {
        Err(SessionError::Unsupported(
            "subscription update is not available in this build".into(),
        ))
    }
    /// Whether the running session's landing carries a `check_url`
    /// (P0-3). `None` when no session runs or the backend does not know.
    /// Default: unknown.
    fn check_url_present(&self) -> Option<bool> {
        None
    }
    /// Egress probe through the running session's tunnel. Called only while
    /// the session runs behind the Nextfo block. Default: not available.
    fn egress_probe(&mut self) -> (EgressCheck, Option<CountryCode>) {
        (EgressCheck::NotAvailable, None)
    }
    /// Lists the usable fronts of the caller's stored subscription copy
    /// (read-only, local; no network). Entries carry no address, port,
    /// secret or URL. Default: unsupported.
    fn select_route(
        &mut self,
        _caller: Option<&CallerIdentity>,
        _id: &str,
    ) -> Result<(), SessionError> {
        Err(SessionError::Unsupported(
            "route selection unavailable".into(),
        ))
    }
    fn import_routes(
        &mut self,
        _caller: Option<&CallerIdentity>,
        _bytes: &[u8],
    ) -> Result<SubscriptionSummary, SessionError> {
        Err(SessionError::Unsupported("route import unavailable".into()))
    }
    fn list_fronts(&mut self, _caller: Option<&CallerIdentity>) -> Result<FrontList, SessionError> {
        Err(SessionError::Unsupported(
            "front listing is not available in this build".into(),
        ))
    }
    /// The caller's exit list and the active entry. Default: unsupported.
    fn list_exits(
        &mut self,
        _caller: Option<&CallerIdentity>,
    ) -> Result<(ExitList, Option<ExitId>), SessionError> {
        Err(SessionError::Unsupported(
            "exit listing is not available in this build".into(),
        ))
    }
    /// Adds a subscription's usable nodes as exits. Default: unsupported.
    fn import_exits(
        &mut self,
        _path: Option<&str>,
        _url: Option<&SecretUrl>,
        _caller: Option<&CallerIdentity>,
    ) -> Result<(), SessionError> {
        Err(SessionError::Unsupported(
            "exit import is not available in this build".into(),
        ))
    }
    /// Parse in-memory subscription data, never a path or URL.
    fn import_exit_content(
        &mut self,
        _bytes: &[u8],
        _caller: Option<&CallerIdentity>,
    ) -> Result<(), SessionError> {
        Err(SessionError::Unsupported(
            "exit content import unavailable".into(),
        ))
    }
    /// Removes an exit that is not in use. Default: unsupported.
    fn remove_exit(
        &mut self,
        _caller: Option<&CallerIdentity>,
        _id: ExitId,
    ) -> Result<(), SessionError> {
        Err(SessionError::Unsupported(
            "exit removal is not available in this build".into(),
        ))
    }
    /// Makes a listed exit active for the next `connect`. Default:
    /// unsupported.
    fn select_exit(
        &mut self,
        _caller: Option<&CallerIdentity>,
        _id: ExitId,
    ) -> Result<(), SessionError> {
        Err(SessionError::Unsupported(
            "exit selection is not available in this build".into(),
        ))
    }
}

/// The list as the client sees it: metadata only.
fn exits_response(list: &ExitList, active: Option<ExitId>) -> Response {
    let exits = list
        .entries()
        .iter()
        .map(|e| ExitInfo {
            id: e.id.to_string(),
            kind: e.kind,
            name: e.name.clone(),
            protocol: e.protocol.clone(),
            country: e.country,
        })
        .collect();
    Response::Exits {
        exits,
        selected: active.map(|id| id.to_string()),
    }
}

/// Derives the resident UI state (pure; see [`UiState`]).
pub fn derive_ui_state(
    connecting: bool,
    session: SessionState,
    guard: Result<&GuardSummary, ()>,
    recorded: Option<BlockReason>,
) -> UiState {
    if connecting {
        return UiState::Connecting;
    }
    match guard {
        Err(()) => UiState::Blocked {
            reason: BlockReason::GuardUnreadable,
        },
        Ok(g) if g.blocking_shape() => match session {
            SessionState::Connected => UiState::Protected,
            SessionState::Idle => UiState::Blocked {
                reason: recorded.unwrap_or(BlockReason::FoundAtStartup),
            },
        },
        Ok(g) if g.is_clean() => UiState::Unprotected,
        Ok(_) => UiState::Blocked {
            reason: BlockReason::GuardUnreadable,
        },
    }
}

/// Guard enum for `check`.
pub fn guard_check(guard: Result<&GuardSummary, ()>) -> GuardCheck {
    match guard {
        Err(()) => GuardCheck::Unreadable,
        Ok(g) if g.blocking_shape() => GuardCheck::Blocking,
        Ok(g) if g.is_clean() => GuardCheck::Clean,
        Ok(_) => GuardCheck::Partial,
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
    legacy_hello: bool,
    caller: Option<CallerIdentity>,
}

impl Connection {
    pub(crate) fn permits_passive(&self, req: &RequestLine) -> bool {
        let rules = policy(&req.request);
        version_accepted(req.v)
            && !(self.legacy_hello && rules.refused_after_legacy_hello)
            && !(req.v < PROTOCOL_VERSION && rules.refused_below_v2)
            && match rules.gate {
                Gate::Central(op, crate::policy::Precondition::None) => {
                    authorize(op, self.caller()).is_ok()
                }
                _ => matches!(req.request, Request::Status),
            }
    }
    pub(crate) fn can_interrupt(&self, req: &RequestLine) -> bool {
        self.hello
            && !self.legacy_hello
            && req.v == PROTOCOL_VERSION
            && matches!(&req.request,Request::ReleaseProtection{confirm} if confirm_ok(confirm))
            && authorize(Op::Unlock, self.caller()).is_ok()
    }
    pub(crate) fn fast_hello(&mut self, req: &RequestLine) -> Reply {
        let id = req.id;
        let Request::Hello { version, .. } = &req.request else {
            unreachable!()
        };
        let version = *version;
        if !version_accepted(req.v) || !version_accepted(version) {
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
        self.hello = true;
        self.legacy_hello |= req.v < PROTOCOL_VERSION || version < PROTOCOL_VERSION;
        Reply {
            line: ResponseLine::ok(
                id,
                Response::Hello {
                    version: PROTOCOL_VERSION,
                    server: format!("nextfo-service {}", env!("CARGO_PKG_VERSION")),
                },
            ),
            close: false,
        }
    }

    /// A fresh connection (no `hello` yet, caller unknown).
    pub fn new() -> Self {
        Self::default()
    }

    /// A fresh connection for a known caller.
    pub fn with_caller(caller: Option<CallerIdentity>) -> Self {
        Self {
            hello: false,
            legacy_hello: false,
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

/// Who started the current session (P1-16). `Unknown` is distinct from
/// `None`: a session started by a caller whose identity could not be
/// read (or whose SID was not well-formed) must not become
/// disconnectable / retryable by anybody.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SessionOwner {
    /// No session owner recorded (no session, or the session ended).
    None,
    /// Well-formed SID of the caller that started the session.
    Known(String),
    /// The session was started by an unknown caller. Only an elevated
    /// administrator may disconnect / retry it. Trade-off: the standard
    /// user who started it cannot disconnect it themselves if their
    /// identity was unreadable at connect time; they must elevate (or
    /// stop the service, which keeps the block). Fail-closed wins over
    /// convenience here, and on the production pipe an unreadable
    /// identity already refuses the connection (S-10), so this state is
    /// defense in depth for other transports.
    Unknown,
}

/// The service-side state machine.
pub struct ServiceCore<G, S> {
    // Outlives the last MSI request and SCM stop budget. A failed MSI cannot
    // leave a permanently fenced running service.
    uninstall_until: Option<std::time::Instant>,
    guard: G,
    session: S,
    state: SessionState,
    unlock_on_exit: bool,
    /// Owner of the current session; see [`SessionOwner`].
    session_owner: SessionOwner,
    // Only a failed automatic stop can schedule follow-up work.
    restore_retry: Option<(std::time::Instant, u8)>,
    watch: front_watch::Window,
    fronts: front_observations::History,
    last_port_check: Option<std::time::Instant>,
    audit: Box<dyn AuditSink>,
    /// Parameters of the last authorized connect / retry attempt.
    last_params: Option<ConnectParams>,
    /// A connect / retry is running (see [`UiState::Connecting`]).
    connecting: bool,
    /// Grows on every session / block change.
    revision: u64,
    /// Why the block is installed without a session, when known.
    block_reason: Option<BlockReason>,
    /// The audit log directory, when logging is enabled.
    log_dir: Option<String>,
    instance: Option<d::InstanceId>,
    observation_context: d::ObservationContext,
    generation: u64,
    generation_exhausted: bool,
    diagnostic_failure: Option<d::DiagnosticFailure>,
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
    policy(req).audit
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
        (Some(Response::Imported { landing }), _) => AuditOutcome::Imported {
            connect_ready: landing.connect_ready,
        },
        (
            Some(
                Response::Check { .. }
                | Response::FrontChecked { .. }
                | Response::SavedLanding { .. },
            ),
            _,
        ) => AuditOutcome::Checked,
        (Some(Response::FrontWatch { state, .. }), _) => AuditOutcome::FrontWatch { state: *state },
        (Some(Response::SubscriptionUpdated { usable_fronts, .. }), _) => {
            AuditOutcome::SubscriptionUpdated {
                usable_fronts: *usable_fronts,
            }
        }
        (Some(Response::LogDir { .. }), _) => AuditOutcome::LogDirReturned,
        (Some(Response::FrontObservations { entries }), _) => AuditOutcome::FrontsListed {
            count: entries.len(),
        },
        (Some(Response::Fronts { fronts, .. }), _) => AuditOutcome::FrontsListed {
            count: fronts.len(),
        },
        (Some(Response::Exits { exits, .. }), _) => {
            AuditOutcome::ExitsListed { count: exits.len() }
        }
        (_, Some(e)) => AuditOutcome::Error { code: e.code },
        _ => AuditOutcome::Error {
            code: ErrorCode::Failed,
        },
    }
}

impl<G: GuardBackend, S: SessionBackend> ServiceCore<G, S> {
    /// A core with no session and no audit sink.
    pub fn new(guard: G, session: S) -> Self {
        Self::new_with_instance(guard, session, None)
    }
    pub fn new_with_instance(guard: G, session: S, instance: Option<d::InstanceId>) -> Self {
        // Only elevated administrators may retry cleanup after owner loss.
        let session_owner = if session.cleanup_pending() {
            SessionOwner::Unknown
        } else {
            SessionOwner::None
        };
        let mut core = Self {
            uninstall_until: None,
            guard,
            session,
            state: SessionState::Idle,
            unlock_on_exit: false,
            session_owner,
            restore_retry: None,
            watch: Default::default(),
            fronts: Default::default(),
            last_port_check: None,
            audit: Box::new(NullSink),
            last_params: None,
            connecting: false,
            revision: 0,
            block_reason: None,
            log_dir: None,
            observation_context: d::ObservationContext::new(None),
            instance,
            generation: 0,
            generation_exhausted: false,
            diagnostic_failure: None,
        };
        core.observation_context = d::ObservationContext::new(core.diagnostic_stamp());
        core.session
            .set_observation_context(core.observation_context.clone());
        core
    }

    /// A startup attempt must never reconnect or unlock.
    #[cfg(any(windows, test))]
    pub(crate) fn recover_at_startup(&mut self) {
        if self.last_params.is_some()
            || self.state != SessionState::Idle
            || !matches!(self.session_owner, SessionOwner::Unknown)
            || !self.session.cleanup_pending()
        {
            return;
        }
        self.advance_diagnostics();
        if self.session.disconnect().is_ok() && !self.session.cleanup_pending() {
            self.session_owner = SessionOwner::None;
        } else {
            self.note_diagnostic_failure(d::FailureStage::Restore, d::FailureKind::Failed);
        }
        self.bump();
    }

    fn diagnostic_stamp(&self) -> Option<d::SnapshotStamp> {
        self.instance.clone().map(|instance| d::SnapshotStamp {
            instance,
            generation: self.generation,
        })
    }
    fn note_diagnostic_failure(&mut self, stage: d::FailureStage, kind: d::FailureKind) {
        if !self.generation_exhausted {
            self.diagnostic_failure = Some(d::DiagnosticFailure { stage, kind });
        }
    }
    fn advance_diagnostics(&mut self) -> bool {
        self.restore_retry = None;
        if let Some(next) = self
            .generation
            .checked_add(1)
            .filter(|_| !self.generation_exhausted)
        {
            self.generation = next;
        } else {
            self.generation_exhausted = true;
            self.instance = None;
            self.diagnostic_failure = Some(d::DiagnosticFailure {
                stage: d::FailureStage::Generation,
                kind: d::FailureKind::Exhausted,
            });
        }
        self.observation_context = d::ObservationContext::new(self.diagnostic_stamp());
        self.session
            .set_observation_context(self.observation_context.clone());
        !self.generation_exhausted
    }
    // Keep automatic teardown at the same ownership boundary as Disconnect.
    // Never apply unlock_on_exit on failure. Retain caller binding for Retry.
    fn supervise(&mut self, refresh_only: bool) {
        if self.state != SessionState::Connected || self.session.cleanup_pending() {
            return;
        }
        let Some(failure) = self.session.supervision_failure(refresh_only) else {
            return;
        };
        self.watch = Default::default();
        self.advance_diagnostics();
        self.note_diagnostic_failure(failure.stage, failure.kind);
        if failure.stage == d::FailureStage::Tun {
            self.audit.record(&AuditRecord::now(
                None,
                AuditOp::TunHealth,
                AuditOutcome::TunFailure {
                    evidence: self.session.fatal_tun_evidence(),
                },
            ));
        }
        if self.session.disconnect().is_ok() && !self.session.cleanup_pending() {
            self.state = SessionState::Idle;
            self.unlock_on_exit = false;
        } else if self.session.cleanup_pending() {
            self.restore_retry = Some((
                std::time::Instant::now() + std::time::Duration::from_secs(2),
                2,
            ));
        }
        self.block_reason = Some(BlockReason::ConnectFailed);
        self.bump();
    }

    /// Supervise first, then take a passive snapshot of the remaining owner.
    fn observe_owner(&mut self) -> (d::BackendObservation, bool) {
        self.supervise(false);
        let context = self.observation_context.clone();
        let observation = self.session.passive_observation();
        let belongs = observation
            .context
            .as_ref()
            .is_some_and(|c| c.same(&context));
        if observation.invalidated && belongs {
            self.advance_diagnostics();
            if !self.generation_exhausted {
                self.diagnostic_failure = Some(d::DiagnosticFailure {
                    stage: d::FailureStage::DataPlane,
                    kind: if observation.process == d::ProcessObservation::Exited {
                        d::FailureKind::Exited
                    } else {
                        d::FailureKind::Unknown
                    },
                });
            }
            self.block_reason = Some(BlockReason::ConnectFailed);
            self.bump();
        }
        (observation, belongs)
    }
    fn diagnose(&mut self) -> d::DiagnosticReport {
        self.diagnose_capture().0
    }
    fn diagnose_capture(&mut self) -> (d::DiagnosticReport, Result<GuardSummary, String>) {
        let before = self.diagnostic_stamp();
        let (observation, belongs) = self.observe_owner();
        let capture = self.guard.status();
        let guard = match &capture {
            Ok(g) if g.is_clean() => d::GuardObservation::Clean,
            Ok(g) if g.blocking_shape() => d::GuardObservation::Blocking,
            Ok(_) => d::GuardObservation::ObjectsPresent,
            Err(_) => d::GuardObservation::Unreadable,
        };
        let after = self.diagnostic_stamp();
        let freshness = if after.is_none() {
            d::Freshness::IdentityUnavailable
        } else if before != after {
            d::Freshness::Stale
        } else if observation.stamp.is_none() && observation.context.is_none() {
            d::Freshness::ObservationUnavailable
        } else if observation.stamp != after || !belongs {
            d::Freshness::Stale
        } else {
            d::Freshness::Current
        };
        let current = freshness == d::Freshness::Current;
        let pending = self.session.cleanup_pending();
        let report = d::DiagnosticReport {
            service: if self.audit.degraded() {
                ServiceCheck::AuditDegraded
            } else {
                ServiceCheck::Ok
            },
            stamp: after,
            freshness,
            guard,
            session: if pending {
                d::DiagnosticSession::CleanupPending
            } else if self.connecting {
                d::DiagnosticSession::Connecting
            } else if self.state == SessionState::Connected {
                d::DiagnosticSession::Active
            } else {
                d::DiagnosticSession::Idle
            },
            cleanup_pending: pending,
            process: if current {
                observation.process
            } else {
                d::ProcessObservation::Unknown
            },
            tun: if current {
                observation.tun
            } else {
                d::TunEvidence::Unknown
            },
            dns: if current {
                observation.dns
            } else {
                d::DnsEvidence::Unknown
            },
            last_failure: self.diagnostic_failure,
        };
        (report, capture)
    }

    pub(crate) fn passive_snapshot(&mut self) -> Response {
        let (diagnostic, capture) = self.diagnose_capture();
        Response::Snapshot {
            diagnostic,
            status: self.status_report(capture),
        }
    }

    fn status_report(&self, capture: Result<GuardSummary, String>) -> StatusReport {
        let (guard, guard_error) = match capture {
            Ok(g) => (Some(g), None),
            Err(e) => (None, Some(e)),
        };
        let ui = derive_ui_state(
            self.connecting,
            self.effective_session(),
            guard.as_ref().ok_or(()),
            if self.session.cleanup_pending() {
                Some(BlockReason::ConnectFailed)
            } else {
                self.block_reason
            },
        );
        StatusReport {
            check_url_present: self.session.check_url_present(),
            session: self.effective_session(),
            guard,
            guard_error,
            audit_degraded: self.audit.degraded(),
            ui,
            revision: self.revision,
        }
    }

    /// Sets the audit log directory returned by `open_log_dir`.
    pub fn with_log_dir(mut self, dir: Option<String>) -> Self {
        self.log_dir = dir;
        self
    }

    /// The status / UI revision counter.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn bump(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    /// The session and guard state a centrally gated request needs.
    fn check_precondition(&mut self, need: Precondition) -> Result<(), ProtocolError> {
        let (busy, needs_clean) = match need {
            Precondition::None => return Ok(()),
            Precondition::IdleSession(busy) => (busy, false),
            Precondition::CleanIdle(disconnect) => {
                if self.effective_session() != SessionState::Idle {
                    return Err(ProtocolError::new(
                        ErrorCode::Failed,
                        disconnect.to_string(),
                    ));
                }
                (
                    "a clean idle guard is required to fetch the subscription",
                    true,
                )
            }
        };
        if self.effective_session() != SessionState::Idle {
            return Err(ProtocolError::new(ErrorCode::Failed, busy.to_string()));
        }
        if needs_clean {
            let guard = self.guard.status();
            if self.session.cleanup_pending() || !guard.is_ok_and(|g| g.is_clean()) {
                return Err(ProtocolError::new(
                    ErrorCode::BlockedNoSession,
                    busy.to_string(),
                ));
            }
        }
        Ok(())
    }

    fn effective_session(&self) -> SessionState {
        if self.session.cleanup_pending() {
            SessionState::Idle
        } else {
            self.state
        }
    }

    /// Refuses a Disconnect / Retry from a caller other than the one that
    /// started the session, unless the caller is an elevated administrator
    /// (P1-16). Runs after the existing `authorize` tier check, so the
    /// privilege-tier error semantics are unchanged; reuses
    /// `ForbiddenNotElevatedAdmin` with an owner-specific message, so no
    /// wire error code changes. A session whose owner is unknown (the
    /// connecting caller could not be identified) may be disconnected /
    /// retried only by an elevated administrator — never by anybody who
    /// happens to ask (see [`SessionOwner::Unknown`] for the trade-off).
    /// `SessionOwner::None` (no session recorded) imposes no restriction,
    /// preserving the existing retry-after-failed-connect semantics.
    fn check_session_owner(&self, caller: Option<&CallerIdentity>) -> Result<(), ProtocolError> {
        let allowed = match &self.session_owner {
            SessionOwner::None => true,
            SessionOwner::Known(owner) => match caller {
                Some(c) if c.sid == *owner => true,
                Some(c) if c.is_elevated_admin() => true,
                _ => false,
            },
            SessionOwner::Unknown => {
                matches!(caller, Some(c) if c.is_elevated_admin())
            }
        };
        if allowed {
            Ok(())
        } else {
            Err(ProtocolError::new(
                ErrorCode::ForbiddenNotElevatedAdmin,
                "only the caller that started this session, or an elevated administrator, may disconnect or retry it",
            ))
        }
    }

    /// Connect / retry shared path: `params` already validated.
    fn start_session(
        &mut self,
        params: ConnectParams,
        caller: Option<&CallerIdentity>,
        replacement: bool,
    ) -> Result<(), ProtocolError> {
        if !replacement {
            self.watch = Default::default();
        }
        if !self.advance_diagnostics() {
            return Err(ProtocolError::new(
                ErrorCode::Failed,
                "session generation exhausted; cleanup and restart required",
            ));
        }
        self.diagnostic_failure = None;
        self.last_params = Some(params.clone());
        self.connecting = true;
        let r = if replacement {
            self.session.connect_replacement(&params, caller)
        } else {
            self.session.connect(&params, caller)
        };
        self.connecting = false;
        self.bump();
        // A failed first start can retain routes, DNS or a cleanup marker.
        // Bind those resources just as strictly as a running session.
        if r.is_ok() || self.session.cleanup_pending() {
            self.session_owner = match caller.map(|c| sanitize_sid(&c.sid)) {
                Some(sid) if sid != "unknown" => SessionOwner::Known(sid),
                _ => SessionOwner::Unknown,
            };
        }
        match r {
            Ok(()) => {
                self.state = SessionState::Connected;
                self.unlock_on_exit = params.unlock_on_exit;
                self.block_reason = None;
                Ok(())
            }
            Err(e) => {
                self.advance_diagnostics();
                if !self.generation_exhausted {
                    self.diagnostic_failure = Some(d::DiagnosticFailure {
                        stage: d::FailureStage::Connect,
                        kind: match &e {
                            SessionError::Unsupported(_) => d::FailureKind::Unsupported,
                            _ => d::FailureKind::Failed,
                        },
                    });
                }
                self.block_reason = Some(BlockReason::ConnectFailed);
                Err(match e {
                    SessionError::Unsupported(m) => ProtocolError::new(ErrorCode::Unsupported, m),
                    SessionError::Failed(m) => ProtocolError::new(ErrorCode::Failed, m),
                })
            }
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

    /// Records a refused connection whose caller identity could not be
    /// established (S-10). Fixed category only: SID is `unknown`, and no
    /// OS error text or token detail is recorded, so the failure is
    /// distinguishable in the audit log without leaking anything.
    pub fn audit_caller_identity_unresolved(&mut self) {
        self.audit.record(&AuditRecord::now(
            None,
            AuditOp::CallerIdentity,
            AuditOutcome::CallerIdentityUnresolved,
        ));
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

    // This runs under the same serialized owner for the entire request.
    // Do not dispatch Disconnect (which may auto-unlock) and then Unlock.
    fn release_protection(
        &mut self,
        caller: Option<&CallerIdentity>,
        confirm: &str,
    ) -> Result<Response, ProtocolError> {
        if !confirm_ok(confirm) {
            return Err(ProtocolError::new(
                ErrorCode::ConfirmRequired,
                CONFIRM_REQUIRED_MSG,
            ));
        }
        authorize(Op::Unlock, caller)?;
        self.check_session_owner(caller)?;
        let failed = |message| ProtocolError::new(ErrorCode::Failed, message);
        if self.state == SessionState::Connected && !self.session.cleanup_pending() {
            let _ = self.observe_owner();
        }
        if self.session.cleanup_pending() {
            return Err(failed(
                "session cleanup is pending; confirm cleanup before release",
            ));
        }
        if !matches!(self.guard.status(), Ok(guard) if guard.blocking_shape()) {
            return Err(failed("active protection could not be confirmed"));
        }

        self.watch = Default::default();
        self.last_params = None;
        self.advance_diagnostics();
        self.bump();
        if self.state == SessionState::Connected {
            if self.session.disconnect().is_err() || self.session.cleanup_pending() {
                self.note_diagnostic_failure(d::FailureStage::Restore, d::FailureKind::Failed);
                if self.session.cleanup_pending() {
                    self.block_reason = Some(BlockReason::ConnectFailed);
                }
                return Err(failed(
                    "session restoration incomplete; protection was not released",
                ));
            }
            self.state = SessionState::Idle;
            self.session_owner = SessionOwner::None;
            self.unlock_on_exit = false;
            self.block_reason = Some(BlockReason::KeptAfterDisconnect);
        }
        let result = self
            .guard
            .unlock()
            .map_err(|_| failed("guard release failed"))?;
        if !matches!(self.guard.status(), Ok(guard) if guard.is_clean()) {
            return Err(failed("guard release could not be verified"));
        }
        self.block_reason = None;
        Ok(Response::Unlocked {
            filters_deleted: result.filters_deleted,
            was_noop: result.was_noop,
        })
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

        let rules = policy(&req.request);
        if !version_accepted(req.v)
            || (conn.legacy_hello && rules.refused_after_legacy_hello)
            || (req.v < PROTOCOL_VERSION && rules.refused_below_v2)
        {
            return Reply {
                line: ResponseLine::err(
                    id,
                    ProtocolError::new(ErrorCode::VersionMismatch, "unsupported protocol version"),
                ),
                close: true,
            };
        }

        if self
            .uninstall_until
            .is_some_and(|end| std::time::Instant::now() < end)
            && !matches!(
                &req.request,
                Request::PrepareUninstall { .. }
                    | Request::Hello { .. }
                    | Request::Status
                    | Request::ReadSnapshot
                    | Request::Diagnose
            )
        {
            return err(ErrorCode::Failed, "uninstall in progress".into());
        }
        // Before hello the dispatch below answers `HelloRequired`.
        if conn.hello {
            if let Gate::Central(op, need) = rules.gate {
                if let Err(e) = authorize(op, conn.caller()) {
                    return err(e.code, e.message);
                }
                if let Err(e) = self.check_precondition(need) {
                    return err(e.code, e.message);
                }
            }
        }
        match req.request {
            Request::PrepareUninstall { confirm } => {
                if !confirm_ok(&confirm) {
                    return err(ErrorCode::ConfirmRequired, CONFIRM_REQUIRED_MSG.into());
                }
                if let Err(e) = authorize(Op::Unlock, conn.caller()) {
                    return err(e.code, e.message);
                }
                self.watch = Default::default();
                self.last_params = None;
                if self.state == SessionState::Connected || self.session.cleanup_pending() {
                    self.advance_diagnostics();
                    if self.session.disconnect().is_err() || self.session.cleanup_pending() {
                        self.note_diagnostic_failure(
                            d::FailureStage::Restore,
                            d::FailureKind::Failed,
                        );
                        return err(ErrorCode::Failed, "session restoration incomplete".into());
                    }
                    self.state = SessionState::Idle;
                    self.session_owner = SessionOwner::None;
                    self.block_reason = Some(BlockReason::KeptAfterDisconnect);
                    self.unlock_on_exit = false;
                    self.bump();
                }
                self.uninstall_until =
                    Some(std::time::Instant::now() + std::time::Duration::from_secs(180));
                ok(Response::Disconnected { block_kept: true })
            }
            Request::Hello { .. } => conn.fast_hello(&req),
            Request::SubscribeSnapshot | Request::WaitChange { .. } => err(
                ErrorCode::Unsupported,
                "notification transport unavailable".into(),
            ),
            _ if !conn.hello => err(ErrorCode::HelloRequired, "send hello first".into()),
            Request::Status => {
                // P1-14/S-6: a plain Status must not report Protected for
                // a dead dataplane. Reuse the passive observation that
                // Diagnose already runs: it latches cleanup_pending when
                // the child is gone, so the report below downgrades to
                // Blocked. Never unlocks, never touches the guard policy;
                // the block stays. The observation is one-shot (a latched
                // cleanup reports invalidated=false afterwards), so
                // poll-frequency Status calls do not advance diagnostics
                // repeatedly.
                let _ = self.observe_owner();
                let capture = self.guard.status();
                ok(Response::Status {
                    status: self.status_report(capture),
                })
            }
            Request::ReadSnapshot => ok(self.passive_snapshot()),
            Request::Diagnose => ok(Response::Diagnosed {
                report: self.diagnose(),
            }),
            Request::Connect { params } => {
                if params.wintun_dll.is_some() {
                    return err(
                        ErrorCode::BadRequest,
                        "external Wintun overrides are not supported".into(),
                    );
                }
                if self.session.cleanup_pending() {
                    return err(
                        ErrorCode::Failed,
                        "session cleanup is pending; retry cleanup before connecting".into(),
                    );
                }
                if self.state == SessionState::Connected {
                    return err(
                        ErrorCode::AlreadyConnected,
                        "a session is already running".into(),
                    );
                }
                if params.imported_landing == !params.exit_file.is_empty() {
                    return err(
                        ErrorCode::BadRequest,
                        "give exactly one of exit_file or imported_landing".into(),
                    );
                }
                if params.stored_subscription && params.sub_file.is_some() {
                    return err(
                        ErrorCode::BadRequest,
                        "give at most one of sub_file or stored_subscription".into(),
                    );
                }
                if params.front_ref.is_some()
                    && (!params.stored_subscription
                        || params.front_id.is_some()
                        || params.front_name.is_some())
                {
                    return err(
                        ErrorCode::BadRequest,
                        "front_ref needs stored_subscription and excludes front_id / front_name"
                            .into(),
                    );
                }
                let op = Op::Connect {
                    unlock_on_exit: params.unlock_on_exit,
                };
                if let Err(e) = authorize(op, conn.caller()) {
                    return err(e.code, e.message);
                }
                match self.start_session(params, conn.caller(), false) {
                    Ok(()) => ok(Response::Connected),
                    Err(e) => err(e.code, e.message),
                }
            }
            Request::Retry => {
                if self.state == SessionState::Connected && !self.session.cleanup_pending() {
                    return err(
                        ErrorCode::AlreadyConnected,
                        "a session is already running".into(),
                    );
                }
                let Some(params) = self.last_params.clone() else {
                    return err(
                        ErrorCode::NothingToRetry,
                        "no earlier connect to retry".into(),
                    );
                };
                let op = Op::Retry {
                    unlock_on_exit: params.unlock_on_exit,
                };
                if let Err(e) = authorize(op, conn.caller()) {
                    return err(e.code, e.message);
                }
                if let Err(e) = self.check_session_owner(conn.caller()) {
                    return err(e.code, e.message);
                }
                if self.session.cleanup_pending() {
                    // Explicit Retry is fully authorized before touching
                    // retained resources. Backend cleanup never unlocks,
                    // including a previous unlock_on_exit session.
                    self.advance_diagnostics();
                    match self.session.disconnect() {
                        Ok(()) => {
                            self.state = SessionState::Idle;
                            self.unlock_on_exit = false;
                            self.session_owner = SessionOwner::None;
                            self.bump();
                        }
                        Err(SessionError::Failed(m) | SessionError::Unsupported(m)) => {
                            self.note_diagnostic_failure(
                                d::FailureStage::Restore,
                                d::FailureKind::Failed,
                            );
                            self.block_reason = Some(BlockReason::ConnectFailed);
                            self.bump();
                            return err(ErrorCode::Failed, m);
                        }
                    }
                }
                match self.start_session(params, conn.caller(), false) {
                    Ok(()) => ok(Response::Connected),
                    Err(e) => err(e.code, e.message),
                }
            }
            Request::SavedLanding => {
                let Some(caller) = conn.caller().filter(|c| {
                    c.is_interactive && crate::service_session::store_dir_name(&c.sid).is_some()
                }) else {
                    return err(ErrorCode::BadRequest, "interactive caller required".into());
                };
                match self.session.saved_landing(caller) {
                    Ok(landing) => ok(Response::SavedLanding { landing }),
                    Err(_) => err(ErrorCode::Failed, "saved landing unavailable".into()),
                }
            }
            Request::ImportLanding { path } => {
                match self.session.import_landing(&path, conn.caller()) {
                    Ok(landing) => {
                        self.fronts.invalidate(conn.caller());
                        ok(Response::Imported { landing })
                    }
                    Err(SessionError::Unsupported(m)) => err(ErrorCode::Unsupported, m),
                    Err(SessionError::Failed(m)) => err(ErrorCode::Failed, m),
                }
            }
            Request::TestRoute { front_ref } => {
                let mut millis = None;
                let target = ExitId::parse(&front_ref).map(PortTarget::Exit).or_else(|| {
                    crate::protocol::front_quality::QualityFrontRef::try_from(front_ref)
                        .ok()
                        .map(PortTarget::Front)
                });
                let result = self.measured_check(
                    conn.caller(),
                    target,
                    crate::protocol::FrontCheckPath::Port,
                    std::time::Instant::now(),
                    &mut millis,
                );
                if result != crate::protocol::FrontCheckResult::Reachable {
                    millis = None;
                }
                ok(Response::RouteTested { result, millis })
            }
            Request::WatchGroup {
                front_ref,
                stamp,
                members,
            } => {
                match self.watch_limited(
                    conn.caller(),
                    front_ref,
                    stamp,
                    std::time::Instant::now(),
                    Some(&members),
                ) {
                    Ok(response) => ok(response),
                    Err(e) => err(e.code, e.message),
                }
            }
            Request::CheckFront { front_ref, path } => ok(Response::FrontChecked {
                result: self.check_front(conn.caller(), front_ref, path, std::time::Instant::now()),
            }),
            Request::WatchFront { front_ref, stamp } => {
                match self.watch_front(conn.caller(), front_ref, stamp, std::time::Instant::now()) {
                    Ok(response) => ok(response),
                    Err(e) => err(e.code, e.message),
                }
            }
            Request::Check { egress } => {
                let stamp = if egress {
                    let (obs, belongs) = self.observe_owner();
                    self.check_front_stamp(conn.caller(), &obs, belongs)
                } else {
                    None
                };
                let mut g = self.guard.status();
                let connected = self.effective_session() == SessionState::Connected;
                let blocking = matches!(&g, Ok(s) if s.blocking_shape());
                // The probe runs only while the session runs behind the
                // block: then any public traffic outside the tunnel is
                // dropped by WFP, so the probe can only leave through it.
                let (egress_result, egress_country) = if !connected {
                    (EgressCheck::NoSession, None)
                } else if !egress {
                    (EgressCheck::NotRequested, None)
                } else if !blocking {
                    (EgressCheck::NotProtected, None)
                } else {
                    let (result, country, elapsed) = self.timed_egress_probe(conn.caller());
                    let (obs, belongs) = self.observe_owner();
                    g = self.guard.status();
                    if self.effective_session() != SessionState::Connected {
                        (EgressCheck::NoSession, None)
                    } else if !matches!(&g, Ok(s) if s.blocking_shape()) {
                        (EgressCheck::NotProtected, None)
                    } else {
                        if stamp.is_some()
                            && stamp == self.check_front_stamp(conn.caller(), &obs, belongs)
                        {
                            self.remember_front(conn.caller(), result, elapsed);
                        }
                        (result, country)
                    }
                };
                let connected_now = self.effective_session() == SessionState::Connected;
                ok(Response::Check {
                    report: CheckReport {
                        service: if self.audit.degraded() {
                            ServiceCheck::AuditDegraded
                        } else {
                            ServiceCheck::Ok
                        },
                        guard: guard_check(g.as_ref().map_err(|_| ())),
                        session: self.effective_session(),
                        first_hop: self.session.first_hop_check(connected_now),
                        egress: egress_result,
                        egress_country,
                    },
                })
            }
            Request::ImportRoutes { content } => {
                match self.session.import_routes(conn.caller(), content.bytes()) {
                    Ok(summary) => {
                        self.fronts.invalidate(conn.caller());
                        ok(Response::SubscriptionUpdated {
                            usable_fronts: summary.usable_fronts,
                            skipped: summary.skipped,
                        })
                    }
                    Err(_) => err(ErrorCode::Failed, "route import refused".into()),
                }
            }
            Request::SelectRoute { front_ref } => match self
                .session
                .select_route(conn.caller(), &front_ref)
                .and_then(|()| self.session.list_exits(conn.caller()))
            {
                Ok((list, active)) => {
                    self.fronts.invalidate(conn.caller());
                    ok(exits_response(&list, active))
                }
                Err(_) => err(ErrorCode::Failed, "route cannot be used as exit".into()),
            },
            Request::ImportSubscription { path } => {
                match self.session.import_subscription(&path, conn.caller()) {
                    Ok(s) => {
                        self.fronts.invalidate(conn.caller());
                        ok(Response::SubscriptionUpdated {
                            usable_fronts: s.usable_fronts,
                            skipped: s.skipped,
                        })
                    }
                    Err(SessionError::Unsupported(m)) => err(ErrorCode::Unsupported, m),
                    Err(SessionError::Failed(m)) => err(ErrorCode::Failed, m),
                }
            }
            Request::UpdateSubscription { url } => {
                // Direct fetch is only for clean idle. A cached Connected state
                // must not survive a failed, stale or unavailable observation.
                let guard = self.guard.status();
                let allowed = match self.state {
                    SessionState::Idle => {
                        !self.session.cleanup_pending() && guard.is_ok_and(|g| g.is_clean())
                    }
                    SessionState::Connected => {
                        let (obs, belongs) = self.observe_owner();
                        belongs
                            && obs.stamp == self.diagnostic_stamp()
                            && obs.process == d::ProcessObservation::Running
                            && !obs.invalidated
                            && !self.session.cleanup_pending()
                            && guard.is_ok_and(|g| g.blocking_shape())
                    }
                };
                if !allowed {
                    return err(
                        ErrorCode::BlockedNoSession,
                        "a clean idle guard or a verified running session is required to fetch the subscription".into(),
                    );
                }
                match self
                    .session
                    .update_subscription(url.as_ref(), conn.caller())
                {
                    Ok(s) => {
                        self.fronts.invalidate(conn.caller());
                        ok(Response::SubscriptionUpdated {
                            usable_fronts: s.usable_fronts,
                            skipped: s.skipped,
                        })
                    }
                    Err(SessionError::Unsupported(m)) => err(ErrorCode::Unsupported, m),
                    Err(SessionError::Failed(m)) => err(ErrorCode::Failed, m),
                }
            }
            Request::ListExits => match self.session.list_exits(conn.caller()) {
                Ok((list, active)) => ok(exits_response(&list, active)),
                Err(SessionError::Unsupported(m)) => err(ErrorCode::Unsupported, m),
                Err(SessionError::Failed(m)) => err(ErrorCode::Failed, m),
            },
            Request::SelectExit { exit } => {
                // A running session keeps its exit: the gate requires idle.
                let Some(id) = ExitId::parse(&exit) else {
                    return err(ErrorCode::Failed, "no such exit".into());
                };
                let changed = self.session.select_exit(conn.caller(), id);
                let listed = changed.and_then(|()| self.session.list_exits(conn.caller()));
                match listed {
                    Ok((list, active)) => {
                        self.fronts.invalidate(conn.caller());
                        ok(exits_response(&list, active))
                    }
                    Err(SessionError::Unsupported(m)) => err(ErrorCode::Unsupported, m),
                    Err(SessionError::Failed(m)) => err(ErrorCode::Failed, m),
                }
            }
            Request::ImportExitContent { content } => {
                let listed = self
                    .session
                    .import_exit_content(content.bytes(), conn.caller())
                    .and_then(|()| self.session.list_exits(conn.caller()));
                match listed {
                    Ok((list, active)) => ok(exits_response(&list, active)),
                    Err(SessionError::Unsupported(m)) => err(ErrorCode::Unsupported, m),
                    Err(SessionError::Failed(m)) => err(ErrorCode::Failed, m),
                }
            }
            Request::ImportExits { path, url } => {
                let imported =
                    self.session
                        .import_exits(path.as_deref(), url.as_ref(), conn.caller());
                let listed = imported.and_then(|()| self.session.list_exits(conn.caller()));
                match listed {
                    Ok((list, active)) => ok(exits_response(&list, active)),
                    Err(SessionError::Unsupported(m)) => err(ErrorCode::Unsupported, m),
                    Err(SessionError::Failed(m)) => err(ErrorCode::Failed, m),
                }
            }
            Request::RemoveExit { exit } => {
                let Some(id) = ExitId::parse(&exit) else {
                    return err(ErrorCode::Failed, "no such exit".into());
                };
                let removed = self.session.remove_exit(conn.caller(), id);
                let listed = removed.and_then(|()| self.session.list_exits(conn.caller()));
                match listed {
                    Ok((list, active)) => ok(exits_response(&list, active)),
                    Err(SessionError::Unsupported(m)) => err(ErrorCode::Unsupported, m),
                    Err(SessionError::Failed(m)) => err(ErrorCode::Failed, m),
                }
            }
            Request::FrontObservations => ok(Response::FrontObservations {
                entries: self.front_observations(conn.caller()),
            }),
            Request::ListFronts => {
                // Local read of the caller's stored copy; allowed in every
                // state (no network, no WFP change).
                match self.session.list_fronts(conn.caller()) {
                    Ok(l) => ok(Response::Fronts {
                        fronts: l.fronts,
                        skipped: l.skipped,
                        unlisted: l.unlisted,
                    }),
                    Err(SessionError::Unsupported(m)) => err(ErrorCode::Unsupported, m),
                    Err(SessionError::Failed(m)) => err(ErrorCode::Failed, m),
                }
            }
            Request::OpenLogDir => match &self.log_dir {
                Some(path) => ok(Response::LogDir { path: path.clone() }),
                None => err(
                    ErrorCode::Unsupported,
                    "audit logging is disabled; no log directory".into(),
                ),
            },
            Request::Disconnect => {
                if self.state != SessionState::Connected && !self.session.cleanup_pending() {
                    return err(ErrorCode::NotConnected, "no session is running".into());
                }
                let op = Op::Disconnect {
                    unlock_effect: self.unlock_on_exit,
                };
                if let Err(e) = authorize(op, conn.caller()) {
                    return err(e.code, e.message);
                }
                if let Err(e) = self.check_session_owner(conn.caller()) {
                    return err(e.code, e.message);
                }
                self.watch = Default::default();
                let cleanup_was_pending = self.session.cleanup_pending();
                self.advance_diagnostics();
                match self.session.disconnect() {
                    Ok(()) => {
                        self.state = SessionState::Idle;
                        self.session_owner = SessionOwner::None;
                        self.bump();
                        self.block_reason = Some(BlockReason::KeptAfterDisconnect);
                        let unlock = std::mem::take(&mut self.unlock_on_exit);
                        if !unlock {
                            return ok(Response::Disconnected { block_kept: true });
                        }
                        match self.guard.unlock() {
                            Ok(_) => {
                                self.block_reason = None;
                                ok(Response::Disconnected { block_kept: false })
                            }
                            Err(e) => err(
                                ErrorCode::Failed,
                                format!("session stopped, but unlock failed (block kept): {e}"),
                            ),
                        }
                    }
                    Err(error) => {
                        self.note_diagnostic_failure(
                            d::FailureStage::Restore,
                            match &error {
                                SessionError::Unsupported(_) => d::FailureKind::Unsupported,
                                _ => d::FailureKind::Failed,
                            },
                        );
                        if !cleanup_was_pending && self.session.cleanup_pending() {
                            self.block_reason = Some(BlockReason::ConnectFailed);
                            self.bump();
                        }
                        match error {
                            SessionError::Unsupported(m) => err(ErrorCode::Unsupported, m),
                            SessionError::Failed(m) => err(ErrorCode::Failed, m),
                        }
                    }
                }
            }
            Request::ReleaseProtection { confirm } => {
                match self.release_protection(conn.caller(), &confirm) {
                    Ok(response) => ok(response),
                    Err(error) => err(error.code, error.message),
                }
            }
            Request::Unlock { confirm } => {
                if !confirm_ok(&confirm) {
                    return err(ErrorCode::ConfirmRequired, CONFIRM_REQUIRED_MSG.into());
                }
                if let Err(e) = authorize(Op::Unlock, conn.caller()) {
                    return err(e.code, e.message);
                }
                // Supervision may retire a failed session. Idle alone is not
                // restoration evidence: partial startup can retain resources.
                self.supervise(false);
                if self.session.cleanup_pending() {
                    return err(
                        ErrorCode::DisconnectFirst,
                        "session cleanup pending; disconnect before unlocking".into(),
                    );
                }
                if self.state == SessionState::Connected {
                    return err(
                        ErrorCode::DisconnectFirst,
                        "a session is running; disconnect first".into(),
                    );
                }
                self.watch = Default::default();
                match self.guard.unlock() {
                    Ok(u) => {
                        // The removal may already have taken effect even if
                        // readback fails. Invalidate old state; do not replay.
                        self.bump();
                        if !matches!(self.guard.status(), Ok(guard) if guard.is_clean()) {
                            return err(
                                ErrorCode::Failed,
                                "guard release could not be verified".into(),
                            );
                        }
                        self.block_reason = None;
                        ok(Response::Unlocked {
                            filters_deleted: u.filters_deleted,
                            was_noop: u.was_noop,
                        })
                    }
                    Err(e) => err(ErrorCode::Failed, e),
                }
            }
        }
    }

    /// Debounced network change or resume: re-detect and re-apply through the
    /// session. Never unlocks, never changes the session state.
    pub fn on_network_change(&mut self) -> NetChangeReport {
        self.fronts = Default::default();
        if self.effective_session() != SessionState::Connected {
            return NetChangeReport::NoSession;
        }
        let result = self.session.refresh_lan();
        self.supervise(true);
        match result {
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
        self.watch = Default::default();
        let mut report = StopReport {
            session_stopped: false,
            disconnect_error: None,
            block_kept: true,
        };
        if self.state == SessionState::Connected || self.session.cleanup_pending() {
            self.advance_diagnostics();
            report.session_stopped = true;
            if let Err(SessionError::Failed(m) | SessionError::Unsupported(m)) =
                self.session.disconnect()
            {
                self.note_diagnostic_failure(d::FailureStage::Restore, d::FailureKind::Failed);
                report.disconnect_error = Some(m);
            }
            self.state = SessionState::Idle;
            self.unlock_on_exit = false;
            self.session_owner = SessionOwner::None;
            self.bump();
        }
        report
    }
}

#[cfg(test)]
pub(crate) mod fakes {
    use super::*;

    #[derive(Debug, Default)]
    pub struct FakeGuard {
        pub installed: bool,
        pub unlock_calls: usize,
        pub status_calls: usize,
        pub fail_status: bool,
        pub fail_status_at: Option<usize>,
        pub fail_unlock: bool,
    }

    impl GuardBackend for FakeGuard {
        fn status(&mut self) -> Result<GuardSummary, String> {
            self.status_calls += 1;
            if self.fail_status || self.fail_status_at == Some(self.status_calls) {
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
        pub diagnostic_stamp: Option<d::SnapshotStamp>,
        pub diagnostic_context: Option<d::ObservationContext>,
        pub observation: Option<d::BackendObservation>,
        pub connects: Vec<ConnectParams>,
        pub disconnects: usize,
        pub fail_connect: bool,
        pub fail_disconnect: bool,
        /// Models a real stop which retained partially restored resources.
        pub retain_failed_cleanup: bool,
        pub cleanup_pending: bool,
        /// Set by connect (the real backend installs the guard).
        pub guard_installed_by_connect: bool,
        pub refreshes: usize,
        pub fail_refresh: bool,
        /// Caller SIDs passed to connect.
        pub callers: Vec<Option<String>>,
        /// (path, caller SID) passed to import_landing.
        pub imports: Vec<(String, Option<String>)>,
        pub fail_import: bool,
        /// URLs (exposed, test only) passed to update_subscription.
        pub sub_updates: Vec<Option<String>>,
        pub fail_update: bool,
        pub lists: usize,
        pub fail_list: bool,
        pub watch_list: Option<Vec<FrontEntry>>,
        pub exit_list: ExitList,
        pub active_exit: Option<ExitId>,
        pub exit_list_calls: usize,
        pub selected_exits: Vec<ExitId>,
        pub probes: usize,
        pub probe_result: Option<EgressCheck>,
        pub sources_changed: bool,
        pub change_sources_on_probe: bool,
        pub unpinned: bool,
        pub unpin_on_probe: bool,
    }

    impl SessionBackend for FakeSession {
        fn set_observation_context(&mut self, context: d::ObservationContext) {
            if !self
                .diagnostic_context
                .as_ref()
                .is_some_and(|c| c.same(&context))
            {
                self.observation = None;
            }
            self.set_diagnostic_generation(context.stamp.clone());
            self.diagnostic_context = Some(context);
        }
        fn set_diagnostic_generation(&mut self, stamp: Option<d::SnapshotStamp>) {
            if self.diagnostic_stamp != stamp {
                self.observation = None;
            }
            self.diagnostic_stamp = stamp;
        }
        fn passive_observation(&mut self) -> d::BackendObservation {
            let observation = self.observation.clone().unwrap_or_default();
            if observation.invalidated
                && observation
                    .context
                    .as_ref()
                    .zip(self.diagnostic_context.as_ref())
                    .is_some_and(|(a, b)| a.same(b))
            {
                self.cleanup_pending = true;
                if let Some(stored) = &mut self.observation {
                    stored.invalidated = false;
                }
            }
            observation
        }
        fn connect(
            &mut self,
            params: &ConnectParams,
            caller: Option<&CallerIdentity>,
        ) -> Result<(), SessionError> {
            self.connects.push(params.clone());
            self.callers.push(caller.map(|c| c.sid.clone()));
            if self.fail_connect {
                self.cleanup_pending = self.retain_failed_cleanup;
                return Err(SessionError::Failed("sidecar did not start".into()));
            }
            self.guard_installed_by_connect = true;
            Ok(())
        }

        fn disconnect(&mut self) -> Result<(), SessionError> {
            self.disconnects += 1;
            if self.fail_disconnect {
                if self.retain_failed_cleanup {
                    self.cleanup_pending = true;
                }
                return Err(SessionError::Failed("route restore failed".into()));
            }
            self.cleanup_pending = false;
            Ok(())
        }

        fn cleanup_pending(&self) -> bool {
            self.cleanup_pending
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

        fn import_landing(
            &mut self,
            path: &str,
            caller: Option<&CallerIdentity>,
        ) -> Result<LandingSummary, SessionError> {
            self.imports
                .push((path.to_string(), caller.map(|c| c.sid.clone())));
            if self.fail_import {
                return Err(SessionError::Failed(
                    "landing comes only from an exit file".into(),
                ));
            }
            Ok(LandingSummary {
                check_url_present: None,
                check_url_plaintext_http: false,
                protocol: "vless-reality".into(),
                connect_ready: true,
            })
        }

        fn first_hop_check(&mut self, connected: bool) -> FirstHopCheck {
            if connected && !self.unpinned {
                FirstHopCheck::Pinned
            } else {
                FirstHopCheck::NoCache
            }
        }

        fn update_subscription(
            &mut self,
            url: Option<&SecretUrl>,
            _caller: Option<&CallerIdentity>,
        ) -> Result<SubscriptionSummary, SessionError> {
            self.sub_updates.push(url.map(|u| u.expose().to_string()));
            if self.fail_update {
                return Err(SessionError::Failed("subscription fetch failed".into()));
            }
            Ok(SubscriptionSummary {
                usable_fronts: 2,
                skipped: 1,
            })
        }

        fn import_subscription(
            &mut self,
            _: &str,
            _: Option<&CallerIdentity>,
        ) -> Result<SubscriptionSummary, SessionError> {
            Ok(SubscriptionSummary {
                usable_fronts: 2,
                skipped: 0,
            })
        }
        fn watch_revision(&self) -> Option<SourceRevision> {
            let mut subscription = [0; 32];
            subscription[..6].copy_from_slice(&[0x0a, 0x1b, 0x2c, 0x3d, 0x4e, 0x5f]);
            Some(SourceRevision {
                landing: [0; 32],
                subscription: Some(subscription),
            })
        }
        fn sources_match(&mut self, _: Option<&CallerIdentity>, revision: &SourceRevision) -> bool {
            !self.sources_changed && Some(revision) == self.watch_revision().as_ref()
        }
        fn connect_replacement(
            &mut self,
            params: &ConnectParams,
            caller: Option<&CallerIdentity>,
        ) -> Result<(), SessionError> {
            self.connect(params, caller)
        }
        fn egress_probe(&mut self) -> (EgressCheck, Option<CountryCode>) {
            self.probes += 1;
            self.sources_changed |= self.change_sources_on_probe;
            self.unpinned |= self.unpin_on_probe;
            (
                self.probe_result.unwrap_or(EgressCheck::MatchesLanding),
                CountryCode::parse("NL"),
            )
        }

        fn list_fronts(
            &mut self,
            _caller: Option<&CallerIdentity>,
        ) -> Result<FrontList, SessionError> {
            self.lists += 1;
            if self.fail_list {
                return Err(SessionError::Failed(
                    "no stored subscription for this user; update it first".into(),
                ));
            }
            if let Some(fronts) = self.watch_list.clone() {
                return Ok(FrontList {
                    fronts,
                    skipped: 0,
                    unlisted: 0,
                });
            }
            Ok(FrontList {
                fronts: vec![
                    crate::protocol::FrontEntry {
                        id: "0a1b2c3d4e5f-0".into(),
                        name: "front-a".into(),
                        protocol: "ss".into(),
                    },
                    crate::protocol::FrontEntry {
                        id: "0a1b2c3d4e5f-1".into(),
                        name: "front-b".into(),
                        protocol: "trojan".into(),
                    },
                ],
                skipped: 1,
                unlisted: 0,
            })
        }

        fn list_exits(
            &mut self,
            caller: Option<&CallerIdentity>,
        ) -> Result<(ExitList, Option<ExitId>), SessionError> {
            if caller
                .and_then(|c| crate::service_session::store_dir_name(&c.sid))
                .is_none()
            {
                return Err(SessionError::Failed(
                    "caller identity unknown; no per-user config".into(),
                ));
            }
            self.exit_list_calls += 1;
            Ok((self.exit_list.clone(), self.active_exit))
        }

        fn select_exit(
            &mut self,
            caller: Option<&CallerIdentity>,
            id: ExitId,
        ) -> Result<(), SessionError> {
            if caller
                .and_then(|c| crate::service_session::store_dir_name(&c.sid))
                .is_none()
            {
                return Err(SessionError::Failed(
                    "caller identity unknown; no per-user config".into(),
                ));
            }
            self.exit_list
                .select(id)
                .map_err(|e| SessionError::Failed(e.to_string()))?;
            self.active_exit = Some(id);
            self.selected_exits.push(id);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn audit_review_failed_start_keeps_cleanup_owner() {
        let mut core = diagnostic_core(1);
        core.session.fail_connect = true;
        core.session.retain_failed_cleanup = true;
        let mut a = hello_as(&mut core, Some(filtered_admin()));
        assert_eq!(
            code(&send(
                &mut core,
                &mut a,
                Request::Connect {
                    params: params(false)
                }
            )),
            ErrorCode::Failed
        );
        assert!(core.session.cleanup_pending());
        let mut b = hello_as(&mut core, Some(standard_user()));
        for request in [Request::Disconnect, Request::Retry] {
            let reply = send(&mut core, &mut b, request);
            assert_eq!(core.session.disconnects, 0);
            assert_eq!(code(&reply), ErrorCode::ForbiddenNotElevatedAdmin);
        }
        core.session.fail_connect = false;
        assert!(send(&mut core, &mut a, Request::Retry)
            .line
            .result
            .is_some());
        assert_eq!(core.session.disconnects, 1);
        let mut admin = hello(&mut core);
        assert!(send(&mut core, &mut admin, Request::Disconnect)
            .line
            .result
            .is_some());
    }

    #[test]
    fn audit_review_protection_requires_more_than_one_arbitrary_block() {
        let g = GuardSummary {
            provider_present: true,
            sublayer_present: true,
            permit_filters: 0,
            block_filters: 1,
        };
        assert_ne!(
            derive_ui_state(false, SessionState::Connected, Ok(&g), None),
            UiState::Protected
        );
    }
    #[test]
    fn audit_review_update_rechecks_child_before_fetch() {
        let mut core = diagnostic_core(1);
        let mut conn = hello(&mut core);
        assert!(send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(false)
            }
        )
        .line
        .result
        .is_some());
        core.session.observation = Some(d::BackendObservation {
            context: Some(core.observation_context.clone()),
            ..backend_observation(core.diagnostic_stamp(), true)
        });
        let reply = send(
            &mut core,
            &mut conn,
            Request::UpdateSubscription { url: None },
        );
        assert_eq!(core.session.sub_updates.len(), 0);
        assert_eq!(code(&reply), ErrorCode::BlockedNoSession);
    }

    use super::fakes::{FakeGuard, FakeSession};
    use super::*;
    use crate::audit::{contains_ip_like, MemorySink};
    use crate::authz::fakes::{elevated_admin, filtered_admin, standard_user};
    use crate::protocol::{GuardSummary, UNLOCK_CONFIRM};
    include!("core_diagnostics_tests.rs");
    include!("core_snapshot_tests.rs");
    include!("front_watch_tests.rs");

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
            front_ref: None,
            unlock_on_exit,
            clash_bin: None,
            wintun_dll: None,
            imported_landing: false,
            stored_subscription: false,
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

    mod release_protection {
        include!("release_tests.rs");
    }

    mod uninstall_tests {
        include!("uninstall_tests.rs");
    }

    fn unlock() -> Request {
        Request::Unlock {
            confirm: UNLOCK_CONFIRM.into(),
        }
    }

    #[test]
    fn v2_rejects_external_wintun_before_session_or_guard_changes() {
        let mut core = ServiceCore::new(FakeGuard::default(), FakeSession::default());
        let mut user = hello_as(&mut core, Some(standard_user()));
        for value in ["", "private-override.dll"] {
            let mut p = params(false);
            p.wintun_dll = Some(value.into());
            let reply = send(&mut core, &mut user, Request::Connect { params: p }).line;
            let err = reply.error.unwrap();
            assert_eq!(err.code, ErrorCode::BadRequest);
            assert_eq!(err.message, "external Wintun overrides are not supported");
        }
        assert!(core.session().connects.is_empty());
        assert_eq!(core.guard().unlock_calls, 0);
    }

    #[test]
    fn list_and_select_exits_are_caller_scoped_and_selection_is_idle_only() {
        let mut core = core_with_block();
        let id = core
            .session
            .exit_list
            .add(
                crate::exit_list::ExitKind::LandingFile,
                "local exit",
                "vless-reality",
                None,
                1,
            )
            .unwrap();
        let mut anonymous = hello_as(&mut core, None);
        assert_eq!(
            code(&send(&mut core, &mut anonymous, Request::ListExits)),
            ErrorCode::Failed
        );

        let mut user = hello_as(&mut core, Some(standard_user()));
        let listed = send(&mut core, &mut user, Request::ListExits);
        assert!(matches!(
            listed.line.result,
            Some(Response::Exits { exits, selected: None })
                if exits.len() == 1 && exits[0].id == id.to_string()
        ));
        assert_eq!(core.session.exit_list_calls, 1);

        let selected = send(
            &mut core,
            &mut user,
            Request::SelectExit {
                exit: id.to_string(),
            },
        );
        assert!(matches!(
            selected.line.result,
            Some(Response::Exits { selected: Some(ref selected), .. }) if selected == &id.to_string()
        ));
        assert_eq!(core.session.selected_exits, vec![id]);

        assert!(send(
            &mut core,
            &mut user,
            Request::Connect {
                params: params(false)
            }
        )
        .line
        .result
        .is_some());
        let reply = send(
            &mut core,
            &mut user,
            Request::SelectExit {
                exit: id.to_string(),
            },
        );
        assert_eq!(code(&reply), ErrorCode::Failed);
        assert_eq!(core.session.selected_exits, vec![id]);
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
    fn disconnect_by_a_different_standard_caller_is_refused() {
        let mut core = core_with_block();
        let mut owner = hello_as(&mut core, Some(standard_user()));
        let r = send(
            &mut core,
            &mut owner,
            Request::Connect {
                params: params(false),
            },
        );
        assert!(r.line.result.is_some(), "{r:?}");
        let mut other = hello_as(&mut core, Some(filtered_admin()));
        let r = send(&mut core, &mut other, Request::Disconnect);
        assert_eq!(code(&r), ErrorCode::ForbiddenNotElevatedAdmin);
        assert_eq!(core.state(), SessionState::Connected);
        assert_eq!(core.session().disconnects, 0);
        assert_eq!(core.guard().unlock_calls, 0);
        // The owner can still disconnect.
        let r = send(&mut core, &mut owner, Request::Disconnect);
        assert!(r.line.result.is_some(), "{r:?}");
        assert_eq!(core.state(), SessionState::Idle);
    }

    #[test]
    fn unknown_owner_session_disconnect_needs_elevated_admin() {
        let mut core = core_with_block();
        // Session started by a caller whose identity could not be read.
        let mut anon = hello_as(&mut core, None);
        let r = send(
            &mut core,
            &mut anon,
            Request::Connect {
                params: params(false),
            },
        );
        assert!(r.line.result.is_some(), "{r:?}");
        // Neither an unknown caller nor a standard user may disconnect
        // it (P1-16 residual: unknown owner must not mean unrestricted).
        for caller in [None, Some(standard_user()), Some(filtered_admin())] {
            let mut other = hello_as(&mut core, caller);
            let r = send(&mut core, &mut other, Request::Disconnect);
            assert_eq!(code(&r), ErrorCode::ForbiddenNotElevatedAdmin);
            assert_eq!(core.state(), SessionState::Connected);
            assert_eq!(core.session().disconnects, 0);
        }
        // An elevated administrator may.
        let mut admin = hello_as(&mut core, Some(elevated_admin()));
        let r = send(&mut core, &mut admin, Request::Disconnect);
        assert!(r.line.result.is_some(), "{r:?}");
        assert_eq!(core.state(), SessionState::Idle);
    }

    #[test]
    fn malformed_sid_owner_is_treated_as_unknown() {
        let mut core = core_with_block();
        let malformed = CallerIdentity {
            sid: "not-a-sid".into(),
            is_admin_member: false,
            is_elevated: false,
            is_interactive: true,
        };
        let mut owner = hello_as(&mut core, Some(malformed));
        let r = send(
            &mut core,
            &mut owner,
            Request::Connect {
                params: params(false),
            },
        );
        assert!(r.line.result.is_some(), "{r:?}");
        let mut other = hello_as(&mut core, Some(standard_user()));
        assert_eq!(
            code(&send(&mut core, &mut other, Request::Disconnect)),
            ErrorCode::ForbiddenNotElevatedAdmin
        );
        assert_eq!(core.state(), SessionState::Connected);
    }

    #[test]
    fn unknown_owner_retry_needs_elevated_admin_while_cleanup_pends() {
        let mut core = ServiceCore::new(
            FakeGuard::default(),
            FakeSession {
                fail_disconnect: true,
                retain_failed_cleanup: true,
                ..Default::default()
            },
        );
        let mut anon = hello_as(&mut core, None);
        let r = send(
            &mut core,
            &mut anon,
            Request::Connect {
                params: params(false),
            },
        );
        assert!(r.line.result.is_some(), "{r:?}");
        // Elevated admin disconnect attempt fails; cleanup pends and the
        // unknown owner is retained.
        let mut admin = hello_as(&mut core, Some(elevated_admin()));
        assert_eq!(
            code(&send(&mut core, &mut admin, Request::Disconnect)),
            ErrorCode::Failed
        );
        assert!(core.session().cleanup_pending());
        assert_eq!(core.session().disconnects, 1);
        for caller in [None, Some(standard_user())] {
            let mut other = hello_as(&mut core, caller);
            assert_eq!(
                code(&send(&mut core, &mut other, Request::Retry)),
                ErrorCode::ForbiddenNotElevatedAdmin
            );
            // The refused retry never touched the retained session.
            assert_eq!(core.session().disconnects, 1);
        }
        // The elevated administrator may retry (cleanup runs, fails again).
        assert_eq!(
            code(&send(&mut core, &mut admin, Request::Retry)),
            ErrorCode::Failed
        );
        assert_eq!(core.session().disconnects, 2);
    }

    #[test]
    fn elevated_admin_may_disconnect_another_callers_session() {
        let mut core = core_with_block();
        let mut owner = hello_as(&mut core, Some(standard_user()));
        let r = send(
            &mut core,
            &mut owner,
            Request::Connect {
                params: params(false),
            },
        );
        assert!(r.line.result.is_some(), "{r:?}");
        let mut admin = hello_as(&mut core, Some(elevated_admin()));
        let r = send(&mut core, &mut admin, Request::Disconnect);
        assert!(r.line.result.is_some(), "{r:?}");
        assert_eq!(core.state(), SessionState::Idle);
    }

    #[test]
    fn retry_by_a_different_standard_caller_is_refused_while_cleanup_pends() {
        let mut core = ServiceCore::new(
            FakeGuard::default(),
            FakeSession {
                fail_disconnect: true,
                retain_failed_cleanup: true,
                ..Default::default()
            },
        );
        let mut owner = hello_as(&mut core, Some(standard_user()));
        let r = send(
            &mut core,
            &mut owner,
            Request::Connect {
                params: params(false),
            },
        );
        assert!(r.line.result.is_some(), "{r:?}");
        assert_eq!(
            code(&send(&mut core, &mut owner, Request::Disconnect)),
            ErrorCode::Failed
        );
        assert!(core.session().cleanup_pending());
        assert_eq!(core.session().disconnects, 1);
        let mut other = hello_as(&mut core, Some(filtered_admin()));
        let r = send(&mut core, &mut other, Request::Retry);
        assert_eq!(code(&r), ErrorCode::ForbiddenNotElevatedAdmin);
        // The refused retry never touched the retained session.
        assert_eq!(core.session().disconnects, 1);
        // The owner may retry (its cleanup attempt runs and fails again).
        let r = send(&mut core, &mut owner, Request::Retry);
        assert_eq!(code(&r), ErrorCode::Failed);
        assert_eq!(core.session().disconnects, 2);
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
    fn status_observes_a_dead_dataplane_and_downgrades_from_protected() {
        let mut core = diagnostic_core(1);
        let mut conn = hello(&mut core);
        let r = send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(false),
            },
        );
        assert!(r.line.result.is_some(), "{r:?}");
        core.session.observation = Some(d::BackendObservation {
            context: Some(core.observation_context.clone()),
            ..backend_observation(core.diagnostic_stamp(), true)
        });
        let Response::Status { status } = send(&mut core, &mut conn, Request::Status)
            .line
            .result
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(status.session, SessionState::Idle);
        assert!(matches!(
            status.ui,
            UiState::Blocked {
                reason: BlockReason::ConnectFailed
            }
        ));
        // No auto-unlock: the block stays, only the reported state drops.
        assert_eq!(core.guard().unlock_calls, 0);
        assert_eq!(status.guard.map(|g| g.block_filters), Some(2));
        // A second poll stays downgraded without advancing diagnostics again.
        let generation = core.diagnostic_stamp().unwrap().generation;
        let Response::Status { status } = send(&mut core, &mut conn, Request::Status)
            .line
            .result
            .unwrap()
        else {
            panic!()
        };
        assert!(matches!(
            status.ui,
            UiState::Blocked {
                reason: BlockReason::ConnectFailed
            }
        ));
        assert_eq!(core.diagnostic_stamp().unwrap().generation, generation);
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

    fn pending_cleanup(unlock_on_exit: bool) -> (Core, Connection) {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        send(
            &mut core,
            &mut conn,
            Request::Connect {
                params: params(unlock_on_exit),
            },
        );
        core.session.retain_failed_cleanup = true;
        core.session.fail_disconnect = true;
        let previous = core.revision();
        assert_eq!(
            code(&send(&mut core, &mut conn, Request::Disconnect)),
            ErrorCode::Failed
        );
        assert!(
            core.revision() > previous,
            "public active-to-cleanup transition changes revision"
        );
        (core, conn)
    }

    #[test]
    fn pending_cleanup_is_idle_blocked_and_never_runs_active_work() {
        let (mut core, mut conn) = pending_cleanup(false);
        let Some(Response::Status { status }) =
            send(&mut core, &mut conn, Request::Status).line.result
        else {
            panic!()
        };
        assert_eq!(status.session, SessionState::Idle);
        assert_eq!(
            status.ui,
            UiState::Blocked {
                reason: BlockReason::ConnectFailed
            }
        );
        let Some(Response::Check { report }) =
            send(&mut core, &mut conn, Request::Check { egress: true })
                .line
                .result
        else {
            panic!()
        };
        assert_eq!(report.session, SessionState::Idle);
        assert_eq!(report.egress, EgressCheck::NoSession);
        assert_ne!(report.first_hop, FirstHopCheck::Pinned);
        assert_eq!(core.session.probes, 0);
        assert_eq!(
            code(&send(
                &mut core,
                &mut conn,
                Request::UpdateSubscription { url: None }
            )),
            ErrorCode::BlockedNoSession
        );
        assert!(core.session.sub_updates.is_empty());
        assert_eq!(core.on_network_change(), NetChangeReport::NoSession);
        assert_eq!(core.session.refreshes, 0);
        assert_eq!(
            code(&send(
                &mut core,
                &mut conn,
                Request::Connect {
                    params: params(false)
                }
            )),
            ErrorCode::Failed
        );
        assert_eq!(core.session.connects.len(), 1);
    }

    #[test]
    fn explicit_retry_retries_cleanup_and_connects_only_after_it_succeeds() {
        let (mut core, mut conn) = pending_cleanup(false);
        assert_eq!(
            code(&send(&mut core, &mut conn, Request::Retry)),
            ErrorCode::Failed
        );
        assert_eq!(core.session.disconnects, 2);
        assert_eq!(core.session.connects.len(), 1);
        core.session.fail_disconnect = false;
        assert_eq!(
            send(&mut core, &mut conn, Request::Retry).line.result,
            Some(Response::Connected)
        );
        assert_eq!(core.session.disconnects, 3);
        assert_eq!(core.session.connects.len(), 2);
        assert_eq!(core.guard.unlock_calls, 0);
    }

    #[test]
    fn pending_retry_authorizes_before_cleanup_and_does_not_unlock_on_exit() {
        let (mut core, mut admin) = pending_cleanup(true);
        for caller in [standard_user(), filtered_admin()] {
            let mut user = hello_as(&mut core, Some(caller));
            assert_eq!(
                code(&send(&mut core, &mut user, Request::Retry)),
                ErrorCode::ForbiddenNotElevatedAdmin
            );
            assert_eq!(core.session.disconnects, 1);
            assert_eq!(core.session.connects.len(), 1);
        }
        core.session.fail_disconnect = false;
        assert_eq!(
            send(&mut core, &mut admin, Request::Retry).line.result,
            Some(Response::Connected)
        );
        assert_eq!(core.session.disconnects, 2);
        assert_eq!(core.session.connects.len(), 2);
        assert_eq!(
            core.guard.unlock_calls, 0,
            "Retry cleanup never executes unlock_on_exit"
        );
        assert!(
            core.unlock_on_exit,
            "the newly connected session preserves its original parameter"
        );
    }

    #[test]
    fn repeated_stop_really_retries_pending_cleanup_even_after_internal_idle() {
        let (mut core, _conn) = pending_cleanup(true);
        for expected in [2, 3] {
            let report = core.on_stop();
            assert!(report.disconnect_error.is_some());
            assert!(report.block_kept);
            assert_eq!(core.session.disconnects, expected);
            assert!(core.session.cleanup_pending());
            assert_eq!(core.state, SessionState::Idle);
        }
        core.session.fail_disconnect = false;
        assert!(core.on_stop().disconnect_error.is_none());
        assert_eq!(core.session.disconnects, 4);
        assert!(!core.session.cleanup_pending());
        assert_eq!(core.guard.unlock_calls, 0);
    }

    #[test]
    fn pending_owner_does_not_bypass_explicit_unlock_authorization_or_disconnect_first() {
        let (mut core, mut admin) = pending_cleanup(false);
        let mut user = hello_as(&mut core, Some(standard_user()));
        assert_eq!(
            code(&send(&mut core, &mut user, unlock())),
            ErrorCode::ForbiddenNotElevatedAdmin
        );
        assert_eq!(
            code(&send(&mut core, &mut admin, unlock())),
            ErrorCode::DisconnectFirst
        );
        assert_eq!(core.guard.unlock_calls, 0);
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
    fn ordinary_unlock_requires_clean_readback() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        core.guard.fail_status = true;
        assert_eq!(
            code(&send(&mut core, &mut conn, unlock())),
            ErrorCode::Failed
        );
        assert_eq!(core.guard.unlock_calls, 1);
        assert!(!core.guard.installed);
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
            front_ref: None,
            unlock_on_exit: true,
            clash_bin: None,
            wintun_dll: None,
            imported_landing: false,
            stored_subscription: false,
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

    fn status_of(core: &mut Core, conn: &mut Connection) -> StatusReport {
        match send(core, conn, Request::Status).line.result {
            Some(Response::Status { status }) => status,
            other => panic!("{other:?}"),
        }
    }

    fn connect(core: &mut Core, conn: &mut Connection, unlock_on_exit: bool) -> Reply {
        send(
            core,
            conn,
            Request::Connect {
                params: params(unlock_on_exit),
            },
        )
    }

    #[test]
    fn ui_state_derivation_covers_all_four_states() {
        let blocking = GuardSummary {
            provider_present: true,
            sublayer_present: true,
            permit_filters: 3,
            block_filters: 2,
        };
        let clean = GuardSummary::default();
        let idle = SessionState::Idle;
        let up = SessionState::Connected;
        assert_eq!(
            derive_ui_state(true, idle, Ok(&clean), None),
            UiState::Connecting
        );
        assert_eq!(
            derive_ui_state(false, up, Ok(&blocking), None),
            UiState::Protected
        );
        assert_eq!(
            derive_ui_state(false, up, Ok(&clean), None),
            UiState::Unprotected
        );
        assert_eq!(
            derive_ui_state(false, idle, Ok(&clean), Some(BlockReason::ConnectFailed)),
            UiState::Unprotected
        );
        assert_eq!(
            derive_ui_state(false, idle, Ok(&blocking), None),
            UiState::Blocked {
                reason: BlockReason::FoundAtStartup
            }
        );
        assert_eq!(
            derive_ui_state(
                false,
                idle,
                Ok(&blocking),
                Some(BlockReason::KeptAfterDisconnect)
            ),
            UiState::Blocked {
                reason: BlockReason::KeptAfterDisconnect
            }
        );
        assert_eq!(
            derive_ui_state(false, up, Err(()), None),
            UiState::Blocked {
                reason: BlockReason::GuardUnreadable
            }
        );
    }

    #[test]
    fn status_tracks_ui_state_and_revision_through_a_session() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        let s0 = status_of(&mut core, &mut conn);
        assert_eq!(
            s0.ui,
            UiState::Blocked {
                reason: BlockReason::FoundAtStartup
            }
        );
        assert!(connect(&mut core, &mut conn, false).line.result.is_some());
        let s1 = status_of(&mut core, &mut conn);
        assert_eq!(s1.ui, UiState::Protected);
        assert!(s1.revision > s0.revision);
        // Polling without a change keeps the revision.
        assert_eq!(status_of(&mut core, &mut conn).revision, s1.revision);
        send(&mut core, &mut conn, Request::Disconnect);
        let s2 = status_of(&mut core, &mut conn);
        assert_eq!(
            s2.ui,
            UiState::Blocked {
                reason: BlockReason::KeptAfterDisconnect
            }
        );
        assert!(s2.revision > s1.revision);
        send(&mut core, &mut conn, unlock());
        let s3 = status_of(&mut core, &mut conn);
        assert_eq!(s3.ui, UiState::Unprotected);
        assert!(s3.revision > s2.revision);
    }

    #[test]
    fn failed_connect_reports_blocked_connect_failed() {
        let mut core = core_with_block();
        core.session.fail_connect = true;
        let mut conn = hello(&mut core);
        assert_eq!(
            code(&connect(&mut core, &mut conn, false)),
            ErrorCode::Failed
        );
        assert_eq!(
            status_of(&mut core, &mut conn).ui,
            UiState::Blocked {
                reason: BlockReason::ConnectFailed
            }
        );
        assert_eq!(core.guard().unlock_calls, 0);
    }

    #[test]
    fn unreadable_guard_is_blocked_not_unprotected() {
        let mut core = core_with_block();
        core.guard.fail_status = true;
        let mut conn = hello(&mut core);
        assert_eq!(
            status_of(&mut core, &mut conn).ui,
            UiState::Blocked {
                reason: BlockReason::GuardUnreadable
            }
        );
    }

    #[test]
    fn connect_needs_exactly_one_landing_source() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        let mut both = params(false);
        both.imported_landing = true;
        let mut neither = params(false);
        neither.exit_file.clear();
        for p in [both, neither] {
            let r = send(&mut core, &mut conn, Request::Connect { params: p });
            assert_eq!(code(&r), ErrorCode::BadRequest);
        }
        assert!(core.session().connects.is_empty());
        let mut imported = params(false);
        imported.exit_file.clear();
        imported.imported_landing = true;
        let r = send(&mut core, &mut conn, Request::Connect { params: imported });
        assert!(r.line.result.is_some(), "{r:?}");
    }

    #[test]
    fn retry_reuses_last_params_as_the_retrying_caller() {
        let mut core = core_with_block();
        let mut user = hello_as(&mut core, Some(standard_user()));
        assert_eq!(
            code(&send(&mut core, &mut user, Request::Retry)),
            ErrorCode::NothingToRetry
        );
        core.session.fail_connect = true;
        assert_eq!(
            code(&connect(&mut core, &mut user, false)),
            ErrorCode::Failed
        );
        core.session.fail_connect = false;
        let mut other = hello_as(&mut core, Some(filtered_admin()));
        let r = send(&mut core, &mut other, Request::Retry);
        assert_eq!(r.line.result, Some(Response::Connected), "{r:?}");
        assert_eq!(core.session().connects.len(), 2);
        assert_eq!(core.session().connects[0], core.session().connects[1]);
        assert_eq!(
            core.session().callers,
            vec![Some(standard_user().sid), Some(filtered_admin().sid)]
        );
        assert_eq!(
            code(&send(&mut core, &mut other, Request::Retry)),
            ErrorCode::AlreadyConnected
        );
    }

    #[test]
    fn retry_with_unlock_on_exit_needs_elevated_admin() {
        let mut core = core_with_block();
        let mut admin = hello(&mut core);
        core.session.fail_connect = true;
        assert_eq!(
            code(&connect(&mut core, &mut admin, true)),
            ErrorCode::Failed
        );
        core.session.fail_connect = false;
        for c in [None, Some(standard_user()), Some(filtered_admin())] {
            let mut conn = hello_as(&mut core, c);
            assert_eq!(
                code(&send(&mut core, &mut conn, Request::Retry)),
                ErrorCode::ForbiddenNotElevatedAdmin
            );
        }
        assert_eq!(core.session().connects.len(), 1);
        let r = send(&mut core, &mut admin, Request::Retry);
        assert_eq!(r.line.result, Some(Response::Connected));
    }

    #[test]
    fn unauthorized_connect_is_not_retryable() {
        let mut core = core_with_block();
        let mut user = hello_as(&mut core, Some(standard_user()));
        assert_eq!(
            code(&connect(&mut core, &mut user, true)),
            ErrorCode::ForbiddenNotElevatedAdmin
        );
        assert_eq!(
            code(&send(&mut core, &mut user, Request::Retry)),
            ErrorCode::NothingToRetry
        );
    }

    #[test]
    fn import_check_and_log_dir_are_open_to_the_interactive_user() {
        let mut core = core_with_block().with_log_dir(Some(r"C:\ProgramData\Nextfo\logs".into()));
        let mut user = hello_as(&mut core, Some(standard_user()));
        let r = send(
            &mut core,
            &mut user,
            Request::ImportLanding {
                path: r"C:\Users\u\exit.yaml".into(),
            },
        );
        assert!(
            matches!(r.line.result, Some(Response::Imported { .. })),
            "{r:?}"
        );
        assert_eq!(
            core.session().imports,
            vec![(
                r"C:\Users\u\exit.yaml".to_string(),
                Some(standard_user().sid)
            )]
        );
        let r = send(&mut core, &mut user, Request::Check { egress: false });
        assert_eq!(
            r.line.result,
            Some(Response::Check {
                report: CheckReport {
                    service: ServiceCheck::Ok,
                    guard: GuardCheck::Blocking,
                    session: SessionState::Idle,
                    first_hop: FirstHopCheck::NoCache,
                    egress: EgressCheck::NoSession,
                    egress_country: None,
                }
            })
        );
        let r = send(&mut core, &mut user, Request::OpenLogDir);
        assert_eq!(
            r.line.result,
            Some(Response::LogDir {
                path: r"C:\ProgramData\Nextfo\logs".into()
            })
        );
        assert_eq!(core.guard().unlock_calls, 0);
    }

    #[test]
    fn check_while_connected_and_with_unreadable_guard() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        connect(&mut core, &mut conn, false);
        core.guard.fail_status = true;
        match send(&mut core, &mut conn, Request::Check { egress: false })
            .line
            .result
        {
            Some(Response::Check { report }) => {
                assert_eq!(report.guard, GuardCheck::Unreadable);
                assert_eq!(report.session, SessionState::Connected);
                assert_eq!(report.first_hop, FirstHopCheck::Pinned);
                assert_eq!(report.egress, EgressCheck::NotRequested);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn guard_check_distinguishes_partial() {
        let partial = GuardSummary {
            provider_present: true,
            sublayer_present: false,
            permit_filters: 0,
            block_filters: 0,
        };
        assert_eq!(guard_check(Ok(&partial)), GuardCheck::Partial);
        assert_eq!(guard_check(Ok(&GuardSummary::default())), GuardCheck::Clean);
    }

    #[test]
    fn log_dir_without_logging_is_unsupported() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        assert_eq!(
            code(&send(&mut core, &mut conn, Request::OpenLogDir)),
            ErrorCode::Unsupported
        );
    }

    #[test]
    fn v2_commands_are_audited_with_enums_only() {
        let sink = MemorySink::default();
        let probe = sink.clone();
        let mut core = core_with_block()
            .with_audit(sink)
            .with_log_dir(Some(r"C:\ProgramData\Nextfo\logs".into()));
        core.session.fail_import = true;
        let mut user = hello_as(&mut core, Some(standard_user()));
        send(
            &mut core,
            &mut user,
            Request::ImportLanding {
                path: r"C:\Users\u\exit.yaml".into(),
            },
        );
        send(&mut core, &mut user, Request::Check { egress: false });
        send(&mut core, &mut user, Request::OpenLogDir);
        send(&mut core, &mut user, Request::Retry);
        let recs = probe.records();
        let ops: Vec<_> = recs.iter().map(|r| (r.op, r.outcome)).collect();
        assert_eq!(
            ops,
            vec![
                (
                    AuditOp::ImportLanding,
                    AuditOutcome::Error {
                        code: ErrorCode::Failed
                    }
                ),
                (AuditOp::Check, AuditOutcome::Checked),
                (AuditOp::OpenLogDir, AuditOutcome::LogDirReturned),
                (
                    AuditOp::Retry,
                    AuditOutcome::Error {
                        code: ErrorCode::NothingToRetry
                    }
                ),
            ]
        );
        for r in recs.iter() {
            let line = serde_json::to_string(r).unwrap();
            assert!(!contains_ip_like(&line), "{line}");
            assert!(!line.contains("yaml"), "{line}");
            assert!(!line.contains("ProgramData"), "{line}");
        }
    }

    fn update(url: Option<&str>) -> Request {
        Request::UpdateSubscription {
            url: url.map(|u| SecretUrl(u.into())),
        }
    }

    const SUB_URL: &str = "https://sub.example.com/link?token=s3cret-token";

    #[test]
    fn downloaded_exit_content_still_requires_a_clean_idle_guard() {
        let mut core = core_with_block();
        let mut user = hello_as(&mut core, Some(standard_user()));
        let request = Request::ImportExitContent {
            content: crate::protocol::ExitContent::new("private-credential".into()).unwrap(),
        };
        assert!(!format!("{request:?}").contains("private-credential"));
        assert_eq!(
            code(&send(&mut core, &mut user, request)),
            ErrorCode::BlockedNoSession
        );
    }

    #[test]
    fn exit_link_import_never_opens_a_path_through_the_block() {
        let import = || Request::ImportExits {
            path: None,
            url: Some(SecretUrl(SUB_URL.into())),
        };
        let mut core = core_with_block();
        let mut user = hello_as(&mut core, Some(standard_user()));
        let r = send(&mut core, &mut user, import());
        assert_eq!(code(&r), ErrorCode::BlockedNoSession);
        assert!(!r.line.error.unwrap().message.contains("s3cret"));
        // An unreadable guard counts as blocked.
        core.guard.fail_status = true;
        let r = send(&mut core, &mut user, import());
        assert_eq!(code(&r), ErrorCode::BlockedNoSession);
        // A clean guard reaches the backend, which this fake does not support.
        let mut core = ServiceCore::new(FakeGuard::default(), FakeSession::default());
        let mut user = hello_as(&mut core, Some(standard_user()));
        let r = send(&mut core, &mut user, import());
        assert_eq!(code(&r), ErrorCode::Unsupported);
    }

    #[test]
    fn subscription_fetch_never_opens_a_path_through_the_block() {
        // Block installed, no session: refused before the backend.
        let mut core = core_with_block();
        let mut user = hello_as(&mut core, Some(standard_user()));
        let r = send(&mut core, &mut user, update(Some(SUB_URL)));
        assert_eq!(code(&r), ErrorCode::BlockedNoSession);
        assert!(!r.line.error.unwrap().message.contains("s3cret"));
        // Unreadable guard counts as blocked.
        core.guard.fail_status = true;
        assert_eq!(
            code(&send(&mut core, &mut user, update(None))),
            ErrorCode::BlockedNoSession
        );
        assert!(core.session().sub_updates.is_empty());
        // Session running: the fetch goes through the tunnel.
        core.guard.fail_status = false;
        connect(&mut core, &mut user, false);
        // Missing or inconclusive process evidence fails closed.
        assert_eq!(
            code(&send(&mut core, &mut user, update(None))),
            ErrorCode::BlockedNoSession
        );
        core.session.observation = Some(d::BackendObservation {
            context: Some(core.observation_context.clone()),
            stamp: core.diagnostic_stamp(),
            process: d::ProcessObservation::Unknown,
            ..Default::default()
        });
        assert_eq!(
            code(&send(&mut core, &mut user, update(None))),
            ErrorCode::BlockedNoSession
        );
        assert!(core.session.sub_updates.is_empty());
        core.session.observation.as_mut().unwrap().process = d::ProcessObservation::Running;
        let r = send(&mut core, &mut user, update(Some(SUB_URL)));
        assert_eq!(
            r.line.result,
            Some(Response::SubscriptionUpdated {
                usable_fronts: 2,
                skipped: 1
            })
        );
        // No block at all: direct.
        let mut core = ServiceCore::new(FakeGuard::default(), FakeSession::default());
        let mut user = hello_as(&mut core, Some(standard_user()));
        assert!(send(&mut core, &mut user, update(None))
            .line
            .result
            .is_some());
        assert_eq!(core.session().sub_updates, vec![None]);
        // Never an unlock on the way.
        assert_eq!(core.guard().unlock_calls, 0);
    }

    #[test]
    fn subscription_update_is_audited_without_the_url() {
        let sink = MemorySink::default();
        let probe = sink.clone();
        let mut core =
            ServiceCore::new(FakeGuard::default(), FakeSession::default()).with_audit(sink);
        let mut user = hello_as(&mut core, Some(standard_user()));
        send(&mut core, &mut user, update(Some(SUB_URL)));
        core.session.fail_update = true;
        send(&mut core, &mut user, update(Some(SUB_URL)));
        let recs = probe.records();
        assert_eq!(
            recs.iter().map(|r| (r.op, r.outcome)).collect::<Vec<_>>(),
            vec![
                (
                    AuditOp::UpdateSubscription,
                    AuditOutcome::SubscriptionUpdated { usable_fronts: 2 }
                ),
                (
                    AuditOp::UpdateSubscription,
                    AuditOutcome::Error {
                        code: ErrorCode::Failed
                    }
                ),
            ]
        );
        for r in recs.iter() {
            let line = r.to_line();
            assert!(
                !line.contains("s3cret") && !line.contains("example.com"),
                "{line}"
            );
        }
    }

    #[test]
    fn list_fronts_is_open_to_the_user_in_any_state_and_audited_by_count() {
        let sink = MemorySink::default();
        let probe = sink.clone();
        // Blocked with no session: still a local read.
        let mut core = core_with_block().with_audit(sink);
        let mut user = hello_as(&mut core, Some(standard_user()));
        let reply = send(&mut core, &mut user, Request::ListFronts).line;
        let Some(Response::Fronts {
            fronts, skipped, ..
        }) = reply.result
        else {
            panic!("{reply:?}")
        };
        assert_eq!((fronts.len(), skipped), (2, 1));
        core.session.fail_list = true;
        let reply = send(&mut core, &mut user, Request::ListFronts).line;
        assert_eq!(reply.error.unwrap().code, ErrorCode::Failed);
        assert_eq!(core.session().lists, 2);
        assert_eq!(core.guard().unlock_calls, 0);
        let recs = probe.records();
        assert_eq!(
            recs.iter().map(|r| (r.op, r.outcome)).collect::<Vec<_>>(),
            vec![
                (AuditOp::ListFronts, AuditOutcome::FrontsListed { count: 2 }),
                (
                    AuditOp::ListFronts,
                    AuditOutcome::Error {
                        code: ErrorCode::Failed
                    }
                ),
            ]
        );
        // Neither names nor ids reach the audit log.
        for r in recs.iter() {
            let line = r.to_line();
            assert!(
                !line.contains("front-a") && !line.contains("0a1b2c3d4e5f"),
                "{line}"
            );
        }
    }

    #[test]
    fn front_ref_needs_the_stored_subscription_and_no_other_selector() {
        let mut core = ServiceCore::new(FakeGuard::default(), FakeSession::default());
        let mut user = hello_as(&mut core, Some(standard_user()));
        let base = ConnectParams {
            exit_file: String::new(),
            imported_landing: true,
            stored_subscription: true,
            sub_file: None,
            front_id: None,
            front_name: None,
            front_ref: Some("0a1b2c3d4e5f-0".into()),
            unlock_on_exit: false,
            clash_bin: None,
            wintun_dll: None,
        };
        for bad in [
            ConnectParams {
                stored_subscription: false,
                ..base.clone()
            },
            ConnectParams {
                front_id: Some("0123456789abcdef0123456789abcdef".into()),
                ..base.clone()
            },
            ConnectParams {
                front_name: Some("front-a".into()),
                ..base.clone()
            },
        ] {
            let reply = send(&mut core, &mut user, Request::Connect { params: bad }).line;
            assert_eq!(reply.error.unwrap().code, ErrorCode::BadRequest);
        }
        assert!(core.session().connects.is_empty());
        let reply = send(&mut core, &mut user, Request::Connect { params: base }).line;
        assert_eq!(reply.result, Some(Response::Connected));
    }

    #[test]
    fn egress_probe_runs_only_inside_a_protected_session() {
        let check = |core: &mut Core, conn: &mut Connection, egress| match send(
            core,
            conn,
            Request::Check { egress },
        )
        .line
        .result
        {
            Some(Response::Check { report }) => (report.egress, report.egress_country),
            other => panic!("{other:?}"),
        };
        let mut core = core_with_block();
        let mut user = hello_as(&mut core, Some(standard_user()));
        assert_eq!(
            check(&mut core, &mut user, true),
            (EgressCheck::NoSession, None)
        );
        connect(&mut core, &mut user, false);
        assert_eq!(
            check(&mut core, &mut user, false),
            (EgressCheck::NotRequested, None)
        );
        assert_eq!(
            check(&mut core, &mut user, true),
            (EgressCheck::MatchesLanding, CountryCode::parse("NL"))
        );
        assert_eq!(core.session().probes, 1);
        // Session but no block (removed outside the service): not run.
        core.guard.installed = false;
        assert_eq!(
            check(&mut core, &mut user, true),
            (EgressCheck::NotProtected, None)
        );
        assert_eq!(core.session().probes, 1);
    }

    #[test]
    fn egress_result_is_discarded_when_protection_cannot_be_reverified() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        assert!(connect(&mut core, &mut conn, false).line.result.is_some());
        core.guard.fail_status_at = Some(core.guard.status_calls + 2);
        let reply = send(&mut core, &mut conn, Request::Check { egress: true });
        let Some(Response::Check { report }) = reply.line.result else {
            panic!()
        };
        assert_eq!(report.guard, GuardCheck::Unreadable);
        assert_eq!(report.egress, EgressCheck::NotProtected);
        assert_eq!(report.egress_country, None);
        assert_eq!(core.session.probes, 1);
    }

    #[test]
    fn connect_takes_at_most_one_front_source() {
        let mut core = core_with_block();
        let mut conn = hello(&mut core);
        let mut p = params(false);
        p.sub_file = Some(r"C:\nextfo\sub.yaml".into());
        p.stored_subscription = true;
        p.front_name = Some("f".into());
        let r = send(&mut core, &mut conn, Request::Connect { params: p });
        assert_eq!(code(&r), ErrorCode::BadRequest);
        assert!(core.session().connects.is_empty());
    }
}
