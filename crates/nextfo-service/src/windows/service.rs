//! windows-service skeleton: entry point, stop handler, network-change and
//! resume handling.
//!
//! Stop / shutdown: stop accepting clients, run [`ServiceCore::on_stop`]
//! (stops a session, never unlocks), report `Stopped`. A crash runs nothing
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
use std::io::BufReader;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use nextfo_netwatch::windows::ChangeNotifier;
use nextfo_netwatch::Debouncer;

use windows_service::service::{
    PowerEventParam, ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState,
    ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

use super::pipe::PipeServer;
use super::real::RealGuard;
use super::session_host::WindowsHost;
use crate::core::ServiceCore;
use crate::logdir_policy::sink_for;
use crate::server::serve_connection;
use crate::service_session::ServiceSession;
use crate::SERVICE_NAME;

const SERVICE_TYPE: ServiceType = ServiceType::OWN_PROCESS;
/// How long a stop waits for the pipe thread before stopping anyway.
const STOP_GRACE: Duration = Duration::from_secs(5);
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

fn run_service() -> windows_service::Result<()> {
    let (event_tx, event_rx) = mpsc::channel::<Event>();
    let control_tx = Mutex::new(event_tx.clone());
    let handler = move |control: ServiceControl| -> ServiceControlHandlerResult {
        if let ServiceControl::Interrogate = control {
            return ServiceControlHandlerResult::NoError;
        }
        match event_of(&control) {
            Some(e) => {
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

    let server = match PipeServer::create() {
        Ok(s) => s,
        Err(_) => {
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
        ServiceCore::new(
            RealGuard,
            // M5 PR-d2: real sessions (shared nextfo-session flow) with the
            // work directory under %ProgramData%\Nextfo\run; PR-e1: the
            // per-caller config under %ProgramData%\Nextfo\config.
            ServiceSession::new(
                WindowsHost::new(super::logdir::secure_run_dir())
                    .with_store(super::logdir::secure_config_store()),
            ),
        )
        .with_audit_box(audit)
        .with_log_dir(log_dir),
    ));
    let stopping = Arc::new(AtomicBool::new(false));
    let (done_tx, done_rx) = mpsc::channel::<()>();
    {
        let core = Arc::clone(&core);
        let stopping = Arc::clone(&stopping);
        std::thread::spawn(move || {
            while server.accept().is_ok() && !stopping.load(Ordering::SeqCst) {
                let io = server.io();
                let _ = serve_connection(&core, BufReader::new(&*io), &*io, || {
                    server.client_identity().ok()
                });
                server.disconnect();
            }
            let _ = done_tx.send(());
        });
    }

    // Interface / address change notifications (read-only callbacks). If
    // registration fails the service still runs; resume events still work.
    let notify_tx = Mutex::new(event_tx);
    let _notifier = ChangeNotifier::register(Box::new(move || {
        let _ = notify_tx
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .send(Event::NetChange);
    }))
    .ok();

    handle.set_service_status(status(
        ServiceState::Running,
        ServiceControlAccept::STOP
            | ServiceControlAccept::SHUTDOWN
            | ServiceControlAccept::POWER_EVENT,
        0,
    ))?;

    let start = Instant::now();
    let now_ms = || start.elapsed().as_millis() as u64;
    let mut debouncer = Debouncer::default();
    loop {
        let wait = debouncer
            .deadline()
            .map(|d| Duration::from_millis(d.saturating_sub(now_ms())))
            .unwrap_or(IDLE_TICK);
        match event_rx.recv_timeout(wait) {
            Ok(Event::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Event::NetChange | Event::Resume) => debouncer.event(now_ms()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if debouncer.fire_if_due(now_ms()) {
            // Re-detect + one-transaction re-apply inside the session;
            // failure keeps the previous policy and never unlocks.
            let _report = core
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .on_network_change();
        }
    }
    drop(_notifier);
    handle.set_service_status(status(
        ServiceState::StopPending,
        ServiceControlAccept::empty(),
        0,
    ))?;
    stopping.store(true, Ordering::SeqCst);
    // Wake a pending ConnectNamedPipe so the thread sees `stopping`.
    let _ = crate::client::connect_pipe();
    let _ = done_rx.recv_timeout(STOP_GRACE);

    // Fail-closed: stop the session, keep the WFP block.
    let _report = core.lock().unwrap_or_else(|p| p.into_inner()).on_stop();

    handle.set_service_status(status(
        ServiceState::Stopped,
        ServiceControlAccept::empty(),
        0,
    ))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
