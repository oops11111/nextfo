//! windows-service skeleton: entry point, stop handler, network-change and
//! resume handling.
//!
//! Stop / shutdown: stop accepting clients, run [`ServiceCore::on_stop`]
//! (stops a session, never unlocks), destroy the final core owner, then report
//! `Stopped`. A crash runs nothing
//! and the persistent WFP filters stay: fail-closed either way.
//!
//! Network change / sleep-wake (M5 PR-c): `NotifyIpInterfaceChange` and
//! `NotifyUnicastIpAddressChange` callbacks and `SERVICE_CONTROL_POWEREVENT`
//! (`PBT_APMRESUMEAUTOMATIC` / `PBT_APMRESUMESUSPEND`) feed one event
//! channel; a [`Debouncer`] coalesces bursts, then
//! [`ServiceCore::on_network_change`] asks the session to re-detect the LAN
//! and re-apply in one transaction. Failure keeps the previous policy; it
//! never unlocks.

use std::ffi::OsString;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use nextfo_netwatch::windows::ChangeNotifier;
use nextfo_netwatch::Debouncer;

use windows_service::service::{
    PowerEventParam, ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState,
    ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{
    self, ServiceControlHandlerResult, ServiceStatusHandle,
};
use windows_service::{define_windows_service, service_dispatcher};

use super::pipe::{PipeServer, StopSignal};
use super::real::RealGuard;
use super::session_host::WindowsHost;
use crate::core::ServiceCore;
use crate::logdir_policy::sink_for;
use crate::service_session::ServiceSession;
use crate::SERVICE_NAME;

const SERVICE_TYPE: ServiceType = ServiceType::OWN_PROCESS;
/// SCM hint, not a deadline after which it is safe to abandon a worker.
const STOP_WAIT_HINT: Duration = Duration::from_secs(5);
/// Idle wake-up of the event loop when nothing is pending.
const IDLE_TICK: Duration = Duration::from_secs(60);

/// Events for the service main loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Stop,
    NetChange,
    Resume,
}

/// Maps a service control to a loop event.
fn event_of(control: &ServiceControl) -> Option<Event> {
    match control {
        ServiceControl::Stop | ServiceControl::Shutdown => Some(Event::Stop),
        ServiceControl::PowerEvent(
            PowerEventParam::ResumeAutomatic | PowerEventParam::ResumeSuspend,
        ) => Some(Event::Resume),
        _ => None,
    }
}

define_windows_service!(ffi_service_main, service_main);

/// Hands the process to the service control dispatcher. Only works when the
/// SCM started the process (`nextfo-cli service run`); otherwise it returns
/// an error (`ERROR_FAILED_SERVICE_CONTROLLER_CONNECT`).
pub fn run_dispatcher() -> windows_service::Result<()> {
    service_dispatcher::start(SERVICE_NAME, ffi_service_main)
}

fn service_main(_arguments: Vec<OsString>) {
    let _ = run_service();
}

fn status(state: ServiceState, accept: ServiceControlAccept, exit: u32) -> ServiceStatus {
    ServiceStatus {
        service_type: SERVICE_TYPE,
        current_state: state,
        controls_accepted: accept,
        exit_code: if exit == 0 {
            ServiceExitCode::Win32(0)
        } else {
            ServiceExitCode::ServiceSpecific(exit)
        },
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    }
}

fn pending_status(checkpoint: u32) -> ServiceStatus {
    let mut result = status(ServiceState::StopPending, ServiceControlAccept::empty(), 0);
    result.checkpoint = checkpoint;
    result.wait_hint = STOP_WAIT_HINT;
    result
}

fn completed_status(checkpoint: u32, failed: bool) -> Option<ServiceStatus> {
    // Phase 3 is published only after the worker joined and cleanup
    // returned. Never turn a still-running worker/restore into Stopped.
    (checkpoint == 3).then(|| {
        status(
            ServiceState::Stopped,
            ServiceControlAccept::empty(),
            if failed { 2 } else { 0 },
        )
    })
}

