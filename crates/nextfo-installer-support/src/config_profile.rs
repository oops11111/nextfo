use crate::PreflightRefusal;

const EXPECTED_SERVICE_TYPE: u32 = 0x10; // SERVICE_WIN32_OWN_PROCESS
pub(crate) const SERVICE_AUTO_START: u32 = 0x2;
#[cfg(feature = "i2-start-barrier")]
pub(crate) const SERVICE_DISABLED: u32 = 0x4;
const EXPECTED_ERROR_CONTROL: u32 = 0x1; // SERVICE_ERROR_NORMAL
pub(crate) const EXPECTED_ACCOUNT: &[u8] = b"LocalSystem";
pub(crate) const EXPECTED_DEPENDENCIES: &[u8] = b"BFE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProfileFields {
    pub service_type: u32,
    pub start_type: u32,
    pub error_control: u32,
    pub account_matches: bool,
    pub dependencies_match: bool,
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
}
