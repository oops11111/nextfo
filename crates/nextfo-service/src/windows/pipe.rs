//! `\\.\pipe\NextfoGuard` server: bounded instances, local clients only, DACL from
//! [`crate::pipe_security::PIPE_SDDL`].

use std::io::{self, BufReader, Read, Write};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_BROKEN_PIPE, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    CheckTokenMembership, CreateWellKnownSid, GetTokenInformation, RevertToSelf, TokenElevation,
    TokenUser, WinBuiltinAdministratorsSid, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
    SECURITY_MAX_SID_SIZE, TOKEN_ELEVATION, TOKEN_QUERY, TOKEN_USER,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::ImpersonateNamedPipeClient;
use windows_sys::Win32::System::Pipes::{
    CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};

use super::pipe_operation::{Buffer, Operation};
pub use super::pipe_stop::StopSignal;
use crate::authz::CallerIdentity;
use crate::pipe_security::{EMERGENCY_PIPE, MAX_INSTANCES, PIPE_SDDL, STATUS_PIPE};
use crate::protocol::PIPE_NAME;
use crate::server::{Control, Lane};

const BUFFER: u32 = 64 * 1024;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A security descriptor built from SDDL, freed with `LocalFree`.
pub struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

impl SecurityDescriptor {
    /// Parses `sddl`. Pure conversion; touches no system object.
    pub fn from_sddl(sddl: &str) -> io::Result<Self> {
        let w = wide(sddl);
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `w` is NUL-terminated and outlives the call; `sd` receives
        // a LocalAlloc'd descriptor that Drop frees.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(sd))
    }
}

impl SecurityDescriptor {
    /// Raw pointer for `SECURITY_ATTRIBUTES`.
    pub fn as_ptr(&self) -> PSECURITY_DESCRIPTOR {
        self.0
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}

/// The pipe server handle (single instance, reused for every client).
pub struct PipeServer {
    handle: HANDLE,
    stop: StopSignal,
}

// SAFETY: a pipe handle may be used from any thread; only one thread uses it.
unsafe impl Send for PipeServer {}

impl PipeServer {
    /// Creates the first instance of the pipe.
    pub fn create() -> io::Result<Self> {
        Self::create_with_stop(StopSignal::new()?)
    }

    /// Uses the lifecycle's stop event without changing pipe security.
    pub fn create_with_stop(stop: StopSignal) -> io::Result<Self> {
        Self::create_named(PIPE_NAME, stop)
    }

    fn create_named(name: &str, stop: StopSignal) -> io::Result<Self> {
        Self::create_instance(name, stop, FILE_FLAG_FIRST_PIPE_INSTANCE)
    }

    /// On a name collision, drop all previously created handles.
    pub(super) fn create_lanes(stop: StopSignal) -> io::Result<[(Self, Lane); 6]> {
        Self::lanes_named([PIPE_NAME, STATUS_PIPE, EMERGENCY_PIPE], stop)
    }

    fn lanes_named(
        [normal, status, emergency]: [&str; 3],
        stop: StopSignal,
    ) -> io::Result<[(Self, Lane); 6]> {
        let [a, b] = Self::pair_named(normal, stop.clone())?;
        let [c, d] = Self::pair_named(status, stop.clone())?;
        let [e, f] = Self::pair_named(emergency, stop)?;
        Ok([
            (a, Lane::Normal),
            (b, Lane::Normal),
            (c, Lane::Status),
            (d, Lane::Status),
            (e, Lane::Emergency),
            (f, Lane::Emergency),
        ])
    }

    fn pair_named(name: &str, stop: StopSignal) -> io::Result<[Self; 2]> {
        // Keep the exclusively created first handle alive throughout.
        let first = Self::create_named(name, stop.clone())?;
        let second = Self::create_instance(name, stop, 0)?;
        Ok([first, second])
    }

