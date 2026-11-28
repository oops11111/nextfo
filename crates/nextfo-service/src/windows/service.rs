//! windows-service skeleton: entry point and stop handler.
//!
//! Stop / shutdown: stop accepting clients, run [`ServiceCore::on_stop`]
//! (stops a session, never unlocks), report `Stopped`. A crash runs nothing
//! and the persistent WFP filters stay: fail-closed either way.

use std::ffi::OsString;
use std::io::BufReader;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

use super::pipe::PipeServer;
use super::real::RealGuard;
use crate::audit::{AuditSink, NullSink, RotatingFileSink, DEFAULT_MAX_BYTES, DEFAULT_MAX_FILES};
use crate::core::{DeferredSession, ServiceCore};
use crate::server::serve_connection;
use crate::SERVICE_NAME;

const SERVICE_TYPE: ServiceType = ServiceType::OWN_PROCESS;
/// How long a stop waits for the pipe thread before stopping anyway.
const STOP_GRACE: Duration = Duration::from_secs(5);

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
    let (stop_tx, stop_rx) = mpsc::channel();
    let handler = move |event| -> ServiceControlHandlerResult {
        match event {
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            ServiceControl::Stop | ServiceControl::Shutdown => {
                let _ = stop_tx.send(());
                ServiceControlHandlerResult::NoError
            }
            _ => ServiceControlHandlerResult::NotImplemented,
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
    // Audit log under %ProgramData%\Nextfo\logs. If the directory cannot be
    // created the service still runs (unlock must stay reachable) without a
    // file log.
    let audit: Box<dyn AuditSink> = match super::logdir::ensure_audit_dir() {
        Ok(dir) => Box::new(RotatingFileSink::new(
            dir,
            DEFAULT_MAX_BYTES,
            DEFAULT_MAX_FILES,
        )),
        Err(_) => Box::new(NullSink),
    };
    let core = Arc::new(Mutex::new(
        ServiceCore::new(RealGuard, DeferredSession).with_audit_box(audit),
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

    handle.set_service_status(status(
        ServiceState::Running,
        ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        0,
    ))?;

    let _ = stop_rx.recv();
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
