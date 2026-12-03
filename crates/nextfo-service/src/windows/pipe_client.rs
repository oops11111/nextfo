//! Client I/O with one absolute deadline, using the existing windows-sys.
//! Cancellation is drained before buffers/OVERLAPPED/event are released.

use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsHandle;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_BROKEN_PIPE, ERROR_PIPE_BUSY, ERROR_SEM_TIMEOUT};
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OVERLAPPED;
use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

use crate::client::{request_budget, Client, ClientError, LOCAL_BUDGET};
use crate::protocol::{Request, Response, PIPE_NAME};

#[derive(Clone, Debug)]
struct Transport {
    file: Arc<File>,
    deadline: Arc<Mutex<Instant>>,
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

impl Read for Transport {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let deadline = *self.deadline.lock().unwrap_or_else(|p| p.into_inner());
        super::pipe_operation::Operation::transfer(
            self.file.as_handle(),
            super::pipe_operation::Buffer::Read(buffer),
            None,
            Some(deadline),
            || {},
        )
        .or_else(|error| {
            if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                Ok(0)
            } else {
                Err(error)
            }
        })
    }
}
impl Write for Transport {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let deadline = *self.deadline.lock().unwrap_or_else(|p| p.into_inner());
        super::pipe_operation::Operation::transfer(
            self.file.as_handle(),
            super::pipe_operation::Buffer::Write(buffer),
            None,
            Some(deadline),
            || {},
        )
    }
    fn flush(&mut self) -> io::Result<()> {
        // Write completion, never synchronous peer-consumption flushing.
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
    connect_until(Instant::now() + budget)
}
pub(crate) fn connect_until(deadline: Instant) -> io::Result<PipeClient> {
    connect_named_until(PIPE_NAME, deadline)
}

#[cfg(test)]
pub(super) fn connect_named(name: &str, budget: Duration) -> io::Result<PipeClient> {
    connect_named_until(name, Instant::now() + budget)
}
fn connect_named_until(name: &str, deadline: Instant) -> io::Result<PipeClient> {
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
    if name == PIPE_NAME {
        verify_pipe_server(&file)?;
    }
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

/// Fail-closed server-identity check for the production pipe (S-1): the
/// process at the other end of the pipe must run as LocalSystem, i.e. the
/// Nextfo Guard service. A same-named pipe created by any other process
/// (for example while the service is stopped) is refused before hello or
/// any business request is sent, so no subscription URL or file path is
/// ever handed to an impersonator. Test pipes (any name other than
/// [`PIPE_NAME`]) are not verified: their server is the test process
/// itself, not the service.
///
/// Partial: whether a standard (non-elevated) user can query a SYSTEM
/// process token with `PROCESS_QUERY_LIMITED_INFORMATION` + `TOKEN_QUERY`
/// has not been established statically. If the query is denied for a
/// standard user, this check refuses every connection for that user
/// (fail-closed, loudly) instead of connecting. A live test as a standard
/// user against the real service is required before this is claimed to
/// prevent impersonation on a standard-user desktop.
fn verify_pipe_server(file: &File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, IsWellKnownSid, TokenUser, WinLocalSystemSid, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    struct OwnedHandle(HANDLE);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            // SAFETY: we own the handle.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
    fn refused() -> io::Error {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the pipe server is not the LocalSystem Nextfo Guard service; refusing to send any request",
        )
    }

    let mut pid = 0u32;
    // SAFETY: valid pipe handle and output pointer.
    let ok = unsafe { GetNamedPipeServerProcessId(file.as_raw_handle(), &mut pid) };
    if ok == 0 || pid == 0 {
        return Err(refused());
    }
    // SAFETY: process id from the pipe query.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process == INVALID_HANDLE_VALUE || process.is_null() {
        return Err(refused());
    }
    let process = OwnedHandle(process);
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: valid process handle and output pointer.
    let ok = unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) };
    if ok == 0 || token.is_null() {
        return Err(refused());
    }
    let token = OwnedHandle(token);
    let mut buf = vec![0u8; 256];
    let mut len = 0u32;
    // SAFETY: buffer and length are valid; retried once with the size asked for.
    let mut ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            &mut len,
        )
    };
    if ok == 0 && len as usize > buf.len() {
        buf.resize(len as usize, 0);
        // SAFETY: as above with the larger buffer.
        ok = unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut len,
            )
        };
    }
    if ok == 0 {
        return Err(refused());
    }
    // SAFETY: on success the buffer starts with a TOKEN_USER; read unaligned.
    let user: TOKEN_USER = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast()) };
    // SAFETY: SID pointer from a successful TokenUser query.
    let is_system = unsafe { IsWellKnownSid(user.User.Sid, WinLocalSystemSid) } != 0;
    if !is_system {
        return Err(refused());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;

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
                crate::server::serve_connection(&core, BufReader::new(&server), &server, || {
                    Ok(None)
                })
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
