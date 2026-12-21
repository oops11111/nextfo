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
    // SAFETY: zero_vec clears the vector before writing any spare
    // slots, leaving the string empty and therefore valid UTF-8.
    zero_vec(unsafe { s.as_mut_vec() });
}

/// Clears all retained bytes, including any unused capacity. The same
/// limits on copies and prior allocations as [`zero_bytes`] apply.
pub fn zero_vec(buffer: &mut Vec<u8>) {
    buffer.clear();
    for slot in buffer.spare_capacity_mut() {
        // SAFETY: the slot is writable and aligned. A volatile write
        // initializes it without reading or dropping its previous contents.
        unsafe { std::ptr::write_volatile(slot.as_mut_ptr(), 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Largest buffer `SecretBytes::read_prefix` reserves before reading: the
/// 4 MiB subscription limit plus the one-byte overflow sentinel.
const READ_PREFIX_PREALLOC_MAX: usize = 4 * 1024 * 1024 + 1;

/// Owns sensitive input until parsing, hashing or storage completes.
/// Wipes the retained allocation on drop, including on early returns.
pub struct SecretBytes(Vec<u8>);

impl SecretBytes {
    /// Read at most `limit + 1` bytes. The extra byte is an overflow
    /// sentinel: callers must reject a length above `limit` before use.
    pub fn read_prefix(reader: impl std::io::Read, limit: usize) -> std::io::Result<Self> {
        use std::io::{ErrorKind, Read};
        let bound = limit
            .checked_add(1)
            .and_then(|n| u64::try_from(n).ok())
            .ok_or(ErrorKind::InvalidInput)?;
        // Reserve the whole bound up front (capped) so a normal read never
        // reallocates: growth would leave freed, unzeroed copies of the
        // secret behind that `Drop` cannot reach.
        let capacity = usize::try_from(bound)
            .unwrap_or(usize::MAX)
            .min(READ_PREFIX_PREALLOC_MAX);
        let mut bytes = Self(Vec::with_capacity(capacity));
        reader.take(bound).read_to_end(&mut bytes.0)?;
        Ok(bytes)
    }
}

impl From<Vec<u8>> for SecretBytes {
    fn from(value: Vec<u8>) -> Self {
        Self(value)
    }
}

impl std::ops::Deref for SecretBytes {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        zero_vec(&mut self.0);
    }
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
    fn secret_bytes_hide_and_clear_spare_capacity() {
        let mut raw = Vec::with_capacity(32);
        raw.resize(raw.capacity(), b'x');
        raw.truncate(5);
        let mut bytes = super::SecretBytes::from(raw);
        assert_eq!(format!("{bytes:?}"), "***");
        assert_eq!(&*bytes, b"xxxxx");
        super::zero_vec(&mut bytes.0);
        assert!(bytes.is_empty());
        // SAFETY: every slot was initialized before truncation.
        assert!(bytes
            .0
            .spare_capacity_mut()
            .iter()
            .all(|slot| unsafe { slot.assume_init() } == 0));
    }

    #[test]
    fn secret_bytes_read_one_extra_byte_and_propagate_partial_io_errors() {
        use std::io::{self, Read};
        struct Fails;
        impl Read for Fails {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::ErrorKind::PermissionDenied.into())
            }
        }
        assert_eq!(
            super::SecretBytes::read_prefix(Fails, usize::MAX)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        let mut source = &b"abcdef"[..];
        let bytes = super::SecretBytes::read_prefix(&mut source, 3).unwrap();
        assert_eq!(&*bytes, b"abcd");
        assert_eq!(source, b"ef");
        let exact = super::SecretBytes::read_prefix(source, 2).unwrap();
        assert_eq!(&*exact, b"ef");
        let err = super::SecretBytes::read_prefix(source.chain(Fails), 3).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn read_prefix_reserves_up_front_and_survives_huge_limits() {
        let bytes = super::SecretBytes::read_prefix(&b"abc"[..], 1024).unwrap();
        assert_eq!(&*bytes, b"abc");
        assert!(bytes.0.capacity() > 1024);
        // A limit near usize::MAX must not attempt a matching allocation.
        let huge = super::SecretBytes::read_prefix(&b"ab"[..], usize::MAX - 1).unwrap();
        assert_eq!(&*huge, b"ab");
    }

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
