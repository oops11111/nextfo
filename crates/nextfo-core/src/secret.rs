//! Redacted secret wrapper for passwords, UUIDs, and keys.

use std::fmt;

/// Overwrites every byte of `bytes` with zero through volatile writes,
/// fenced so the writes cannot be reordered past this call. Best effort
/// only, and deliberately dependency-free (no `zeroize` crate): bytes
/// copied out by reallocation, cloning, formatting, or hashing are not
/// covered, and the allocator may retain freed buffers. Callers must
/// still avoid copying secrets into long-lived buffers; this only
/// shortens the lifetime of the buffer it is given.
pub fn zero_bytes(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: `byte` is a valid, aligned `u8` reference for the
        // duration of the write.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Clears `s`, then overwrites its entire retained allocation with zeros.
///
/// The full capacity is zeroed, not just `len` (P1-31): after a
/// truncate/clear/pop the tail beyond `len` can still hold secret
/// bytes, and growth reallocations leave the same residue in spare
/// capacity. Same best-effort limits as [`zero_bytes`].
pub fn zero_string(s: &mut String) {
    // Clear first so the whole allocation is spare, including any
    // uninitialized tail. Never form a u8 reference to that tail.
    s.clear();
    // SAFETY: the vector stays empty throughout, hence valid UTF-8.
    let buffer = unsafe { s.as_mut_vec() };
    for slot in buffer.spare_capacity_mut() {
        // SAFETY: the slot is writable and aligned. A volatile write
        // initializes it without reading or dropping its previous contents.
        unsafe { std::ptr::write_volatile(slot.as_mut_ptr(), 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// A sensitive string that redacts its value in [`Debug`] output.
///
/// Dropping a [`Secret`] zeroes its whole allocation (length and spare
/// capacity) with [`zero_string`]. Each clone is an independent buffer
/// and is likewise zeroed when that clone drops. The same limitation
/// applies as there: copies made outside `Secret` before the drop
/// (formatted output, hash inputs, `expose().to_string()`) are not
/// covered and remain the caller's responsibility.
///
/// Library code must not write the inner value to ordinary log formats.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Drop for Secret {
    fn drop(&mut self) {
        zero_string(&mut self.0);
    }
}

impl Secret {
    /// Wraps an owned secret value.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Returns the inner value. Callers must not log this.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

#[cfg(test)]
mod tests {
    use super::Secret;

    #[test]
    fn zero_string_clears_the_buffer_and_spare_capacity() {
        // Fill the allocation so even a broken wipe leaves initialized bytes.
        for keep in [None, Some(4), Some(0)] {
            let mut value = String::with_capacity(64);
            value.push_str("example-password-not-real");
            let capacity = value.capacity();
            while value.len() < capacity {
                value.push('x');
            }
            if let Some(len) = keep {
                value.truncate(len);
            }
            super::zero_string(&mut value);
            assert!(value.is_empty());
            assert_eq!(value.capacity(), capacity);
            // SAFETY: inspection only, with every slot initialized above.
            let slots = unsafe { value.as_mut_vec() }.spare_capacity_mut();
            assert!(slots.iter().all(|slot| unsafe { slot.assume_init() } == 0));
        }
    }

    #[test]
    fn zero_string_handles_uninitialized_spare_capacity_and_utf8_reuse() {
        for mut value in [String::new(), String::with_capacity(64)] {
            let capacity = value.capacity();
            super::zero_string(&mut value);
            assert!(value.is_empty());
            assert_eq!(value.capacity(), capacity);
            value.push_str("跨步");
            let capacity = value.capacity();
            super::zero_string(&mut value);
            assert!(value.is_empty());
            assert_eq!(value.capacity(), capacity);
            value.push_str("可复用");
            assert_eq!(value, "可复用");
        }
    }

    #[test]
    fn debug_does_not_reveal_value() {
        let secret = Secret::new("example-password-not-real");
        let rendered = format!("{secret:?}");
        assert_eq!(rendered, "***");
        assert!(!rendered.contains("example-password-not-real"));
        assert_eq!(secret.expose(), "example-password-not-real");
    }

    #[test]
    fn debug_does_not_reveal_uuid() {
        let secret = Secret::new("00000000-0000-4000-8000-000000000001");
        let rendered = format!("{secret:?}");
        assert_eq!(rendered, "***");
        assert!(!rendered.contains("00000000"));
    }
}
