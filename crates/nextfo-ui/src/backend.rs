//! Talking to the Nextfo Guard service: a [`Backend`] trait (the real pipe
//! through `nextfo_service::client`, or a fake in tests) and the worker loop
//! that polls `status` and runs commands off the UI thread.

#[cfg(any(windows, test))]
#[path = "exit_link.rs"]
mod exit_link;
#[cfg(windows)]
#[path = "shared_display.rs"]
pub(crate) mod shared_display;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use nextfo_service::client::{ClientError, FailureKind};
use nextfo_service::protocol::{
    ConnectParams, ExitInfo, FrontCheckPath, FrontCheckResult, FrontHealth, LandingSummary,
    Request, Response, SecretUrl, StatusReport, UNLOCK_CONFIRM,
};

use crate::model::{Command, Failure, FrontsView, Outcome};
use nextfo_service::diagnostic_client::{Compatibility, DiagnosticRead, ReadFailure};
use nextfo_service::diagnostics::{
    DiagnosticReport, DiagnosticSession, Freshness, GuardObservation, ProcessObservation,
    SnapshotStamp,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticketed<T> {
    pub ticket: u64,
    pub value: T,
}

pub fn sanitize_status(mut status: StatusReport) -> StatusReport {
    if status.guard_error.is_some() {
        status.guard_error = Some("guard state unavailable".into());
    }
    status
}

pub fn eligible_stamp(read: &DiagnosticRead) -> Option<SnapshotStamp> {
    match read {
        DiagnosticRead::Detailed(DiagnosticReport {
            freshness: Freshness::Current,
            session: DiagnosticSession::Active,
            guard: GuardObservation::Blocking,
            process: ProcessObservation::Running,
            cleanup_pending: false,
            stamp,
            ..
        }) => stamp.clone(),
        _ => None,
    }
}
pub fn cleanup_metadata_current(read: &DiagnosticRead) -> bool {
    matches!(read, DiagnosticRead::Detailed(r) if
        (r.freshness == Freshness::Current && r.stamp.is_some()) || r.freshness == Freshness::IdentityUnavailable)
}
pub fn cleanup_pending_confirmed(read: &DiagnosticRead) -> bool {
    cleanup_metadata_current(read)
        && matches!(read, DiagnosticRead::Detailed(r) if r.cleanup_pending && r.session == DiagnosticSession::CleanupPending)
}

fn unavailable_diagnostic() -> DiagnosticRead {
    DiagnosticRead::Fallback {
        compatibility: Compatibility::Unconfirmed,
        diagnostic_failure: ReadFailure::Rejected(nextfo_service::protocol::ErrorCode::Unsupported),
        status: Err(ReadFailure::Rejected(
            nextfo_service::protocol::ErrorCode::Unsupported,
        )),
    }
}

/// Fallback when WaitChange is quiet. Jobs interrupt this wait immediately.
pub const POLL_INTERVAL: Duration = Duration::from_secs(15);

/// One request / reply exchange with the service.
pub trait Backend {
    /// None means not in a usable SCM startup state. Only the native
    /// backend observes SCM, and only once at launch or in the short window.
    fn startup_pending(&mut self) -> Result<Option<bool>, Failure> {
        Ok(None)
    }

    fn startup_read(
        &mut self,
        _deadline: Instant,
    ) -> Result<(DiagnosticRead, StatusReport), Failure> {
        Err(Failure::Unreachable)
    }
    fn diagnose(&mut self) -> DiagnosticRead {
        unavailable_diagnostic()
    }
    // None means a subscribed writer invalidated its publication. Do not
    // compete for its owner lock or treat the old state as a new sample.
    fn display_snapshot(&mut self) -> Option<nextfo_service::diagnostic_client::SnapshotRead> {
        Some(self.snapshot())
    }
    fn snapshot(&mut self) -> nextfo_service::diagnostic_client::SnapshotRead {
        nextfo_service::diagnostic_client::SnapshotRead {
            diagnostic: self.diagnose(),
            status: None,
            snapshot_failure: None,
        }
    }
    fn call_observed(
        &mut self,
        request: Request,
        _accepted: &mut dyn FnMut(u64),
    ) -> Result<Response, Failure> {
        self.call(request)
    }
    /// Sends `request`, returns the reply.
    fn call(&mut self, request: Request) -> Result<Response, Failure>;
    fn release_protection(&mut self) -> Result<(), Failure> {
        Err(Failure::ElevationFailed)
    }
    /// Explicit confirmed unlock; production supplies an elevated adjacent CLI.
    fn unlock(&mut self) -> Result<(), Failure> {
        match self.call(request_for(Command::Unlock, None))? {
            // An unlock that deleted nothing and was not a no-op did
            // not do what was asked; treat it as a protocol violation
            // rather than success.
            Response::Unlocked {
                filters_deleted,
                was_noop,
            } if filters_deleted > 0 || was_noop => Ok(()),
            _ => Err(Failure::Protocol),
        }
    }
    /// Short read with a remaining recovery budget. Fakes complete inline.
    fn status(&mut self, _budget: Duration) -> Result<Response, Failure> {
        self.call(Request::Status)
    }
}

/// Authenticated per-request transport. The service separates read,
/// command and emergency admission.
#[derive(Debug, Default)]
pub struct PipeBackend;

impl Backend for PipeBackend {
    #[cfg(windows)]
    fn startup_pending(&mut self) -> Result<Option<bool>, Failure> {
        nextfo_service::windows::scm::startup_pending().map_err(|_| Failure::Unreachable)
    }

    fn startup_read(
        &mut self,
        deadline: Instant,
    ) -> Result<(DiagnosticRead, StatusReport), Failure> {
        nextfo_service::diagnostic_client::startup_snapshot_until(&client_name(), deadline).map_err(
            |err| match err {
                ReadFailure::Rejected(code) => Failure::Rejected(code),
                ReadFailure::Transport(f) => failure_of(ClientError::Failed(f)),
            },
        )
    }
    fn display_snapshot(&mut self) -> Option<nextfo_service::diagnostic_client::SnapshotRead> {
        #[cfg(windows)]
        if let Some(reader) = shared_display::reader() {
            let (diagnostic, status) = reader.read()?;
            return Some(nextfo_service::diagnostic_client::SnapshotRead {
                diagnostic: DiagnosticRead::Detailed(diagnostic),
                status: Some(status),
                snapshot_failure: None,
            });
        }
        Some(nextfo_service::diagnostic_client::snapshot(&client_name()))
    }
    fn diagnose(&mut self) -> DiagnosticRead {
        nextfo_service::diagnostic_client::diagnose(&client_name())
    }
    fn call(&mut self, request: Request) -> Result<Response, Failure> {
        self.call_observed(request, &mut |_| {})
    }
    fn call_observed(
        &mut self,
        request: Request,
        accepted: &mut dyn FnMut(u64),
    ) -> Result<Response, Failure> {
        // Confirmed UI Unlock has a separate privileged dispatch, never an
        // ordinary-token attempt (including after elevation fails).
        if matches!(
            request,
            Request::Unlock { .. } | Request::ReleaseProtection { .. }
        ) {
            return Err(Failure::Protocol);
        }
        #[cfg(windows)]
        let request = match request {
            Request::ImportExits {
                path: None,
                url: Some(url),
            } => exit_link::request(url)?,
            other => other,
        };
        let classify: fn(ClientError) -> Failure =
            if matches!(&request, Request::ImportLanding { .. }) {
                import_failure
            } else if matches!(
                &request,
                Request::ImportExits { .. } | Request::ImportExitContent { .. }
            ) {
                exit_import_failure
            } else if matches!(&request, Request::Connect { .. } | Request::Retry) {
                connect_failure
            } else if matches!(
                &request,
                Request::ImportSubscription { .. } | Request::UpdateSubscription { .. }
            ) {
                subscription_failure
            } else {
                failure_of
            };
        nextfo_service::client::call_pipe_observed(request, &client_name(), accepted)
            .map_err(classify)
    }

    fn unlock(&mut self) -> Result<(), Failure> {
        #[cfg(windows)]
        {
            let exe = std::env::current_exe().map_err(|_| Failure::ElevationFailed)?;
            crate::elevate::unlock_guard(
                &crate::elevate::ShellRunas,
                &exe,
                &crate::elevate::cli_looks_valid,
            )
        }
        #[cfg(not(windows))]
        {
            Err(Failure::ElevationFailed)
        }
    }

    #[cfg(windows)]
    fn release_protection(&mut self) -> Result<(), Failure> {
        let exe = std::env::current_exe().map_err(|_| Failure::ElevationFailed)?;
        crate::elevate::release_guard(
            &crate::elevate::ShellRunas,
            &exe,
            &crate::elevate::cli_looks_valid,
        )
    }

    fn status(&mut self, budget: Duration) -> Result<Response, Failure> {
        nextfo_service::client::call_status(&client_name(), budget).map_err(failure_of)
    }
}

/// `hello` client name.
pub fn client_name() -> String {
    format!("nextfo-ui {}", env!("CARGO_PKG_VERSION"))
}

fn exit_import_failure(e: ClientError) -> Failure {
    use crate::copy::Key;
    use nextfo_service::protocol::ErrorCode;
    if let ClientError::Rejected(p) = &e {
        if matches!(
            p.code,
            ErrorCode::Unsupported | ErrorCode::BadRequest | ErrorCode::VersionMismatch
        ) {
            return Failure::Subscription(Key::ExitUpdate);
        }
        if p.code == ErrorCode::Failed {
            let key = match p.message.as_str() {
                "no new node here could be added as an exit (already listed, or none usable)" => {
                    Key::ExitNoNew
                }
                "exit storage unavailable or full" => Key::ExitStorage,
                "subscription file could not be parsed (details withheld)"
                | "subscription file is not UTF-8"
                | "this is an exit file; fronts come only from a subscription" => Key::ExitInvalid,
                m if m.starts_with("subscription URL refused:") => Key::ExitAddress,
                _ => return subscription_failure(e),
            };
            return Failure::Subscription(key);
        }
    }
    subscription_failure(e)
}

fn subscription_failure(e: ClientError) -> Failure {
    use crate::copy::Key;
    if let ClientError::Rejected(p) = &e {
        if p.code == nextfo_service::protocol::ErrorCode::Failed {
            let m = p.message.as_str();
            if m.starts_with("subscription file refused: ") {
                return Failure::Subscription(Key::FrontRefused);
            }
            if m.starts_with("subscription fetch failed:") {
                return Failure::Subscription(Key::FrontFetch);
            }
            if m.starts_with("subscription URL refused:")
                || m == "no subscription URL stored for this user; give one"
            {
                return Failure::Subscription(Key::FrSubBadUrl);
            }
            if m == "subscription file could not be parsed (details withheld)"
                || m == "the subscription has no usable fronts; the stored copy was kept"
            {
                return Failure::Subscription(Key::FrontInvalid);
            }
        }
    }
    failure_of(e)
}
fn connect_failure(e: ClientError) -> Failure {
    use crate::model::ConnectIssue as C;
    use nextfo_service::protocol::ErrorCode;
    let ClientError::Rejected(p) = &e else {
        return failure_of(e);
    };
    if p.code != ErrorCode::Failed {
        return failure_of(e);
    }
    let msg = p.message.as_str();
    let issue = if let Some(detail) = msg
        .strip_prefix("session start failed: ")
        .and_then(|t| t.strip_suffix("; any Nextfo block stays"))
    {
        let (detail, phase) = [
            ("preparation: ", C::Preparation),
            ("foreign tunnel: ", C::OtherTun),
            ("guard phase 1: ", C::GuardOne),
            ("TUN start: ", C::Tun),
            ("plan validation: ", C::PlanValidation),
            ("guard phase 2: ", C::GuardTwo),
            ("dataplane liveness: ", C::Supervision),
            ("DNS setup: ", C::Dns),
        ]
        .into_iter()
        .find_map(|(prefix, phase)| detail.strip_prefix(prefix).map(|d| (d, phase)))
        .unwrap_or((detail, C::Start));
        if detail.starts_with("the service work directory could not be secured; connect refused") {
            C::RunDir
        } else if detail.starts_with(
            "refusing to start TUN: another TUN/VPN adapter already owns the default route (",
        ) {
            C::OtherTun
        } else if detail.starts_with("cannot locate the physical default route: ") {
            C::Route
        } else if detail.contains("first-hop resolution failed; nothing was started.") {
            C::Resolve
        } else if detail.starts_with("guard phase 1 failed; TUN not started") {
            C::GuardOne
        } else if detail == "TUN start failed: TUN start failed: dataplane start failed: restricted sidecar token launch failed" {
            C::RestrictedLaunch
        } else if detail == "data plane supervision unavailable"
            || detail.starts_with("dataplane liveness failed")
            || (detail.starts_with("TUN start failed:")
                && detail.ends_with("dataplane start failed: isolated TUN process creation failed"))
        {
            C::Supervision
        } else if detail.starts_with("TUN start failed") {
            C::Tun
        } else if detail.starts_with("guard phase 2 failed") {
            C::GuardTwo
        } else if detail.starts_with("DNS setup failed") {
            C::Dns
        } else if detail.starts_with("restoring routes / DNS failed") {
            C::Restore
        } else {
            phase
        }
    } else {
        match msg {
            "--wintun-dll is not the official wintun.dll (SHA-256 mismatch)" => C::WinHash,
            m if m.starts_with("imported landing unreadable: ") => C::Landing,
            "no imported landing for this user; import one first" => C::Landing,
            "exit file could not be parsed (details withheld)" => C::Landing,
            "the landing is parsed only and not enabled for connect" => C::Landing,
            m if m.starts_with("--clash-bin ") => C::Clash,
            "no clash-rs binary configured for the service" => C::Clash,
            m if m.starts_with("--wintun-dll ") => C::Wintun,
            "no wintun.dll configured for the service" => C::Wintun,
            "session cleanup is pending; retry cleanup before connecting" => C::Cleanup,
            _ => return failure_of(e),
        }
    };
    Failure::Connect(issue)
}

// Only import replies with exact known messages get a local category.
// Neither unknown strings nor any service-provided text is displayed.
fn import_failure(e: ClientError) -> Failure {
    use crate::model::ImportIssue;
    use nextfo_service::protocol::ErrorCode;
    if let ClientError::Rejected(p) = &e {
        if p.code == ErrorCode::Failed {
            let issue=match p.message.as_str(){
"landing is not connect-ready; saved landing unchanged"=> ImportIssue::NotReady,
"exit file refused: file must be owned by the requesting user or by Administrators"=> ImportIssue::Owner,
"exit file refused: file grants write access to an untrusted account; refused"|"exit file refused: file has no access control list; refused"=> ImportIssue::Acl,
"exit file refused: file could not be opened or inspected"=> ImportIssue::Read,
"exit file refused: file is too large"=> ImportIssue::Size,
"exit file refused: file is a symlink or other reparse point; refused"|"exit file refused: path is not a regular file"|"exit file refused: file path is empty"|"exit file refused: file path must be an absolute local path (X:\\...)"|"exit file refused: network, device and \\\\?\\ paths are not accepted"|"exit file refused: file path must not contain . or .. components"|"exit file refused: file path contains a stream separator or control character"=> ImportIssue::Path,
"this is a subscription; the landing comes only from an exit file"=> ImportIssue::Sub,
"exit file could not be parsed (details withheld)"=> ImportIssue::Parse,
"caller identity unknown; no per-user config"|"could not store the landing: caller identity is not a valid SID"=> ImportIssue::Identity,
"could not store the landing: the service config directory could not be secured"|"could not store the landing: the config store contains a reparse point; refused"|"could not store the landing: the config store could not be inspected"=> ImportIssue::Store,
"could not store the landing: could not create the per-user config directory"=> ImportIssue::Dir,
"could not store the landing: could not write the config item"|"could not store the landing: could not write the config item or remove its temporary"|"could not store the landing: item too large"=> ImportIssue::Write,
"could not store the landing: could not replace the config item"=> ImportIssue::Replace,
_=>return failure_of(e)
};
            return Failure::Import(issue);
        }
    }
    failure_of(e)
}
fn failure_of(e: ClientError) -> Failure {
    match e {
        ClientError::Failed(f) if f.outcome_unknown => Failure::Unknown,
        ClientError::Failed(f) => match f.kind {
            FailureKind::Busy => Failure::Busy,
            FailureKind::Timeout => Failure::Timeout,
            FailureKind::Protocol => Failure::Protocol,
            FailureKind::Unreachable => Failure::Unreachable,
        },
        ClientError::Rejected(p) => Failure::Rejected(p.code),
    }
}

/// The request for a UI command. `front` is the opaque `list_fronts` id
/// the user picked (experimental two-hop); `None` connects straight to the
/// VPS (the default).
pub fn request_for(cmd: Command, front: Option<&str>) -> Request {
    match cmd {
        // The landing comes only from the caller's imported exit file; a
        // front comes only from the caller's stored subscription, by opaque
        // id; the block is kept on exit (unlock_on_exit would need an
        // elevated Administrator).
        Command::Connect => Request::Connect {
            params: ConnectParams {
                exit_file: String::new(),
                imported_landing: true,
                stored_subscription: front.is_some(),
                sub_file: None,
                front_id: None,
                front_name: None,
                front_ref: front.map(str::to_string),
                unlock_on_exit: false,
                clash_bin: None,
                wintun_dll: None,
            },
        },
        Command::Retry => Request::Retry,
        Command::Disconnect => Request::Disconnect,
        Command::Unlock => Request::Unlock {
            confirm: UNLOCK_CONFIRM.to_string(),
        },
        Command::Check => Request::Check { egress: true },
        Command::UpdateSubscription => Request::UpdateSubscription { url: None },
        Command::OpenLogDir => Request::OpenLogDir,
    }
}

/// Runs one command (`front`: see [`request_for`]).
pub fn run_command(backend: &mut dyn Backend, cmd: Command, front: Option<&str>) -> Outcome {
    run_command_observed(backend, cmd, front, &mut |_| true)
}
fn run_command_observed(
    backend: &mut dyn Backend,
    cmd: Command,
    front: Option<&str>,
    observed: &mut dyn FnMut(DiagnosticRead) -> bool,
) -> Outcome {
    run_command_events(backend, cmd, front, observed, &mut |_| {})
}
fn run_command_events(
    backend: &mut dyn Backend,
    cmd: Command,
    front: Option<&str>,
    observed: &mut dyn FnMut(DiagnosticRead) -> bool,
    accepted: &mut dyn FnMut(u64),
) -> Outcome {
    if cmd == Command::Unlock {
        return match backend.unlock() {
            // P1-41: the elevated CLI's exit code alone does not prove
            // the guard is gone (a replaced or broken CLI can exit 0
            // having deleted nothing). Verify against the service:
            // success requires an Unprotected status with a clean (or
            // unreadable-but-absent) guard summary; anything else goes
            // through the finite recheck as Unknown, never Done.
            Ok(()) => match poll_status(backend) {
                Ok(status)
                    if status.ui == nextfo_service::protocol::UiState::Unprotected
                        && status.guard.as_ref().is_none_or(|g| g.is_clean()) =>
                {
                    Outcome::Done(cmd)
                }
                _ => Outcome::Failed(cmd, Failure::Unknown),
            },
            Err(f) => Outcome::Failed(cmd, f),
        };
    }
    let before = if cmd == Command::Check {
        let read = backend.diagnose();
        let stamp = eligible_stamp(&read);
        if !observed(read) {
            return Outcome::Failed(cmd, Failure::StateUnconfirmed);
        }
        let Some(stamp) = stamp else {
            return Outcome::Failed(cmd, Failure::StateUnconfirmed);
        };
        Some(stamp)
    } else {
        None
    };
    match backend.call_observed(request_for(cmd, front), accepted) {
        Ok(Response::Check { report }) if cmd == Command::Check => {
            let after = backend.diagnose();
            let stamp = eligible_stamp(&after);
            if !observed(after) {
                return Outcome::Failed(cmd, Failure::StateUnconfirmed);
            }
            if stamp != before {
                return Outcome::Failed(cmd, Failure::StateUnconfirmed);
            }
            Outcome::Checked(report, before.expect("check preflight"))
        }
        Ok(Response::LogDir { path }) if cmd == Command::OpenLogDir => Outcome::LogDir(path),
        Ok(resp) if reply_matches(cmd, &resp) => Outcome::Done(cmd),
        Ok(_) => Outcome::Failed(cmd, Failure::Protocol),
        Err(f) => Outcome::Failed(cmd, f),
    }
}

pub(crate) fn release_once(backend: &mut dyn Backend) -> Outcome {
    use nextfo_service::protocol::{SessionState, UiState};
    if let Err(error) = backend.release_protection() {
        return Outcome::Failed(Command::Unlock, error);
    }
    match poll_status(backend) {
        Ok(s)
            if s.ui == UiState::Unprotected
                && s.session == SessionState::Idle
                && s.guard_error.is_none()
                && s.guard.as_ref().is_some_and(|g| g.is_clean()) =>
        {
            Outcome::Done(Command::Unlock)
        }
        _ => Outcome::Failed(Command::Unlock, Failure::Unknown),
    }
}

fn reply_matches(cmd: Command, resp: &Response) -> bool {
    match (cmd, resp) {
        // A disconnect that dropped the block is not a success: the
        // fail-closed promise is the whole point.
        (Command::Disconnect, Response::Disconnected { block_kept }) => *block_kept,
        (Command::Connect | Command::Retry, Response::Connected) => true,
        (Command::Unlock, Response::Unlocked { .. }) => true,
        (Command::UpdateSubscription, Response::SubscriptionUpdated { .. }) => true,
        _ => false,
    }
}

/// A call that carries data (a path, a URL) or returns data (the front
/// list); used by first run and the panels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataCall {
    /// `import_landing` with an absolute path.
    Import(String),
    /// `update_subscription` with a new URL (secret; masked in `Debug`), or
    /// with the stored one (`None`).
    Subscribe(Option<SecretUrl>),
    ImportSubscription(String),
    Share(nextfo_service::protocol::ExitContent),
    /// `list_fronts` (names, opaque ids and protocols only).
    ListFronts,
}

