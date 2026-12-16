//! Descriptor equivalence on the pinned object. The general ObjectFacts
//! projection omits deny, inherit-only and other ACEs, so it cannot prove
//! an exact match. Inspect all ACE bytes against the parsed reset template.
use super::*;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::GetSecurityInfo;
use windows_sys::Win32::Security::{
    EqualSid, GetAce, GetSecurityDescriptorControl, IsValidAcl, IsValidSecurityDescriptor,
    IsValidSid, IsWellKnownSid, WinLocalSystemSid, ACE_HEADER, INHERITED_ACE, PSECURITY_DESCRIPTOR,
    SE_DACL_PROTECTED,
};

struct LocalSd(PSECURITY_DESCRIPTOR);
impl Drop for LocalSd {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: GetSecurityInfo allocated the descriptor with LocalAlloc.
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}

struct Parts {
    owner: PSID,
    dacl: *mut ACL,
    protected: bool,
}

// The caller keeps the parsed target or LocalSd alive throughout inspection.
unsafe fn parts(sd: PSECURITY_DESCRIPTOR) -> io::Result<Parts> {
    let mut owner = std::ptr::null_mut();
    let mut dacl = std::ptr::null_mut();
    let (mut control, mut revision, mut present, mut defaulted) = (0, 0, 0, 0);
    // SAFETY: sd belongs to a live descriptor returned by the OS.
    unsafe {
        if sd.is_null()
            || IsValidSecurityDescriptor(sd) == 0
            || GetSecurityDescriptorControl(sd, &mut control, &mut revision) == 0
            || GetSecurityDescriptorOwner(sd, &mut owner, &mut defaulted) == 0
            || GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted) == 0
            || owner.is_null()
            || IsValidSid(owner) == 0
            || (!dacl.is_null() && IsValidAcl(dacl) == 0)
        {
            return Err(io::Error::other("invalid ACL descriptor"));
        }
    }
    if present == 0 {
        dacl = std::ptr::null_mut();
    }
    Ok(Parts {
        owner,
        dacl,
        protected: control & SE_DACL_PROTECTED != 0,
    })
}

impl Parts {
    fn ace(&self, index: u32) -> io::Result<&[u8]> {
        let mut ace = std::ptr::null_mut();
        // SAFETY: validated ACL, the descriptor is retained by our caller.
        // GetAce provides a complete ACE starting with its fixed header.
        unsafe {
            if GetAce(self.dacl, index, &mut ace) == 0 || ace.is_null() {
                return Err(io::Error::other("unreadable ACE"));
            }
            let len = (*ace.cast::<ACE_HEADER>()).AceSize as usize;
            if len < std::mem::size_of::<ACE_HEADER>() {
                return Err(io::Error::other("short ACE"));
            }
            Ok(std::slice::from_raw_parts(ace.cast(), len))
        }
    }
}

// SAFETY: actual is from a live descriptor held by the caller.
unsafe fn matches_target(
    actual: PSECURITY_DESCRIPTOR,
    expected: &SecurityDescriptor,
    managed: bool,
) -> io::Result<bool> {
    // SAFETY: both descriptors are live for this comparison.
    let (a, b) = unsafe { (parts(actual)?, parts(expected.as_ptr())?) };
    if a.dacl.is_null() || b.dacl.is_null() || (managed && !a.protected) {
        return Ok(false);
    }
    // SAFETY: valid non-null SIDs and ACLs from parts above.
    unsafe {
        if (*a.dacl).AceCount != 2
            || (*b.dacl).AceCount != 2
            || (EqualSid(a.owner, b.owner) == 0
                && (managed || IsWellKnownSid(a.owner, WinLocalSystemSid) == 0))
        {
            return Ok(false);
        }
    }
    // Data below a verified parent may have inherited these same two
    // grants. Only the inherited marker can differ; masks, propagation,
    // SID, ACE type and length must all agree. No extra ACEs are permitted.
    let same = |actual: &[u8], target: &[u8]| {
        actual == target
            || (!managed
                && !a.protected
                && actual[1] == target[1] | INHERITED_ACE as u8
                && actual[0] == target[0]
                && actual[2..] == target[2..])
    };
    let (a0, a1, b0, b1) = (a.ace(0)?, a.ace(1)?, b.ace(0)?, b.ace(1)?);
    Ok((same(a0, b0) && same(a1, b1)) || (same(a1, b0) && same(a0, b1)))
}

