//! One authenticated subscription per UI. The map is display-only; recovery,
//! preflight, checks and commands always retain the pipe protocol.
use nextfo_service::{
    client::call_pipe,
    diagnostics::DiagnosticReport,
    protocol::{Request, Response, StatusReport},
    windows::shared_status::Reader,
};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
    time::{Duration, Instant},
};

type Pair = (DiagnosticReport, StatusReport);
static CURRENT: RwLock<Option<Arc<Reader>>> = RwLock::new(None);
fn current() -> Option<Arc<Reader>> {
    CURRENT.read().unwrap().clone()
}
pub(super) fn reader() -> Option<Arc<Reader>> {
    current()
}

// A command can keep the job worker occupied. Don't wait for that worker
// before revoking an expired or superseded display indication.
pub(crate) fn permits_green(vm: &crate::model::ViewModel) -> bool {
    let Some(reader) = current() else { return true };
    let Some((diag, status)) = reader.read() else {
        return false;
    };
    matches!(vm.diagnostic(),Some(nextfo_service::diagnostic_client::DiagnosticRead::Detailed(d)) if d==&diag)
        && matches!(vm.link(),crate::model::Link::Status(s) if s==&status)
}

pub(crate) fn watch(running: &AtomicBool, mut notify: impl FnMut()) -> bool {
    let mut previous: Option<Pair> = None;
    let mut attached = false;
    while running.load(Ordering::Acquire) {
        let next = match call_pipe(Request::SubscribeSnapshot, &super::client_name()) {
            Ok(Response::SnapshotChannel { id }) => Reader::open(&id).ok(),
            _ => None,
        };
        let Some(reader) = next else {
            if !attached {
                return false;
            }
            // Do not use old evidence while reconnecting to a restarted service.
            if previous.take().is_some() {
                notify();
            }
            std::thread::sleep(Duration::from_millis(500));
            continue;
        };
        let reader = Arc::new(reader);
        *CURRENT.write().unwrap() = Some(reader.clone());
        attached = true;
        let started = Instant::now();
        let mut missing = None;
        while running.load(Ordering::Acquire) && started.elapsed() < Duration::from_secs(30) {
            let pair = reader.read();
            if pair.is_none()
                && missing.get_or_insert_with(Instant::now).elapsed() >= Duration::from_millis(600)
            {
                if previous.take().is_some() {
                    notify();
                }
                break;
            }
            if pair.is_some() && (previous != pair || missing.is_some()) {
                missing = None;
                previous = pair;
                notify();
            }
            reader.wait();
        }
    }
    *CURRENT.write().unwrap() = None;
    true
}
