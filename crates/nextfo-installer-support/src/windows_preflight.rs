use std::mem::{align_of, size_of};

use windows_service::service::{Service, ServiceAccess};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_sys::Win32::System::Services::{QueryServiceConfigW, QUERY_SERVICE_CONFIGW};

use crate::config_profile::{equals_multi_sz, equals_wide_z, matches_fixed_profile, ProfileFields};
use crate::config_profile::{EXPECTED_ACCOUNT, EXPECTED_DEPENDENCIES};
use crate::{PreflightRefusal, StoredServiceConfigMatches};

const SERVICE_NAME: &str = "NextfoGuard";
const QUERY_BUFFER_BYTES: usize = 8192;
const SENTINEL: u64 = 0xA5A5_A5A5_A5A5_A5A5;

pub(super) fn stored_config_matches() -> Result<StoredServiceConfigMatches, PreflightRefusal> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|_| PreflightRefusal::Unavailable)?;
    let service = manager
        .open_service(SERVICE_NAME, ServiceAccess::QUERY_CONFIG)
        .map_err(|_| PreflightRefusal::Unavailable)?;

    let fields = read_profile_fields(&service)?;
    matches_fixed_profile(fields)?;

    Ok(StoredServiceConfigMatches { _sealed: () })
}

pub(super) fn read_profile_fields(service: &Service) -> Result<ProfileFields, PreflightRefusal> {
    let mut buffer = vec![SENTINEL; QUERY_BUFFER_BYTES / size_of::<u64>()];
    let raw = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    let mut needed = 0u32;
    // SAFETY: `buffer` is 8-byte aligned, sized to the fixed bounded query
    // capacity, and remains alive and writable for the synchronous API call.
    let success = unsafe {
        QueryServiceConfigW(
            service.raw_handle(),
            raw,
            QUERY_BUFFER_BYTES as u32,
            &mut needed,
        )
    };
    if success == 0 {
        return Err(PreflightRefusal::Unavailable);
    }
    if (raw as usize) & (align_of::<QUERY_SERVICE_CONFIGW>() - 1) != 0 {
        return Err(PreflightRefusal::MalformedConfiguration);
    }

    // SAFETY: On success the API filled a QUERY_SERVICE_CONFIGW at the start
    // of the aligned output buffer. Pointer fields are only converted to
    // integers here; their targets are separately range-checked before reads.
    let config = unsafe { &*raw };
    let bytes =
        unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), QUERY_BUFFER_BYTES) };
    let payload = bytes
        .get(size_of::<QUERY_SERVICE_CONFIGW>()..)
        .ok_or(PreflightRefusal::MalformedConfiguration)?;
    let base = payload.as_ptr() as usize;
    Ok(ProfileFields {
        service_type: config.dwServiceType,
        start_type: config.dwStartType,
        error_control: config.dwErrorControl,
        account_matches: equals_wide_z(
            payload,
            base,
            config.lpServiceStartName as usize,
            EXPECTED_ACCOUNT,
        )?,
        dependencies_match: equals_multi_sz(
            payload,
            base,
            config.lpDependencies as usize,
            EXPECTED_DEPENDENCIES,
        )?,
    })
}
