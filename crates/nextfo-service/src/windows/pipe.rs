//! `\\.\pipe\NextfoGuard` server: one instance, local clients only, DACL from
//! [`crate::pipe_security::PIPE_SDDL`].

use std::fs::File;
use std::io;
use std::mem::ManuallyDrop;
use std::os::windows::io::{FromRawHandle, RawHandle};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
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
    FlushFileBuffers, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::ImpersonateNamedPipeClient;
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};

use crate::authz::CallerIdentity;
use crate::pipe_security::{MAX_INSTANCES, PIPE_SDDL};
use crate::protocol::PIPE_NAME;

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
}

// SAFETY: a pipe handle may be used from any thread; only one thread uses it.
unsafe impl Send for PipeServer {}

impl PipeServer {
    /// Creates the first and only instance of the pipe.
    pub fn create() -> io::Result<Self> {
        let sd = SecurityDescriptor::from_sddl(PIPE_SDDL)?;
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: 0,
        };
        let name = wide(PIPE_NAME);
        // SAFETY: valid NUL-terminated name and security attributes that live
        // for the duration of the call.
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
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
        Ok(Self { handle })
    }

    /// Blocks until a client connects.
    pub fn accept(&self) -> io::Result<()> {
        // SAFETY: valid pipe handle; synchronous (no OVERLAPPED).
        let ok = unsafe { ConnectNamedPipe(self.handle, std::ptr::null_mut()) };
        if ok == 0 {
            // SAFETY: trivially safe.
            let err = unsafe { GetLastError() };
            if err != ERROR_PIPE_CONNECTED {
                return Err(io::Error::from_raw_os_error(err as i32));
            }
        }
        Ok(())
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

    /// The connected pipe as a `File` for `Read` / `Write`. Not closed on drop.
    pub fn io(&self) -> ManuallyDrop<File> {
        // SAFETY: the handle stays owned by `self`; ManuallyDrop prevents a
        // double close.
        ManuallyDrop::new(unsafe { File::from_raw_handle(self.handle as RawHandle) })
    }

    /// Flushes and disconnects the current client.
    pub fn disconnect(&self) {
        // SAFETY: valid pipe handle.
        unsafe {
            FlushFileBuffers(self.handle);
            DisconnectNamedPipe(self.handle);
        }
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

    // BUILTIN\Administrators membership (deny-only in a filtered token → false).
    let mut admins = [0u8; SECURITY_MAX_SID_SIZE as usize];
    let mut size = SECURITY_MAX_SID_SIZE;
    // SAFETY: buffer of SECURITY_MAX_SID_SIZE bytes.
    let ok = unsafe {
        CreateWellKnownSid(
            WinBuiltinAdministratorsSid,
            std::ptr::null_mut(),
            admins.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut member = 0;
    // SAFETY: impersonation token from OpenThreadToken; valid SID buffer.
    let ok = unsafe { CheckTokenMembership(token.0, admins.as_mut_ptr().cast(), &mut member) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }

    Ok(CallerIdentity {
        sid,
        is_admin_member: member != 0,
        is_elevated: elevation.TokenIsElevated != 0,
    })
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
