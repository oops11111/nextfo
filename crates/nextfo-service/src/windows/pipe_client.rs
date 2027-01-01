//! Client I/O with one absolute deadline, using the existing windows-sys.
//! Cancellation is drained before buffers/OVERLAPPED/event are released.

use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsHandle;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::startup_trace::{mark, Stage};
use windows_sys::Win32::Foundation::{ERROR_BROKEN_PIPE, ERROR_PIPE_BUSY, ERROR_SEM_TIMEOUT};
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OVERLAPPED;
use windows_sys::Win32::System::Pipes::WaitNamedPipeW;

use crate::client::{request_budget, Client, ClientError, LOCAL_BUDGET};
#[cfg(feature = "i2-owner-pipe")]
use crate::client::{ClientFailure, FailureStage};
use crate::pipe_security::{EMERGENCY_PIPE, STATUS_PIPE};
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
        let result = self.inner.hello(name);
        mark(Stage::Hello, result.is_ok());
        result
    }

    /// Short first requests share open + hello's absolute deadline. Long
    /// business requests get their own budget after the handshake.
    pub fn call(&mut self, request: Request) -> Result<Response, ClientError> {
        self.call_with_receipt(request, |_| {})
    }

    /// Notify the caller of task acceptance while awaiting the final reply.
    pub fn call_with_receipt(
        &mut self,
        request: Request,
        receipt: impl FnOnce(u64),
    ) -> Result<Response, ClientError> {
        let budget = request_budget(&request);
        if !self.first_request || budget != LOCAL_BUDGET {
            *self.deadline.lock().unwrap_or_else(|p| p.into_inner()) = Instant::now() + budget;
        }
        self.first_request = false;
        let observe = matches!(request, Request::ReadSnapshot | Request::Status);
        let result = self.inner.call_with_receipt(request, receipt);
        if observe {
            mark(
                Stage::StatusReply,
                matches!(
                    result,
                    Ok(Response::Status { .. } | Response::Snapshot { .. })
                ),
            );
        }
        result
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

fn endpoint(request: &Request) -> &'static str {
    match request {
        Request::Status
        | Request::ReadSnapshot
        | Request::Diagnose
        | Request::SubscribeSnapshot
        | Request::WaitChange { .. } => STATUS_PIPE,
        Request::Unlock { confirm } | Request::ReleaseProtection { confirm }
            if crate::protocol::confirm_ok(confirm) =>
        {
            EMERGENCY_PIPE
        }
        _ => PIPE_NAME,
    }
}

pub(crate) fn connect_request(request: &Request) -> io::Result<PipeClient> {
    connect_named_until(endpoint(request), Instant::now() + LOCAL_BUDGET)
}

pub(crate) fn connect_status_until(deadline: Instant) -> io::Result<PipeClient> {
    connect_named_until(STATUS_PIPE, deadline)
}

#[cfg(test)]
pub(super) fn connect_named(name: &str, budget: Duration) -> io::Result<PipeClient> {
    connect_named_until(name, Instant::now() + budget)
}
fn connect_named_until(name: &str, deadline: Instant) -> io::Result<PipeClient> {
    connect_named_qos(name, deadline, None)
}
/// Limit the elevated installer's token to identification, even before
/// the usual SCM, LocalSystem and process-image checks have completed.
pub fn connect_uninstaller() -> io::Result<PipeClient> {
    use windows_sys::Win32::Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};
    connect_named_qos(
        PIPE_NAME,
        Instant::now() + Duration::from_secs(8),
        Some(SECURITY_IDENTIFICATION | SECURITY_SQOS_PRESENT),
    )
}
// Compatibility with older services. Restrict the fallback to the file-open
// stage: never retry a peer verification failure, Hello, or a sent request.
fn open_compatible<T>(name: &str, mut open: impl FnMut(&str) -> io::Result<T>) -> io::Result<T> {
    match open(name) {
        Err(error)
            if matches!(name, STATUS_PIPE | EMERGENCY_PIPE)
                && error.raw_os_error()
                    == Some(windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND as i32) =>
        {
            open(PIPE_NAME)
        }
        result => result,
    }
}