    fn create_instance(name: &str, stop: StopSignal, flags: u32) -> io::Result<Self> {
        let descriptor = SecurityDescriptor::from_sddl(PIPE_SDDL);
        crate::startup_trace::mark(
            crate::startup_trace::Stage::PipeSecurity,
            descriptor.is_ok(),
        );
        let sd = descriptor?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: 0,
        };
        let name = wide(name);
        // SAFETY: valid NUL-terminated name and security attributes that live
        // for the duration of the call.
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | flags | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                MAX_INSTANCES,
                BUFFER,
                BUFFER,
                0,
                &sa,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { handle, stop })
    }

    /// Blocks until a client connects.
    pub fn accept(&self) -> io::Result<()> {
        self.accept_after_check(|| {})
    }

    fn accept_after_check(&self, before_issue: impl FnOnce()) -> io::Result<()> {
        // SAFETY: self owns the pipe and outlives the synchronous facade/drain.
        let handle = unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(self.handle) };
        Operation::connect(handle, &self.stop, before_issue)
    }
    /// Reads the connected client's identity: `ImpersonateNamedPipeClient`,
    /// `OpenThreadToken` (TOKEN_QUERY, as self), then `RevertToSelf` before
    /// anything else (also on every error path, via a guard). The token is
    /// then queried for its user SID, `TokenElevation`, and
    /// `CheckTokenMembership(BUILTIN\Administrators)`.
    ///
    /// Must be called after at least one read from the pipe.
    pub fn client_identity(&self) -> io::Result<CallerIdentity> {
        let token = {
            // SAFETY: valid, connected pipe handle.
            if unsafe { ImpersonateNamedPipeClient(self.handle) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let _revert = RevertGuard;
            let mut token: HANDLE = std::ptr::null_mut();
            // SAFETY: the current thread is impersonating; `token` receives a
            // handle owned by `OwnedToken` below.
            let ok = unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            OwnedToken(token)
            // `_revert` drops here: RevertToSelf before the token is queried.
        };
        token_identity(&token)
    }

    /// Borrowed I/O; only this server owns and closes the pipe handle.
    /// Served reads/writes run under a [`crate::server::ServeBudget`]
    /// (P1-15 / S-2): a sliding idle deadline (a silent client loses the
    /// instance), capped by an absolute connection lifetime and a
    /// half-line limit, so dripping bytes cannot hold a pipe
    /// instance indefinitely. Expiry fails the transfer and the
    /// connection is disconnected; the WFP block is unaffected.
    pub fn io(&self) -> PipeIo<'_> {
        PipeIo {
            server: self,
            budget: Some(crate::server::ServeBudget::new(
                Instant::now(),
                SERVE_IDLE_TIMEOUT,
            )),
            fixed_deadline: None,
        }
    }

    /// Disconnects after all overlapped operations have completed. Never
    /// waits in synchronous FlushFileBuffers for an uncooperative peer.
    pub fn disconnect(&self) {
        // SAFETY: valid pipe handle.
        unsafe {
            DisconnectNamedPipe(self.handle);
        }
    }

    #[cfg(test)]
    pub(crate) fn serve<G: crate::core::GuardBackend, S: crate::core::SessionBackend>(
        &self,
        core: &Mutex<crate::core::ServiceCore<G, S>>,
    ) {
        self.serve_ready(core, Lane::Normal, &Control::new(), || {});
    }

    /// Serves serially until stopped. A close-after-reply gets a bounded,
    /// cancellable grace period for the peer to consume its rejection and
    /// close; no request received during this drain is dispatched.
    pub(crate) fn serve_ready<G, S>(
        &self,
        core: &Mutex<crate::core::ServiceCore<G, S>>,
        lane: Lane,
        control: &Control,
        ready: impl FnOnce(),
    ) where
        G: crate::core::GuardBackend,
        S: crate::core::SessionBackend,
    {
        let mut first = Some(ready);
        while !self.stop.is_requested() {
            let result = if first.is_some() {
                // SAFETY: self owns the handle until exchange drains all pending I/O.
                let handle =
                    unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(self.handle) };
                Operation::connect_notify(
                    handle,
                    &self.stop,
                    || {},
                    || {
                        if let Some(ready) = first.take() {
                            ready();
                        }
                    },
                )
            } else {
                self.accept()
            };
            if let Err(error) = result {
                // A polling client may open and close the instance before the
                // first ConnectNamedPipe. Reuse only a successfully reset
                // instance. Never retry cancellation or unrelated failures.
                if error.raw_os_error()
                    != Some(windows_sys::Win32::Foundation::ERROR_NO_DATA as i32)
                    || self.stop.is_requested()
                {
                    break;
                }
                // SAFETY: accept has drained its I/O. This worker owns the handle.
                if unsafe { DisconnectNamedPipe(self.handle) } == 0 {
                    break;
                }
                continue;
            }
            if self.stop.is_requested() {
                break;
            }
            let io = self.io();
            let served = crate::server::serve_connection_on_lane(
                core,
                BufReader::new(io),
                self.io(),
                // S-10: an identity that cannot be established refuses
                // the connection; it is never silently served as
                // unprivileged.
                || self.client_identity().map(Some),
                || self.stop.is_requested(),
                lane,
                control,
            );
            if served.is_ok() && !self.stop.is_requested() {
                let mut drain = PipeIo {
                    server: self,
                    budget: None,
                    fixed_deadline: Some(Instant::now() + Duration::from_secs(2)),
                };
                let mut discard = [0u8; 1024];
                while matches!(drain.read(&mut discard), Ok(n) if n != 0) {}
            }
            self.disconnect();
        }
    }
}

