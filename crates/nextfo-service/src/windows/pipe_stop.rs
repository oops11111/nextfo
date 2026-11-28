//! A latched stop event and completion-safe overlapped pipe operations.
//! The stop event stays signalled across the check -> issue I/O race.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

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

/// Owns the operation's event. Keep this object at a stable address after
/// issuing the operation and call `complete` before dropping any buffers.
pub(super) struct Operation {
    pub overlapped: OVERLAPPED,
    _event: OwnedEvent,
}

impl Operation {
    pub fn new() -> io::Result<Self> {
        let event = OwnedEvent::new()?;
        Ok(Self {
            overlapped: OVERLAPPED {
                hEvent: event.0,
                ..Default::default()
            },
            _event: event,
        })
    }

    pub fn complete(
        &mut self,
        handle: HANDLE,
        stop: &StopSignal,
        deadline: Option<Instant>,
        error: io::Error,
    ) -> io::Result<u32> {
        if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
            return Err(error);
        }
        let timeout = deadline
            .map(|d| {
                let remaining = d.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    0
                } else {
                    remaining
                        .as_millis()
                        .saturating_add(1)
                        .min(u32::MAX as u128 - 1) as u32
                }
            })
            .unwrap_or(INFINITE);
        // Stop is first: if completion and stop are both signalled we stop
        // and drain, never dispatch a just-arrived request after stopping.
        let events = [stop.0.event.0, self.overlapped.hEvent];
        // SAFETY: both manual-reset events remain live for the whole wait.
        let wait = unsafe { WaitForMultipleObjects(2, events.as_ptr(), 0, timeout) };
        let mut transferred = 0;
        if wait != WAIT_OBJECT_0 + 1 {
            let failure = if wait == WAIT_OBJECT_0 {
                stopped()
            } else if wait == windows_sys::Win32::Foundation::WAIT_TIMEOUT {
                io::ErrorKind::TimedOut.into()
            } else {
                io::Error::last_os_error()
            };
            // SAFETY: cancel only this pending operation, then drain even
            // if CancelIoEx loses a race (ERROR_NOT_FOUND) with completion.
            unsafe {
                CancelIoEx(handle, &self.overlapped);
                GetOverlappedResult(handle, &self.overlapped, &mut transferred, 1);
            }
            return Err(failure);
        }
        // SAFETY: own completion event signalled; collect the final status.
        if unsafe { GetOverlappedResult(handle, &self.overlapped, &mut transferred, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        stop.check()?;
        Ok(transferred)
    }
}
