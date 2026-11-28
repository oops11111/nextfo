//! Ephemeral process instance identity from the Windows system RNG.
use crate::diagnostics::InstanceId;
use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};

pub(super) fn generate() -> Option<InstanceId> {
    generate_using(|bytes| {
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        status >= 0
    })
}
fn generate_using(fill: impl FnOnce(&mut [u8; 16]) -> bool) -> Option<InstanceId> {
    let mut bytes = [0u8; 16];
    // SAFETY: synchronous fill of an exclusively borrowed local buffer. No
    // machine address, timestamp or resetting process counter is an identity.
    if !fill(&mut bytes) {
        None
    } else {
        Some(InstanceId::from_bytes(bytes))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn failed_random_fill_never_publishes_partial_bytes_or_a_counter_fallback() {
        assert!(super::generate_using(|bytes| {
            bytes.fill(7);
            false
        })
        .is_none());
    }
    #[test]
    #[ignore = "explicit local read-only system RNG, no service or network"]
    fn native_system_random_source_produces_distinct_instances() {
        assert_ne!(super::generate().unwrap(), super::generate().unwrap());
    }
}
