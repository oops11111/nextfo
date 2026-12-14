use crate::PreflightRefusal;

const EXPECTED_SERVICE_TYPE: u32 = 0x10; // SERVICE_WIN32_OWN_PROCESS
pub(crate) const SERVICE_AUTO_START: u32 = 0x2;
#[cfg(feature = "i2-start-barrier")]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
pub(crate) const SERVICE_DISABLED: u32 = 0x4;
const EXPECTED_ERROR_CONTROL: u32 = 0x1; // SERVICE_ERROR_NORMAL
pub(crate) const EXPECTED_ACCOUNT: &[u8] = b"LocalSystem";
/// Alternate stored form of the same account. Registration writes
/// `LocalSystem` explicitly; older registrations created with a null
/// account name may read back in either form, so both are accepted and
/// every other account is refused (I-7).
pub(crate) const EXPECTED_ACCOUNT_ALTERNATE: &[u8] = b"NT AUTHORITY\\SYSTEM";

/// Whether the stored service account name is LocalSystem in either of its
/// two stored forms, compared ASCII case-insensitively.
pub(crate) fn account_name_matches(
    payload: &[u8],
    base: usize,
    address: usize,
) -> Result<bool, PreflightRefusal> {
    // An address outside the payload is malformed; a short stored name
    // that cannot hold either form is simply a different account.
    address
        .checked_sub(base)
        .filter(|offset| *offset <= payload.len())
        .ok_or(PreflightRefusal::MalformedConfiguration)?;
    Ok(
        equals_wide_z(payload, base, address, EXPECTED_ACCOUNT) == Ok(true)
            || equals_wide_z(payload, base, address, EXPECTED_ACCOUNT_ALTERNATE) == Ok(true),
    )
}
pub(crate) const EXPECTED_DEPENDENCIES: &[u8] = b"BFE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProfileFields {
    pub service_type: u32,
    pub start_type: u32,
    pub error_control: u32,
    pub account_matches: bool,
    pub dependencies_match: bool,
    /// Stored delayed-auto-start flag (SERVICE_CONFIG_DELAYED_AUTO_START_INFO).
    /// Observed so a delayed service is refused at preflight instead of
    /// silently keeping delayed start after start-mode restore (I-19).
    pub delayed_auto_start: bool,
}

pub(crate) fn matches_fixed_profile(fields: ProfileFields) -> Result<(), PreflightRefusal> {
    matches_fixed_profile_with_start(fields, SERVICE_AUTO_START)
}

pub(crate) fn matches_fixed_profile_with_start(
    fields: ProfileFields,
    expected_start_type: u32,
) -> Result<(), PreflightRefusal> {
    if fields.service_type != EXPECTED_SERVICE_TYPE
        || fields.start_type != expected_start_type
        || fields.error_control != EXPECTED_ERROR_CONTROL
        || !fields.account_matches
        || !fields.dependencies_match
        // Delayed auto-start is part of the fixed profile only when auto
        // start is expected; barrier/recovery reads of a disabled service
        // must not brick on a flag preflight already refused.
        || (expected_start_type == SERVICE_AUTO_START && fields.delayed_auto_start)
    {
        return Err(PreflightRefusal::ConfigurationMismatch);
    }
    Ok(())
}

/// Compare one fixed NUL-terminated UTF-16 literal inside the owned query
/// payload. `base` is the address of the payload, after the native header.
pub(crate) fn equals_wide_z(
    payload: &[u8],
    base: usize,
    address: usize,
    expected: &[u8],
) -> Result<bool, PreflightRefusal> {
    equals_terminated(payload, base, address, expected, 1)
}

/// Compare one fixed MULTI_SZ literal and its double-NUL terminator.
pub(crate) fn equals_multi_sz(
    payload: &[u8],
    base: usize,
    address: usize,
    expected: &[u8],
) -> Result<bool, PreflightRefusal> {
    equals_terminated(payload, base, address, expected, 2)
}

