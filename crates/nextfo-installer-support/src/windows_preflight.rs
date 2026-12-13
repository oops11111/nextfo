use std::mem::{align_of, size_of};

use windows_service::service::{Service, ServiceAccess};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_sys::Win32::Foundation::{GetLastError, ERROR_INSUFFICIENT_BUFFER};
use windows_sys::Win32::System::Services::{
    QueryServiceConfig2W, QueryServiceConfigW, QUERY_SERVICE_CONFIGW,
    SERVICE_CONFIG_DELAYED_AUTO_START_INFO, SERVICE_DELAYED_AUTO_START_INFO,
};

#[cfg(feature = "i2-image-stage")]
use nextfo_payload_manifest_contract::journal::JournalScope;
#[cfg(feature = "i2-image-stage")]
use nextfo_payload_manifest_contract::protected_storage::{
    bind_old_service_image, BoundOldServiceImage, StageImageFailureKind, StagedServiceImage,
};
#[cfg(feature = "i2-image-stage")]
use nextfo_payload_manifest_contract::Manifest;

use crate::config_profile::{account_name_matches, EXPECTED_DEPENDENCIES};
use crate::config_profile::{copy_wide_z, equals_multi_sz, matches_fixed_profile, ProfileFields};
#[cfg(feature = "i2-image-stage")]
use crate::OldImageCommandRefusal;
use crate::{PreflightRefusal, StoredServiceConfigMatches};

const SERVICE_NAME: &str = "NextfoGuard";
const QUERY_BUFFER_BYTES: usize = 8192;
/// Hard cap for the QueryServiceConfigW retry buffer (I-19): a stored
/// configuration larger than this is refused, never chased unboundedly.
const MAX_QUERY_BUFFER_BYTES: usize = 65_536;

/// Next query buffer size after an insufficient-buffer reply, or `None`
/// to refuse. Pure so the bound is testable without SCM.
fn query_buffer_retry_size(needed: u32, current: usize) -> Option<usize> {
    let needed = usize::try_from(needed).ok()?;
    (needed > current && needed <= MAX_QUERY_BUFFER_BYTES).then_some(needed)
}
const MAX_BINARY_PATH_UTF16_UNITS: usize = 4096;
const SENTINEL: u64 = 0xA5A5_A5A5_A5A5_A5A5;

#[cfg(feature = "i2-image-stage")]
pub(super) struct ServiceConfigSnapshot {
    pub profile: ProfileFields,
    pub binary_path: Vec<u16>,
}

/// Opaque read-only observation retaining both the fixed SCM service handle
/// and the old installed file/ancestry handles. It does not authorize a stop,
/// switch, or start operation.
#[cfg(feature = "i2-image-stage")]
pub struct RetainedOldServiceImageCommand<'journal> {
    _manager: ServiceManager,
    _service: Service,
    old_image: BoundOldServiceImage<'journal>,
}

#[cfg(feature = "i2-image-stage")]
impl RetainedOldServiceImageCommand<'_> {
    pub fn sha256(&self) -> &[u8; 32] {
        self.old_image.sha256()
    }

    pub fn length(&self) -> u64 {
        self.old_image.length()
    }
}

/// Query the fixed service and compare its stored command to the old image
/// derived from the same live candidate journal. The full command and path are
/// never returned or logged; only an opaque owner with fixed identity accessors
/// is returned on a match.
#[cfg(feature = "i2-image-stage")]
pub fn observe_old_service_image_command<'journal>(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    candidate: &StagedServiceImage<'journal>,
) -> Result<RetainedOldServiceImageCommand<'journal>, OldImageCommandRefusal> {
    let old_image =
        bind_old_service_image(manifest, scope, candidate).map_err(|error| match error.kind {
            StageImageFailureKind::Cancelled => OldImageCommandRefusal::Cancelled,
            StageImageFailureKind::Busy => OldImageCommandRefusal::Busy,
            _ => OldImageCommandRefusal::OldImageMismatch,
        })?;

    if candidate.cancellation_requested() {
        return Err(OldImageCommandRefusal::Cancelled);
    }
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|_| OldImageCommandRefusal::ServiceUnavailable)?;
    // Read-only observation (I-15): the retained handle is never used for
    // a mutating operation, so it carries no CHANGE_CONFIG/STOP rights.
    // The barrier/switch paths open their own handles with the rights
    // their journaled operations require.
    let service = manager
        .open_service(
            SERVICE_NAME,
            ServiceAccess::QUERY_CONFIG | ServiceAccess::QUERY_STATUS,
        )
        .map_err(|_| OldImageCommandRefusal::ServiceUnavailable)?;
    let snapshot = read_service_config_snapshot(&service).map_err(|error| match error {
        PreflightRefusal::MalformedConfiguration => OldImageCommandRefusal::MalformedConfiguration,
        PreflightRefusal::UnsupportedPlatform
        | PreflightRefusal::Unavailable
        | PreflightRefusal::ConfigurationMismatch => OldImageCommandRefusal::ServiceUnavailable,
    })?;
    classify_old_image_command_snapshot(
        candidate.cancellation_requested(),
        matches_fixed_profile(snapshot.profile),
        Some(&snapshot.binary_path),
        |command| old_image.matches_registered_service_command(command),
    )?;
    Ok(RetainedOldServiceImageCommand {
        _manager: manager,
        _service: service,
        old_image,
    })
}

