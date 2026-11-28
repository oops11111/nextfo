//! Talking to the Nextfo Guard service: a [`Backend`] trait (the real pipe
//! through `nextfo_service::client`, or a fake in tests) and the worker loop
//! that polls `status` and runs commands off the UI thread.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use nextfo_service::client::ClientError;
use nextfo_service::protocol::{
    ConnectParams, LandingSummary, Request, Response, SecretUrl, StatusReport, UNLOCK_CONFIRM,
};

use crate::model::{Command, Failure, Outcome};

/// How often the worker polls `status` (protocol v2 chose polling; the
/// `revision` counter tells the UI whether anything changed).
pub const POLL_INTERVAL: Duration = Duration::from_secs(1);

/// One request / reply exchange with the service.
pub trait Backend {
    /// Sends `request`, returns the reply.
    fn call(&mut self, request: Request) -> Result<Response, Failure>;
}

/// The real service pipe. Each exchange opens the pipe, says `hello` and
/// closes it again, so the UI never holds the (single-client) pipe between
/// polls and the CLI keeps working next to it.
#[derive(Debug, Default)]
pub struct PipeBackend;

impl Backend for PipeBackend {
    fn call(&mut self, request: Request) -> Result<Response, Failure> {
        let mut client =
            nextfo_service::client::connect_pipe().map_err(|_| Failure::Unreachable)?;
        client.hello(&client_name()).map_err(failure_of)?;
        client.call(request).map_err(failure_of)
    }
}

/// `hello` client name.
pub fn client_name() -> String {
    format!("nextfo-ui {}", env!("CARGO_PKG_VERSION"))
}

fn failure_of(e: ClientError) -> Failure {
    match e {
        ClientError::Io(_) => Failure::Unreachable,
        ClientError::Protocol(_) => Failure::Protocol,
        ClientError::Rejected(p) => Failure::Rejected(p.code),
    }
}

/// The request for a UI command.
pub fn request_for(cmd: Command) -> Request {
    match cmd {
        // The landing comes only from the caller's imported exit file; no
        // front (acceleration) is chosen here, and the block is kept on exit
        // (unlock_on_exit would need an elevated Administrator).
        Command::Connect => Request::Connect {
            params: ConnectParams {
                exit_file: String::new(),
                imported_landing: true,
                stored_subscription: false,
                sub_file: None,
                front_id: None,
                front_name: None,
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

/// Runs one command.
pub fn run_command(backend: &mut dyn Backend, cmd: Command) -> Outcome {
    match backend.call(request_for(cmd)) {
        Ok(Response::Check { report }) if cmd == Command::Check => Outcome::Checked(report.egress),
        Ok(Response::LogDir { path }) if cmd == Command::OpenLogDir => Outcome::LogDir(path),
        Ok(resp) if reply_matches(cmd, &resp) => Outcome::Done(cmd),
        Ok(_) => Outcome::Failed(cmd, Failure::Protocol),
        Err(f) => Outcome::Failed(cmd, f),
    }
}

fn reply_matches(cmd: Command, resp: &Response) -> bool {
    matches!(
        (cmd, resp),
        (Command::Connect | Command::Retry, Response::Connected)
            | (Command::Disconnect, Response::Disconnected { .. })
            | (Command::Unlock, Response::Unlocked { .. })
            | (
                Command::UpdateSubscription,
                Response::SubscriptionUpdated { .. }
            )
    )
}

/// A first-run call that carries data (a path or a URL).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirstRunCall {
    /// `import_landing` with an absolute path.
    Import(String),
    /// `update_subscription` with a new URL (secret; masked in `Debug`).
    Subscribe(SecretUrl),
}

/// Reply to a [`FirstRunCall`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirstRunReply {
    /// `import_landing` result.
    Imported(Result<LandingSummary, Failure>),
    /// `update_subscription` result: usable fronts and skipped entries.
    Subscribed(Result<(usize, usize), Failure>),
}

/// Runs one first-run call.
pub fn run_first_run_call(backend: &mut dyn Backend, call: FirstRunCall) -> FirstRunReply {
    match call {
        FirstRunCall::Import(path) => {
            FirstRunReply::Imported(match backend.call(Request::ImportLanding { path }) {
                Ok(Response::Imported { landing }) => Ok(landing),
                Ok(_) => Err(Failure::Protocol),
                Err(f) => Err(f),
            })
        }
        FirstRunCall::Subscribe(url) => FirstRunReply::Subscribed(
            match backend.call(Request::UpdateSubscription { url: Some(url) }) {
                Ok(Response::SubscriptionUpdated {
                    usable_fronts,
                    skipped,
                }) => Ok((usable_fronts, skipped)),
                Ok(_) => Err(Failure::Protocol),
                Err(f) => Err(f),
            },
        ),
    }
}

/// Polls `status` once. `None` when the service is not reachable or the
/// reply is not a status.
pub fn poll_status(backend: &mut dyn Backend) -> Option<StatusReport> {
    match backend.call(Request::Status) {
        Ok(Response::Status { status }) => Some(status),
        _ => None,
    }
}

/// Messages from the worker to the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Update {
    /// A poll result.
    Status(Option<StatusReport>),
    /// A command outcome.
    Outcome(Outcome),
    /// A first-run call result.
    FirstRun(FirstRunReply),
}

/// Messages from the UI to the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Run a command, then poll.
    Run(Command),
    /// Run a first-run call, then poll.
    FirstRun(FirstRunCall),
    /// Poll now.
    Refresh,
    /// Stop the worker.
    Stop,
}