/// Copy one bounded NUL-terminated UTF-16 string from the owned query payload.
/// The returned vector includes its terminating NUL for exact command checks.
pub(crate) fn copy_wide_z(
    payload: &[u8],
    base: usize,
    address: usize,
    max_units: usize,
) -> Result<Vec<u16>, PreflightRefusal> {
    let offset = checked_offset(payload, base, address)?;
    let available_units = (payload.len() - offset) / 2;
    let limit = available_units.min(max_units);
    let mut result = Vec::with_capacity(limit.min(256));
    for index in 0..limit {
        let start = offset + index * 2;
        let unit = u16::from_le_bytes([payload[start], payload[start + 1]]);
        result.push(unit);
        if unit == 0 {
            if result.len() == 1 {
                return Err(PreflightRefusal::MalformedConfiguration);
            }
            if String::from_utf16(&result[..result.len() - 1]).is_err() {
                return Err(PreflightRefusal::MalformedConfiguration);
            }
            return Ok(result);
        }
    }
    Err(PreflightRefusal::MalformedConfiguration)
}

fn equals_terminated(
    payload: &[u8],
    base: usize,
    address: usize,
    expected: &[u8],
    terminators: usize,
) -> Result<bool, PreflightRefusal> {
    let offset = checked_offset(payload, base, address)?;
    let units = expected
        .len()
        .checked_add(terminators)
        .ok_or(PreflightRefusal::MalformedConfiguration)?;
    let byte_count = units
        .checked_mul(2)
        .ok_or(PreflightRefusal::MalformedConfiguration)?;
    let end = offset
        .checked_add(byte_count)
        .ok_or(PreflightRefusal::MalformedConfiguration)?;
    let actual = payload
        .get(offset..end)
        .ok_or(PreflightRefusal::MalformedConfiguration)?;

    for (index, expected_unit) in expected.iter().copied().enumerate() {
        let start = index * 2;
        let unit = u16::from_le_bytes([actual[start], actual[start + 1]]);
        if unit > u8::MAX as u16 || !(unit as u8).eq_ignore_ascii_case(&expected_unit) {
            return Ok(false);
        }
    }
    let terminator_start = expected.len() * 2;
    for index in 0..terminators {
        let start = terminator_start + index * 2;
        if actual[start] != 0 || actual[start + 1] != 0 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn checked_offset(payload: &[u8], base: usize, address: usize) -> Result<usize, PreflightRefusal> {
    if address == 0 || base & 1 != 0 || address & 1 != 0 {
        return Err(PreflightRefusal::MalformedConfiguration);
    }
    let end = base
        .checked_add(payload.len())
        .ok_or(PreflightRefusal::MalformedConfiguration)?;
    if address < base || address >= end {
        return Err(PreflightRefusal::MalformedConfiguration);
    }
    let offset = address - base;
    if offset & 1 != 0 {
        return Err(PreflightRefusal::MalformedConfiguration);
    }
    Ok(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields() -> ProfileFields {
        ProfileFields {
            service_type: EXPECTED_SERVICE_TYPE,
            start_type: SERVICE_AUTO_START,
            error_control: EXPECTED_ERROR_CONTROL,
            account_matches: true,
            dependencies_match: true,
            delayed_auto_start: false,
        }
    }

    #[test]
    fn exact_profile_matches() {
        assert_eq!(matches_fixed_profile(fields()), Ok(()));
    }

    #[test]
    fn every_fixed_profile_field_is_checked_exactly() {
        for bad in [
            ProfileFields {
                service_type: EXPECTED_SERVICE_TYPE | 1,
                ..fields()
            },
            ProfileFields {
                service_type: 0x20,
                ..fields()
            },
            ProfileFields {
                start_type: 3,
                ..fields()
            },
            ProfileFields {
                error_control: 2,
                ..fields()
            },
            ProfileFields {
                account_matches: false,
                ..fields()
            },
            ProfileFields {
                dependencies_match: false,
                ..fields()
            },
            ProfileFields {
                delayed_auto_start: true,
                ..fields()
            },
        ] {
            assert_eq!(
                matches_fixed_profile(bad),
                Err(PreflightRefusal::ConfigurationMismatch)
            );
        }
    }

    #[test]
    fn bounded_utf16_reader_requires_exact_literal_and_terminator() {
        let payload = [108, 0, 0, 0, 0xA5, 0xA5];
        assert_eq!(equals_wide_z(&payload, 0x1000, 0x1000, b"L"), Ok(true));
        assert_eq!(equals_wide_z(&payload, 0x1000, 0x1000, b"S"), Ok(false));
        assert_eq!(
            equals_wide_z(&payload[..2], 0x1000, 0x1000, b"L"),
            Err(PreflightRefusal::MalformedConfiguration)
        );
        assert_eq!(
            equals_wide_z(&payload, 0x1000, 0x1001, b"L"),
            Err(PreflightRefusal::MalformedConfiguration)
        );
        assert_eq!(
            equals_wide_z(&payload, 0x1000, 0x2000, b"L"),
            Err(PreflightRefusal::MalformedConfiguration)
        );
    }

    #[test]
    fn explicit_localsystem_account_compares_ascii_case_insensitively() {
        let mut payload = Vec::new();
        for unit in EXPECTED_ACCOUNT {
            payload.push(unit.to_ascii_lowercase());
            payload.push(0);
        }
        payload.extend_from_slice(&[0, 0]);
        assert_eq!(
            equals_wide_z(&payload, 0x1000, 0x1000, EXPECTED_ACCOUNT),
            Ok(true)
        );
    }

    #[test]
    fn i7_account_accepts_both_localsystem_forms_and_refuses_others() {
        for account in [
            "LocalSystem",
            "localsystem",
            "NT AUTHORITY\\SYSTEM",
            "nt authority\\system",
        ] {
            let mut payload = Vec::new();
            for unit in account.encode_utf16() {
                payload.extend_from_slice(&unit.to_le_bytes());
            }
            payload.extend_from_slice(&[0, 0]);
            assert_eq!(
                account_name_matches(&payload, 0x1000, 0x1000),
                Ok(true),
                "{account}"
            );
        }
        for account in ["LocalService", "NetworkService", ".\\LocalSystem", "SYSTEM"] {
            let mut payload = Vec::new();
            for unit in account.encode_utf16() {
                payload.extend_from_slice(&unit.to_le_bytes());
            }
            payload.extend_from_slice(&[0, 0]);
            assert_eq!(
                account_name_matches(&payload, 0x1000, 0x1000),
                Ok(false),
                "{account}"
            );
        }
    }

    #[test]
    fn dependency_multisz_requires_exact_double_nul_and_bounded_bytes() {
        let payload: [u8; 12] = [98, 0, 102, 0, 101, 0, 0, 0, 0, 0, 0xA5, 0xA5];
        assert_eq!(
            equals_multi_sz(&payload, 0x1000, 0x1000, EXPECTED_DEPENDENCIES),
            Ok(true)
        );
        assert_eq!(equals_multi_sz(&payload, 0x1000, 0x1000, b"BF"), Ok(false));
        assert_eq!(
            equals_multi_sz(&payload[..6], 0x1000, 0x1000, EXPECTED_DEPENDENCIES),
            Err(PreflightRefusal::MalformedConfiguration)
        );
        let missing_second_nul = [66, 0, 70, 0, 69, 0, 0xA5, 0xA5, 0xA5, 0xA5];
        assert_eq!(
            equals_multi_sz(&missing_second_nul, 0x1000, 0x1000, EXPECTED_DEPENDENCIES),
            Ok(false)
        );
    }

    #[test]
    fn binary_path_copy_is_bounded_valid_utf16_and_includes_one_nul() {
        let payload = [b'C', 0, b':', 0, b'\\', 0, 0, 0, 0xa5, 0xa5];
        assert_eq!(
            copy_wide_z(&payload, 0x1000, 0x1000, 8),
            Ok(vec![b'C' as u16, b':' as u16, b'\\' as u16, 0])
        );
        assert_eq!(
            copy_wide_z(&payload[..6], 0x1000, 0x1000, 8),
            Err(PreflightRefusal::MalformedConfiguration)
        );
        let unpaired_surrogate = [0x00, 0xd8, 0, 0, 0xa5, 0xa5];
        assert_eq!(
            copy_wide_z(&unpaired_surrogate, 0x1000, 0x1000, 8),
            Err(PreflightRefusal::MalformedConfiguration)
        );
        assert_eq!(
            copy_wide_z(&payload, 0x1000, 0x1000, 2),
            Err(PreflightRefusal::MalformedConfiguration)
        );
    }
}
