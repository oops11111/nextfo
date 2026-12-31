//! Per-transaction rollback state. Only a generated nonce crosses MSI properties.
//! The elevated actions read/write a fixed-size, machine-protected value.
use super::{install, Failure, Result, ServiceState};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::ERROR_FILE_NOT_FOUND,
        System::{Com::CoCreateGuid, Registry::*},
    },
};

#[link(name = "msi")]
extern "system" {
    fn MsiSetPropertyW(h: u32, name: *const u16, value: *const u16) -> u32;
}

/// Immediate action, before the rollback script is scheduled. Never accept
/// caller-provided flags or reuse the journal of an interrupted uninstall.
#[no_mangle]
pub extern "system" fn NextfoRemovalId(h: u32) -> u32 {
    std::panic::catch_unwind(|| {
        let mut guid = windows_sys::core::GUID::default();
        // SAFETY: writable GUID and live, terminated strings for each MSI call.
        unsafe {
            if CoCreateGuid(&mut guid) != 0 {
                return 1603;
            }
            let id: Vec<_> = format!(
                "{:08x}{:04x}{:04x}{:016x}",
                guid.data1,
                guid.data2,
                guid.data3,
                u64::from_be_bytes(guid.data4)
            )
            .encode_utf16()
            .chain([0])
            .collect();
            for name in [
                w!("NextfoRemoveGuard"),
                w!("NextfoRollbackGuard"),
                w!("NextfoCommitCleanup"),
            ] {
                if MsiSetPropertyW(h, name, id.as_ptr()) != 0 {
                    return 1603;
                }
            }
        }
        0
    })
    .unwrap_or(1603)
}

fn name(h: u32) -> Result<Vec<u16>> {
    let id = install::read_value(|buf, len| {
        // SAFETY: read_value owns the buffer and length.
        unsafe { install::MsiGetPropertyW(h, w!("CustomActionData"), buf, len) }
    })
    .map_err(|_| Failure::Identity)?;
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Failure::Identity);
    }
    Ok(format!("Nextfo.Uninstall.{id}")
        .encode_utf16()
        .chain([0])
        .collect())
}

#[derive(Debug, PartialEq)]
pub(super) struct Before {
    pub present: bool,
    pub running: bool,
    pub block: bool,
}
impl Before {
    fn encode(state: Option<ServiceState>, block: bool) -> Result<u32> {
        let service = match state {
            None => 0,
            Some(ServiceState::Stopped) => 1,
            Some(ServiceState::Running) => 3,
            _ => return Err(Failure::Stop),
        };
        Ok(service | (u32::from(block) << 2))
    }
    fn decode(v: u32) -> Result<Self> {
        if v > 7 || v & 3 == 2 {
            return Err(Failure::Identity);
        }
        Ok(Self {
            present: v & 1 != 0,
            running: v & 2 != 0,
            block: v & 4 != 0,
        })
    }
}

pub(super) fn save(h: u32, state: Option<ServiceState>, block: bool) -> Result<()> {
    let key = name(h)?;
    let value = Before::encode(state, block)?;
    // SAFETY: fixed HKLM branch, terminated name and a live DWORD.
    let rc = unsafe {
        RegSetKeyValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE"),
            key.as_ptr(),
            REG_DWORD,
            (&raw const value).cast(),
            4,
        )
    };
    if rc != 0 || load(h)? != Some(Before::decode(value)?) {
        return Err(Failure::Data);
    }
    Ok(())
}

pub(super) fn load(h: u32) -> Result<Option<Before>> {
    let key = name(h)?;
    let mut value = 0u32;
    let mut size = 4;
    // SAFETY: only a DWORD is accepted into the four-byte buffer.
    let rc = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE"),
            key.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    match rc {
        ERROR_FILE_NOT_FOUND => Ok(None),
        0 if size == 4 => Before::decode(value).map(Some),
        _ => Err(Failure::Data),
    }
}

pub(super) fn clear(h: u32) -> Result<()> {
    let key = name(h)?;
    // SAFETY: only the generated value, never the key, is removed.
    match unsafe { RegDeleteKeyValueW(HKEY_LOCAL_MACHINE, w!("SOFTWARE"), key.as_ptr()) } {
        0 | ERROR_FILE_NOT_FOUND => Ok(()),
        _ => Err(Failure::Data),
    }
}

#[test]
fn rollback_preserves_pre_unlock_policy_independent_of_service_state() {
    for state in [
        None,
        Some(ServiceState::Stopped),
        Some(ServiceState::Running),
    ] {
        for block in [false, true] {
            let saved = Before::decode(Before::encode(state, block).unwrap()).unwrap();
            assert_eq!(saved.block, block);
            assert_eq!(saved.present, state.is_some());
            assert_eq!(saved.running, state == Some(ServiceState::Running));
        }
    }
    assert!(Before::encode(Some(ServiceState::StopPending), false).is_err());
    for invalid in [2, 6, 8, u32::MAX] {
        assert!(Before::decode(invalid).is_err());
    }
}