/// Idle time after which a served connection that sent nothing loses the
/// pipe instance (S-2). Long enough that no legitimate requester holding
/// one connection between requests is cut off; short enough that a silent
/// client cannot deny the management plane indefinitely.
const SERVE_IDLE_TIMEOUT: Duration = Duration::from_secs(300);

/// Borrowed server I/O, cancellable by the service's latched stop event.
pub struct PipeIo<'a> {
    server: &'a PipeServer,
    /// Served-connection budget (idle + absolute + half-line). `None` only
    /// for the post-reply drain, which keeps its fixed deadline.
    budget: Option<crate::server::ServeBudget>,
    fixed_deadline: Option<Instant>,
}

impl PipeIo<'_> {
    fn deadline(&self) -> Option<Instant> {
        match &self.budget {
            Some(budget) => Some(budget.deadline()),
            None => self.fixed_deadline,
        }
    }

    fn transfer_after_check(
        &self,
        buffer: Buffer<'_>,
        before_issue: impl FnOnce(),
    ) -> io::Result<usize> {
        // SAFETY: server borrow keeps its unique handle alive through drain.
        let handle =
            unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(self.server.handle) };
        let read = matches!(buffer, Buffer::Read(_));
        Operation::transfer(
            handle,
            buffer,
            Some(&self.server.stop),
            self.deadline(),
            before_issue,
        )
        .or_else(|error| {
            if read && error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
                Ok(0)
            } else {
                Err(error)
            }
        })
    }
}
impl Read for PipeIo<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let n = self.transfer_after_check(Buffer::Read(bytes), || {})?;
        if n > 0 {
            if let Some(budget) = &mut self.budget {
                budget.note_read(&bytes[..n], Instant::now());
            }
        }
        Ok(n)
    }
}

impl Write for PipeIo<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }
        let n = self.transfer_after_check(Buffer::Write(bytes), || {})?;
        if n > 0 {
            if let Some(budget) = &mut self.budget {
                budget.note_write(Instant::now());
            }
        }
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.server.stop.check()
    }
}

/// Reverts impersonation on drop. If `RevertToSelf` fails the thread would
/// keep the client's identity, so the process aborts (fail-closed: the WFP
/// block stays and the SCM sees a crash).
struct RevertGuard;

impl Drop for RevertGuard {
    fn drop(&mut self) {
        // SAFETY: trivially safe; reverts the calling thread.
        if unsafe { RevertToSelf() } == 0 {
            std::process::abort();
        }
    }
}

/// Only a custom action running as elevated LocalSystem may
/// change network policy via the local MSI path.
pub fn system_installer_identity() -> bool {
    effective_admin(true)
}

pub(super) fn effective_admin(require_system: bool) -> bool {
    effective_identity(|c| c.is_elevated_admin() && (!require_system || c.sid == "S-1-5-18"))
}

/// Only an ordinary interactive process may fetch a synthetic-DNS subscription.
pub fn ordinary_interactive_user() -> bool {
    effective_identity(|c| c.is_interactive && !c.is_elevated && !c.is_admin_member)
}