fn finish_after_notifier_quiescence(
    cancel_once: impl FnOnce() -> bool,
    finish: impl FnOnce(),
) -> bool {
    if !cancel_once() {
        return false;
    }
    finish();
    true
}

/// Bounded stop diagnostic (S-9): while stop is pending, one fixed
/// line per interval naming the phase still being waited on and how
/// long it has been. The wait itself stays unbounded by design (a
/// worker/owner is never abandoned or reported Stopped early); this
/// only makes a stuck stop observable beyond the SCM checkpoint.
/// Returns the line to emit at `elapsed`, or `None` before the first
/// interval. Callers throttle to one line per interval.
fn stop_wait_diagnostic(checkpoint: u32, elapsed: Duration) -> Option<String> {
    const FIRST: Duration = Duration::from_secs(30);
    if elapsed < FIRST {
        return None;
    }
    let waiting_on = match checkpoint {
        1 => "pipe worker join / admitted business operation",
        2 => "session cleanup / extra core owner release",
        3 => "network-change notifier quiescence",
        _ => "stop cleanup",
    };
    Some(format!(
        "nextfo-service: stop still pending after {}s (checkpoint {checkpoint}: waiting on {waiting_on}); the WFP block stays and Stopped is not reported until cleanup actually finishes",
        elapsed.as_secs()
    ))
}

struct StatusUpdates {
    handle: Mutex<Option<ServiceStatusHandle>>,
    stop: StopSignal,
    checkpoint: AtomicU32,
    failed: AtomicBool,
}

impl StatusUpdates {
    fn pending(&self) {
        let handle = self.handle.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(handle) = *handle {
            if handle
                .set_service_status(pending_status(self.checkpoint.load(Ordering::SeqCst)))
                .is_err()
            {
                self.failed.store(true, Ordering::SeqCst);
            }
        }
    }

    fn advance(&self, checkpoint: u32) {
        self.checkpoint.store(checkpoint, Ordering::SeqCst);
        self.pending();
    }

    fn running(&self) -> windows_service::Result<()> {
        let handle = self.handle.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(handle) = *handle {
            // Serialize with the handler's pending update. A late startup
            // must never regress an accepted stop back to Running.
            if self.stop.is_requested() {
                handle.set_service_status(pending_status(self.checkpoint.load(Ordering::SeqCst)))
            } else {
                handle.set_service_status(status(
                    ServiceState::Running,
                    ServiceControlAccept::STOP
                        | ServiceControlAccept::SHUTDOWN
                        | ServiceControlAccept::POWER_EVENT,
                    0,
                ))
            }
        } else {
            Ok(())
        }
    }
}

