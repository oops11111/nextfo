//! Synchronous borrowed-buffer facade over raw-owned overlapped operations.
use std::io;
use std::os::windows::io::{AsRawHandle, BorrowedHandle};
use std::ptr::{null, null_mut};
use std::time::Instant;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_IO_INCOMPLETE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows_sys::Win32::System::Pipes::ConnectNamedPipe;
use windows_sys::Win32::System::Threading::{
    CreateEventW, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use super::pipe_stop::{stopped, StopSignal};

pub(super) enum Buffer<'a> {
    Read(&'a mut [u8]),
    Write(&'a [u8]),
}
enum Issue<'a> {
    Connect,
    Transfer(Buffer<'a>),
}

/// No safe raw-pointer issuing API is exposed. These synchronous methods keep
/// both handle and buffer borrowed until the inner owner has drained/dropped.
pub(super) struct Operation;
impl Operation {
    pub fn connect(
        handle: BorrowedHandle<'_>,
        stop: &StopSignal,
        before_issue: impl FnOnce(),
    ) -> io::Result<()> {
        Self::connect_notify(handle, stop, before_issue, || {})
    }

    pub fn connect_notify(
        handle: BorrowedHandle<'_>,
        stop: &StopSignal,
        before_issue: impl FnOnce(),
        ready: impl FnOnce(),
    ) -> io::Result<()> {
        exchange(
            handle,
            Issue::Connect,
            Some(stop),
            None,
            before_issue,
            |_| {
                if !stop.is_requested() {
                    ready();
                }
            },
        )
        .map(|_| ())
    }
    pub fn transfer(
        handle: BorrowedHandle<'_>,
        buffer: Buffer<'_>,
        stop: Option<&StopSignal>,
        deadline: Option<Instant>,
        before_issue: impl FnOnce(),
    ) -> io::Result<usize> {
        exchange(
            handle,
            Issue::Transfer(buffer),
            stop,
            deadline,
            before_issue,
            |_| {},
        )
        .map(|n| n as usize)
    }
}

struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Only this raw allocation, never a Box/&mut OVERLAPPED during pending I/O.
struct Active<'h> {
    raw: *mut OVERLAPPED,
    event: Event,
    handle: BorrowedHandle<'h>,
    pending: bool,
}
impl<'h> Active<'h> {
    fn new(handle: BorrowedHandle<'h>) -> io::Result<Self> {
        let event = Event(unsafe { CreateEventW(null(), 1, 0, null()) });
        if event.0.is_null() {
            return Err(io::Error::last_os_error());
        }
        let raw = Box::into_raw(Box::new(OVERLAPPED {
            hEvent: event.0,
            ..Default::default()
        }));
        Ok(Self {
            raw,
            event,
            handle,
            pending: false,
        })
    }
    fn collect(&mut self, wait: bool) -> io::Result<u32> {
        let mut count = 0;
        // SAFETY: raw/event/borrowed handle remain live; the synchronous output
        // count is not retained by GetOverlappedResult, unlike issuing async I/O.
        let ok = unsafe {
            GetOverlappedResult(
                self.handle.as_raw_handle(),
                self.raw,
                &mut count,
                i32::from(wait),
            )
        };
        if ok != 0 {
            self.pending = false;
            return Ok(count);
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_IO_INCOMPLETE as i32) {
            // A completion event (or successful wait inside the API) must be
            // observed before treating an arbitrary operation error as final.
            if unsafe { WaitForSingleObject(self.event.0, 0) } == WAIT_OBJECT_0 {
                self.pending = false;
            }
        }
        Err(error)
    }
    fn drain(&mut self) {
        if !self.pending {
            return;
        }
        unsafe {
            CancelIoEx(self.handle.as_raw_handle(), self.raw);
        }
        // ERROR_NOT_FOUND races with completion; it is never proof of release.
        while self.pending {
            let _ = self.collect(true);
            if self.pending {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }
    fn finish(&mut self, stop: Option<&StopSignal>, deadline: Option<Instant>) -> io::Result<u32> {
        let timeout = deadline
            .map(|d| {
                let left = d.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    0
                } else {
                    left.as_millis().saturating_add(1).min(u32::MAX as u128 - 1) as u32
                }
            })
            .unwrap_or(INFINITE);
        let wait = if let Some(stop) = stop {
            let events = [stop.event_handle(), self.event.0];
            unsafe { WaitForMultipleObjects(2, events.as_ptr(), 0, timeout) }
        } else {
            unsafe { WaitForSingleObject(self.event.0, timeout) }
        };
        let completed = if stop.is_some() {
            WAIT_OBJECT_0 + 1
        } else {
            WAIT_OBJECT_0
        };
        if wait != completed {
            let error = if wait == WAIT_TIMEOUT {
                io::ErrorKind::TimedOut.into()
            } else if stop.is_some() && wait == WAIT_OBJECT_0 {
                stopped()
            } else {
                io::Error::last_os_error()
            };
            self.drain();
            return Err(error);
        }
        let result = self.collect(false);
        if let Some(stop) = stop {
            stop.check()?;
        }
        result
    }
}
impl Drop for Active<'_> {
    fn drop(&mut self) {
        self.drain();
        // SAFETY: confirmed no OS access remains. Event closes after this Drop.
        unsafe {
            drop(Box::from_raw(self.raw));
        }
    }
}

fn exchange(
    handle: BorrowedHandle<'_>,
    mut issue: Issue<'_>,
    stop: Option<&StopSignal>,
    deadline: Option<Instant>,
    before_issue: impl FnOnce(),
    after_issue: impl FnOnce(bool),
) -> io::Result<u32> {
    if let Some(stop) = stop {
        stop.check()?;
    }
    if deadline.is_some_and(|d| Instant::now() >= d) {
        return Err(io::ErrorKind::TimedOut.into());
    }
    let mut active = Active::new(handle)?;
    before_issue();
    // Register before issuing, so every subsequent early return/unwind drains.
    active.pending = true;
    let connect = matches!(issue, Issue::Connect);
    // SAFETY: the safe facade borrows handle and buffer until Active drops.
    // OS may mutate only raw-owned OVERLAPPED and the exclusive read slice;
    // no Rust access to either occurs before completion/cancellation drain.
    let ok = unsafe {
        match &mut issue {
            Issue::Connect => ConnectNamedPipe(handle.as_raw_handle(), active.raw),
            Issue::Transfer(Buffer::Read(bytes)) => ReadFile(
                handle.as_raw_handle(),
                bytes.as_mut_ptr(),
                bytes.len().min(u32::MAX as usize) as u32,
                null_mut(),
                active.raw,
            ),
            Issue::Transfer(Buffer::Write(bytes)) => WriteFile(
                handle.as_raw_handle(),
                bytes.as_ptr(),
                bytes.len().min(u32::MAX as usize) as u32,
                null_mut(),
                active.raw,
            ),
        }
    };
    if ok == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
            active.pending = false; // issuing failed; no asynchronous operation
            if connect && error.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) {
                if let Some(stop) = stop {
                    stop.check()?;
                }
                after_issue(false);
                return Ok(0);
            }
            return Err(error);
        }
    } else if connect {
        active.pending = false; // completed connect has no byte-count result
        if let Some(stop) = stop {
            stop.check()?;
        }
        after_issue(false);
        return Ok(0);
    }
    after_issue(ok == 0); // true means API actually returned ERROR_IO_PENDING
    if ok != 0 {
        // Async handle immediate-success also uses the documented completion
        // byte count. lpNumberOfBytesRead/Written at issue is always NULL.
        let result = active.collect(false);
        if let Some(stop) = stop {
            stop.check()?;
        }
        result
    } else {
        active.finish(stop, deadline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{File, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsHandle, FromRawHandle};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
    };
    use windows_sys::Win32::System::Pipes::{
        CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

    fn isolated() -> (String, File) {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let name = format!(r"\\.\pipe\NextfoTest-Owned-{}-{nonce}", std::process::id());
        assert_ne!(name, crate::protocol::PIPE_NAME);
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        let raw = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                512,
                512,
                0,
                null(),
            )
        };
        assert_ne!(raw, INVALID_HANDLE_VALUE);
        (name, unsafe { File::from_raw_handle(raw) })
    }
    fn open(name: &str) -> File {
        OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_OVERLAPPED)
            .open(name)
            .unwrap()
    }
    fn count() -> u32 {
        let mut count = 0;
        assert_ne!(
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) },
            0
        );
        count
    }

    #[test]
    #[ignore = "explicit unique isolated pipes only; run with --exact --test-threads=1"]
    fn isolated_pipe_owner_pending_panic_drains_before_buffer_and_handle_release() {
        let baseline = count();
        for _ in 0..4 {
            for mode in ["accept", "read", "write"] {
                let (name, server) = isolated();
                let stop = StopSignal::new().unwrap();
                let client = if mode == "accept" {
                    None
                } else {
                    Some(open(&name))
                };
                if client.is_some() {
                    // Client opened before ConnectNamedPipe: explicit
                    // ERROR_PIPE_CONNECTED path has no pending operation.
                    Operation::connect(server.as_handle(), &stop, || {}).unwrap();
                }
                let mut read = [0u8; 8];
                let write = vec![b'x'; 1024 * 1024];
                let observed_pending = std::cell::Cell::new(false);
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let issue = match mode {
                        "accept" => Issue::Connect,
                        "read" => Issue::Transfer(Buffer::Read(&mut read)),
                        _ => Issue::Transfer(Buffer::Write(&write)),
                    };
                    exchange(
                        server.as_handle(),
                        issue,
                        Some(&stop),
                        Some(Instant::now() + std::time::Duration::from_secs(2)),
                        || {},
                        |was_pending| {
                            observed_pending.set(was_pending);
                            assert!(was_pending, "fixture must really reach ERROR_IO_PENDING");
                            panic!("synthetic pending I/O unwind");
                        },
                    )
                }));
                assert!(result.is_err());
                assert!(
                    observed_pending.get(),
                    "panic must follow real ERROR_IO_PENDING, not a failed assertion"
                );
                if mode != "write" {
                    let client = client.unwrap_or_else(|| open(&name));
                    if mode == "accept" {
                        Operation::connect(server.as_handle(), &stop, || {}).unwrap();
                    }
                    let deadline = Some(Instant::now() + std::time::Duration::from_secs(2));
                    assert_eq!(
                        Operation::transfer(
                            client.as_handle(),
                            Buffer::Write(b"abcd"),
                            None,
                            deadline,
                            || {}
                        )
                        .unwrap(),
                        4
                    );
                    let mut immediate = 0;
                    let mut buffer = [0u8; 2];
                    for expected in [b"ab", b"cd"] {
                        assert_eq!(
                            exchange(
                                server.as_handle(),
                                Issue::Transfer(Buffer::Read(&mut buffer)),
                                Some(&stop),
                                deadline,
                                || {},
                                |pending| {
                                    immediate += usize::from(!pending);
                                }
                            )
                            .unwrap(),
                            2
                        );
                        assert_eq!(&buffer, expected);
                    }
                    assert!(
                        immediate > 0,
                        "buffered data must exercise immediate completion"
                    );
                }
                // Write's peer intentionally never reads. Both endpoints are
                // only released after unwind has cancelled/drained its write.
            }
        }
        assert!(
            count() <= baseline + 2,
            "isolated operation/event handles leaked"
        );
    }
}
