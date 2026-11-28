//! Client I/O with one absolute deadline, using the existing windows-sys.
//! Cancellation is drained before buffers/OVERLAPPED/event are released.

use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_BUSY, ERROR_SEM_TIMEOUT, HANDLE,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile, FILE_FLAG_OVERLAPPED};
use windows_sys::Win32::System::Pipes::WaitNamedPipeW;
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use crate::client::{request_budget, Client, ClientError, LOCAL_BUDGET};
use crate::protocol::{Request, Response, PIPE_NAME};

#[derive(Clone, Debug)]
struct Transport {
    file: Arc<File>,
    deadline: Arc<Mutex<Instant>>,
}

struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: owns the event; every pending operation has been drained.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn remaining_ms(deadline: Instant) -> io::Result<u32> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::ErrorKind::TimedOut.into());
    }
    // Round up: zero would be polling, and INFINITE must never be returned.
    Ok(remaining
        .as_millis()
        .saturating_add(1)
        .min(u32::MAX as u128 - 1) as u32)
}

impl Transport {
    fn transfer(&self, buffer: *mut u8, length: usize, write: bool) -> io::Result<usize> {
        let deadline = *self.deadline.lock().unwrap_or_else(|p| p.into_inner());
        remaining_ms(deadline)?;
        // SAFETY: manual-reset event; no inherited handle or external name.
        let event = Event(unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) });
        if event.0.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut overlapped = OVERLAPPED {
            hEvent: event.0,
            ..Default::default()
        };
        let handle = self.file.as_raw_handle() as HANDLE;
        let count = length.min(u32::MAX as usize) as u32;
        let mut transferred = 0;
        // SAFETY: the caller supplies a live buffer. It, `overlapped` and
        // `event` remain alive until completion, including after cancellation.
        let ok = unsafe {
            if write {
                WriteFile(handle, buffer, count, &mut transferred, &mut overlapped)
            } else {
                ReadFile(handle, buffer, count, &mut transferred, &mut overlapped)
            }
        };
        if ok != 0 {
            return Ok(transferred as usize);
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
            if !write && error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                return Ok(0);
            }
            return Err(error);
        }
        let wait = match remaining_ms(deadline) {
            Ok(ms) => {
                // SAFETY: valid event for this operation, bounded wait.
                unsafe { WaitForSingleObject(event.0, ms) }
            }
            Err(_) => WAIT_TIMEOUT,
        };
        if wait != WAIT_OBJECT_0 {
            let failure = if wait == WAIT_TIMEOUT {
                io::Error::from(io::ErrorKind::TimedOut)
            } else {
                io::Error::last_os_error()
            };
            // SAFETY: target only this operation. ERROR_NOT_FOUND is a
            // normal race with completion; either way drain completion.
            unsafe {
                CancelIoEx(handle, &overlapped);
                GetOverlappedResult(handle, &overlapped, &mut transferred, 1);
            }
            return Err(failure);
        }
        // SAFETY: the operation's event signalled; obtain its final status.
        if unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, 0) } == 0 {
            let error = io::Error::last_os_error();
            if !write && error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                return Ok(0);
            }
            return Err(error);
        }
        Ok(transferred as usize)
    }
}

impl Read for Transport {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        self.transfer(buffer.as_mut_ptr(), buffer.len(), false)
    }
}

impl Write for Transport {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        // WriteFile treats this pointer as const; it does not mutate it.
        self.transfer(buffer.as_ptr().cast_mut(), buffer.len(), true)
    }

    fn flush(&mut self) -> io::Result<()> {
        // WriteFile completion commits each write to the pipe. Do not use
        // FlushFileBuffers: it waits for the peer to consume all data.
        Ok(())
    }
}

/// Real pipe client. A failed exchange poisons the inner protocol stream.
#[derive(Debug)]
pub struct PipeClient {
    inner: Client<BufReader<Transport>, Transport>,
    deadline: Arc<Mutex<Instant>>,
    first_request: bool,
}

impl PipeClient {
    /// Hello shares the initial opening deadline.
    pub fn hello(&mut self, name: &str) -> Result<String, ClientError> {
        self.inner.hello(name)
    }

    /// Short first requests share open + hello's absolute deadline. Long
    /// business requests get their own budget after the handshake.
    pub fn call(&mut self, request: Request) -> Result<Response, ClientError> {
        let budget = request_budget(&request);
        if !self.first_request || budget != LOCAL_BUDGET {
            *self.deadline.lock().unwrap_or_else(|p| p.into_inner()) = Instant::now() + budget;
        }
        self.first_request = false;
        self.inner.call(request)
    }
}

/// Opens only the production local pipe. Only ERROR_PIPE_BUSY is retried,
/// and only before hello or any business request has been sent.
pub fn connect_pipe() -> io::Result<PipeClient> {
    connect_with_budget(LOCAL_BUDGET)
}

