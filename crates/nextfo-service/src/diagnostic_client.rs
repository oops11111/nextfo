//! Bounded passive diagnostics. No control requests or raw remote error text.
use crate::client::{ClientError, ClientFailure, FailureKind, FailureStage, LOCAL_BUDGET};
use crate::diagnostics::{DiagnosticReport, GuardObservation};
use crate::protocol::{ErrorCode, Request, Response, SessionState, StatusReport, UiState};
use nextfo_core::operation::{Clock, SystemClock};
use std::time::{Duration, Instant};

pub const DIAGNOSTIC_BUDGET: Duration = Duration::from_secs(4);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadFailure {
    Rejected(ErrorCode),
    Transport(ClientFailure),
}
impl From<ClientError> for ReadFailure {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Rejected(e) => Self::Rejected(e.code),
            ClientError::Failed(e) => Self::Transport(e),
        }
    }
}
fn timeout(stage: FailureStage) -> ReadFailure {
    ReadFailure::Transport(ClientFailure {
        stage,
        kind: FailureKind::Timeout,
        outcome_unknown: false,
    })
}
fn protocol() -> ReadFailure {
    ReadFailure::Transport(ClientFailure {
        stage: FailureStage::Decode,
        kind: FailureKind::Protocol,
        outcome_unknown: false,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compatibility {
    ExplicitUnsupported,
    Unconfirmed,
}

/// Legacy wire strings (notably guard_error) never cross this boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafeStatus {
    pub session: SessionState,
    pub guard: GuardObservation,
    pub ui: UiState,
    pub revision: u64,
    pub audit_degraded: bool,
}
impl From<StatusReport> for SafeStatus {
    fn from(status: StatusReport) -> Self {
        let guard = if status.guard_error.is_some() {
            GuardObservation::Unreadable
        } else {
            match status.guard {
                Some(g) if g.is_clean() => GuardObservation::Clean,
                Some(g) if g.blocking_shape() => GuardObservation::Blocking,
                Some(_) => GuardObservation::ObjectsPresent,
                None => GuardObservation::Unreadable,
            }
        };
        Self {
            session: status.session,
            guard,
            ui: status.ui,
            revision: status.revision,
            audit_degraded: status.audit_degraded,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagnosticRead {
    Detailed(DiagnosticReport),
    Fallback {
        compatibility: Compatibility,
        diagnostic_failure: ReadFailure,
        status: Result<SafeStatus, ReadFailure>,
    },
}

/// Deliberately cannot express a mutation or active probe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassiveRequest {
    ReadSnapshot,
    Diagnose,
    Status,
}
pub trait PassiveConnection {
    fn hello(&mut self, name: &str) -> Result<(), ReadFailure>;
    fn request(&mut self, request: PassiveRequest) -> Result<Response, ReadFailure>;
}
pub trait PassiveFactory {
    type Connection: PassiveConnection;
    /// All I/O on this connection, including hello, shares this absolute deadline.
    fn open(&mut self, deadline: Instant) -> Result<Self::Connection, ReadFailure>;
}

fn check_returned<T, C: Clock>(
    clock: &C,
    deadline: Instant,
    result: &Result<T, ReadFailure>,
    fallback_stage: FailureStage,
) -> Result<(), ReadFailure> {
    if clock.now() < deadline {
        return Ok(());
    }
    // A completed transport already knows whether e.g. the write or read
    // expired. Preserve that evidence; a late reply/rejection has no such stage.
    let stage = match result {
        Err(ReadFailure::Transport(f)) => f.stage,
        _ => fallback_stage,
    };
    Err(timeout(stage))
}

fn exchange<F: PassiveFactory, C: Clock>(
    factory: &mut F,
    clock: &C,
    total: Instant,
    name: &str,
    request: PassiveRequest,
) -> Result<Response, (ReadFailure, bool)> {
    let deadline = total.min(clock.now() + LOCAL_BUDGET);
    let check = |stage| {
        if clock.now() >= deadline {
            Err(timeout(stage))
        } else {
            Ok(())
        }
    };
    check(FailureStage::Open).map_err(|e| (e, false))?;
    let opened = factory.open(deadline);
    check_returned(clock, deadline, &opened, FailureStage::Open).map_err(|e| (e, false))?;
    let mut connection = opened.map_err(|e| (e, false))?;
    check(FailureStage::Hello).map_err(|e| (e, false))?;
    let hello = connection.hello(name);
    check_returned(clock, deadline, &hello, FailureStage::Hello).map_err(|e| (e, false))?;
    hello.map_err(|e| (e, false))?;
    check(FailureStage::Write).map_err(|e| (e, false))?;
    let reply = connection.request(request);
    check_returned(clock, deadline, &reply, FailureStage::Read).map_err(|e| (e, true))?;
    reply.map_err(|e| (e, true))
    // connection is dropped before the caller can open fallback.
}

pub fn diagnose_with<F: PassiveFactory, C: Clock>(
    factory: &mut F,
    clock: &C,
    name: &str,
) -> DiagnosticRead {
    let deadline = clock.now() + DIAGNOSTIC_BUDGET;
    diagnose_until(factory, clock, name, deadline)
}

fn diagnose_until<F: PassiveFactory, C: Clock>(
    factory: &mut F,
    clock: &C,
    name: &str,
    deadline: Instant,
) -> DiagnosticRead {
    let failure = match exchange(factory, clock, deadline, name, PassiveRequest::Diagnose) {
        Ok(Response::Diagnosed { report }) => return DiagnosticRead::Detailed(report),
        Ok(_) => (protocol(), true),
        Err(error) => error,
    };
    let compatibility = if failure.1 && failure.0 == ReadFailure::Rejected(ErrorCode::Unsupported) {
        Compatibility::ExplicitUnsupported
    } else {
        Compatibility::Unconfirmed
    };
    let status = match exchange(factory, clock, deadline, name, PassiveRequest::Status) {
        Ok(Response::Status { status }) => Ok(status.into()),
        Ok(_) => Err(protocol()),
        Err((error, _)) => Err(error),
    };
    DiagnosticRead::Fallback {
        compatibility,
        diagnostic_failure: failure.0,
        status,
    }
}

/// One UI poll's two existing views. None status asks the worker to use its
/// ordinary independent short Status path after its queued-control check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotRead {
    pub diagnostic: DiagnosticRead,
    pub status: Option<StatusReport>,
    /// Fixed evidence from the combined attempt, never remote error text.
    pub snapshot_failure: Option<ReadFailure>,
}

pub fn snapshot_with<F: PassiveFactory, C: Clock>(
    factory: &mut F,
    clock: &C,
    name: &str,
) -> SnapshotRead {
    let deadline = clock.now() + DIAGNOSTIC_BUDGET;
    let failure = match exchange(factory, clock, deadline, name, PassiveRequest::ReadSnapshot) {
        Ok(Response::Snapshot {
            diagnostic,
            mut status,
        }) => {
            // Keep the UI's existing no-raw-error boundary on this new path.
            if status.guard_error.is_some() {
                status.guard_error = Some("guard state unavailable".into());
            }
            return SnapshotRead {
                diagnostic: DiagnosticRead::Detailed(diagnostic),
                status: Some(status),
                snapshot_failure: None,
            };
        }
        Ok(_) => protocol(),
        Err((error, _issued)) => error,
    };
    if matches!(
        failure,
        ReadFailure::Transport(ClientFailure {
            stage: FailureStage::Read,
            kind: FailureKind::Busy,
            ..
        })
    ) {
        // An authenticated busy response is not a protocol downgrade. Do not
        // turn one status tick into repeated calls against a busy owner.
        return SnapshotRead {
            diagnostic: DiagnosticRead::Fallback {
                compatibility: Compatibility::Unconfirmed,
                diagnostic_failure: failure,
                status: Err(failure),
            },
            status: None,
            snapshot_failure: Some(failure),
        };
    }
    // Stateless passive fallback. The probe consumes the SAME original4s,
    // including open/hello failures; BadRequest is never ExplicitUnsupported.
    let diagnostic = diagnose_until(factory, clock, name, deadline);
    SnapshotRead {
        diagnostic,
        status: None,
        snapshot_failure: Some(failure),
    }
}

/// A startup attempt has already spent part of the initial local budget
/// waiting for SCM. Keep its deadline and never reopen on a peer failure.
pub fn startup_snapshot_until(
    name: &str,
    deadline: Instant,
) -> Result<(DiagnosticRead, StatusReport), ReadFailure> {
    startup_exchange(&mut NativeFactory, &SystemClock, name, deadline)
}

fn startup_exchange<F: PassiveFactory, C: Clock>(
    factory: &mut F,
    clock: &C,
    name: &str,
    deadline: Instant,
) -> Result<(DiagnosticRead, StatusReport), ReadFailure> {
    match exchange(factory, clock, deadline, name, PassiveRequest::ReadSnapshot) {
        Ok(Response::Snapshot {
            diagnostic,
            mut status,
        }) => {
            if status.guard_error.is_some() {
                status.guard_error = Some("guard state unavailable".into());
            }
            Ok((DiagnosticRead::Detailed(diagnostic), status))
        }
        Ok(_) => Err(protocol()),
        Err((e, _)) => Err(e),
    }
}

pub fn snapshot(name: &str) -> SnapshotRead {
    snapshot_with(&mut NativeFactory, &SystemClock, name)
}

struct NativeFactory;
impl PassiveFactory for NativeFactory {
    type Connection = crate::client::PipeClient;
    fn open(&mut self, deadline: Instant) -> Result<Self::Connection, ReadFailure> {
        #[cfg(windows)]
        let connection = crate::windows::pipe_client::connect_status_until(deadline);
        #[cfg(not(windows))]
        let connection = {
            let _ = deadline;
            crate::client::connect_pipe()
        };
        connection.map_err(|e| {
            ReadFailure::Transport(ClientFailure::from_io(FailureStage::Open, &e, false))
        })
    }
}
impl PassiveConnection for crate::client::PipeClient {
    fn hello(&mut self, name: &str) -> Result<(), ReadFailure> {
        self.hello(name).map(|_| ()).map_err(Into::into)
    }
    fn request(&mut self, request: PassiveRequest) -> Result<Response, ReadFailure> {
        self.call(match request {
            PassiveRequest::ReadSnapshot => Request::ReadSnapshot,
            PassiveRequest::Diagnose => Request::Diagnose,
            PassiveRequest::Status => Request::Status,
        })
        .map_err(Into::into)
    }
}
pub fn diagnose(name: &str) -> DiagnosticRead {
    diagnose_with(&mut NativeFactory, &SystemClock, name)
}

#[cfg(test)]
mod tests {
    include!("diagnostic_client_tests.rs");
}