fn connect_named_qos(name: &str, deadline: Instant, qos: Option<u32>) -> io::Result<PipeClient> {
    mark(Stage::OpenBegin, true);
    let opened = open_compatible(name, |path| open_pipe_file(path, deadline, qos));
    mark(Stage::OpenEnd, opened.is_ok());
    let file = opened?;
    if !cfg!(test) || matches!(name, PIPE_NAME | STATUS_PIPE | EMERGENCY_PIPE) {
        let verified = verify_pipe_server(&file);
        mark(Stage::PeerVerified, verified.is_ok());
        verified?;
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

fn open_pipe_file(name: &str, deadline: Instant, security_qos: Option<u32>) -> io::Result<File> {
    let mut was_busy = false;
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    loop {
        remaining_ms(deadline).map_err(|error| {
            if was_busy {
                io::Error::from_raw_os_error(ERROR_PIPE_BUSY as i32)
            } else {
                error
            }
        })?;
        let mut options = OpenOptions::new();
        options
            .access_mode(crate::pipe_security::CLIENT_ACCESS_MASK)
            .custom_flags(FILE_FLAG_OVERLAPPED);
        if let Some(flags) = security_qos {
            options.security_qos_flags(flags);
        }
        match options.open(name) {
            Ok(file) => return Ok(file),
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
    }
}

/// Opaque same-connection pipe peer retained for the fixed owner-stop action.
/// It exposes only identity comparisons and completion observations.
#[cfg(feature = "i2-owner-pipe")]
pub struct OwnerStopPipe {
    pipe: Arc<File>,
    process: OwnedHandle,
    process_id: u32,
    creation_time: u64,
}

/// Bounded wait result for the same retained peer process.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg(feature = "i2-owner-pipe")]
pub enum OwnerProcessWait {
    Signaled,
    Timeout,
    Unknown,
}

#[cfg(feature = "i2-owner-pipe")]
impl OwnerStopPipe {
    /// Rechecks that the retained pipe endpoint and process still match the
    /// SCM PID. No raw PID or handle is returned to the caller.
    pub fn matches_service_process(&mut self, service_pid: u32) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        let mut pipe_pid = 0u32;
        // SAFETY: retained live pipe handle and writable output.
        if unsafe { GetNamedPipeServerProcessId(self.pipe.as_raw_handle(), &mut pipe_pid) } == 0 {
            return false;
        }
        let Some((pid, creation)) = query_process_identity(self.process.0) else {
            return false;
        };
        // SAFETY: the retained process handle owns SYNCHRONIZE; zero-time
        // polling does not block or release it.
        let wait = unsafe { WaitForSingleObject(self.process.0, 0) };
        peer_identity_matches(
            self.process_id,
            self.creation_time,
            pipe_pid,
            pid,
            creation,
            service_pid,
            wait,
        )
    }

    /// Compares the live, same-instance pipe peer's native process image name
    /// with a name obtained from the retained candidate file. The candidate
    /// comparison folds ASCII letter case only (I-10); identity still rests
    /// on the retained process instance and SCM PID checks, not the name.
    /// The observed name remains local and is never exposed or formatted.
    pub fn matches_service_process_native_image_name(
        &mut self,
        service_pid: u32,
        matches_candidate: impl FnOnce(&[u16]) -> bool,
    ) -> bool {
        if !self.matches_service_process(service_pid) {
            return false;
        }
        let Some(observed) = query_process_native_image_name(self.process.0) else {
            return false;
        };
        let candidate_matches = candidate_name_match(&observed, matches_candidate);
        let peer_still_matches = self.matches_service_process(service_pid);
        candidate_matches && peer_still_matches
    }

    /// Whether the retained process object is distinct from an earlier
    /// process instance. PID alone is deliberately insufficient.
    pub fn is_distinct_process_instance_from(&self, previous: &Self) -> bool {
        process_instance_is_distinct(
            self.process_id,
            self.creation_time,
            previous.process_id,
            previous.creation_time,
        )
    }

    /// Waits once on the retained process handle. `timeout_ms` must be finite.
    pub fn wait_for_exit(&mut self, timeout_ms: u32) -> OwnerProcessWait {
        use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        if timeout_ms == u32::MAX {
            return OwnerProcessWait::Unknown;
        }
        // SAFETY: retained process handle has SYNCHRONIZE access and remains
        // owned for the complete wait.
        match unsafe { WaitForSingleObject(self.process.0, timeout_ms) } {
            WAIT_OBJECT_0 => OwnerProcessWait::Signaled,
            WAIT_TIMEOUT => OwnerProcessWait::Timeout,
            _ => OwnerProcessWait::Unknown,
        }
    }
}

/// Opens the fixed local pipe under identification-level SQOS, verifies and
/// retains its LocalSystem server process, and performs only the ordinary
/// read-only Hello with a fresh request id. No business request is exposed.
#[cfg(feature = "i2-owner-pipe")]
pub fn connect_owner_stop_pipe() -> Result<OwnerStopPipe, ClientError> {
    connect_owner_stop_pipe_until(Instant::now() + LOCAL_BUDGET)
}

/// As [`connect_owner_stop_pipe`], but opening, verifying, and the Hello share
/// the caller's absolute transaction deadline.
#[cfg(feature = "i2-owner-pipe")]
pub fn connect_owner_stop_pipe_until(deadline: Instant) -> Result<OwnerStopPipe, ClientError> {
    use windows_sys::Win32::Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};

    let request_id = random_initial_request_id().map_err(|error| {
        ClientError::Failed(ClientFailure::from_io(FailureStage::Open, &error, false))
    })?;
    let file = open_pipe_file(
        PIPE_NAME,
        deadline,
        Some(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION),
    )
    .map_err(|error| {
        ClientError::Failed(ClientFailure::from_io(FailureStage::Open, &error, false))
    })?;
    let (process, process_id, creation_time) = verify_pipe_server_retained(&file)?;
    let pipe = Arc::new(file);
    let deadline = Arc::new(Mutex::new(deadline));
    let transport = Transport {
        file: Arc::clone(&pipe),
        deadline,
    };
    let mut client =
        Client::with_initial_id(BufReader::new(transport.clone()), transport, request_id).ok_or(
            ClientError::Failed(ClientFailure {
                stage: FailureStage::Open,
                kind: crate::client::FailureKind::Protocol,
                outcome_unknown: false,
            }),
        )?;
    client.hello("nextfo-installer-support")?;
    Ok(OwnerStopPipe {
        pipe,
        process,
        process_id,
        creation_time,
    })
}

#[cfg(feature = "i2-owner-pipe")]
fn query_process_native_image_name(
    process: windows_sys::Win32::Foundation::HANDLE,
) -> Option<Vec<u16>> {
    use windows_sys::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_NATIVE};

    const MAX_NATIVE_IMAGE_UNITS: usize = 32_768;
    let mut name = vec![0u16; MAX_NATIVE_IMAGE_UNITS];
    let mut length = u32::try_from(name.len()).ok()?;
    // SAFETY: the retained process handle has PROCESS_QUERY_LIMITED_INFORMATION
    // and the buffer is writable for the supplied character count.
    if unsafe {
        QueryFullProcessImageNameW(process, PROCESS_NAME_NATIVE, name.as_mut_ptr(), &mut length)
    } == 0
        || length == 0
        || length as usize > name.len()
    {
        return None;
    }
    name.truncate(length as usize);
    (!name.contains(&0)).then_some(name)
}