pub(crate) fn connect_with_budget(budget: Duration) -> io::Result<PipeClient> {
    connect_named(PIPE_NAME, budget)
}

pub(super) fn connect_named(name: &str, budget: Duration) -> io::Result<PipeClient> {
    let deadline = Instant::now() + budget;
    let mut was_busy = false;
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let file = loop {
        remaining_ms(deadline).map_err(|error| {
            if was_busy {
                io::Error::from_raw_os_error(ERROR_PIPE_BUSY as i32)
            } else {
                error
            }
        })?;
        match OpenOptions::new()
            .access_mode(crate::pipe_security::CLIENT_ACCESS_MASK)
            .custom_flags(FILE_FLAG_OVERLAPPED)
            .open(name)
        {
            Ok(file) => break file,
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                was_busy = true;
                let ms = remaining_ms(deadline)
                    .map_err(|_| io::Error::from_raw_os_error(ERROR_PIPE_BUSY as i32))?;
                // SAFETY: name is NUL terminated; bounded wait grants no
                // ownership, so retry open if another client wins the race.
                if unsafe { WaitNamedPipeW(wide.as_ptr(), ms) } == 0 {
                    let error = io::Error::last_os_error();
                    if error.raw_os_error() == Some(ERROR_SEM_TIMEOUT as i32) {
                        return Err(io::Error::from_raw_os_error(ERROR_PIPE_BUSY as i32));
                    }
                    return Err(error);
                }
            }
            Err(error) => return Err(error),
        }
    };
    let deadline = Arc::new(Mutex::new(deadline));
    let transport = Transport {
        file: Arc::new(file),
        deadline: Arc::clone(&deadline),
    };
    Ok(PipeClient {
        inner: Client::new(BufReader::new(transport.clone()), transport),
        deadline,
        first_request: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadline_is_absolute_and_never_infinite() {
        assert_eq!(
            remaining_ms(Instant::now() - LOCAL_BUDGET)
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
        let deadline = Instant::now() + LOCAL_BUDGET;
        let first = remaining_ms(deadline).unwrap();
        let second = remaining_ms(deadline).unwrap();
        assert!(second <= first && first <= 2001);
    }

    fn test_pipe() -> (String, File) {
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
        };
        use windows_sys::Win32::System::Pipes::{
            CreateNamedPipeW, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
        };
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let name = format!(r"\\.\pipe\NextfoTest-{}-{nonce}", std::process::id());
        assert_ne!(name, PIPE_NAME);
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: test-only unique local name and default current-user ACL;
        // never creates or opens the production pipe or a service.
        let handle = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65536,
                65536,
                0,
                std::ptr::null(),
            )
        };
        assert_ne!(handle, INVALID_HANDLE_VALUE);
        // SAFETY: newly created handle transferred into File ownership.
        (name, unsafe { File::from_raw_handle(handle) })
    }

    fn accept(file: &File) {
        use windows_sys::Win32::Foundation::ERROR_PIPE_CONNECTED;
        // SAFETY: test server's valid synchronous pipe handle.
        let ok = unsafe {
            windows_sys::Win32::System::Pipes::ConnectNamedPipe(
                file.as_raw_handle(),
                std::ptr::null_mut(),
            )
        };
        assert!(
            ok != 0
                || io::Error::last_os_error().raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32)
        );
    }

    fn handle_count() -> u32 {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
        let mut count = 0;
        // SAFETY: current-process pseudo handle and valid output pointer.
        assert_ne!(
            unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) },
            0
        );
        count
    }

    /// Explicit entry: cargo test -p nextfo-service --lib isolated_pipe_
    /// -- --ignored --test-threads=1. No production pipe or network access.
    #[test]
    #[ignore = "explicit isolated native pipe I/O; never the installed service"]
    fn isolated_pipe_read_cancellation_drains_and_releases_handles() {
        let baseline = handle_count();
        for _ in 0..8 {
            let (name, server) = test_pipe();
            let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let thread = std::thread::spawn(move || {
                accept(&server);
                accepted_tx.send(()).unwrap();
                let _ = release_rx.recv_timeout(Duration::from_secs(3));
            });
            let mut client = connect_named(&name, Duration::from_millis(100)).unwrap();
            accepted_rx.recv_timeout(Duration::from_secs(1)).unwrap();
            let start = Instant::now();
            let failure = client.hello("test").unwrap_err();
            assert!(
                matches!(failure, ClientError::Failed(f) if f.kind == crate::client::FailureKind::Timeout && !f.outcome_unknown)
            );
            assert!(start.elapsed() < Duration::from_secs(2));
            drop(client);
            let _ = release_tx.send(());
            thread.join().unwrap();
        }
        assert!(
            handle_count() <= baseline + 2,
            "no accumulating file/event/thread handles"
        );
    }

    #[test]
    #[ignore = "explicit isolated native pipe I/O; never the installed service"]
    fn isolated_pipe_busy_open_has_one_finite_budget() {
        let (name, server) = test_pipe();
        let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            accept(&server);
            accepted_tx.send(()).unwrap();
            let _ = release_rx.recv_timeout(Duration::from_secs(3));
        });
        let first = connect_named(&name, LOCAL_BUDGET).unwrap();
        accepted_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        let start = Instant::now();
        let error = connect_named(&name, Duration::from_millis(100)).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(ERROR_PIPE_BUSY as i32));
        assert!(start.elapsed() < Duration::from_secs(2));
        drop(first);
        let _ = release_tx.send(());
        thread.join().unwrap();
    }

    #[test]
    #[ignore = "explicit isolated native pipe I/O; never the installed service"]
    fn isolated_pipe_write_cancellation_drains_and_releases_handles() {
        let baseline = handle_count();
        for _ in 0..4 {
            let (name, server) = test_pipe();
            let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let thread = std::thread::spawn(move || {
                accept(&server);
                accepted_tx.send(()).unwrap();
                // Deliberately never reads: the oversized synthetic frame
                // fills this isolated pipe's 64 KiB input buffer.
                let _ = release_rx.recv_timeout(Duration::from_secs(3));
            });
            let mut client = connect_named(&name, Duration::from_millis(100)).unwrap();
            accepted_rx.recv_timeout(Duration::from_secs(1)).unwrap();
            let start = Instant::now();
            // Bypass PipeClient's business-budget reset only in this test;
            // exercise the real overlapped writer with a short deadline.
            let error = client
                .inner
                .call(Request::ImportLanding {
                    path: "x".repeat(256 * 1024),
                })
                .unwrap_err();
            assert!(
                matches!(error, ClientError::Failed(f) if f.stage == crate::client::FailureStage::Write
                && f.kind == crate::client::FailureKind::Timeout && f.outcome_unknown)
            );
            assert!(start.elapsed() < Duration::from_secs(2));
            drop(client);
            let _ = release_tx.send(());
            thread.join().unwrap();
        }
        assert!(
            handle_count() <= baseline + 2,
            "no accumulating file/event/thread handles"
        );
    }

    #[test]
    #[ignore = "explicit isolated native pipe I/O; never the installed service"]
    fn isolated_pipe_two_readers_complete_100_overlapping_rounds() {
        use crate::core::{
            fakes::{FakeGuard, FakeSession},
            ServiceCore,
        };
        let (name, server) = test_pipe();
        let thread = std::thread::spawn(move || {
            let core = Mutex::new(ServiceCore::new(
                FakeGuard::default(),
                FakeSession::default(),
            ));
            for _ in 0..200 {
                accept(&server);
                crate::server::serve_connection(&core, BufReader::new(&server), &server, || None)
                    .unwrap();
                // SAFETY: this private pipe's client closed after its reply.
                unsafe {
                    windows_sys::Win32::System::Pipes::DisconnectNamedPipe(server.as_raw_handle());
                }
            }
        });
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let workers: Vec<_> = (0..2)
            .map(|_| {
                let name = name.clone();
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    for _ in 0..100 {
                        barrier.wait();
                        let mut client = connect_named(&name, LOCAL_BUDGET).unwrap();
                        client.hello("test").unwrap();
                        assert!(matches!(
                            client.call(Request::Status),
                            Ok(Response::Status { .. })
                        ));
                        drop(client);
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        thread.join().unwrap();
    }

    #[test]
    #[ignore = "explicit isolated native pipe I/O; never the installed service"]
    fn isolated_pipe_hello_and_status_share_one_deadline() {
        use crate::protocol::{encode_response, ResponseLine, PROTOCOL_VERSION};
        let (name, server) = test_pipe();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            accept(&server);
            let mut reader = BufReader::new(&server);
            let mut request = Vec::new();
            crate::server::read_line_limited(&mut reader, &mut request).unwrap();
            std::thread::sleep(Duration::from_millis(200));
            let hello = encode_response(&ResponseLine::ok(
                1,
                Response::Hello {
                    version: PROTOCOL_VERSION,
                    server: "test".into(),
                },
            ));
            (&server).write_all(hello.as_bytes()).unwrap();
            crate::server::read_line_limited(&mut reader, &mut request).unwrap();
            let _ = release_rx.recv_timeout(Duration::from_secs(3));
        });
        let start = Instant::now();
        let mut client = connect_named(&name, Duration::from_millis(500)).unwrap();
        client.hello("test").unwrap();
        assert!(
            matches!(client.call(Request::Status), Err(ClientError::Failed(f))
            if f.stage == crate::client::FailureStage::Read && f.kind == crate::client::FailureKind::Timeout)
        );
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "status must not reset hello's deadline"
        );
        drop(client);
        let _ = release_tx.send(());
        thread.join().unwrap();
    }
}