fn effective_identity(allowed: impl Fn(CallerIdentity) -> bool + Copy) -> bool {
    use windows_sys::Win32::{
        Security::{DuplicateToken, SecurityIdentification, TOKEN_DUPLICATE},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let mut thread = std::ptr::null_mut();
    // SAFETY: check both effective thread and host against the same policy.
    if unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut thread) } != 0 {
        if !token_identity(&OwnedToken(thread)).is_ok_and(allowed) {
            return false;
        }
    } else if io::Error::last_os_error().raw_os_error()
        != Some(windows_sys::Win32::Foundation::ERROR_NO_TOKEN as i32)
    {
        return false;
    }
    let mut primary = std::ptr::null_mut();
    let mut dup = std::ptr::null_mut();
    // SAFETY: Opened tokens are owned exactly once on each success.
    unsafe {
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_DUPLICATE | TOKEN_QUERY,
            &mut primary,
        ) == 0
        {
            return false;
        }
        let primary = OwnedToken(primary);
        if DuplicateToken(primary.0, SecurityIdentification, &mut dup) == 0 {
            return false;
        }
    }
    token_identity(&OwnedToken(dup)).is_ok_and(allowed)
}

struct OwnedToken(HANDLE);

impl Drop for OwnedToken {
    fn drop(&mut self) {
        // SAFETY: we own the token handle.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn token_identity(token: &OwnedToken) -> io::Result<CallerIdentity> {
    // User SID.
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
        return Err(io::Error::last_os_error());
    }
    // SAFETY: on success the buffer starts with a TOKEN_USER; read unaligned.
    let user: TOKEN_USER = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast()) };
    let sid = sid_string(user.User.Sid)?;

    // Elevation.
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    // SAFETY: correctly sized output struct.
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }

    Ok(CallerIdentity {
        sid,
        is_admin_member: token_member(token, WinBuiltinAdministratorsSid)?,
        is_elevated: elevation.TokenIsElevated != 0,
        // Failure only withholds the optional manual checks. Ordinary service
        // and installer calls keep their existing elevation policy.
        is_interactive: token_member(token, windows_sys::Win32::Security::WinInteractiveSid)
            .unwrap_or(false),
    })
}