#[cfg(feature = "i2-owner-pipe")]
fn candidate_name_match(observed: &[u16], matches_candidate: impl FnOnce(&[u16]) -> bool) -> bool {
    !observed.is_empty() && !observed.contains(&0) && matches_candidate(observed)
}

#[cfg(feature = "i2-owner-pipe")]
fn process_instance_is_distinct(
    current_pid: u32,
    current_creation: u64,
    previous_pid: u32,
    previous_creation: u64,
) -> bool {
    current_pid != 0
        && previous_pid != 0
        && (current_pid, current_creation) != (previous_pid, previous_creation)
}

#[cfg(feature = "i2-owner-pipe")]
fn random_initial_request_id() -> io::Result<u64> {
    random_initial_request_id_with(|bytes| {
        use windows_sys::Win32::Security::Cryptography::{
            BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        };
        // SAFETY: synchronous system RNG fills this exclusively borrowed buffer.
        unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            ) >= 0
        }
    })
}

#[cfg(feature = "i2-owner-pipe")]
fn random_initial_request_id_with(fill: impl FnOnce(&mut [u8; 8]) -> bool) -> io::Result<u64> {
    let mut bytes = [0u8; 8];
    if !fill(&mut bytes) {
        return Err(io::Error::other("request id randomness unavailable"));
    }
    let id = u64::from_ne_bytes(bytes);
    if id == 0 || id == u64::MAX {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "request id outside supported range",
        ));
    }
    Ok(id)
}