/// Observability while an admitted business operation or restoration is
/// finishing. Checkpoints advance only at real phase boundaries; a stuck
/// business operation retains the same checkpoint rather than fake progress.
struct PendingReporter {
    finish: mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PendingReporter {
    fn start(updates: Arc<StatusUpdates>) -> Self {
        let (finish, finished) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let mut stop_since: Option<Instant> = None;
            let mut last_diagnostic: Option<Instant> = None;
            loop {
                if updates.stop.is_requested() {
                    updates.pending();
                    let since = *stop_since.get_or_insert_with(Instant::now);
                    let due = last_diagnostic
                        .is_none_or(|last| last.elapsed() >= Duration::from_secs(30));
                    if due {
                        if let Some(line) = stop_wait_diagnostic(
                            updates.checkpoint.load(Ordering::SeqCst),
                            since.elapsed(),
                        ) {
                            eprintln!("{line}");
                            last_diagnostic = Some(Instant::now());
                        }
                    }
                }
                match finished.recv_timeout(Duration::from_secs(1)) {
                    Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        });
        Self {
            finish,
            thread: Some(thread),
        }
    }
}

impl Drop for PendingReporter {
    fn drop(&mut self) {
        let _ = self.finish.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The worker is always stopped and joined before its owner can return,
/// including error paths. No five-second timeout detaches a live thread.
struct JoinOnStop {
    stop: StopSignal,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl JoinOnStop {
    fn join(&mut self) -> bool {
        self.stop.request();
        self.thread
            .take()
            .is_none_or(|thread| thread.join().is_ok())
    }
}

impl Drop for JoinOnStop {
    fn drop(&mut self) {
        self.join();
    }
}

/// Only the final owner may finish shutdown. Keep the caller's pending
/// reporter alive while cleanup, extra-owner release and destructors run.
/// The callback is the publication gate: it cannot run before actual Drop.
fn finalize_core_owner<T, R>(
    owner: Arc<Mutex<T>>,
    cleanup: impl FnOnce(&mut T) -> bool,
    mut wait_for_other_owners: impl FnMut(),
    after_drop: impl FnOnce(bool) -> R,
) -> R {
    let cleanup_failed = {
        let mut core = owner.lock().unwrap_or_else(|poison| poison.into_inner());
        cleanup(&mut core)
    };
    let mut owner = owner;
    let core = loop {
        match Arc::try_unwrap(owner) {
            Ok(core) => {
                break core
                    .into_inner()
                    .unwrap_or_else(|poison| poison.into_inner())
            }
            Err(shared) => {
                owner = shared;
                // No fabricated progress or detached owner. A future extra
                // owner which never releases leaves StopPending observable.
                wait_for_other_owners();
            }
        }
    };
    drop(core);
    after_drop(cleanup_failed)
}

fn run_service() -> windows_service::Result<()> {
    let stop = StopSignal::new().map_err(windows_service::Error::Winapi)?;
    let updates = Arc::new(StatusUpdates {
        handle: Mutex::new(None),
        stop: stop.clone(),
        checkpoint: AtomicU32::new(1),
        failed: AtomicBool::new(false),
    });
    let (event_tx, event_rx) = mpsc::channel::<Event>();
    let control_tx = Mutex::new(event_tx.clone());
    let control_updates = Arc::clone(&updates);
    let handler = move |control: ServiceControl| -> ServiceControlHandlerResult {
        if let ServiceControl::Interrogate = control {
            return ServiceControlHandlerResult::NoError;
        }
        match event_of(&control) {
            Some(e) => {
                if e == Event::Stop {
                    // Independent of the service main/core lock: a long
                    // business operation cannot prevent pipe cancellation.
                    control_updates.stop.request();
                    control_updates.pending();
                }
                let _ = control_tx.lock().unwrap_or_else(|p| p.into_inner()).send(e);
                ServiceControlHandlerResult::NoError
            }
            // Other power events (suspend, battery) need no action.
            None if matches!(control, ServiceControl::PowerEvent(_)) => {
                ServiceControlHandlerResult::NoError
            }
            None => ServiceControlHandlerResult::NotImplemented,
        }
    };
    let handle = service_control_handler::register(SERVICE_NAME, handler)?;
    *updates.handle.lock().unwrap_or_else(|p| p.into_inner()) = Some(handle);
    let reporter = PendingReporter::start(Arc::clone(&updates));

    let server = match PipeServer::create_with_stop(stop.clone()) {
        Ok(s) => s,
        Err(_) => {
            drop(reporter);
            *updates.handle.lock().unwrap_or_else(|p| p.into_inner()) = None;
            handle.set_service_status(status(
                ServiceState::Stopped,
                ServiceControlAccept::empty(),
                1,
            ))?;
            return Ok(());
        }
    };
    // Audit log under %ProgramData%\Nextfo\logs: created protected, or an
    // existing directory reset to SYSTEM / Administrators. A reparse point
    // or a failed reset disables file logging (status: audit_degraded); the
    // service still runs so unlock stays reachable.
    let log_setup = super::logdir::secure_audit_dir();
    let log_dir = match &log_setup {
        crate::logdir_policy::LogSetup::Enabled(d) => Some(d.display().to_string()),
        crate::logdir_policy::LogSetup::Disabled(_) => None,
    };
    let audit = sink_for(&log_setup);
    let core = Arc::new(Mutex::new(
        ServiceCore::new_with_instance(
            RealGuard,
            // M5 PR-d2: real sessions (shared nextfo-session flow) with the
            // work directory under %ProgramData%\Nextfo\run; PR-e1: the
            // per-caller config under %ProgramData%\Nextfo\config.
            ServiceSession::new(
                WindowsHost::new(super::logdir::secure_run_dir())
                    .with_stop(stop.clone())
                    .with_store(super::logdir::secure_config_store()),
            ),
            super::instance::generate(),
        )
        .with_audit_box(audit)
        .with_log_dir(log_dir),
    ));
    let timing_publication = crate::service_timing::initialize();
    let mut pipe_worker = {
        let core = Arc::clone(&core);
        JoinOnStop {
            stop: stop.clone(),
            thread: Some(std::thread::spawn(move || server.serve(&core))),
        }
    };

    // Interface / address change notifications (read-only callbacks). If
    // registration fails the service still runs; resume events still work.
    let notify_tx = Mutex::new(event_tx);
    let mut notifier = match ChangeNotifier::register(Box::new(move || {
        let _ = notify_tx
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .send(Event::NetChange);
    })) {
        Ok(notifier) => Some(notifier),
        Err(failure) => {
            let _ = failure.error;
            eprintln!("nextfo-service: network-change notifications unavailable; resume events remain enabled");
            failure.owner
        }
    };

    let running_status = updates.running();

    let start = Instant::now();
    let now_ms = || start.elapsed().as_millis() as u64;
    let mut debouncer = Debouncer::default();
    while running_status.is_ok() && !stop.is_requested() {
        let wait = debouncer
            .deadline()
            .map(|d| Duration::from_millis(d.saturating_sub(now_ms())))
            .unwrap_or(IDLE_TICK);
        match event_rx.recv_timeout(wait) {
            Ok(Event::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Event::NetChange | Event::Resume) => debouncer.event(now_ms()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if stop.is_requested() {
            break;
        }
        if debouncer.fire_if_due(now_ms()) {
            // Re-detect + one-transaction re-apply inside the session;
            // failure keeps the previous policy and never unlocks.
            let _report = crate::server::with_running_core(
                &core,
                || stop.is_requested(),
                |core| core.on_network_change(),
            );
        }
    }
    stop.request();
    updates.pending();
    // Callbacks remain read-only and can only send into this channel. Closing
    // the receiver first prevents any notification from reaching service work
    // while stop cleanup proceeds.
    drop(event_rx);
    let worker_joined = pipe_worker.join();
    updates.advance(2);

    // Fail-closed: stop the session, keep the WFP block.
    let cleanup_failed = finalize_core_owner(
        core,
        |core| core.on_stop().disconnect_error.is_some(),
        || std::thread::sleep(Duration::from_millis(10)),
        |failed| failed,
    );
    // Cancellation is synchronous and may not return. The core and pipe
    // cleanup above are independent and complete first. Phase 3, successful
    // timing publication, and Stopped are withheld until the notifier owner
    // confirms every registration was cancelled.
    let notifier_quiescent = finish_after_notifier_quiescence(
        || notifier.as_mut().is_none_or(ChangeNotifier::shutdown_once),
        || {
            updates.advance(3);
            crate::service_timing::publish(timing_publication, worker_joined, !cleanup_failed);
        },
    );
    if !notifier_quiescent {
        // S-9: never report Stopped while the notifier owner has not
        // confirmed quiescence; say so periodically instead of
        // parking silently.
        let since = Instant::now();
        let mut last_diagnostic: Option<Instant> = None;
        loop {
            let due = last_diagnostic.is_none_or(|last| last.elapsed() >= Duration::from_secs(30));
            if due {
                if let Some(line) = stop_wait_diagnostic(3, since.elapsed()) {
                    eprintln!("{line}");
                    last_diagnostic = Some(Instant::now());
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    // Stop the observer before publishing Stopped. A worker, cleanup, or
    // notifier which has not finished leaves StopPending observable.
    drop(reporter);
    // The registered callback may still exist. Remove its publication
    // handle before Stopped so a late control cannot regress SCM state.
    *updates.handle.lock().unwrap_or_else(|p| p.into_inner()) = None;

    let complete = completed_status(
        updates.checkpoint.load(Ordering::SeqCst),
        !worker_joined || cleanup_failed || updates.failed.load(Ordering::SeqCst),
    )
    .ok_or_else(|| {
        windows_service::Error::Winapi(std::io::Error::other("service cleanup is incomplete"))
    })?;
    let stopped_status = handle.set_service_status(complete);
    running_status?;
    stopped_status
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_diagnostic_is_bounded_and_names_the_waited_phase() {
        // S-9: nothing before the first interval; then one fixed
        // line per phase, never claiming Stopped.
        assert!(stop_wait_diagnostic(1, Duration::from_secs(29)).is_none());
        for (checkpoint, phase) in [
            (1, "pipe worker join"),
            (2, "extra core owner"),
            (3, "notifier quiescence"),
        ] {
            let line = stop_wait_diagnostic(checkpoint, Duration::from_secs(95)).unwrap();
            assert!(line.contains("stop still pending after 95s"), "{line}");
            assert!(line.contains(phase), "{line}");
            assert!(line.contains("Stopped is not reported"), "{line}");
        }
    }

    #[test]
    fn notifier_failure_withholds_phase_three_publication() {
        use std::{cell::RefCell, rc::Rc};
        let trace = Rc::new(RefCell::new(Vec::new()));
        let cancel_trace = Rc::clone(&trace);
        let finish_trace = Rc::clone(&trace);
        let completed = finish_after_notifier_quiescence(
            || {
                cancel_trace.borrow_mut().push("cancel");
                false
            },
            || finish_trace.borrow_mut().push("phase_three"),
        );
        assert!(!completed);
        assert_eq!(&*trace.borrow(), &["cancel"]);
    }

    #[test]
    fn notifier_quiescence_precedes_phase_three_publication() {
        use std::{cell::RefCell, rc::Rc};
        let trace = Rc::new(RefCell::new(Vec::new()));
        let cancel_trace = Rc::clone(&trace);
        let finish_trace = Rc::clone(&trace);
        let completed = finish_after_notifier_quiescence(
            || {
                cancel_trace.borrow_mut().push("cancel");
                true
            },
            || finish_trace.borrow_mut().push("phase_three"),
        );
        assert!(completed);
        assert_eq!(&*trace.borrow(), &["cancel", "phase_three"]);
    }

    #[test]
    fn publication_waits_for_the_real_core_destructor() {
        struct BlockingDrop {
            entered: mpsc::Sender<()>,
            release: mpsc::Receiver<()>,
        }
        impl Drop for BlockingDrop {
            fn drop(&mut self) {
                self.entered.send(()).unwrap();
                self.release.recv().unwrap();
            }
        }
        let (entered_tx, entered) = mpsc::channel();
        let (release, release_rx) = mpsc::channel();
        let (published_tx, published) = mpsc::channel();
        let owner = Arc::new(Mutex::new(BlockingDrop {
            entered: entered_tx,
            release: release_rx,
        }));
        let worker = std::thread::spawn(move || {
            finalize_core_owner(
                owner,
                |_| true,
                || panic!("unexpected extra owner"),
                |failed| {
                    published_tx.send(failed).unwrap();
                },
            )
        });
        let entered = entered.recv_timeout(Duration::from_secs(5));
        let before_release = published.try_recv();
        release.send(()).unwrap();
        worker.join().unwrap();
        assert!(entered.is_ok());
        assert!(matches!(before_release, Err(mpsc::TryRecvError::Empty)));
        assert!(
            published.recv().unwrap(),
            "cleanup failure survives final destruction"
        );
    }

    #[test]
    fn extra_arc_owner_prevents_destruction_and_publication() {
        struct DropMarker(Arc<AtomicBool>);
        impl Drop for DropMarker {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let destroyed = Arc::new(AtomicBool::new(false));
        let owner = Arc::new(Mutex::new(DropMarker(destroyed.clone())));
        let mut extra = Some(owner.clone());
        let mut waited = 0;
        finalize_core_owner(
            owner,
            |_| false,
            || {
                waited += 1;
                assert!(!destroyed.load(Ordering::SeqCst));
                drop(extra.take());
            },
            |failed| {
                assert!(destroyed.load(Ordering::SeqCst));
                assert!(!failed);
            },
        );
        assert_eq!(waited, 1);
    }

    #[test]
    fn poisoned_core_still_cleans_and_drops_before_publication() {
        struct DropMarker(Arc<AtomicBool>);
        impl Drop for DropMarker {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }
        let destroyed = Arc::new(AtomicBool::new(false));
        let owner = Arc::new(Mutex::new(DropMarker(destroyed.clone())));
        let poisoning = owner.clone();
        assert!(std::thread::spawn(move || {
            let _held = poisoning.lock().unwrap();
            panic!("synthetic poisoned mutex");
        })
        .join()
        .is_err());
        let mut cleaned = false;
        finalize_core_owner(
            owner,
            |_| {
                cleaned = true;
                false
            },
            || panic!("unexpected extra owner"),
            |failed| {
                assert!(destroyed.load(Ordering::SeqCst));
                assert!(!failed);
            },
        );
        assert!(cleaned);
    }

    #[test]
    fn pending_status_exposes_phase_without_fabricated_progress_or_running_controls() {
        for checkpoint in [1, 2, 3] {
            let first = pending_status(checkpoint);
            let again = pending_status(checkpoint);
            assert_eq!(first.current_state, ServiceState::StopPending);
            assert_eq!(first.controls_accepted, ServiceControlAccept::empty());
            assert_eq!(first.checkpoint, checkpoint);
            assert_eq!(
                again.checkpoint, checkpoint,
                "heartbeats must not manufacture progress"
            );
            assert_eq!(first.wait_hint, STOP_WAIT_HINT);
        }
    }

    #[test]
    fn stopped_is_unavailable_until_worker_join_cleanup_and_final_drop_return() {
        for checkpoint in [0, 1, 2] {
            assert!(completed_status(checkpoint, false).is_none());
            assert!(completed_status(checkpoint, true).is_none());
        }
        let complete = completed_status(3, false).unwrap();
        assert_eq!(complete.current_state, ServiceState::Stopped);
        assert_eq!(complete.exit_code, ServiceExitCode::Win32(0));
        let failed = completed_status(3, true).unwrap();
        assert_eq!(failed.exit_code, ServiceExitCode::ServiceSpecific(2));
    }

    #[test]
    #[ignore = "explicit lifecycle event/worker test; no SCM, service pipe or network"]
    fn isolated_server_owner_does_not_detach_an_admitted_business_worker() {
        let stop = StopSignal::new().unwrap();
        let (release, waiting) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            waiting.recv().unwrap();
        });
        let owner = JoinOnStop {
            stop: stop.clone(),
            thread: Some(worker),
        };
        let (done, finished) = mpsc::channel();
        let joiner = std::thread::spawn(move || {
            drop(owner);
            done.send(()).unwrap();
        });
        assert!(
            matches!(
                finished.recv_timeout(Duration::from_millis(30)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ),
            "stop request must not detach an in-flight business worker"
        );
        assert!(stop.is_requested());
        release.send(()).unwrap();
        finished.recv_timeout(Duration::from_secs(1)).unwrap();
        joiner.join().unwrap();
    }

    #[test]
    fn controls_map_to_events() {
        assert_eq!(event_of(&ServiceControl::Stop), Some(Event::Stop));
        assert_eq!(event_of(&ServiceControl::Shutdown), Some(Event::Stop));
        assert_eq!(
            event_of(&ServiceControl::PowerEvent(
                PowerEventParam::ResumeAutomatic
            )),
            Some(Event::Resume)
        );
        assert_eq!(
            event_of(&ServiceControl::PowerEvent(PowerEventParam::ResumeSuspend)),
            Some(Event::Resume)
        );
        assert_eq!(
            event_of(&ServiceControl::PowerEvent(PowerEventParam::Suspend)),
            None
        );
        assert_eq!(event_of(&ServiceControl::Interrogate), None);
    }
}