#[cfg(feature = "i2-image-stage")]
fn classify_old_image_command_snapshot(
    cancelled: bool,
    profile: Result<(), PreflightRefusal>,
    command: Option<&[u16]>,
    matches_expected: impl FnOnce(&[u16]) -> bool,
) -> Result<(), OldImageCommandRefusal> {
    if cancelled {
        return Err(OldImageCommandRefusal::Cancelled);
    }
    profile.map_err(|_| OldImageCommandRefusal::ConfigurationMismatch)?;
    let command = command.ok_or(OldImageCommandRefusal::MalformedConfiguration)?;
    if !matches_expected(command) {
        return Err(OldImageCommandRefusal::CommandMismatch);
    }
    Ok(())
}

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
    query_service_config(service, false).map(|(profile, _)| profile)
}

#[cfg(feature = "i2-image-stage")]
pub(super) fn read_service_config_snapshot(
    service: &Service,
) -> Result<ServiceConfigSnapshot, PreflightRefusal> {
    let (profile, binary_path) = query_service_config(service, true)?;
    Ok(ServiceConfigSnapshot {
        profile,
        binary_path: binary_path.ok_or(PreflightRefusal::MalformedConfiguration)?,
    })
}

fn query_service_config(
    service: &Service,
    include_binary_path: bool,
) -> Result<(ProfileFields, Option<Vec<u16>>), PreflightRefusal> {
    // Bounded retry (I-19): the fixed 8 KiB buffer refuses real stored
    // configurations with long dependency lists; grow once to the SCM-
    // reported size, capped, instead of refusing outright.
    let mut capacity = QUERY_BUFFER_BYTES;
    let (buffer, config_len) = loop {
        let mut buffer = vec![SENTINEL; capacity.div_ceil(size_of::<u64>())];
        let raw = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        let mut needed = 0u32;
        // SAFETY: `buffer` is 8-byte aligned, sized to the bounded query
        // capacity, and remains alive and writable for the synchronous call.
        let success =
            unsafe { QueryServiceConfigW(service.raw_handle(), raw, capacity as u32, &mut needed) };
        if success != 0 {
            break (buffer, capacity);
        }
        // SAFETY: reads this thread's last-error from the call above.
        let error = unsafe { GetLastError() };
        if error != ERROR_INSUFFICIENT_BUFFER {
            return Err(PreflightRefusal::Unavailable);
        }
        capacity =
            query_buffer_retry_size(needed, capacity).ok_or(PreflightRefusal::Unavailable)?;
    };
    let raw = buffer.as_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    if (raw as usize) & (align_of::<QUERY_SERVICE_CONFIGW>() - 1) != 0 {
        return Err(PreflightRefusal::MalformedConfiguration);
    }

    // SAFETY: On success the API filled a QUERY_SERVICE_CONFIGW at the start
    // of the aligned output buffer. Pointer fields are only converted to
    // integers here; their targets are separately range-checked before reads.
    let config = unsafe { &*raw };
    let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), config_len) };
    let payload = bytes
        .get(size_of::<QUERY_SERVICE_CONFIGW>()..)
        .ok_or(PreflightRefusal::MalformedConfiguration)?;
    let base = payload.as_ptr() as usize;
    let profile = ProfileFields {
        service_type: config.dwServiceType,
        start_type: config.dwStartType,
        error_control: config.dwErrorControl,
        account_matches: account_name_matches(payload, base, config.lpServiceStartName as usize)?,
        dependencies_match: equals_multi_sz(
            payload,
            base,
            config.lpDependencies as usize,
            EXPECTED_DEPENDENCIES,
        )?,
        delayed_auto_start: query_delayed_auto_start(service)?,
    };
    let binary_path = include_binary_path
        .then(|| {
            copy_wide_z(
                payload,
                base,
                config.lpBinaryPathName as usize,
                MAX_BINARY_PATH_UTF16_UNITS,
            )
        })
        .transpose()?;
    Ok((profile, binary_path))
}