/// Fail-closed server-identity check for the production pipe (S-1): the
/// process at the other end of the pipe must (a) run as LocalSystem,
/// (b) be the process the SCM reports as the running `NextfoGuard`
/// service, and (c) run the service image (`nextfo-cli.exe`, the binary
/// registered with `service run` arguments). A same-named pipe created
/// by any other process (for example while the service is stopped, or
/// by another LocalSystem process) is refused before hello or any
/// business request is sent, so no subscription URL or file path is
/// ever handed to an impersonator. Every query failure refuses; nothing
/// here falls back to the weaker LocalSystem-only check. Test pipes
/// (distinct from all production names) are not verified: their server is
/// the test process itself, not the service.
///
/// The installer owner-stop path (`connect_owner_stop_pipe`) deliberately
/// keeps only the LocalSystem base check here and does its own stronger
/// retained-process / SCM-PID / candidate-image comparison, because it
/// must also work across staged-image maintenance states.
///
/// Partial: whether a standard (non-elevated) user can query a SYSTEM
/// process token with `PROCESS_QUERY_LIMITED_INFORMATION` + `TOKEN_QUERY`,
/// read its image name, and query the service status from the SCM has
/// not been established statically. If any query is denied for a
/// standard user, this check refuses every connection for that user
/// (fail-closed, loudly) instead of connecting. A live test as a standard
/// user against the real service is required before this is claimed to
/// prevent impersonation on a standard-user desktop.
fn verify_pipe_server(file: &File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows_sys::Win32::System::Threading::PROCESS_QUERY_LIMITED_INFORMATION;

    let (process, pipe_pid) = open_verified_pipe_server(file, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let scm_pid = scm_service_pid();
    let image_matches =
        query_process_image_name(process.0).is_some_and(|name| image_basename_is_service(&name));
    // Re-read the pipe peer PID last: if the service restarted (or the
    // pipe changed hands) during the checks, the PIDs no longer agree
    // and the connection is refused. The retained process handle pins
    // the process instance the image name was read from.
    let mut pipe_pid_recheck = 0u32;
    // SAFETY: valid pipe handle and writable output.
    let recheck_ok =
        unsafe { GetNamedPipeServerProcessId(file.as_raw_handle(), &mut pipe_pid_recheck) } != 0;
    if pipe_server_identity_accepted(
        pipe_pid,
        scm_pid,
        image_matches,
        recheck_ok.then_some(pipe_pid_recheck),
    ) {
        Ok(())
    } else {
        Err(refusal())
    }
}

/// Pure acceptance decision for [`verify_pipe_server`] (the LocalSystem
/// token check has already passed in `open_verified_pipe_server`): the
/// pipe peer PID must be nonzero, equal the SCM-reported running service
/// PID, still be the pipe peer on recheck, and run the service image.
fn pipe_server_identity_accepted(
    pipe_pid: u32,
    scm_pid: Option<u32>,
    image_matches: bool,
    pipe_pid_recheck: Option<u32>,
) -> bool {
    pipe_pid != 0
        && scm_pid == Some(pipe_pid)
        && pipe_pid_recheck == Some(pipe_pid)
        && image_matches
}

/// PID of the running `NextfoGuard` service according to the SCM, or
/// `None` on any failure (not installed, not running, query denied).
/// Read-only: `CONNECT` + `QUERY_STATUS` only. Uses the already-present
/// `windows-service` dependency; its `query_status` is
/// `QueryServiceStatusEx(SC_STATUS_PROCESS_INFO)` and reports
/// `process_id` only while running.
fn scm_service_pid() -> Option<u32> {
    use windows_service::service::{ServiceAccess, ServiceState};
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};

    let manager =
        ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT).ok()?;
    let service = manager
        .open_service(crate::SERVICE_NAME, ServiceAccess::QUERY_STATUS)
        .ok()?;
    let status = service.query_status().ok()?;
    if status.current_state != ServiceState::Running {
        return None;
    }
    status.process_id.filter(|pid| *pid != 0)
}