/// The worker loop: polls every `interval`, runs jobs as they arrive and
/// polls right after each one. `wake` is called after every update (the app
/// passes `egui::Context::request_repaint`). Returns when `Stop` arrives or
/// either channel closes.
pub fn run_worker(
    backend: &mut dyn Backend,
    jobs: &Receiver<Job>,
    updates: &Sender<Update>,
    wake: &dyn Fn(),
    interval: Duration,
) {
    loop {
        if updates.send(Update::Status(poll_status(backend))).is_err() {
            return;
        }
        wake();
        match jobs.recv_timeout(interval) {
            Ok(Job::Run(cmd)) => {
                let outcome = run_command(backend, cmd);
                if updates.send(Update::Outcome(outcome)).is_err() {
                    return;
                }
                wake();
            }
            Ok(Job::FirstRun(call)) => {
                let reply = run_first_run_call(backend, call);
                if updates.send(Update::FirstRun(reply)).is_err() {
                    return;
                }
                wake();
            }
            Ok(Job::Refresh) | Err(RecvTimeoutError::Timeout) => {}
            Ok(Job::Stop) | Err(RecvTimeoutError::Disconnected) => return,
        }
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
        pub(crate) replies: VecDeque<Result<Response, Failure>>,
        pub(crate) seen: Vec<Request>,
    }

    impl Backend for FakeBackend {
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
    fn commands_map_to_protocol_v2_requests() {
        match request_for(Command::Connect) {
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
        assert_eq!(request_for(Command::Retry), Request::Retry);
        assert_eq!(request_for(Command::Disconnect), Request::Disconnect);
        assert_eq!(
            request_for(Command::Unlock),
            Request::Unlock {
                confirm: UNLOCK_CONFIRM.to_string()
            }
        );
        assert_eq!(request_for(Command::Check), Request::Check { egress: true });
        assert_eq!(
            request_for(Command::UpdateSubscription),
            Request::UpdateSubscription { url: None },
            "the UI never sends a subscription URL here"
        );
        assert_eq!(request_for(Command::OpenLogDir), Request::OpenLogDir);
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
        assert!(vm.apply_status(poll_status(&mut fake)));
        assert!(matches!(vm.resident(), Some(Resident::Blocked(_))));
        assert_eq!(fake.seen, vec![Request::Status]);
        fake.status = None;
        assert!(vm.apply_status(poll_status(&mut fake)));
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
        assert_eq!(
            run_command(&mut fake, Command::Retry),
            Outcome::Done(Command::Retry)
        );
        assert_eq!(
            run_command(&mut fake, Command::Disconnect),
            Outcome::Done(Command::Disconnect)
        );
        // A reply of the wrong kind is not taken as success.
        assert_eq!(
            run_command(&mut fake, Command::Unlock),
            Outcome::Failed(Command::Unlock, Failure::Protocol)
        );
        assert_eq!(
            run_command(&mut fake, Command::Unlock),
            Outcome::Failed(
                Command::Unlock,
                Failure::Rejected(ErrorCode::ForbiddenNotElevatedAdmin)
            )
        );
        assert_eq!(
            run_command(&mut fake, Command::Check),
            Outcome::Checked(EgressCheck::MatchesLanding)
        );
        assert_eq!(
            run_command(&mut fake, Command::OpenLogDir),
            Outcome::LogDir(r"C:\ProgramData\Nextfo\logs".into())
        );
        assert_eq!(
            run_command(&mut fake, Command::Retry),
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
        job_tx.send(Job::Run(Command::Disconnect)).unwrap();
        job_tx.send(Job::Refresh).unwrap();
        job_tx.send(Job::Stop).unwrap();
        let wakes = std::cell::Cell::new(0);
        run_worker(
            &mut fake,
            &job_rx,
            &up_tx,
            &|| wakes.set(wakes.get() + 1),
            Duration::from_millis(1),
        );
        let got: Vec<Update> = up_rx.try_iter().collect();
        assert_eq!(
            got,
            vec![
                Update::Status(Some(status(UiState::Protected, 1))),
                Update::Outcome(Outcome::Done(Command::Disconnect)),
                Update::Status(Some(status(UiState::Protected, 1))),
                Update::Status(Some(status(UiState::Protected, 1))),
            ]
        );
        assert_eq!(wakes.get(), 4);
        assert_eq!(
            fake.seen,
            vec![
                Request::Status,
                Request::Disconnect,
                Request::Status,
                Request::Status
            ]
        );
    }

    #[test]
    fn first_run_calls_carry_the_path_and_url() {
        let mut fake = FakeBackend::default();
        fake.replies.push_back(Ok(Response::Imported {
            landing: LandingSummary {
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
            run_first_run_call(&mut fake, FirstRunCall::Import(path.clone())),
            FirstRunReply::Imported(Ok(LandingSummary {
                protocol: "ss-aead".into(),
                connect_ready: true
            }))
        );
        let url = SecretUrl("https://example.com/sub?token=x".into());
        assert_eq!(
            run_first_run_call(&mut fake, FirstRunCall::Subscribe(url.clone())),
            FirstRunReply::Subscribed(Ok((3, 1)))
        );
        assert_eq!(
            run_first_run_call(&mut fake, FirstRunCall::Import(path.clone())),
            FirstRunReply::Imported(Err(Failure::Rejected(ErrorCode::Failed)))
        );
        assert_eq!(
            run_first_run_call(&mut fake, FirstRunCall::Subscribe(url.clone())),
            FirstRunReply::Subscribed(Err(Failure::Protocol)),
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
            Job::FirstRun(FirstRunCall::Subscribe(SecretUrl(
                "https://example.com/sub?token=secret".into()
            )))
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
                protocol: "vless-reality".into(),
                connect_ready: true,
            },
        }));
        let (job_tx, job_rx) = mpsc::channel();
        let (up_tx, up_rx) = mpsc::channel();
        job_tx
            .send(Job::FirstRun(FirstRunCall::Import("C:\\x.yaml".into())))
            .unwrap();
        job_tx.send(Job::Stop).unwrap();
        run_worker(&mut fake, &job_rx, &up_tx, &|| {}, Duration::from_millis(1));
        let got: Vec<Update> = up_rx.try_iter().collect();
        assert!(got.iter().any(|u| matches!(
            u,
            Update::FirstRun(FirstRunReply::Imported(Ok(l))) if l.connect_ready
        )));
    }

    #[test]
    fn worker_ends_when_the_ui_goes_away() {
        let mut fake = FakeBackend::default();
        let (job_tx, job_rx) = mpsc::channel::<Job>();
        let (up_tx, up_rx) = mpsc::channel();
        drop(job_tx);
        run_worker(&mut fake, &job_rx, &up_tx, &|| {}, Duration::from_millis(1));
        assert_eq!(up_rx.try_iter().count(), 1);
        let (_job_tx, job_rx) = mpsc::channel::<Job>();
        let (up_tx, up_rx) = mpsc::channel();
        drop(up_rx);
        run_worker(&mut fake, &job_rx, &up_tx, &|| {}, Duration::from_millis(1));
    }
}
