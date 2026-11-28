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
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows_sys::Win32::Storage::FileSystem::{
    FlushFileBuffers, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};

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

    #[test]
    fn bad_sddl_is_an_error() {
        assert!(SecurityDescriptor::from_sddl("D:(garbage").is_err());
    }
}