/// Full image path of `process` (Win32 format), or `None` on failure.
/// The observed path stays local; only the basename decision leaves.
fn query_process_image_name(process: windows_sys::Win32::Foundation::HANDLE) -> Option<Vec<u16>> {
    use windows_sys::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};

    const MAX_IMAGE_UNITS: usize = 32_768;
    let mut name = vec![0u16; MAX_IMAGE_UNITS];
    let mut length = u32::try_from(name.len()).ok()?;
    // SAFETY: the retained process handle has
    // PROCESS_QUERY_LIMITED_INFORMATION and the buffer is writable for
    // the supplied character count.
    if unsafe {
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, name.as_mut_ptr(), &mut length)
    } == 0
        || length == 0
        || length as usize > name.len()
    {
        return None;
    }
    name.truncate(length as usize);
    (!name.contains(&0)).then_some(name)
}

/// Whether the final path component of `image` is the service image
/// name, folding ASCII letter case only. A renamed service binary is
/// refused (fail-closed): the registered service image is
/// `nextfo-cli.exe` in every install / staged-image layout.
fn image_basename_is_service(image: &[u16]) -> bool {
    const SERVICE_IMAGE: &[u8] = b"nextfo-cli.exe";
    if image.is_empty() || image.contains(&0) {
        return false;
    }
    let base = match image
        .iter()
        .rposition(|u| *u == u16::from(b'\\') || *u == u16::from(b'/'))
    {
        Some(sep) => &image[sep + 1..],
        None => image,
    };
    base.len() == SERVICE_IMAGE.len()
        && base.iter().zip(SERVICE_IMAGE).all(|(unit, expected)| {
            u8::try_from(*unit).is_ok_and(|b| b.eq_ignore_ascii_case(expected))
        })
}

struct OwnedHandle(windows_sys::Win32::Foundation::HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: this wrapper is constructed only from a successful native
        // open which transferred unique handle ownership to this value.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

fn refusal() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "the pipe server is not the LocalSystem Nextfo Guard service; refusing to send any request",
    )
}

fn open_verified_pipe_server(file: &File, process_access: u32) -> io::Result<(OwnedHandle, u32)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, IsWellKnownSid, TokenUser, WinLocalSystemSid, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows_sys::Win32::System::Threading::{OpenProcess, OpenProcessToken};

    let mut pid = 0u32;
    // SAFETY: valid pipe handle and output pointer.
    let ok = unsafe { GetNamedPipeServerProcessId(file.as_raw_handle(), &mut pid) };
    if ok == 0 || pid == 0 {
        return Err(refusal());
    }
    // SAFETY: process id from the pipe query.
    let process = unsafe { OpenProcess(process_access, 0, pid) };
    if process == INVALID_HANDLE_VALUE || process.is_null() {
        return Err(refusal());
    }
    let process = OwnedHandle(process);
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: valid process handle and output pointer.
    let ok = unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut token) };
    if ok == 0 || token.is_null() {
        return Err(refusal());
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
        return Err(refusal());
    }
    // SAFETY: on success the buffer starts with a TOKEN_USER; read unaligned.
    let user: TOKEN_USER = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast()) };
    // SAFETY: SID pointer from a successful TokenUser query.
    let is_system = unsafe { IsWellKnownSid(user.User.Sid, WinLocalSystemSid) } != 0;
    if !is_system {
        return Err(refusal());
    }
    Ok((process, pid))
}

