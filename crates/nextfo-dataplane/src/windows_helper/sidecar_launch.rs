//! Only the TUN executable and its bounded banner probe request sidecar
//! credentials. Reducing privileges does not change the account or groups.
use std::io;
use std::ptr::null;
use windows_sys::Win32::System::Threading::*;

#[derive(Debug, thiserror::Error)]
#[error("{}", crate::clashrs_sidecar::RESTRICTED_SIDECAR_FAILURE)]
struct RestrictedLaunchFailed;

pub(crate) fn refused(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|e| e.is::<RestrictedLaunchFailed>())
}

pub(crate) enum ChildToken {
    Caller,
    #[cfg(feature = "restricted-sidecar")]
    Restricted(std::os::windows::io::OwnedHandle),
}

impl ChildToken {
    pub(crate) fn sidecar() -> io::Result<Self> {
        #[cfg(feature = "restricted-sidecar")]
        {
            restricted::derive().map(Self::Restricted)
        }
        #[cfg(not(feature = "restricted-sidecar"))]
        {
            Ok(Self::Caller)
        }
    }

    /// # Safety
    /// Application, command and optional directory must be NUL-terminated.
    /// Keep the attribute list, its backing data and all inherited handles
    /// alive through this call. On success the caller owns both handles.
    pub(crate) unsafe fn create(
        self,
        app: &[u16],
        command: &mut [u16],
        directory: Option<&[u16]>,
        flags: PROCESS_CREATION_FLAGS,
        startup: &STARTUPINFOEXW,
        info: &mut PROCESS_INFORMATION,
    ) -> io::Result<()> {
        let cwd = directory.map_or(null(), |d| d.as_ptr());
        match self {
            Self::Caller => {
                if unsafe {
                    CreateProcessW(
                        app.as_ptr(),
                        command.as_mut_ptr(),
                        null(),
                        null(),
                        1,
                        flags,
                        null(),
                        cwd,
                        &startup.StartupInfo,
                        info,
                    )
                } == 0
                {
                    return Err(super::failure("helper creation failed"));
                }
            }
            #[cfg(feature = "restricted-sidecar")]
            Self::Restricted(token) => {
                use std::os::windows::io::AsRawHandle;
                if unsafe {
                    CreateProcessAsUserW(
                        token.as_raw_handle(),
                        app.as_ptr(),
                        command.as_mut_ptr(),
                        null(),
                        null(),
                        1,
                        flags,
                        null(),
                        cwd,
                        &startup.StartupInfo,
                        info,
                    )
                } == 0
                {
                    return Err(io::Error::other(RestrictedLaunchFailed));
                }
            }
        }
        Ok(())
    }
}

#[cfg(feature = "restricted-sidecar")]
mod restricted {
    use super::*;
    use std::mem::{offset_of, size_of};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Foundation::{HANDLE, LUID},
        Security::*,
    };

    fn denied() -> io::Error {
        io::Error::other(RestrictedLaunchFailed)
    }

    pub(super) fn open(process: HANDLE, rights: TOKEN_ACCESS_MASK) -> io::Result<OwnedHandle> {
        let mut handle = null_mut();
        // SAFETY: process denotes a live process and success transfers a fresh handle.
        unsafe {
            if OpenProcessToken(process, rights, &mut handle) == 0 {
                return Err(denied());
            }
            Ok(OwnedHandle::from_raw_handle(handle))
        }
    }

    pub(super) fn derive() -> io::Result<OwnedHandle> {
        // No adjust rights, no thread token, and no change to the source.
        let source = open(
            unsafe { GetCurrentProcess() },
            TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY,
        )?;
        let mut handle = null_mut();
        // SAFETY: source stays alive; no SID or privilege arrays are passed.
        let token = unsafe {
            if CreateRestrictedToken(
                source.as_raw_handle(),
                DISABLE_MAX_PRIVILEGE,
                0,
                null(),
                0,
                null(),
                0,
                null(),
                &mut handle,
            ) == 0
            {
                return Err(denied());
            }
            OwnedHandle::from_raw_handle(handle)
        };
        verify(&token)?;
        Ok(token)
    }

    // The maximum acceptable result fits in the ABI's single-entry struct.
    // Reject surplus privileges even if their enabled flag is currently off.
    pub(super) fn permitted(list: &TOKEN_PRIVILEGES, used: u32, allowed: LUID) -> bool {
        match list.PrivilegeCount {
            0 => used as usize == offset_of!(TOKEN_PRIVILEGES, Privileges),
            1 => {
                used as usize == size_of::<TOKEN_PRIVILEGES>()
                    && list.Privileges[0].Luid.LowPart == allowed.LowPart
                    && list.Privileges[0].Luid.HighPart == allowed.HighPart
            }
            _ => false,
        }
    }

    pub(super) fn verify(token: &OwnedHandle) -> io::Result<()> {
        let mut kind: TOKEN_TYPE = 0;
        let mut used = 0;
        let mut allowed = LUID::default();
        let mut list = TOKEN_PRIVILEGES::default();
        // SAFETY: writable fixed-size output objects match their information classes.
        // A larger privilege list produces insufficient buffer and is refused.
        unsafe {
            if GetTokenInformation(
                token.as_raw_handle(),
                TokenType,
                std::ptr::from_mut(&mut kind).cast(),
                size_of::<TOKEN_TYPE>() as u32,
                &mut used,
            ) == 0
                || used as usize != size_of::<TOKEN_TYPE>()
                || kind != TokenPrimary
                || LookupPrivilegeValueW(null(), SE_CHANGE_NOTIFY_NAME, &mut allowed) == 0
                || GetTokenInformation(
                    token.as_raw_handle(),
                    TokenPrivileges,
                    std::ptr::from_mut(&mut list).cast(),
                    size_of::<TOKEN_PRIVILEGES>() as u32,
                    &mut used,
                ) == 0
                || !permitted(&list, used, allowed)
            {
                return Err(denied());
            }
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "restricted-sidecar"))]
pub(crate) mod tests;
