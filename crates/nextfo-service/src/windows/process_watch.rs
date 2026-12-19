//! Service-side lifetime of a single supervised process. The waiter has no
//! access to ServiceCore, WFP, the Job owner, configuration, or a PID lookup.
//! A queued wake is only a hint. The service re-reads the current owner.
use super::pipe_stop::StopSignal;
use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use windows_sys::Win32::{
    Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{WaitForMultipleObjects, WaitForSingleObject, INFINITE},
};

pub(super) type Wake = Arc<dyn Fn() + Send + Sync>;

pub(super) struct ProcessWatch {
    cancel: StopSignal,
    thread: Option<JoinHandle<()>>,
}

fn running(process: &OwnedHandle) -> bool {
    // SAFETY: this exact handle stays borrowed until the wait returns.
    unsafe { WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT }
}

impl ProcessWatch {
    pub(super) fn arm(process: OwnedHandle, wake: Wake) -> io::Result<Self> {
        if !running(&process) {
            return Err(io::Error::other(
                "data plane unavailable before supervision",
            ));
        }
        let cancel = StopSignal::new()?;
        let stop = cancel.clone();
        let thread = thread::Builder::new()
            .name("nextfo-process-watch".into())
            .spawn(move || {
                let waits = [stop.event_handle(), process.as_raw_handle()];
                // SAFETY: this thread owns both handles for the entire wait.
                // Cancellation is index zero, so simultaneous stop wins.
                let result = unsafe { WaitForMultipleObjects(2, waits.as_ptr(), 0, INFINITE) };
                if result != WAIT_OBJECT_0 && !stop.is_requested() {
                    // Even WAIT_FAILED can only request a fresh observation.
                    // The independent idle sweep remains available.
                    wake();
                }
            })?;
        Ok(Self {
            cancel,
            thread: Some(thread),
        })
    }
}

impl Drop for ProcessWatch {
    fn drop(&mut self) {
        self.cancel.request();
        if let Some(worker) = self.thread.take() {
            // The callback only sends a wake on the unbounded event queue.
            // Joining here is safe even while the service owns the core lock.
            if worker.join().is_err() {
                eprintln!("NextfoGuard: process observer failed");
            }
        }
    }
}

/// Both subscription and egress requests must remain scoped to the
/// process they started with. Losing the wait handle cancels the request.
pub(super) fn while_running(
    parent: nextfo_core::operation::OperationContext,
    child: Option<OwnedHandle>,
) -> Option<nextfo_core::operation::OperationContext> {
    use nextfo_core::operation::OperationContext;
    let child = child?;
    if parent.is_cleanup() {
        return None;
    }
    let deadline = parent.deadline();
    let cancel = Arc::new(move || parent.remaining().is_err() || !running(&child));
    Some(OperationContext::setup(cancel).capped(deadline))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::{AsHandle, FromRawHandle};
    use std::sync::mpsc;
    use std::time::Duration;
    use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};

    // A test-owned waitable event is the same kernel wait contract. No
    // product process, pipe, service, network or administrator is needed.
    fn event() -> OwnedHandle {
        let raw = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        assert!(!raw.is_null());
        unsafe { OwnedHandle::from_raw_handle(raw) }
    }
    fn duplicate(handle: &OwnedHandle) -> OwnedHandle {
        handle.as_handle().try_clone_to_owned().unwrap()
    }
    fn signal(handle: &OwnedHandle) {
        assert_ne!(unsafe { SetEvent(handle.as_raw_handle()) }, 0);
    }
    fn sender() -> (Wake, mpsc::Receiver<()>) {
        let (tx, rx) = mpsc::channel();
        (
            Arc::new(move || {
                tx.send(()).unwrap();
            }),
            rx,
        )
    }

    #[test]
    #[ignore = "spawns only this test binary and waits on its process handle"]
    fn native_child_exit_wakes_guard_and_cancels_requests() {
        use nextfo_core::operation::{OperationContext, PROBE_BUDGET};
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

        const FIXTURE: &str = "NEXTFO_TEST_WAITER_CHILD";
        if std::env::var_os(FIXTURE).is_some() {
            use std::io::Read;
            assert_eq!(std::io::stdin().read(&mut [0]).unwrap(), 0);
            return;
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "windows::process_watch::tests::native_child_exit_wakes_guard_and_cancels_requests",
            ])
            .env(FIXTURE, "1")
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let (wake, rx) = sender();
        let handle = child.as_handle().try_clone_to_owned().unwrap();
        let watch = ProcessWatch::arm(duplicate(&handle), wake).unwrap();
        let request = while_running(
            OperationContext::with_budget(PROBE_BUDGET, Arc::new(|| false)),
            Some(handle),
        )
        .unwrap();
        assert!(request.remaining().is_ok());
        drop(child.stdin.take());
        let notified = rx.recv_timeout(Duration::from_secs(5));
        if notified.is_err() {
            let _ = child.kill();
        }
        let status = child.wait().unwrap();
        drop(watch);
        assert!(status.success());
        notified.unwrap();
        assert!(request.remaining().is_err());
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn immediate_exit_wakes_once_and_releases_the_waiter() {
        let child = event();
        let (wake, rx) = sender();
        let watch = ProcessWatch::arm(duplicate(&child), wake).unwrap();
        signal(&child);
        rx.recv_timeout(Duration::from_secs(4)).unwrap();
        drop(watch);
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
        let (wake, _) = sender();
        assert!(ProcessWatch::arm(child, wake).is_err());
    }

    #[test]
    fn retirement_joins_a_live_waiter_before_replacement() {
        let child = event();
        let (wake, rx) = sender();
        let watch = ProcessWatch::arm(duplicate(&child), wake).unwrap();
        drop(watch);
        signal(&child);
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn request_budget_dies_with_its_own_child_only() {
        use nextfo_core::operation::{OperationContext, PROBE_BUDGET};
        let child = event();
        let other = event();
        let parent = OperationContext::with_budget(PROBE_BUDGET, Arc::new(|| false));
        assert!(while_running(parent.clone(), None).is_none());
        assert!(while_running(OperationContext::cleanup(), Some(duplicate(&child))).is_none());
        let a = while_running(parent.clone(), Some(duplicate(&child))).unwrap();
        let b = while_running(parent.clone(), Some(other)).unwrap();
        assert_eq!(a.deadline(), parent.deadline());
        assert!(a.remaining().is_ok());
        signal(&child);
        assert!(a.remaining().is_err());
        assert!(b.remaining().is_ok());
    }
}