#[cfg(feature = "i2-owner-pipe")]
fn verify_pipe_server_retained(file: &File) -> Result<(OwnedHandle, u32, u64), ClientError> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
    use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows_sys::Win32::System::Threading::{
        WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };

    let (process, pipe_pid) = open_verified_pipe_server(
        file,
        PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
    )
    .map_err(|error| {
        ClientError::Failed(ClientFailure::from_io(FailureStage::Open, &error, false))
    })?;
    let Some((process_id, creation_time)) = query_process_identity(process.0) else {
        return Err(ClientError::Failed(ClientFailure {
            stage: FailureStage::Open,
            kind: crate::client::FailureKind::Unreachable,
            outcome_unknown: false,
        }));
    };
    let mut current_pipe_pid = 0u32;
    // SAFETY: same retained pipe handle and writable PID output.
    let ok = unsafe { GetNamedPipeServerProcessId(file.as_raw_handle(), &mut current_pipe_pid) };
    // SAFETY: retained process handle owns SYNCHRONIZE; zero-time query only.
    let wait = unsafe { WaitForSingleObject(process.0, 0) };
    if ok == 0 || pipe_pid != process_id || current_pipe_pid != pipe_pid || wait != WAIT_TIMEOUT {
        return Err(ClientError::Failed(ClientFailure {
            stage: FailureStage::Open,
            kind: crate::client::FailureKind::Unreachable,
            outcome_unknown: false,
        }));
    }
    Ok((process, process_id, creation_time))
}

#[cfg(feature = "i2-owner-pipe")]
fn query_process_identity(handle: windows_sys::Win32::Foundation::HANDLE) -> Option<(u32, u64)> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetProcessId, GetProcessTimes};

    // SAFETY: caller retains a live process handle with query rights.
    let pid = unsafe { GetProcessId(handle) };
    if pid == 0 {
        return None;
    }
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: all output pointers are valid; only creation time is consumed.
    if unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) } == 0 {
        return None;
    }
    Some((
        pid,
        (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime),
    ))
}