pub(super) fn is_already_secured(pin: &Pin, target: &SecurityDescriptor) -> io::Result<bool> {
    pin.validate()?;
    let mut sd = std::ptr::null_mut();
    count(Counter::AclCheck);
    // SAFETY: handle includes READ_CONTROL. Only the descriptor is requested.
    let rc = unsafe {
        GetSecurityInfo(
            pin.handle.0,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    let sd = LocalSd(sd);
    if rc != 0 {
        return Err(io::Error::from_raw_os_error(rc as i32));
    }
    // SAFETY: LocalSd owns the result through the comparison.
    let result = unsafe { matches_target(sd.0, target, pin.managed) }?;
    pin.validate()?;
    Ok(result)
}

pub(super) fn reset(pin: &Pin, target: &SecurityDescriptor) -> io::Result<()> {
    pin.validate()?;
    // SAFETY: target is owned by this startup pass.
    let desired = unsafe { parts(target.as_ptr()) }?;
    if !pin.managed || !desired.protected || desired.dacl.is_null() {
        return Err(io::Error::other("invalid reset target"));
    }
    count(Counter::AclWrite);
    // SAFETY: the pinned handle includes WRITE_DAC and WRITE_OWNER. The
    // template outlives SetSecurityInfo and is never taken from the object.
    let rc = unsafe {
        SetSecurityInfo(
            pin.handle.0,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION
                | DACL_SECURITY_INFORMATION
                | PROTECTED_DACL_SECURITY_INFORMATION,
            desired.owner,
            std::ptr::null_mut(),
            desired.dacl,
            std::ptr::null(),
        )
    };
    if rc != 0 {
        return Err(io::Error::from_raw_os_error(rc as i32));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn matches(sddl: &str, dir: bool, managed: bool) -> bool {
        let sd = SecurityDescriptor::from_sddl(sddl).unwrap();
        let target =
            SecurityDescriptor::from_sddl(if dir { RESET_DIR_SDDL } else { RESET_FILE_SDDL })
                .unwrap();
        // SAFETY: both descriptors are owned by this function.
        unsafe { matches_target(sd.as_ptr(), &target, managed) }.unwrap()
    }
    #[test]
    fn exact_owner_protection_flags_access_and_trustees() {
        assert!(matches(RESET_DIR_SDDL, true, true));
        assert!(matches(RESET_FILE_SDDL, false, true));
        assert!(matches(
            "O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)",
            true,
            true
        ));
        for sddl in [
            RESET_FILE_SDDL,
            "O:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)",
            "O:BAD:(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)",
            "O:BAD:P(A;OI;FA;;;SY)(A;OICI;FA;;;BA)",
            "O:BAD:P(A;OICI;FR;;;SY)(A;OICI;FA;;;BA)",
            "O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;BA)",
            "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;FR;;;WD)",
            "O:BAD:P(D;;FR;;;WD)(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)",
            "O:BAD:P(A;OICIIO;FA;;;SY)(A;OICI;FA;;;BA)",
        ] {
            assert!(!matches(sddl, true, true), "{sddl}");
        }
    }
    #[test]
    fn inherited_data_requires_both_grants_and_trusted_owner() {
        let data = "O:SYD:AI(A;ID;FA;;;SY)(A;ID;FA;;;BA)";
        assert!(matches(data, false, false));
        assert!(!matches(data, false, true));
        assert!(!matches(
            "O:BUD:AI(A;ID;FA;;;SY)(A;ID;FA;;;BA)",
            false,
            false
        ));
        assert!(!matches("O:SYD:P(A;;FA;;;SY)", false, false));
    }
}