/// Observe the stored delayed-auto-start flag (I-19). Any query failure
/// refuses: an unobserved flag must not read as "not delayed".
fn query_delayed_auto_start(service: &Service) -> Result<bool, PreflightRefusal> {
    let mut info = SERVICE_DELAYED_AUTO_START_INFO {
        fDelayedAutostart: 0,
    };
    let mut needed = 0u32;
    // SAFETY: `info` is a live, correctly sized output struct for the
    // synchronous call; the service handle carries QUERY_CONFIG.
    let success = unsafe {
        QueryServiceConfig2W(
            service.raw_handle(),
            SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
            (&mut info as *mut SERVICE_DELAYED_AUTO_START_INFO).cast::<u8>(),
            size_of::<SERVICE_DELAYED_AUTO_START_INFO>() as u32,
            &mut needed,
        )
    };
    if success == 0 {
        return Err(PreflightRefusal::Unavailable);
    }
    Ok(info.fDelayedAutostart != 0)
}

#[cfg(all(test, feature = "i2-image-stage"))]
mod tests {
    use super::*;
    use crate::config_profile::{EXPECTED_ACCOUNT, EXPECTED_DEPENDENCIES, SERVICE_AUTO_START};

    fn matching_profile() -> ProfileFields {
        ProfileFields {
            service_type: 0x10,
            start_type: SERVICE_AUTO_START,
            error_control: 0x1,
            account_matches: true,
            dependencies_match: true,
            delayed_auto_start: false,
        }
    }

    #[test]
    fn query_buffer_retry_is_bounded_and_grows_once() {
        assert_eq!(query_buffer_retry_size(8192, 8192), None);
        assert_eq!(query_buffer_retry_size(4096, 8192), None);
        assert_eq!(query_buffer_retry_size(16_384, 8192), Some(16_384));
        assert_eq!(
            query_buffer_retry_size(MAX_QUERY_BUFFER_BYTES as u32, 8192),
            Some(MAX_QUERY_BUFFER_BYTES)
        );
        assert_eq!(
            query_buffer_retry_size(MAX_QUERY_BUFFER_BYTES as u32 + 1, 8192),
            None
        );
        assert_eq!(query_buffer_retry_size(u32::MAX, 8192), None);
    }

    #[test]
    fn retained_old_image_command_issues_only_for_full_fixed_match() {
        let command: Vec<u16> =
            r#""C:\Program Files\Nextfo\images\old\nextfo-cli.exe" service run"#
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
        assert_eq!(
            classify_old_image_command_snapshot(false, Ok(()), Some(&command), |observed| observed
                == command),
            Ok(())
        );

        let wrong_command: Vec<u16> =
            r#""C:\Program Files\Nextfo\images\old\nextfo-cli.exe" service run --extra"#
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
        assert_eq!(
            classify_old_image_command_snapshot(false, Ok(()), Some(&wrong_command), |observed| {
                observed == command
            }),
            Err(OldImageCommandRefusal::CommandMismatch)
        );
        assert_eq!(
            classify_old_image_command_snapshot(
                false,
                Err(PreflightRefusal::ConfigurationMismatch),
                Some(&command),
                |_| panic!("command matcher must not run for a profile mismatch")
            ),
            Err(OldImageCommandRefusal::ConfigurationMismatch)
        );
        assert_eq!(
            classify_old_image_command_snapshot(true, Ok(()), Some(&command), |_| panic!(
                "command matcher must not run after cancellation"
            )),
            Err(OldImageCommandRefusal::Cancelled)
        );
        assert_eq!(
            classify_old_image_command_snapshot(false, Ok(()), None, |_| true),
            Err(OldImageCommandRefusal::MalformedConfiguration)
        );

        // Compile-time use also keeps these fixed profile literals attached to
        // the same read-only snapshot policy used by the production adapter.
        assert_eq!(EXPECTED_ACCOUNT, b"LocalSystem");
        assert_eq!(EXPECTED_DEPENDENCIES, b"BFE");
        assert_eq!(matches_fixed_profile(matching_profile()), Ok(()));
    }
}