fn token_member(
    token: &OwnedToken,
    group: windows_sys::Win32::Security::WELL_KNOWN_SID_TYPE,
) -> io::Result<bool> {
    let mut sid = [0u8; SECURITY_MAX_SID_SIZE as usize];
    let mut size = SECURITY_MAX_SID_SIZE;
    // SAFETY: buffer of SECURITY_MAX_SID_SIZE bytes.
    let ok = unsafe {
        CreateWellKnownSid(
            group,
            std::ptr::null_mut(),
            sid.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut member = 0;
    // SAFETY: impersonation token from OpenThreadToken; valid SID buffer.
    let ok = unsafe { CheckTokenMembership(token.0, sid.as_mut_ptr().cast(), &mut member) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }

    Ok(member != 0)
}

pub(crate) fn sid_string(sid: *mut core::ffi::c_void) -> io::Result<String> {
    let mut out: *mut u16 = std::ptr::null_mut();
    // SAFETY: `sid` points into the TOKEN_USER buffer; `out` is LocalAlloc'd.
    if unsafe { ConvertSidToStringSidW(sid, &mut out) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: NUL-terminated wide string from the API.
    let s = unsafe {
        let mut n = 0;
        while *out.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(out, n))
    };
    // SAFETY: allocated by ConvertSidToStringSidW.
    unsafe {
        LocalFree(out.cast());
    }
    Ok(s)
}

impl Drop for PipeServer {
    fn drop(&mut self) {
        // SAFETY: we own the handle.
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

#[cfg(test)]
#[path = "pipe_stop_tests.rs"]
mod stop_tests;

/// Query-only diagnostic snapshot. Never changes impersonation or privileges.
pub(crate) fn timing_tokens() -> crate::service_timing::Tokens {
    use crate::service_timing::{Identity, ThreadState, Tokens};
    use windows_sys::Win32::Security::{IsWellKnownSid, WinLocalSystemSid};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    fn error() -> Option<u32> {
        io::Error::last_os_error().raw_os_error().map(|v| v as u32)
    }
    fn identity(token: &OwnedToken) -> Identity {
        let mut buf = [0u8; 256];
        let mut len = 0;
        // SAFETY: valid owned token and bounded writable output buffer.
        if unsafe {
            GetTokenInformation(
                token.0,
                TokenUser,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut len,
            )
        } == 0
        {
            return Identity {
                error: error(),
                ..Identity::default()
            };
        }
        // SAFETY: successful TokenUser output starts with TOKEN_USER, potentially unaligned.
        let user: TOKEN_USER = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast()) };
        // SAFETY: successful TOKEN_USER contains a valid SID. FALSE is a
        // normal non-match, not a query failure or GetLastError condition.
        let system = Some(unsafe { IsWellKnownSid(user.User.Sid, WinLocalSystemSid) } != 0);
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        // SAFETY: exact scalar output layout, no retained pointer.
        if unsafe {
            GetTokenInformation(
                token.0,
                TokenElevation,
                (&mut elevation as *mut TOKEN_ELEVATION).cast(),
                std::mem::size_of::<TOKEN_ELEVATION>() as u32,
                &mut len,
            )
        } == 0
        {
            return Identity {
                error: error(),
                ..Identity::default()
            };
        }
        Identity {
            is_system: system,
            elevated: Some(elevation.TokenIsElevated != 0),
            error: None,
        }
    }
    let mut result = Tokens::default();
    let mut handle = std::ptr::null_mut();
    // SAFETY: query-only current process token; OwnedToken closes a successful handle.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) } != 0 {
        result.process = identity(&OwnedToken(handle));
    } else {
        result.process.error = error();
    }
    handle = std::ptr::null_mut();
    // SAFETY: query-only current thread; TRUE selects access-check context, not a revert.
    if unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut handle) } != 0 {
        result.thread_state = ThreadState::Present;
        result.thread = identity(&OwnedToken(handle));
    } else {
        let code = error();
        if code == Some(1008) {
            result.thread_state = ThreadState::None;
        } else {
            result.thread_state = ThreadState::QueryError;
            result.thread_error = code;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    // Pure conversion: validates the SDDL with the real Windows parser
    // without creating any pipe or other system object.
    #[test]
    fn pipe_sddl_parses_on_windows() {
        SecurityDescriptor::from_sddl(PIPE_SDDL).expect("valid SDDL");
    }

    #[test]
    fn constants_match_windows_sys() {
        assert_eq!(
            crate::pipe_security::PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_REJECT_REMOTE_CLIENTS
        );
        assert_eq!(
            crate::pipe_security::CLIENT_ACCESS_MASK,
            windows_sys::Win32::Storage::FileSystem::FILE_GENERIC_READ
                | windows_sys::Win32::Storage::FileSystem::FILE_WRITE_DATA
        );
    }

    // Read-only: queries this test process's own token (duplicated as an
    // identification token, which CheckTokenMembership requires). No pipe,
    // no impersonation, no system change.
    #[test]
    fn token_identity_of_own_process() {
        use windows_sys::Win32::Security::{
            DuplicateToken, SecurityIdentification, TOKEN_DUPLICATE,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let mut primary: HANDLE = std::ptr::null_mut();
        // SAFETY: pseudo-handle of the current process; output handle owned below.
        let ok = unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_DUPLICATE | TOKEN_QUERY,
                &mut primary,
            )
        };
        assert_ne!(ok, 0);
        let primary = OwnedToken(primary);
        let mut dup: HANDLE = std::ptr::null_mut();
        // SAFETY: valid token with TOKEN_DUPLICATE.
        let ok = unsafe { DuplicateToken(primary.0, SecurityIdentification, &mut dup) };
        assert_ne!(ok, 0);
        let dup = OwnedToken(dup);
        let id = token_identity(&dup).expect("identity");
        assert!(id.sid.starts_with("S-1-5-"), "{}", id.sid);
        assert_eq!(crate::authz::sanitize_sid(&id.sid), id.sid);
        // Elevated runners: both true; a non-elevated dev box: elevation false.
        if !id.is_elevated {
            assert!(!id.is_elevated_admin());
        }
    }

    #[test]
    fn bad_sddl_is_an_error() {
        assert!(SecurityDescriptor::from_sddl("D:(garbage").is_err());
    }
}