/// Reply to a [`DataCall`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DataReply {
    /// `import_landing` result.
    Imported(Result<LandingSummary, Failure>),
    /// `update_subscription` result: usable fronts and skipped entries.
    Subscribed(Result<(usize, usize), Failure>),
    /// `list_fronts` result.
    Fronts(Result<FrontsView, Failure>),
}

/// Runs one data call.
pub fn run_data_call(backend: &mut dyn Backend, call: DataCall) -> DataReply {
    match call {
        DataCall::Import(path) => {
            DataReply::Imported(match backend.call(Request::ImportLanding { path }) {
                Ok(Response::Imported { landing }) => Ok(landing),
                Ok(_) => Err(Failure::Protocol),
                Err(f) => Err(f),
            })
        }
        call @ (DataCall::Subscribe(_) | DataCall::Share(_) | DataCall::ImportSubscription(_)) => {
            let request = match call {
                DataCall::Subscribe(url) => Request::UpdateSubscription { url },
                DataCall::Share(content) => Request::ImportRoutes { content },
                DataCall::ImportSubscription(path) => Request::ImportSubscription { path },
                _ => unreachable!(),
            };
            DataReply::Subscribed(match backend.call(request) {
                Ok(Response::SubscriptionUpdated {
                    usable_fronts,
                    skipped,
                }) => Ok((usable_fronts, skipped)),
                Ok(_) => Err(Failure::Protocol),
                Err(f) => Err(f),
            })
        }
        DataCall::ListFronts => DataReply::Fronts(match backend.call(Request::ListFronts) {
            Ok(Response::Fronts {
                fronts,
                skipped,
                unlisted,
            }) => Ok(FrontsView {
                fronts,
                skipped,
                unlisted,
            }),
            Ok(_) => Err(Failure::Protocol),
            Err(f) => Err(f),
        }),
    }
}