#[cfg(feature = "i2-owner-pipe")]
fn peer_identity_matches(
    expected_pid: u32,
    expected_creation: u64,
    pipe_pid: u32,
    process_pid: u32,
    process_creation: u64,
    service_pid: u32,
    wait_status: u32,
) -> bool {
    use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
    expected_pid != 0
        && expected_pid == pipe_pid
        && expected_pid == process_pid
        && expected_pid == service_pid
        && expected_creation == process_creation
        && wait_status == WAIT_TIMEOUT
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::io::AsRawHandle;

    #[test]
    fn lane_selection_reserves_emergency_for_confirmed_requests() {
        for request in [
            Request::Status,
            Request::ReadSnapshot,
            Request::Diagnose,
            Request::SubscribeSnapshot,
            Request::WaitChange { after: 0 },
        ] {
            assert_eq!(endpoint(&request), STATUS_PIPE);
        }
        for request in [
            Request::Unlock {
                confirm: crate::protocol::UNLOCK_CONFIRM.into(),
            },
            Request::ReleaseProtection {
                confirm: crate::protocol::UNLOCK_CONFIRM.into(),
            },
        ] {
            assert_eq!(endpoint(&request), EMERGENCY_PIPE);
        }
        for request in [
            Request::Disconnect,
            Request::Unlock {
                confirm: String::new(),
            },
        ] {
            assert_eq!(endpoint(&request), PIPE_NAME);
        }
    }

    #[test]
    fn legacy_fallback_only_on_missing_lane_before_verification() {
        for lane in [STATUS_PIPE, EMERGENCY_PIPE] {
            for code in [2, 5, 231] {
                let mut opened = Vec::new();
                let result = open_compatible(lane, |name| {
                    opened.push(name.to_owned());
                    if name == PIPE_NAME {
                        Ok(())
                    } else {
                        Err(io::Error::from_raw_os_error(code))
                    }
                });
                assert_eq!(result.is_ok(), code == 2);
                assert_eq!(
                    opened,
                    if code == 2 {
                        vec![lane, PIPE_NAME]
                    } else {
                        vec![lane]
                    }
                );
            }
        }
    }

    #[cfg(feature = "i2-owner-pipe")]
    #[test]
    fn owner_stop_request_id_requires_a_fresh_nonzero_nonmax_value() {
        assert_eq!(
            random_initial_request_id_with(|bytes| {
                *bytes = 0x4a37_91c2_d801_5e62u64.to_ne_bytes();
                true
            })
            .unwrap(),
            0x4a37_91c2_d801_5e62
        );
        for invalid in [0u64, u64::MAX] {
            assert!(random_initial_request_id_with(|bytes| {
                *bytes = invalid.to_ne_bytes();
                true
            })
            .is_err());
        }
        assert!(random_initial_request_id_with(|_| false).is_err());
    }

    #[cfg(feature = "i2-owner-pipe")]
    #[test]
    fn owner_peer_identity_requires_same_live_process_and_pipe() {
        use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};

        assert!(peer_identity_matches(
            41,
            0x1234,
            41,
            41,
            0x1234,
            41,
            WAIT_TIMEOUT
        ));
        for (pipe, process, creation, service, wait) in [
            (42, 41, 0x1234, 41, WAIT_TIMEOUT),
            (41, 42, 0x1234, 41, WAIT_TIMEOUT),
            (41, 41, 0x5678, 41, WAIT_TIMEOUT),
            (41, 41, 0x1234, 42, WAIT_TIMEOUT),
            (41, 41, 0x1234, 41, WAIT_OBJECT_0),
            (41, 41, 0x1234, 41, u32::MAX),
        ] {
            assert!(!peer_identity_matches(
                41, 0x1234, pipe, process, creation, service, wait
            ));
        }
    }

    #[cfg(feature = "i2-owner-pipe")]
    #[test]
    fn native_image_name_requires_exact_well_formed_candidate_match() {
        let candidate: Vec<u16> =
            "\\Device\\Volume3\\Program Files\\Nextfo\\images\\g1\\nextfo-cli.exe"
                .encode_utf16()
                .collect();
        assert!(candidate_name_match(&candidate, |observed| observed == candidate));

        let mut changed_case = candidate.clone();
        changed_case[1] = b'd' as u16;
        assert!(!candidate_name_match(&changed_case, |observed| observed == candidate));
        assert!(!candidate_name_match(
            &candidate[..candidate.len() - 1],
            |observed| { observed == candidate }
        ));

        let mut malformed = candidate.clone();
        malformed.push(0);
        assert!(!candidate_name_match(&malformed, |observed| observed == candidate));
        assert!(!candidate_name_match(&[], |_| true));
    }

    #[cfg(feature = "i2-owner-pipe")]
    #[test]
    fn process_instance_requires_nonzero_identity_and_creation_pair_difference() {
        assert!(process_instance_is_distinct(52, 900, 41, 700));
        assert!(process_instance_is_distinct(52, 900, 52, 700));
        for (pid, creation, old_pid, old_creation) in
            [(0, 900, 41, 700), (52, 900, 0, 700), (41, 700, 41, 700)]
        {
            assert!(!process_instance_is_distinct(
                pid,
                creation,
                old_pid,
                old_creation
            ));
        }
    }

    #[test]
    fn pipe_server_identity_requires_scm_pid_image_and_stable_peer() {
        assert!(pipe_server_identity_accepted(41, Some(41), true, Some(41)));
        // SCM disagrees / service not running / query failed.
        assert!(!pipe_server_identity_accepted(41, Some(42), true, Some(41)));
        assert!(!pipe_server_identity_accepted(41, None, true, Some(41)));
        // Wrong image (another LocalSystem process).
        assert!(!pipe_server_identity_accepted(
            41,
            Some(41),
            false,
            Some(41)
        ));
        // Peer changed during the checks, or recheck failed.
        assert!(!pipe_server_identity_accepted(41, Some(41), true, Some(42)));
        assert!(!pipe_server_identity_accepted(41, Some(41), true, None));
        // Zero PID is never the service.
        assert!(!pipe_server_identity_accepted(0, Some(0), true, Some(0)));
    }

    #[test]
    fn service_image_basename_matches_exactly_with_ascii_case_folding() {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        for ok in [
            r"C:\Program Files\Nextfo\nextfo-cli.exe",
            r"C:\Program Files\Nextfo\images\g1\NEXTFO-CLI.EXE",
            "nextfo-cli.exe",
        ] {
            assert!(image_basename_is_service(&wide(ok)), "{ok}");
        }
        for bad in [
            r"C:\Program Files\Nextfo\nextfo-cli.exe.evil",
            r"C:\Program Files\Nextfo\evil-nextfo-cli.exe",
            r"C:\Program Files\Nextfo\nextfo-ui.exe",
            r"C:\Program Files\Nextfo\",
            "",
        ] {
            assert!(!image_basename_is_service(&wide(bad)), "{bad}");
        }
        let mut malformed = wide(r"C:\Nextfo\nextfo-cli.exe");
        malformed.push(0);
        assert!(!image_basename_is_service(&malformed));
    }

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
