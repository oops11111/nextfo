//! Redacted secret wrapper for passwords, UUIDs, and keys.

use std::fmt;

/// Overwrites every byte of `s` with zero through volatile writes, then
/// clears it. Best effort only, and deliberately dependency-free (no
/// `zeroize` crate): bytes copied out by reallocation, cloning,
/// formatting, or hashing are not covered, and the allocator may retain
/// freed buffers. Callers must still avoid copying secrets into
/// long-lived buffers; this only shortens the lifetime of the buffer
/// it is given.
pub fn zero_string(s: &mut String) {
    unsafe {
        let ptr = s.as_mut_ptr();
        for i in 0..s.len() {
            std::ptr::write_volatile(ptr.add(i), 0);
        }
    }
    s.clear();
}

/// A sensitive string that redacts its value in [`Debug`] output.
///
/// Dropping a [`Secret`] zeroes its buffer with [`zero_string`]. The
/// same limitation applies as there: copies made before the drop
/// (clones, formatted output, hash inputs) are not covered.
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