/// Polls `status` once. `None` when the service is not reachable or the
/// reply is not a status.
pub fn poll_status(backend: &mut dyn Backend) -> Result<StatusReport, Failure> {
    poll_with_budget(backend, nextfo_service::client::LOCAL_BUDGET)
}

fn poll_with_budget(backend: &mut dyn Backend, budget: Duration) -> Result<StatusReport, Failure> {
    match backend.status(budget) {
        Ok(Response::Status { status }) => Ok(sanitize_status(status)),
        Ok(_) => Err(Failure::Protocol),
        Err(f) => Err(f),
    }
}

/// The imported exits and the id of the one in use.
pub type ExitsReply = Result<(Vec<ExitInfo>, Option<String>), Failure>;

fn exits_reply(reply: Result<Response, Failure>) -> ExitsReply {
    match reply {
        Ok(Response::Exits { exits, selected }) => Ok((exits, selected)),
        Ok(_) => Err(Failure::Protocol),
        Err(failure) => Err(failure),
    }
}

/// Messages from the worker to the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    Accepted(u64),
    SavedLanding(Instant, Result<Option<LandingSummary>, Failure>),
    /// Reply to a list, select or remove request; the flag is true for a
    /// select, which changes the exit in use.
    Exits(Instant, bool, ExitsReply),
    Tested(
        Instant,
        String,
        Result<(FrontCheckResult, Option<u32>), Failure>,
    ),
    FrontChecked(Instant, Result<FrontCheckResult, Failure>),
    Observations(
        Instant,
        Result<Vec<nextfo_service::protocol::FrontObservation>, Failure>,
    ),
    Watched(Result<(FrontHealth, String), Failure>),
    Diagnostic(DiagnosticRead),
    /// A poll result.
    Status(Result<StatusReport, Failure>),
    /// The finite status recheck ended; this does not settle the command.
    RecoveryFinished,
    /// A command outcome.
    Outcome(Outcome),
    /// A data call result.
    Data(DataReply),
}

/// Messages from the UI to the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Local per-caller copy. No source path, file picker or connection.
    ReadLanding(Instant),
    ListExits(Instant),
    TestRoute(Instant, String),
    SelectRoute(Instant, String),
    WatchGroup(String, SnapshotStamp, Vec<String>),
    SelectExit(Instant, String),
    RemoveExit(Instant, String),
    /// File path or link, exactly one.
    ImportExits(Instant, Option<String>, Option<SecretUrl>),
    CheckFront {
        front_ref: String,
        path: FrontCheckPath,
        started: Instant,
    },
    ReadObservations(Instant),
    /// One explicit elevation for a serialized disconnect and release.
    ReleaseProtection,
    /// Explicit recovery: fresh passive preflight, then the original Disconnect once.
    Cleanup,
    /// Run a command, then poll.
    Run(Command),
    /// Run a data call, then poll.
    Data(DataCall),
    /// The front used by later `connect` commands (opaque id; `None` =
    /// straight to the VPS).
    SetFront(Option<String>),
    /// Poll now.
    Refresh,
    /// The installation command completed. The timestamp includes queue delay.
    StartupRefresh(Instant),
    /// Stop the worker.
    Stop,
}

#[derive(Debug)]
struct StartupWindow {
    deadline: Instant,
    step: u8,
    observed_pending: bool,
}

impl StartupWindow {
    fn new(start: Instant) -> Self {
        Self {
            deadline: start + nextfo_service::client::LOCAL_BUDGET,
            step: 0,
            observed_pending: false,
        }
    }
    fn delay(&mut self, now: Instant) -> Result<Duration, Failure> {
        let remaining = self.deadline.saturating_duration_since(now);
        if remaining.is_zero() {
            return Err(Failure::Timeout);
        }
        let delay = Duration::from_millis([50, 100, 200][self.step.min(2) as usize]);
        self.step = self.step.saturating_add(1);
        Ok(delay.min(remaining))
    }
}

// Only the startup path uses this single exchange. A queued control wins
// even during a backoff interval. No budget reset and no command retry.
fn startup_poll(
    backend: &mut dyn Backend,
    window: &mut StartupWindow,
    now: impl Fn() -> Instant,
    mut interrupted: impl FnMut(Duration) -> bool,
) -> Option<Result<(DiagnosticRead, StatusReport), Failure>> {
    loop {
        if now() >= window.deadline {
            return Some(Err(Failure::Timeout));
        }
        let state = if std::mem::take(&mut window.observed_pending) {
            Ok(Some(true))
        } else {
            backend.startup_pending()
        };
        match state {
            Ok(Some(true)) => match window.delay(now()) {
                Ok(d) if interrupted(d) => return None,
                Ok(_) => {}
                Err(e) => return Some(Err(e)),
            },
            Ok(Some(false)) => {
                if now() >= window.deadline {
                    return Some(Err(Failure::Timeout));
                }
                if interrupted(Duration::ZERO) {
                    return None;
                }
                return Some(backend.startup_read(window.deadline));
            }
            Ok(None) => return Some(Err(Failure::Unreachable)),
            Err(e) => return Some(Err(e)),
        }
    }
}

