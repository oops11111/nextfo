//! A latched stop event and completion-safe overlapped pipe operations.
//! The stop event stays signalled across the check -> issue I/O race.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent};

pub(super) struct OwnedEvent(HANDLE);

// SAFETY: an event can be signalled/waited from any thread. Arc ownership
// keeps it alive until all users and pending operations have finished.
unsafe impl Send for OwnedEvent {}
unsafe impl Sync for OwnedEvent {}

impl OwnedEvent {
    fn new() -> io::Result<Self> {
        // SAFETY: unnamed, non-inheritable manual-reset event.
        let handle = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for OwnedEvent {
    fn drop(&mut self) {
        // SAFETY: uniquely owned handle, no operation still refers to it.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct StopState {
    event: OwnedEvent,
    requested: AtomicBool,
}

/// A cloneable one-way stop signal. It cannot be reset for another run.
#[derive(Clone)]
pub struct StopSignal(Arc<StopState>);

impl StopSignal {
    /// Creates an unnamed event; does not open a pipe or change the service.
    pub fn new() -> io::Result<Self> {
        Ok(Self(Arc::new(StopState {
            event: OwnedEvent::new()?,
            requested: AtomicBool::new(false),
        })))
    }

    /// Immediately prevents further request admission and wakes pipe I/O.
    pub fn request(&self) {
        self.0.requested.store(true, Ordering::SeqCst);
        // SAFETY: the Arc keeps a valid event alive. Failure would leave
        // pending I/O asleep; abort rather than pretend stop succeeded.
        if unsafe { SetEvent(self.0.event.0) } == 0 {
            std::process::abort();
        }
    }

    /// Whether stopping has been requested.
    pub fn is_requested(&self) -> bool {
        self.0.requested.load(Ordering::SeqCst)
    }

    pub(super) fn event_handle(&self) -> HANDLE {
        self.0.event.0
    }

    pub(super) fn check(&self) -> io::Result<()> {
        if self.is_requested() {
            Err(stopped())
        } else {
            Ok(())
        }
    }
}

pub(super) fn stopped() -> io::Error {
    // Not Interrupted: std::io::read_until/write_all retry Interrupted.
    io::Error::from(io::ErrorKind::ConnectionAborted)
}
