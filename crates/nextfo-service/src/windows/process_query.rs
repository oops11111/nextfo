//! Let the interactive pipe client verify this service process before hello.
//! Only the own-process service and its verified, service-specific primary token.
use std::{io, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::CloseHandle,
    Security::{
        EqualSid, GetTokenInformation, IsWellKnownSid, LookupAccountNameW, TokenGroups, TokenUser,
        WinLocalSystemSid, SID_AND_ATTRIBUTES, TOKEN_GROUPS, TOKEN_QUERY, TOKEN_USER,
    },
    Storage::FileSystem::{READ_CONTROL, WRITE_DAC},
    System::Threading::OpenProcessToken,
};
use windows_sys::Win32::{
    Foundation::{LocalFree, HANDLE},
    Security::{
        AddAccessAllowedAceEx,
        Authorization::{GetSecurityInfo, SetSecurityInfo, SE_KERNEL_OBJECT},
        CreateWellKnownSid, IsValidAcl, WinInteractiveSid, ACL, DACL_SECURITY_INFORMATION,
    },
    System::Threading::{GetCurrentProcess, PROCESS_QUERY_LIMITED_INFORMATION},
};

struct Token(HANDLE);
impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: unique handle returned by OpenProcessToken.
        unsafe {
            CloseHandle(self.0);
        }
    }
}
fn open_self_token(access: u32) -> io::Result<Token> {
    let mut token = null_mut();
    // SAFETY: current process and writable output, no external handles.
    if unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Token(token))
}
fn token_info(token: &Token, class: i32) -> io::Result<(Vec<usize>, usize)> {
    let mut data = vec![0usize; 8192];
    let cap = std::mem::size_of_val(&data[..]);
    let mut used = 0;
    // SAFETY: word aligned storage with capacity supplied in bytes. Fail closed
    // for oversized results, and never expose token data outside this process.
    if unsafe {
        GetTokenInformation(
            token.0,
            class,
            data.as_mut_ptr().cast(),
            cap as u32,
            &mut used,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if used as usize > cap {
        return Err(invalid());
    }
    Ok((data, used as usize))
}
fn group_count_fits(count: usize, len: usize) -> bool {
    let offset = std::mem::offset_of!(TOKEN_GROUPS, Groups);
    count > 0 && count <= len.saturating_sub(offset) / std::mem::size_of::<SID_AND_ATTRIBUTES>()
}
fn verify_service_token(token: &Token) -> io::Result<()> {
    let (user, n) = token_info(token, TokenUser)?;
    if n < std::mem::size_of::<TOKEN_USER>() {
        return Err(invalid());
    }
    // SAFETY: successful TokenUser output, aligned and retained during SID check.
    if unsafe {
        IsWellKnownSid(
            (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid,
            WinLocalSystemSid,
        )
    } == 0
    {
        return Err(invalid());
    }
    let account: Vec<u16> = format!("NT SERVICE\\{}", crate::SERVICE_NAME)
        .encode_utf16()
        .chain([0])
        .collect();
    let mut sid = [0u32; 17];
    let mut domain = [0u16; 256];
    let mut n_sid = std::mem::size_of_val(&sid) as u32;
    let mut n_domain = domain.len() as u32;
    let mut kind = 0;
    // SAFETY: local lookup of the fixed virtual account. No supplied account input.
    if unsafe {
        LookupAccountNameW(
            std::ptr::null(),
            account.as_ptr(),
            sid.as_mut_ptr().cast(),
            &mut n_sid,
            domain.as_mut_ptr(),
            &mut n_domain,
            &mut kind,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let (data, len) = token_info(token, TokenGroups)?;
    if len < std::mem::size_of::<TOKEN_GROUPS>() {
        return Err(invalid());
    }
    let header = data.as_ptr().cast::<TOKEN_GROUPS>();
    // SAFETY: validated header, count checked against bytes actually returned.
    let count = unsafe { (*header).GroupCount } as usize;
    if !group_count_fits(count, len) {
        return Err(invalid());
    }
    let groups = unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!((*header).Groups).cast::<SID_AND_ATTRIBUTES>(),
            count,
        )
    };
    // Only the SCM-created own-process service token with our explicit service
    // SID qualifies. A generic SYSTEM token or a deny-only group never does.
    const DENY_ONLY: u32 = 0x10;
    if groups.iter().any(|g| {
        g.Attributes & DENY_ONLY==0 && !g.Sid.is_null() &&
 // SAFETY: SIDs from a successful token query and local lookup, both retained.
 unsafe{EqualSid(g.Sid,sid.as_mut_ptr().cast())}!=0
    }) {
        Ok(())
    } else {
        Err(invalid())
    }
}
#[derive(Clone, Copy)]
enum Target {
    Process,
    ServiceToken,
}
impl Target {
    fn mask(self) -> u32 {
        match self {
            Self::Process => PROCESS_QUERY_LIMITED_INFORMATION,
            Self::ServiceToken => TOKEN_QUERY,
        }
    }
}

struct Descriptor(HANDLE);
impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: owned GetSecurityInfo result, freed once after the ACL copy.
        unsafe {
            LocalFree(self.0);
        }
    }
}
fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
fn checked(code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}
/// A four-byte aligned ACL. Preserve existing ACE order (including denies).
/// Only merge into a private copy, never into the borrowed descriptor.
unsafe fn append(old: *const ACL, target: Target) -> io::Result<Vec<u32>> {
    let len = usize::from(unsafe { (*old).AclSize });
    let size = u16::try_from(len + 80).map_err(|_| invalid())?;
    let mut storage = vec![0u32; usize::from(size).div_ceil(4)];
    let acl = storage.as_mut_ptr().cast::<ACL>();
    let mut sid = [0u32; 17];
    let mut bytes = std::mem::size_of_val(&sid) as u32;
    // SAFETY: caller supplies an ACL inside a live, validated descriptor.
    // Both buffers are DWORD-aligned, and the SID length is in bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(old.cast::<u8>(), acl.cast::<u8>(), len);
        (*acl).AclSize = size;
        if CreateWellKnownSid(
            WinInteractiveSid,
            null_mut(),
            sid.as_mut_ptr().cast(),
            &mut bytes,
        ) == 0
            || AddAccessAllowedAceEx(
                acl,
                (*old).AclRevision.into(),
                0,
                target.mask(),
                sid.as_mut_ptr().cast(),
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if IsValidAcl(acl) == 0 {
            return Err(invalid());
        }
    }
    Ok(storage)
}
fn current(handle: HANDLE) -> io::Result<DescriptorAcl> {
    let mut old = null_mut();
    let mut sd = null_mut();
    // SAFETY: live handle owned by the caller and writable outputs.
    checked(unsafe {
        GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut old,
            null_mut(),
            &mut sd,
        )
    })?;
    let owner = Descriptor(sd);
    // SAFETY: returned ACL belongs to owner, which is retained below.
    if old.is_null() || unsafe { IsValidAcl(old) } == 0 {
        return Err(invalid());
    }
    Ok(DescriptorAcl { _owner: owner, old })
}
struct DescriptorAcl {
    _owner: Descriptor,
    old: *mut ACL,
}
fn grant(handle: HANDLE, target: Target) -> io::Result<()> {
    let original = current(handle)?;
    // SAFETY: the ACL is validated and owned by original.
    let updated = unsafe { append(original.old, target) }?;
    // SAFETY: only the selected kernel object DACL, containing the original ACEs plus one.
    checked(unsafe {
        SetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            updated.as_ptr().cast(),
            null_mut(),
        )
    })
}
pub(super) fn allow_verification() -> io::Result<()> {
    // SAFETY: pseudo-handle to the calling process only.
    let process = grant(unsafe { GetCurrentProcess() }, Target::Process);
    crate::startup_trace::mark(crate::startup_trace::Stage::ProcessRights, process.is_ok());
    process?;
    let token = open_self_token(TOKEN_QUERY | READ_CONTROL | WRITE_DAC)?;
    verify_service_token(&token)?;
    grant(token.0, Target::ServiceToken)
}
#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::{GetAce, IsWellKnownSid, ACCESS_ALLOWED_ACE};
    #[test]
    fn appends_only_limited_interactive_query_without_applying_it() {
        let original = current(unsafe { GetCurrentProcess() }).unwrap();
        for (target, expected) in [(Target::Process, 0x1000), (Target::ServiceToken, 0x0008)] {
            // SAFETY: compare valid ACLs while both allocations are live.
            unsafe {
                let old = &*original.old;
                let copy = append(original.old, target).unwrap();
                let acl = copy.as_ptr().cast::<ACL>();
                assert_eq!((*acl).AceCount, old.AceCount + 1);
                let ace = |a: *const ACL, i: u16| {
                    let mut p = null_mut();
                    assert_ne!(GetAce(a, i.into(), &mut p), 0);
                    p.cast::<ACCESS_ALLOWED_ACE>()
                };
                for i in 0..old.AceCount {
                    let bytes = |p: *const ACCESS_ALLOWED_ACE| {
                        std::slice::from_raw_parts(p.cast::<u8>(), (*p).Header.AceSize.into())
                    };
                    assert_eq!(bytes(ace(old, i)), bytes(ace(acl, i)));
                }
                let a = ace(acl, old.AceCount);
                assert_eq!((*a).Header.AceType, 0);
                assert_eq!((*a).Header.AceFlags, 0);
                assert_eq!((*a).Mask, expected);
                assert_ne!(
                    IsWellKnownSid(
                        std::ptr::addr_of_mut!((*a).SidStart).cast(),
                        WinInteractiveSid
                    ),
                    0
                );
            }
        }
    }
    #[test]
    fn broken_group_lengths_are_rejected() {
        let len = std::mem::size_of::<TOKEN_GROUPS>();
        assert!(!group_count_fits(0, len));
        assert!(!group_count_fits(1, len - 1));
        assert!(!group_count_fits(usize::MAX, len));
        assert!(group_count_fits(1, len));
    }
    #[test]
    fn normal_test_process_cannot_qualify_as_guard() {
        let t = open_self_token(TOKEN_QUERY).unwrap();
        assert!(verify_service_token(&t).is_err());
    }
}
