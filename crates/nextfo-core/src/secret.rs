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

/// Overwrites the whole allocation of `s` with zero, then clears it.
///
/// The full capacity is zeroed, not just `len` (P1-31): after a
/// truncate/clear/pop the tail beyond `len` can still hold secret
/// bytes, and growth reallocations leave the same residue in spare
/// capacity. Same best-effort limits as [`zero_bytes`].
pub fn zero_string(s: &mut String) {
    let capacity = s.capacity();
    if capacity > 0 {
        let ptr = s.as_mut_ptr();
        // SAFETY: `ptr` is valid for `capacity` bytes; writing zero
        // bytes into the spare capacity is sound for `u8` and the
        // string is cleared immediately after, so no invalid UTF-8 is
        // ever observed through `s`.
        let allocation = unsafe { std::slice::from_raw_parts_mut(ptr, capacity) };
        zero_bytes(allocation);
    }
    s.clear();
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
    fn zero_string_clears_the_buffer() {
        let mut value = String::from("example-password-not-real");
        let ptr = value.as_ptr();
        let len = value.len();
        let capacity = value.capacity();
        super::zero_string(&mut value);
        assert!(value.is_empty());
        assert_eq!(value.capacity(), capacity);
        // The retained buffer prefix that held the secret now holds zeros.
        let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
        assert!(bytes.iter().all(|b| *b == 0));
    }

    #[test]
    fn zero_string_clears_spare_capacity_too() {
        // P1-31: secret bytes beyond `len` (here left by truncate)
        // must not survive in the allocation's spare capacity.
        let mut value = String::from("example-password-not-real");
        value.truncate(4);
        let ptr = value.as_ptr();
        let capacity = value.capacity();
        assert!(capacity > value.len());
        super::zero_string(&mut value);
        assert!(value.is_empty());
        assert_eq!(value.capacity(), capacity);
        let bytes = unsafe { std::slice::from_raw_parts(ptr, capacity) };
        assert!(bytes.iter().all(|b| *b == 0));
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