#[cfg(test)]
#[path = "startup_poll_tests.rs"]
mod startup_poll_tests;

// A refresh on this ticket shares the pending read. Keep the original
// wake-up time even when refresh requests arrive during a delay.
fn wait_startup(
    jobs: &Receiver<Ticketed<Job>>,
    ticket: u64,
    queued: &mut Option<Ticketed<Job>>,
    delay: Duration,
) -> bool {
    let until = Instant::now() + delay;
    // Bound draining a saturated channel while giving a queued stop
    // priority over starting another pipe exchange.
    let mut drained = 0;
    loop {
        match jobs.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Ticketed {
                ticket: t,
                value: Job::Refresh | Job::StartupRefresh(_),
            }) if t == ticket => {
                drained += 1;
                if drained >= 32 && Instant::now() >= until {
                    return false;
                }
            }
            Ok(job) => {
                *queued = Some(job);
                return true;
            }
            Err(RecvTimeoutError::Disconnected) => return true,
            Err(RecvTimeoutError::Timeout) => return false,
        }
    }
}

/// The worker loop: polls every `interval`, runs jobs as they arrive and
/// polls right after each one. `wake` is called after every update (the app
/// passes `egui::Context::request_repaint`). Returns when `Stop` arrives or
/// either channel closes.
pub fn run_worker(
    backend: &mut dyn Backend,
    jobs: &Receiver<Ticketed<Job>>,
    updates: &Sender<Ticketed<Update>>,
    wake: &dyn Fn(),
    interval: Duration,
) {
    use std::sync::mpsc::TryRecvError;
    let mut front: Option<String> = None;
    let mut backoff = PollBackoff::default();
    let mut startup: Option<StartupWindow> = None;
    let mut first_poll = true;
    let mut missing_since = None;
    let mut recovery: Option<(std::time::Instant, u8)> = None;
    let mut ticket = 0;
    let mut queued = None;
    // P1-39: jobs drained while coalescing queued refreshes (below).
    let mut pending: std::collections::VecDeque<Ticketed<Job>> = Default::default();
    let publish = |ticket, value| {
        let sent = updates.send(Ticketed { ticket, value }).is_ok();
        if sent {
            wake();
        }
        sent
    };
    loop {
        let mut next = match pending.pop_front().or_else(|| queued.take()) {
            Some(job) => Some(job),
            None => match jobs.try_recv() {
                Ok(job) => Some(job),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            },
        };
        // Coalesce notifications and fallback polls behind interactive jobs.
        if matches!(
            next.as_ref().map(|j| &j.value),
            Some(Job::Refresh | Job::StartupRefresh(_))
        ) {
            let mut drained = 0;
            loop {
                drained += 1;
                if drained > 64 {
                    break;
                }
                match jobs.try_recv() {
                    Ok(job) if matches!(job.value, Job::Refresh | Job::StartupRefresh(_)) => {}
                    Ok(job) => pending.push_back(job),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        if pending.is_empty() {
                            return;
                        }
                        break;
                    }
                }
            }
            if let Some(job) = pending.pop_front() {
                next = Some(job);
            }
        }
        if let Some(Ticketed {
            ticket: incoming,
            value: job,
        }) = next
        {
            if matches!(job, Job::Stop) {
                return;
            }
            if incoming < ticket {
                continue;
            }
            ticket = incoming;
            // A real job supersedes passive startup work. The normal
            // recovery budget and dispatch semantics always take precedence.
            if !matches!(job, Job::Refresh | Job::StartupRefresh(_)) {
                startup = None;
                first_poll = false;
            }
            match job {
                Job::ListExits(start) => {
                    let result = exits_reply(backend.call(Request::ListExits));
                    if !publish(ticket, Update::Exits(start, false, result)) {
                        return;
                    }
                }
                Job::TestRoute(start, id) => {
                    let result = if recovery.is_some() || start.elapsed() > Duration::from_secs(5) {
                        Err(Failure::StateUnconfirmed)
                    } else {
                        match backend.call(Request::TestRoute {
                            front_ref: id.clone(),
                        }) {
                            Ok(Response::RouteTested { result, millis }) => Ok((result, millis)),
                            Ok(_) => Err(Failure::Protocol),
                            Err(f) => Err(f),
                        }
                    };
                    if !publish(ticket, Update::Tested(start, id, result)) {
                        return;
                    }
                }
                Job::SelectRoute(start, front_ref) => {
                    let result = exits_reply(backend.call(Request::SelectRoute { front_ref }));
                    if !publish(ticket, Update::Exits(start, true, result)) {
                        return;
                    }
                }
                Job::SelectExit(start, exit) => {
                    let result = exits_reply(backend.call(Request::SelectExit { exit }));
                    if !publish(ticket, Update::Exits(start, true, result)) {
                        return;
                    }
                }
                Job::RemoveExit(start, exit) => {
                    let result = exits_reply(backend.call(Request::RemoveExit { exit }));
                    if !publish(ticket, Update::Exits(start, false, result)) {
                        return;
                    }
                }
                Job::ImportExits(start, path, url) => {
                    let request = Request::ImportExits { path, url };
                    let result = exits_reply(backend.call(request));
                    if !publish(ticket, Update::Exits(start, false, result)) {
                        return;
                    }
                }
                Job::ReadLanding(start) => {
                    let result = match backend.call(Request::SavedLanding) {
                        Ok(Response::SavedLanding { landing }) => Ok(landing),
                        Ok(_) => Err(Failure::Protocol),
                        Err(failure) => Err(failure),
                    };
                    if !publish(ticket, Update::SavedLanding(start, result)) {
                        return;
                    }
                }
                Job::CheckFront {
                    front_ref,
                    path,
                    started,
                } => {
                    // Step 4 has its own selection, separate from the worker's
                    // Connect preference. Only the explicit reference is used.
                    let result = if recovery.is_some() {
                        Err(Failure::StateUnconfirmed)
                    } else if started.elapsed() >= nextfo_service::client::LOCAL_BUDGET {
                        Err(Failure::Timeout)
                    } else {
                        match backend.call(Request::CheckFront { front_ref, path }) {
                            Ok(Response::FrontChecked { result }) => Ok(result),
                            Ok(_) => Err(Failure::Protocol),
                            Err(error) => Err(error),
                        }
                    };
                    if !publish(ticket, Update::FrontChecked(started, result)) {
                        return;
                    }
                }
                Job::ReadObservations(start) => {
                    let response = match backend.call(Request::FrontObservations) {
                        Ok(Response::FrontObservations { entries })
                            if entries.len() <= nextfo_service::protocol::MAX_FRONTS_LISTED =>
                        {
                            Ok(entries)
                        }
                        Ok(_) => Err(Failure::Protocol),
                        Err(e) => Err(e),
                    };
                    if !publish(ticket, Update::Observations(start, response)) {
                        return;
                    }
                }
                Job::WatchGroup(front_ref, stamp, members) => {
                    let request = Request::WatchGroup {
                        front_ref: front_ref.clone(),
                        stamp,
                        members,
                    };
                    // Manual work already queued wins. Never retry a mutation
                    // with an uncertain result or issue a direct connection.
                    let reply = match jobs.try_recv() {
                        Ok(job) => {
                            queued = Some(job);
                            Err(Failure::Busy)
                        }
                        Err(TryRecvError::Disconnected) => return,
                        Err(TryRecvError::Empty)
                            if recovery.is_some() || front.as_ref() != Some(&front_ref) =>
                        {
                            Err(Failure::StateUnconfirmed)
                        }
                        Err(TryRecvError::Empty) => match backend.call(request) {
                            Ok(Response::FrontWatch { state, front_ref }) => Ok((state, front_ref)),
                            Ok(_) => Err(Failure::Protocol),
                            Err(f) => Err(f),
                        },
                    };
                    if reply == Err(Failure::Unknown) {
                        recovery = Some((std::time::Instant::now(), 0));
                    }
                    if !publish(ticket, Update::Watched(reply)) {
                        return;
                    }
                }
                Job::Cleanup => {
                    let read = backend.diagnose();
                    let pending = cleanup_pending_confirmed(&read);
                    if !publish(ticket, Update::Diagnostic(read)) {
                        return;
                    }
                    let outcome = if pending {
                        run_command(backend, Command::Disconnect, None)
                    } else {
                        Outcome::Failed(Command::Disconnect, Failure::StateUnconfirmed)
                    };
                    if matches!(outcome, Outcome::Failed(_, Failure::Unknown)) {
                        recovery = Some((std::time::Instant::now(), 0));
                    }
                    if !publish(ticket, Update::Outcome(outcome)) {
                        return;
                    }
                }
                Job::ReleaseProtection => {
                    let outcome = release_once(backend);
                    if matches!(outcome, Outcome::Failed(_, Failure::Unknown)) {
                        recovery = Some((Instant::now(), 0));
                    }
                    if !publish(ticket, Update::Outcome(outcome)) {
                        return;
                    }
                }
                Job::Run(cmd) => {
                    let mut listening = true;
                    let outcome = run_command_events(
                        backend,
                        cmd,
                        front.as_deref(),
                        &mut |read| {
                            listening = publish(ticket, Update::Diagnostic(read));
                            listening
                        },
                        &mut |id| {
                            publish(ticket, Update::Accepted(id));
                        },
                    );
                    if !listening {
                        return;
                    }
                    if matches!(outcome, Outcome::Failed(_, Failure::Unknown)) {
                        recovery = Some((std::time::Instant::now(), 0));
                    }
                    if !publish(ticket, Update::Outcome(outcome)) {
                        return;
                    }
                }
                Job::Data(call) => {
                    let reply = run_data_call(backend, call);
                    if matches!(
                        &reply,
                        DataReply::Imported(Err(Failure::Unknown))
                            | DataReply::Subscribed(Err(Failure::Unknown))
                    ) {
                        recovery = Some((std::time::Instant::now(), 0));
                    }
                    if !publish(ticket, Update::Data(reply)) {
                        return;
                    }
                }
                Job::SetFront(f) => front = f,
                Job::StartupRefresh(start) => {
                    first_poll = false;
                    if recovery.is_none() {
                        startup.get_or_insert_with(|| StartupWindow::new(start));
                    }
                }
                Job::Refresh => {}
                Job::Stop => unreachable!(),
            }
            continue;
        }
        let mut captured_status = None;
        let mut startup_error = None;
        if first_poll && recovery.is_none() {
            first_poll = false;
            let start = Instant::now();
            if matches!(backend.startup_pending(), Ok(Some(true))) {
                startup = Some(StartupWindow {
                    observed_pending: true,
                    ..StartupWindow::new(start)
                });
            }
        }
        if let Some(window) = startup.as_mut() {
            let attempt = startup_poll(backend, window, Instant::now, |delay| {
                wait_startup(jobs, ticket, &mut queued, delay)
            });
            let Some(result) = attempt else { continue };
            startup = None;
            match result {
                Ok((read, status)) => {
                    if !publish(ticket, Update::Diagnostic(read)) {
                        return;
                    }
                    captured_status = Some(status);
                }
                Err(e) => startup_error = Some(e),
            }
        } else if recovery.is_none() {
            let Some(snapshot) = backend.display_snapshot() else {
                // Coalesce the brief gap between invalidation and publication.
                // Incoming jobs always interrupt the wait, including disconnect.
                let elapsed = missing_since.get_or_insert_with(Instant::now).elapsed();
                let delay = if elapsed >= Duration::from_millis(600) {
                    if !publish(ticket, Update::Diagnostic(unavailable_diagnostic()))
                        || !publish(ticket, Update::Status(Err(Failure::Unreachable)))
                    {
                        return;
                    }
                    Duration::from_secs(1)
                } else {
                    Duration::from_millis(100)
                };
                match jobs.recv_timeout(delay) {
                    Ok(job) => queued = Some(job),
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                continue;
            };
            missing_since = None;
            if matches!(snapshot.snapshot_failure,Some(ReadFailure::Transport(f)) if f.kind==FailureKind::Busy && f.stage==nextfo_service::client::FailureStage::Read)
            {
                startup_error = Some(Failure::Busy);
            }
            captured_status = snapshot.status;
            let read = snapshot.diagnostic;
            if !publish(ticket, Update::Diagnostic(read)) {
                return;
            }
            // A stop/control queued during the bounded diagnostic read wins
            // over adding another status read. Already-issued I/O is not cancelled.
            match jobs.try_recv() {
                Ok(job) => {
                    queued = Some(job);
                    continue;
                }
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {}
            }
        }
        let budget = recovery
            .as_ref()
            .map(|(start, _)| Duration::from_secs(6).saturating_sub(start.elapsed()))
            .unwrap_or(nextfo_service::client::LOCAL_BUDGET);
        let status = if let Some(e) = startup_error {
            Err(e)
        } else if let Some(status) = captured_status {
            Ok(sanitize_status(status))
        } else if budget.is_zero() {
            Err(Failure::Timeout)
        } else {
            poll_with_budget(backend, budget.min(nextfo_service::client::LOCAL_BUDGET))
        };
        let wait = backoff.observe(&status, interval);
        let answered = status.is_ok();
        if !publish(ticket, Update::Status(status)) {
            return;
        }
        if let Some((started, attempts)) = &mut recovery {
            *attempts += 1;
            if answered || *attempts >= 3 || started.elapsed() >= Duration::from_secs(6) {
                recovery = None;
                if !publish(ticket, Update::RecoveryFinished) {
                    return;
                }
            }
        }
        match jobs.recv_timeout(if recovery.is_some() {
            Duration::ZERO
        } else {
            wait
        }) {
            Ok(job) => queued = Some(job),
            Err(RecvTimeoutError::Disconnected) => return,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Contention changes read-only polling, never the delivery of commands.
#[derive(Debug, Default)]
struct PollBackoff(u8);

impl PollBackoff {
    fn observe(&mut self, status: &Result<StatusReport, Failure>, base: Duration) -> Duration {
        // Schedule a new passive poll through the interruptible job wait.
        // Never sleep inside a request or replay a command after contention.
        let (initial, max_shift) = match status {
            Err(Failure::Busy) => (base.min(Duration::from_millis(250)), 4),
            Err(Failure::Timeout | Failure::Unreachable) => (base.min(Duration::from_secs(3)), 2),
            _ => {
                self.0 = 0;
                return base;
            }
        };
        let multiplier = 1u32 << self.0.min(max_shift);
        self.0 = self.0.saturating_add(1);
        initial
            .saturating_mul(multiplier)
            .min(Duration::from_secs(4))
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use std::collections::VecDeque;

    use super::*;

    /// Scripted fake service: answers `status` with `status` and each other
    /// request with the next scripted reply; records every request.
    #[derive(Debug, Default)]
    pub(crate) struct FakeBackend {
        pub(crate) status: Option<StatusReport>,
        pub(crate) diagnostics: VecDeque<DiagnosticRead>,
        pub(crate) replies: VecDeque<Result<Response, Failure>>,
        pub(crate) seen: Vec<Request>,
    }

    impl Backend for FakeBackend {
        fn diagnose(&mut self) -> DiagnosticRead {
            self.diagnostics
                .pop_front()
                .unwrap_or_else(unavailable_diagnostic)
        }
        fn call(&mut self, request: Request) -> Result<Response, Failure> {
            self.seen.push(request.clone());
            if matches!(request, Request::Status) {
                return match &self.status {
                    Some(s) => Ok(Response::Status { status: s.clone() }),
                    None => Err(Failure::Unreachable),
                };
            }
            self.replies
                .pop_front()
                .unwrap_or(Err(Failure::Unreachable))
        }
    }
}

#[cfg(test)]
mod tests {
    include!("cleanup_backend_tests.rs");
    include!("backend_diagnostic_tests.rs");
    include!("backend_snapshot_tests.rs");
    include!("backend_unlock_tests.rs");
    fn tag(value: Job) -> Ticketed<Job> {
        Ticketed { ticket: 0, value }
    }
    use std::sync::mpsc;

    use nextfo_service::protocol::{
        BlockReason, CheckReport, EgressCheck, ErrorCode, FirstHopCheck, GuardCheck, ServiceCheck,
        SessionState, UiState,
    };

    use super::fake::FakeBackend;
    use super::*;
    use crate::model::tests::status;
    use crate::model::{Resident, ViewModel};

    #[test]
    fn queued_refreshes_coalesce_and_never_delay_a_real_job() {
        // P1-39: three refreshes queued ahead of a list request must not
        // each trigger a poll before the request runs.
        let (job_tx, job_rx) = mpsc::channel();
        let (up_tx, up_rx) = mpsc::channel();
        for _ in 0..3 {
            job_tx.send(tag(Job::Refresh)).unwrap();
        }
        job_tx.send(tag(Job::ListExits(Instant::now()))).unwrap();
        job_tx.send(tag(Job::Stop)).unwrap();
        let mut fake = FakeBackend {
            status: Some(status(UiState::Unprotected, 1)),
            replies: [Ok(Response::Exits {
                exits: vec![],
                selected: None,
            })]
            .into(),
            ..Default::default()
        };
        run_worker(&mut fake, &job_rx, &up_tx, &|| {}, Duration::ZERO);
        let updates: Vec<_> = up_rx.try_iter().map(|u| u.value).collect();
        assert!(
            matches!(updates.first(), Some(Update::Exits(..))),
            "the real job runs first: {updates:?}"
        );
        assert_eq!(
            fake.seen,
            vec![Request::ListExits],
            "no poll ran ahead of the queued job"
        );
    }

    #[test]
    fn commands_map_to_protocol_v2_requests() {
        match request_for(Command::Connect, None) {
            Request::Connect { params } => {
                assert!(
                    params.imported_landing,
                    "landing only from the imported file"
                );
                assert!(params.exit_file.is_empty());
                assert!(!params.stored_subscription && params.sub_file.is_none());
                assert!(!params.unlock_on_exit, "the block is kept on exit");
                assert!(params.clash_bin.is_none() && params.wintun_dll.is_none());
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(request_for(Command::Retry, None), Request::Retry);
        assert_eq!(request_for(Command::Disconnect, None), Request::Disconnect);
        assert_eq!(
            request_for(Command::Unlock, None),
            Request::Unlock {
                confirm: UNLOCK_CONFIRM.to_string()
            }
        );
        assert_eq!(
            request_for(Command::Check, None),
            Request::Check { egress: true }
        );
        assert_eq!(
            request_for(Command::UpdateSubscription, None),
            Request::UpdateSubscription { url: None },
            "the UI never sends a subscription URL here"
        );
        assert_eq!(request_for(Command::OpenLogDir, None), Request::OpenLogDir);
    }

    #[test]
    fn a_disconnect_reply_that_dropped_the_block_is_not_success() {
        for (kept, expected) in [
            (true, Outcome::Done(Command::Disconnect)),
            (
                false,
                Outcome::Failed(Command::Disconnect, Failure::Protocol),
            ),
        ] {
            let mut fake = FakeBackend {
                replies: [Ok(Response::Disconnected { block_kept: kept })].into(),
                ..Default::default()
            };
            assert_eq!(run_command(&mut fake, Command::Disconnect, None), expected);
        }
    }

    #[test]
    fn an_unlock_reply_that_deleted_nothing_is_not_success() {
        for (deleted, noop, expected) in [
            (2, false, Outcome::Done(Command::Unlock)),
            (0, true, Outcome::Done(Command::Unlock)),
            (
                0,
                false,
                Outcome::Failed(Command::Unlock, Failure::Protocol),
            ),
        ] {
            let mut fake = FakeBackend {
                replies: [Ok(Response::Unlocked {
                    filters_deleted: deleted,
                    was_noop: noop,
                })]
                .into(),
                // P1-41 verification poll after a successful unlock.
                status: Some(status(UiState::Unprotected, 2)),
                ..Default::default()
            };
            assert_eq!(run_command(&mut fake, Command::Unlock, None), expected);
        }
    }

    #[test]
    fn fake_backend_status_drives_the_view_model() {
        let mut fake = FakeBackend {
            status: Some(status(
                UiState::Blocked {
                    reason: BlockReason::KeptAfterDisconnect,
                },
                4,
            )),
            ..Default::default()
        };
        let mut vm = ViewModel::new();
        assert!(vm.apply_poll(poll_status(&mut fake)));
        assert!(matches!(vm.resident(), Some(Resident::Blocked(_))));
        assert_eq!(fake.seen, vec![Request::Status]);
        fake.status = None;
        assert!(vm.apply_poll(poll_status(&mut fake)));
        assert_eq!(vm.resident(), None);
    }

    #[test]
    fn outcomes_are_checked_against_the_reply_kind() {
        let mut fake = FakeBackend::default();
        fake.replies.push_back(Ok(Response::Connected));
        fake.replies
            .push_back(Ok(Response::Disconnected { block_kept: true }));
        fake.replies.push_back(Ok(Response::Connected));
        fake.replies
            .push_back(Err(Failure::Rejected(ErrorCode::ForbiddenNotElevatedAdmin)));
        fake.replies.push_back(Ok(Response::Check {
            report: CheckReport {
                service: ServiceCheck::Ok,
                guard: GuardCheck::Blocking,
                session: SessionState::Connected,
                first_hop: FirstHopCheck::Pinned,
                egress: EgressCheck::MatchesLanding,
                egress_country: None,
            },
        }));
        fake.replies.push_back(Ok(Response::LogDir {
            path: r"C:\ProgramData\Nextfo\logs".into(),
        }));
        fake.diagnostics.extend([
            crate::model::tests::diagnostic(1, 1),
            crate::model::tests::diagnostic(1, 1),
        ]);
        assert_eq!(
            run_command(&mut fake, Command::Retry, None),
            Outcome::Done(Command::Retry)
        );
        assert_eq!(
            run_command(&mut fake, Command::Disconnect, None),
            Outcome::Done(Command::Disconnect)
        );
        // A reply of the wrong kind is not taken as success.
        assert_eq!(
            run_command(&mut fake, Command::Unlock, None),
            Outcome::Failed(Command::Unlock, Failure::Protocol)
        );
        assert_eq!(
            run_command(&mut fake, Command::Unlock, None),
            Outcome::Failed(
                Command::Unlock,
                Failure::Rejected(ErrorCode::ForbiddenNotElevatedAdmin)
            )
        );
        assert_eq!(
            run_command(&mut fake, Command::Check, None),
            Outcome::Checked(
                CheckReport {
                    service: ServiceCheck::Ok,
                    guard: GuardCheck::Blocking,
                    session: SessionState::Connected,
                    first_hop: FirstHopCheck::Pinned,
                    egress: EgressCheck::MatchesLanding,
                    egress_country: None,
                },
                crate::model::tests::stamp(1, 1)
            )
        );
        assert_eq!(
            run_command(&mut fake, Command::OpenLogDir, None),
            Outcome::LogDir(r"C:\ProgramData\Nextfo\logs".into())
        );
        assert_eq!(
            run_command(&mut fake, Command::Retry, None),
            Outcome::Failed(Command::Retry, Failure::Unreachable)
        );
    }

    #[test]
    fn worker_polls_runs_jobs_and_stops() {
        let mut fake = FakeBackend {
            status: Some(status(UiState::Protected, 1)),
            ..Default::default()
        };
        fake.replies
            .push_back(Ok(Response::Disconnected { block_kept: true }));
        let (job_tx, job_rx) = mpsc::channel();
        let (up_tx, up_rx) = mpsc::channel();
        job_tx.send(tag(Job::Run(Command::Disconnect))).unwrap();
        job_tx.send(tag(Job::Refresh)).unwrap();
        job_tx.send(tag(Job::Stop)).unwrap();
        let wakes = std::cell::Cell::new(0);
        run_worker(
            &mut fake,
            &job_rx,
            &up_tx,
            &|| wakes.set(wakes.get() + 1),
            Duration::from_millis(1),
        );
        let got: Vec<Update> = up_rx.try_iter().map(|u| u.value).collect();
        assert_eq!(
            got,
            vec![Update::Outcome(Outcome::Done(Command::Disconnect))]
        );
        assert_eq!(wakes.get(), 1);
        assert_eq!(fake.seen, [Request::Disconnect]);
    }

    #[test]
    fn import_subscription_uses_only_the_local_request() {
        let mut fake = FakeBackend::default();
        fake.replies.push_back(Ok(Response::SubscriptionUpdated {
            usable_fronts: 6,
            skipped: 0,
        }));
        let path = r"C:\fixture\fronts.yaml".to_owned();
        assert_eq!(
            run_data_call(&mut fake, DataCall::ImportSubscription(path.clone())),
            DataReply::Subscribed(Ok((6, 0)))
        );
        assert_eq!(fake.seen, [Request::ImportSubscription { path }]);
        let err = ClientError::Rejected(nextfo_service::protocol::ProtocolError::new(
            ErrorCode::Failed,
            "subscription fetch failed: PRIVATE",
        ));
        assert_eq!(
            subscription_failure(err),
            Failure::Subscription(crate::copy::Key::FrontFetch)
        );
    }
    #[test]
    fn first_run_calls_carry_the_path_and_url() {
        let mut fake = FakeBackend::default();
        fake.replies.push_back(Ok(Response::Imported {
            landing: LandingSummary {
                check_url_present: None,
                check_url_plaintext_http: false,
                protocol: "ss-aead".into(),
                connect_ready: true,
            },
        }));
        fake.replies.push_back(Ok(Response::SubscriptionUpdated {
            usable_fronts: 3,
            skipped: 1,
        }));
        fake.replies
            .push_back(Err(Failure::Rejected(ErrorCode::Failed)));
        fake.replies.push_back(Ok(Response::Connected));

        let path = r"C:\Users\me\exit.yaml".to_string();
        assert_eq!(
            run_data_call(&mut fake, DataCall::Import(path.clone())),
            DataReply::Imported(Ok(LandingSummary {
                check_url_present: None,
                check_url_plaintext_http: false,
                protocol: "ss-aead".into(),
                connect_ready: true
            }))
        );
        let url = SecretUrl("https://example.com/sub?token=x".into());
        assert_eq!(
            run_data_call(&mut fake, DataCall::Subscribe(Some(url.clone()))),
            DataReply::Subscribed(Ok((3, 1)))
        );
        assert_eq!(
            run_data_call(&mut fake, DataCall::Import(path.clone())),
            DataReply::Imported(Err(Failure::Rejected(ErrorCode::Failed)))
        );
        assert_eq!(
            run_data_call(&mut fake, DataCall::Subscribe(Some(url.clone()))),
            DataReply::Subscribed(Err(Failure::Protocol)),
            "a reply of the wrong kind"
        );
        assert_eq!(
            fake.seen,
            vec![
                Request::ImportLanding { path: path.clone() },
                Request::UpdateSubscription {
                    url: Some(url.clone())
                },
                Request::ImportLanding { path },
                Request::UpdateSubscription { url: Some(url) },
            ]
        );
        // The URL never shows up in Debug output (logs, panics).
        let job = format!(
            "{:?}",
            Job::Data(DataCall::Subscribe(Some(SecretUrl(
                "https://example.com/sub?token=secret".into()
            ))))
        );
        assert!(
            !job.contains("secret") && !job.contains("example.com"),
            "{job}"
        );
    }

    #[test]
    fn worker_runs_first_run_calls() {
        let mut fake = FakeBackend {
            status: Some(status(UiState::Unprotected, 1)),
            ..Default::default()
        };
        fake.replies.push_back(Ok(Response::Imported {
            landing: LandingSummary {
                check_url_present: None,
                check_url_plaintext_http: false,
                protocol: "vless-reality".into(),
                connect_ready: true,
            },
        }));
        let (job_tx, job_rx) = mpsc::channel();
        let (up_tx, up_rx) = mpsc::channel();
        job_tx
            .send(tag(Job::Data(DataCall::Import("C:\\x.yaml".into()))))
            .unwrap();
        job_tx.send(tag(Job::Stop)).unwrap();
        run_worker(&mut fake, &job_rx, &up_tx, &|| {}, Duration::from_millis(1));
        let got: Vec<Update> = up_rx.try_iter().map(|u| u.value).collect();
        assert!(got.iter().any(|u| matches!(
            u,
            Update::Data(DataReply::Imported(Ok(l))) if l.connect_ready
        )));
    }

    #[test]
    fn connect_carries_the_chosen_front_only_by_opaque_id() {
        match request_for(Command::Connect, Some("0a1b2c3d4e5f-2")) {
            Request::Connect { params } => {
                assert!(params.imported_landing && params.stored_subscription);
                assert_eq!(params.front_ref.as_deref(), Some("0a1b2c3d4e5f-2"));
                assert!(params.front_id.is_none() && params.front_name.is_none());
                assert!(params.sub_file.is_none() && !params.unlock_on_exit);
            }
            other => panic!("{other:?}"),
        }
        // No node chosen: straight to the VPS, no subscription involved.
        match request_for(Command::Connect, None) {
            Request::Connect { params } => {
                assert!(!params.stored_subscription && params.front_ref.is_none());
            }
            other => panic!("{other:?}"),
        }
        // Retry reuses what the service stored; the front is not resent.
        assert_eq!(request_for(Command::Retry, Some("x-0")), Request::Retry);
    }

    #[test]
    fn list_fronts_and_stored_update_calls() {
        use nextfo_service::protocol::FrontEntry;
        let entry = FrontEntry {
            id: "0a1b2c3d4e5f-0".into(),
            name: "front-a".into(),
            protocol: "ss".into(),
        };
        let mut fake = FakeBackend::default();
        fake.replies.push_back(Ok(Response::Fronts {
            fronts: vec![entry.clone()],
            skipped: 2,
            unlisted: 0,
        }));
        fake.replies.push_back(Ok(Response::Connected));
        fake.replies.push_back(Ok(Response::SubscriptionUpdated {
            usable_fronts: 1,
            skipped: 0,
        }));
        assert_eq!(
            run_data_call(&mut fake, DataCall::ListFronts),
            DataReply::Fronts(Ok(FrontsView {
                fronts: vec![entry],
                skipped: 2,
                unlisted: 0
            }))
        );
        assert_eq!(
            run_data_call(&mut fake, DataCall::ListFronts),
            DataReply::Fronts(Err(Failure::Protocol))
        );
        assert_eq!(
            run_data_call(&mut fake, DataCall::Subscribe(None)),
            DataReply::Subscribed(Ok((1, 0)))
        );
        assert_eq!(
            fake.seen,
            vec![
                Request::ListFronts,
                Request::ListFronts,
                Request::UpdateSubscription { url: None }
            ]
        );
    }

    #[test]
    fn worker_uses_the_front_set_before_connect() {
        let mut fake = FakeBackend {
            status: Some(status(UiState::Unprotected, 1)),
            ..Default::default()
        };
        fake.replies.push_back(Ok(Response::Connected));
        fake.replies.push_back(Ok(Response::Connected));
        let (job_tx, job_rx) = mpsc::channel();
        let (up_tx, _up_rx) = mpsc::channel();
        job_tx
            .send(tag(Job::SetFront(Some("0a1b2c3d4e5f-1".into()))))
            .unwrap();
        job_tx.send(tag(Job::Run(Command::Connect))).unwrap();
        job_tx.send(tag(Job::SetFront(None))).unwrap();
        job_tx.send(tag(Job::Run(Command::Connect))).unwrap();
        job_tx.send(tag(Job::Stop)).unwrap();
        run_worker(&mut fake, &job_rx, &up_tx, &|| {}, Duration::from_millis(1));
        let connects: Vec<Option<String>> = fake
            .seen
            .iter()
            .filter_map(|r| match r {
                Request::Connect { params } => Some(params.front_ref.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(connects, vec![Some("0a1b2c3d4e5f-1".into()), None]);
    }

    #[test]
    fn busy_poll_worker_recovers_only_from_a_new_snapshot() {
        use nextfo_service::client::{ClientFailure, FailureStage};
        use nextfo_service::diagnostic_client::SnapshotRead;
        struct Contended(u8);
        impl Backend for Contended {
            fn call(&mut self, _: Request) -> Result<Response, Failure> {
                panic!("busy snapshot must not trigger a fallback or command");
            }
            fn snapshot(&mut self) -> SnapshotRead {
                self.0 += 1;
                match self.0 {
                    1 => SnapshotRead {
                        diagnostic: unavailable_diagnostic(),
                        status: None,
                        snapshot_failure: Some(ReadFailure::Transport(ClientFailure {
                            kind: FailureKind::Busy,
                            stage: FailureStage::Read,
                            outcome_unknown: false,
                        })),
                    },
                    2 => SnapshotRead {
                        diagnostic: diagnostic(1, 1),
                        status: Some(status(UiState::Unprotected, 2)),
                        snapshot_failure: None,
                    },
                    _ => panic!("stop was ignored"),
                }
            }
        }
        let (tx, rx) = mpsc::channel();
        let (up, updates) = mpsc::channel();
        let wakes = std::cell::Cell::new(0);
        let mut backend = Contended(0);
        run_worker(
            &mut backend,
            &rx,
            &up,
            &|| {
                wakes.set(wakes.get() + 1);
                if wakes.get() == 4 {
                    tx.send(tag(Job::Stop)).unwrap();
                }
            },
            Duration::ZERO,
        );
        let out: Vec<_> = updates.try_iter().map(|u| u.value).collect();
        assert!(matches!(&out[..],[
            Update::Diagnostic(_),Update::Status(Err(Failure::Busy)),
            Update::Diagnostic(_),Update::Status(Ok(s))
        ] if s.ui==UiState::Unprotected));
        assert_eq!(backend.0, 2);
    }

    #[test]
    fn invalidated_display_waits_for_publication_without_a_pipe_retry() {
        struct Invalidated(bool);
        impl Backend for Invalidated {
            fn call(&mut self, _: Request) -> Result<Response, Failure> {
                panic!("no pipe fallback")
            }
            fn display_snapshot(
                &mut self,
            ) -> Option<nextfo_service::diagnostic_client::SnapshotRead> {
                if !std::mem::replace(&mut self.0, true) {
                    return None;
                }
                Some(nextfo_service::diagnostic_client::SnapshotRead {
                    diagnostic: diagnostic(1, 1),
                    status: Some(status(UiState::Unprotected, 3)),
                    snapshot_failure: None,
                })
            }
        }
        let (tx, rx) = mpsc::channel();
        let (up, updates) = mpsc::channel();
        let wakes = std::cell::Cell::new(0);
        run_worker(
            &mut Invalidated(false),
            &rx,
            &up,
            &|| {
                wakes.set(wakes.get() + 1);
                if wakes.get() == 2 {
                    tx.send(tag(Job::Stop)).unwrap();
                }
            },
            Duration::ZERO,
        );
        let out: Vec<_> = updates.try_iter().map(|u| u.value).collect();
        assert!(matches!(&out[..],[Update::Diagnostic(_),Update::Status(Ok(s))] if s.revision==3));
    }

    #[test]
    fn idle_poll_is_a_fifteen_second_fallback() {
        assert_eq!(POLL_INTERVAL, Duration::from_secs(15));
        let mut backoff = PollBackoff::default();
        assert_eq!(
            backoff.observe(&Err(Failure::Unreachable), POLL_INTERVAL),
            Duration::from_secs(3)
        );
    }

    #[test]
    fn busy_poll_rechecks_quickly_then_backs_off_and_resets() {
        let mut backoff = PollBackoff::default();
        for ms in [250, 500, 1000, 2000, 4000, 4000] {
            assert_eq!(
                backoff.observe(&Err(Failure::Busy), POLL_INTERVAL),
                Duration::from_millis(ms)
            );
        }
        assert_eq!(
            backoff.observe(&Ok(status(UiState::Unprotected, 1)), POLL_INTERVAL),
            POLL_INTERVAL
        );
        assert_eq!(
            backoff.observe(&Err(Failure::Busy), POLL_INTERVAL),
            Duration::from_millis(250)
        );
    }

    #[test]
    fn status_failures_keep_their_class_and_backoff_is_bounded() {
        let mut backoff = PollBackoff::default();
        let base = Duration::from_secs(1);
        for expected in [1, 2, 4, 4] {
            assert_eq!(
                backoff.observe(&Err(Failure::Unreachable), base),
                Duration::from_secs(expected)
            );
        }
        assert_eq!(
            backoff.observe(&Ok(status(UiState::Unprotected, 1)), base),
            base
        );
        assert_eq!(backoff.observe(&Err(Failure::Timeout), base), base);
        struct Busy;
        impl Backend for Busy {
            fn call(&mut self, _: Request) -> Result<Response, Failure> {
                Err(Failure::Busy)
            }
        }
        assert_eq!(poll_status(&mut Busy), Err(Failure::Busy));
    }

    #[test]
    fn unknown_control_result_rechecks_only_status_at_most_three_times() {
        struct Lost {
            seen: Vec<Request>,
            polls: usize,
            jobs: std::sync::mpsc::Sender<Ticketed<Job>>,
        }
        impl Backend for Lost {
            fn diagnose(&mut self) -> DiagnosticRead {
                panic!("finite unknown recovery must be status only")
            }
            fn call(&mut self, request: Request) -> Result<Response, Failure> {
                self.seen.push(request.clone());
                if matches!(request, Request::Disconnect) {
                    return Err(Failure::Unknown);
                }
                self.polls += 1;
                if self.polls == 3 {
                    self.jobs.send(tag(Job::Stop)).unwrap();
                }
                Err(Failure::Busy)
            }
        }
        let (job_tx, job_rx) = mpsc::channel();
        let (up_tx, up_rx) = mpsc::channel();
        let mut backend = Lost {
            seen: Vec::new(),
            polls: 0,
            jobs: job_tx.clone(),
        };
        job_tx.send(tag(Job::Run(Command::Disconnect))).unwrap();
        run_worker(
            &mut backend,
            &job_rx,
            &up_tx,
            &|| {},
            Duration::from_secs(1),
        );
        assert_eq!(
            backend
                .seen
                .iter()
                .filter(|r| matches!(r, Request::Disconnect))
                .count(),
            1
        );
        assert_eq!(
            backend.polls, 3,
            "queued command precedes reads, then three bounded recovery reads"
        );
        let updates: Vec<_> = up_rx.try_iter().map(|u| u.value).collect();
        assert_eq!(
            updates
                .iter()
                .filter(|u| matches!(u, Update::RecoveryFinished))
                .count(),
            1
        );
        assert!(updates.contains(&Update::Outcome(Outcome::Failed(
            Command::Disconnect,
            Failure::Unknown
        ))));
    }

    #[test]
    fn a_fresh_snapshot_does_not_turn_unknown_into_command_success() {
        let mut fake = FakeBackend {
            status: Some(status(UiState::Protected, 1)),
            ..Default::default()
        };
        fake.replies.push_back(Err(Failure::Unknown));
        let outcome = run_command(&mut fake, Command::Disconnect, None);
        let mut vm = ViewModel::new();
        vm.apply_outcome(outcome, 0);
        vm.apply_poll(poll_status(&mut fake));
        vm.recovery_finished();
        assert_eq!(vm.last_failure(), Some(Failure::Unconfirmed));
        assert_eq!(vm.main_button().action, crate::model::MainAction::Refresh);
        assert_eq!(fake.seen, [Request::Disconnect, Request::Status]);
    }

    #[test]
    fn worker_ends_when_the_ui_goes_away() {
        let mut fake = FakeBackend::default();
        let (job_tx, job_rx) = mpsc::channel::<Ticketed<Job>>();
        let (up_tx, up_rx) = mpsc::channel();
        drop(job_tx);
        run_worker(&mut fake, &job_rx, &up_tx, &|| {}, Duration::from_millis(1));
        assert_eq!(up_rx.try_iter().count(), 0);
        let (_job_tx, job_rx) = mpsc::channel::<Ticketed<Job>>();
        let (up_tx, up_rx) = mpsc::channel();
        drop(up_rx);
        run_worker(&mut fake, &job_rx, &up_tx, &|| {}, Duration::from_millis(1));
    }
}
#[cfg(test)]
mod import_failure_tests {
    use super::*;
    use nextfo_service::protocol::{ErrorCode, ProtocolError};
    fn rejected(code: ErrorCode, text: &str) -> ClientError {
        ClientError::Rejected(ProtocolError::new(code, text))
    }
    #[test]
    fn import_reason_is_scoped_and_private() {
        let msg = "exit file refused: file could not be opened or inspected";
        assert_eq!(
            import_failure(rejected(ErrorCode::Failed, msg)).code(),
            Some("I03")
        );
        assert_eq!(
            failure_of(rejected(ErrorCode::Failed, msg)),
            Failure::Rejected(ErrorCode::Failed)
        );
        assert_eq!(
            import_failure(rejected(ErrorCode::BadRequest, msg)),
            Failure::Rejected(ErrorCode::BadRequest)
        );
        let other = import_failure(rejected(ErrorCode::Failed, &format!("{msg} PRIVATE_TEST")));
        assert_eq!(other, Failure::Rejected(ErrorCode::Failed));
        assert!(!format!("{other:?}").contains("PRIVATE_TEST"));
    }
    #[test]
    fn import_known_categories() {
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file refused: file must be owned by the requesting user or by Administrators"
            ))
            .code(),
            Some("I01")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file refused: file grants write access to an untrusted account; refused"
            ))
            .code(),
            Some("I02")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file refused: file has no access control list; refused"
            ))
            .code(),
            Some("I02")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file refused: file could not be opened or inspected"
            ))
            .code(),
            Some("I03")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file refused: file is too large"
            ))
            .code(),
            Some("I04")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file refused: file is a symlink or other reparse point; refused"
            ))
            .code(),
            Some("I05")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file refused: path is not a regular file"
            ))
            .code(),
            Some("I05")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file refused: file path is empty"
            ))
            .code(),
            Some("I05")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file refused: file path must be an absolute local path (X:\\...)"
            ))
            .code(),
            Some("I05")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file refused: network, device and \\\\?\\ paths are not accepted"
            ))
            .code(),
            Some("I05")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file refused: file path must not contain . or .. components"
            ))
            .code(),
            Some("I05")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file refused: file path contains a stream separator or control character"
            ))
            .code(),
            Some("I05")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "this is a subscription; the landing comes only from an exit file"
            ))
            .code(),
            Some("I06")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "exit file could not be parsed (details withheld)"
            ))
            .code(),
            Some("I07")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "caller identity unknown; no per-user config"
            ))
            .code(),
            Some("I08")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "could not store the landing: caller identity is not a valid SID"
            ))
            .code(),
            Some("I08")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "could not store the landing: the service config directory could not be secured"
            ))
            .code(),
            Some("I09")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "could not store the landing: the config store contains a reparse point; refused"
            ))
            .code(),
            Some("I09")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "could not store the landing: the config store could not be inspected"
            ))
            .code(),
            Some("I09")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "could not store the landing: could not create the per-user config directory"
            ))
            .code(),
            Some("I10")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "could not store the landing: could not write the config item"
            ))
            .code(),
            Some("I11")
        );
        assert_eq!(import_failure(rejected(ErrorCode::Failed,"could not store the landing: could not write the config item or remove its temporary")).code(),Some("I11"));
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "could not store the landing: item too large"
            ))
            .code(),
            Some("I11")
        );
        assert_eq!(
            import_failure(rejected(
                ErrorCode::Failed,
                "could not store the landing: could not replace the config item"
            ))
            .code(),
            Some("I12")
        );
    }
}

