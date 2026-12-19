use super::restricted::*;
use std::mem::{offset_of, size_of};
use windows_sys::Win32::{Foundation::LUID, Security::*};

#[test]
fn allows_only_a_complete_empty_or_traverse_only_privilege_set() {
    let allowed = LUID {
        LowPart: 7,
        HighPart: 0,
    };
    let header = offset_of!(TOKEN_PRIVILEGES, Privileges) as u32;
    let one = size_of::<TOKEN_PRIVILEGES>() as u32;
    let mut list = TOKEN_PRIVILEGES::default();
    assert!(permitted(&list, header, allowed));
    assert!(!permitted(&list, header - 1, allowed));
    list.PrivilegeCount = 1;
    list.Privileges[0].Luid = allowed;
    assert!(permitted(&list, one, allowed));
    assert!(!permitted(&list, one - 1, allowed));
    list.Privileges[0].Luid.HighPart = 1;
    assert!(!permitted(&list, one, allowed));
    list.Privileges[0].Luid.HighPart = 0;
    list.Privileges[0].Luid.LowPart = 8;
    assert!(!permitted(&list, one, allowed));
    list.Privileges[0].Luid = allowed;
    list.PrivilegeCount = 2;
    assert!(!permitted(&list, one, allowed));
}

use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::HANDLE,
    System::{JobObjects::IsProcessInJob, Threading::*},
};

pub(crate) fn parent_privileges() -> Vec<u32> {
    // SAFETY: read-only query into an aligned, bounded output. Tests compare
    // the raw bytes in memory without disclosing the parent's privileges.
    let mut words = vec![0u32; 1024];
    let mut used = 0;
    unsafe {
        let token = open(GetCurrentProcess(), TOKEN_QUERY).unwrap();
        assert_ne!(
            GetTokenInformation(
                token.as_raw_handle(),
                TokenPrivileges,
                words.as_mut_ptr().cast(),
                std::mem::size_of_val(words.as_slice()) as u32,
                &mut used
            ),
            0
        );
    }
    words.truncate((used as usize).div_ceil(4));
    words
}

pub(crate) fn assert_restricted(process: HANDLE) {
    let token = open(process, TOKEN_QUERY).unwrap();
    verify(&token).unwrap();
}

#[test]
#[ignore = "explicit synthetic token check; no system configuration"]
fn native_token_derivation() {
    let before = parent_privileges();
    let candidate = derive().unwrap();
    verify(&candidate).unwrap();
    assert!(before == parent_privileges());
}

#[test]
#[ignore = "explicit version flags on this test executable only"]
fn native_token_version_probe() {
    let before = parent_privileges();
    let exe = std::env::current_exe().unwrap();
    for flag in ["-v", "--version"] {
        let mut observed = 0;
        let _ = super::super::probe_observed(
            &exe,
            &[flag],
            Instant::now() + Duration::from_secs(5),
            &mut |child, job| {
                assert_restricted(child);
                let mut member = 0;
                // SAFETY: owned live handles provided by the test observer.
                assert_ne!(unsafe { IsProcessInJob(child, job, &mut member) }, 0);
                assert_ne!(member, 0);
                observed += 1;
            },
        )
        .unwrap();
        assert_eq!(observed, 1);
        assert!(before == parent_privileges());
    }
}

#[test]
fn invalid_handles_refuse_inspection_without_os_text() {
    let not_a_token: OwnedHandle = std::fs::File::open(std::env::current_exe().unwrap())
        .unwrap()
        .into();
    for err in [
        open(not_a_token.as_raw_handle(), TOKEN_QUERY).unwrap_err(),
        verify(&not_a_token).unwrap_err(),
    ] {
        assert!(super::refused(&err));
        assert_eq!(
            err.to_string(),
            crate::clashrs_sidecar::RESTRICTED_SIDECAR_FAILURE
        );
    }
}