#[cfg(test)]
mod connect_failure_tests {
    use super::*;
    use nextfo_service::protocol::{ErrorCode, ProtocolError};
    fn rejected(code: ErrorCode, msg: &str) -> ClientError {
        ClientError::Rejected(ProtocolError::new(code, msg))
    }
    #[test]
    fn stages() {
        for (msg,code) in [
("imported landing unreadable: ", "C01"),
("no imported landing for this user; import one first", "C01"),
("exit file could not be parsed (details withheld)", "C01"),
("the landing is parsed only and not enabled for connect", "C01"),
("--clash-bin ", "C02"),
("no clash-rs binary configured for the service", "C02"),
("--wintun-dll ", "C03"),
("no wintun.dll configured for the service", "C03"),
("session cleanup is pending; retry cleanup before connecting", "C04"),
("session start failed: the service work directory could not be secured; connect refused: PRIVATE_TEST; any Nextfo block stays", "C05"),
("session start failed: refusing to start TUN: another TUN/VPN adapter already owns the default route (: PRIVATE_TEST; any Nextfo block stays", "C06"),
("session start failed: cannot locate the physical default route: : PRIVATE_TEST; any Nextfo block stays", "C07"),
("session start failed: first-hop resolution failed; nothing was started.: PRIVATE_TEST; any Nextfo block stays", "C08"),
("session start failed: guard phase 1 failed; TUN not started: PRIVATE_TEST; any Nextfo block stays", "C09"),
("session start failed: TUN start failed: PRIVATE_TEST; any Nextfo block stays", "C10"),
("session start failed: guard phase 2 failed: PRIVATE_TEST; any Nextfo block stays", "C11"),
("session start failed: DNS setup failed: PRIVATE_TEST; any Nextfo block stays", "C12"),
("session start failed: restoring routes / DNS failed: PRIVATE_TEST; any Nextfo block stays", "C13"),
("session start failed: PRIVATE_TEST; any Nextfo block stays", "C14"),
("--wintun-dll is not the official wintun.dll (SHA-256 mismatch)", "C15"),
("session start failed: data plane supervision unavailable; any Nextfo block stays", "C16"),
("session start failed: dataplane liveness failed: PRIVATE_TEST; any Nextfo block stays", "C16"),
("session start failed: TUN start failed: TUN start failed: dataplane start failed: isolated TUN process creation failed; any Nextfo block stays", "C16"),
("session start failed: TUN start failed: TUN start failed: dataplane start failed: restricted sidecar token launch failed; any Nextfo block stays", "C17"),
("session start failed: TUN start failed: PRIVATE_TEST restricted sidecar token launch failed; any Nextfo block stays", "C10"),
("session start failed: TUN start failed: dataplane start failed: restricted sidecar token launch failed PRIVATE_TEST; any Nextfo block stays", "C10"),
("session start failed: guard phase 1: PRIVATE_TEST; any Nextfo block stays", "C09"),
("session start failed: TUN start: PRIVATE_TEST; any Nextfo block stays", "C10"),
("session start failed: guard phase 2: PRIVATE_TEST; any Nextfo block stays", "C11"),
("session start failed: DNS setup: PRIVATE_TEST; any Nextfo block stays", "C12"),
("session start failed: dataplane liveness: PRIVATE_TEST; any Nextfo block stays", "C16"),
("session start failed: preparation: PRIVATE_TEST; any Nextfo block stays", "C18"),
("session start failed: foreign tunnel: details withheld; any Nextfo block stays", "C06"),
("session start failed: plan validation: PRIVATE_TEST; any Nextfo block stays", "C19"),
("session start failed: future phase: PRIVATE_TEST; any Nextfo block stays", "C14"),
("session start failed: TUN start: cannot locate the physical default route: PRIVATE_TEST; any Nextfo block stays", "C07"),
] {
let f=connect_failure(rejected(ErrorCode::Failed,msg));
assert_eq!(f.code(),Some(code));
assert!(!format!("{f:?}").contains("PRIVATE_TEST"));
}
    }
    #[test]
    fn scope() {
        let msg = "--clash-bin path could not be inspected";
        assert_eq!(
            failure_of(rejected(ErrorCode::Failed, msg)),
            Failure::Rejected(ErrorCode::Failed)
        );
        assert_eq!(
            connect_failure(rejected(ErrorCode::BadRequest, msg)),
            Failure::Rejected(ErrorCode::BadRequest)
        );
        for text in [
            "PRIVATE_TEST",
            "session start failed: TUN start failed",
            "TUN start failed",
        ] {
            assert_eq!(
                connect_failure(rejected(ErrorCode::Failed, text)),
                Failure::Rejected(ErrorCode::Failed)
            );
        }
    }
}
