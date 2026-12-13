//! Base64 (standard and URL-safe) decoder with optional padding.
//!
//! Decoded payloads routinely carry credentials, so the symbol
//! table built while decoding is zeroed before it drops (P1-31);
//! the returned bytes are the caller's to zero.

use thiserror::Error;

/// A Base64 decoding failure.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum Base64Error {
    /// An input character was not in the Base64 alphabet.
    #[error("invalid base64")]
    Invalid,
}

/// Decodes standard or URL-safe Base64, accepting missing padding.
///
/// Strict about the rest: padding (`=`) is allowed only as one or two
/// trailing characters in the position missing padding would occupy;
/// standard (`+`, `/`) and URL-safe (`-`, `_`) alphabets must not be
/// mixed; ASCII whitespace is rejected anywhere; and the unused low
/// bits of the final symbol must be zero (so `AB` and `ABC` are
/// rejected while `AQ` and `AQI` decode). Previously the decoder
/// skipped `=` and whitespace anywhere and mixed alphabets freely,
/// which let malformed payloads decode to the wrong bytes.
fn zero_symbols(symbols: &mut Vec<u8>) {
    let capacity = symbols.capacity();
    if capacity > 0 {
        let ptr = symbols.as_mut_ptr();
        for i in 0..capacity {
            // SAFETY: `ptr` is valid for `capacity` bytes.
            unsafe { std::ptr::write_volatile(ptr.add(i), 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
    symbols.clear();
}

pub fn decode(input: &str) -> Result<Vec<u8>, Base64Error> {
    let mut symbols = Vec::with_capacity(input.len());
    let result = decode_with_symbols(input, &mut symbols);
    zero_symbols(&mut symbols);
    result
}

fn decode_with_symbols(input: &str, symbols: &mut Vec<u8>) -> Result<Vec<u8>, Base64Error> {
    let mut standard = false;
    let mut url_safe = false;
    let mut padding = 0usize;
    for byte in input.bytes() {
        if padding > 0 && byte != b'=' {
            return Err(Base64Error::Invalid);
        }
        match byte {
            b'A'..=b'Z' => symbols.push(byte - b'A'),
            b'a'..=b'z' => symbols.push(byte - b'a' + 26),
            b'0'..=b'9' => symbols.push(byte - b'0' + 52),
            b'+' => {
                standard = true;
                symbols.push(62);
            }
            b'-' => {
                url_safe = true;
                symbols.push(62);
            }
            b'/' => {
                standard = true;
                symbols.push(63);
            }
            b'_' => {
                url_safe = true;
                symbols.push(63);
            }
            b'=' => {
                padding += 1;
                if padding > 2 {
                    return Err(Base64Error::Invalid);
                }
            }
            _ => return Err(Base64Error::Invalid),
        }
    }
    if standard && url_safe {
        return Err(Base64Error::Invalid);
    }

    let len = symbols.len();
    if padding > 0 {
        if !(len + padding).is_multiple_of(4) {
            return Err(Base64Error::Invalid);
        }
        if (padding == 1 && len % 4 != 3) || (padding == 2 && len % 4 != 2) {
            return Err(Base64Error::Invalid);
        }
    } else if len % 4 == 1 {
        return Err(Base64Error::Invalid);
    }
    match len % 4 {
        2 if symbols[len - 1] & 0b1111 != 0 => return Err(Base64Error::Invalid),
        3 if symbols[len - 1] & 0b11 != 0 => return Err(Base64Error::Invalid),
        _ => {}
    }

    let mut out = Vec::with_capacity(len * 3 / 4);
    let mut index = 0;
    while index + 4 <= len {
        let n = (u32::from(symbols[index]) << 18)
            | (u32::from(symbols[index + 1]) << 12)
            | (u32::from(symbols[index + 2]) << 6)
            | u32::from(symbols[index + 3]);
        out.push((n >> 16) as u8);
        out.push((n >> 8) as u8);
        out.push(n as u8);
        index += 4;
    }

    match len - index {
        0 => {}
        2 => {
            let n = (u32::from(symbols[index]) << 18) | (u32::from(symbols[index + 1]) << 12);
            out.push((n >> 16) as u8);
        }
        3 => {
            let n = (u32::from(symbols[index]) << 18)
                | (u32::from(symbols[index + 1]) << 12)
                | (u32::from(symbols[index + 2]) << 6);
            out.push((n >> 16) as u8);
            out.push((n >> 8) as u8);
        }
        _ => return Err(Base64Error::Invalid),
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn decodes_ss_userinfo() {
        let raw = decode("YWVzLTI1Ni1nY206ZXhhbXBsZS1wYXNzd29yZC1ub3QtcmVhbA==").unwrap();
        assert_eq!(
            String::from_utf8(raw).unwrap(),
            "aes-256-gcm:example-password-not-real"
        );
    }

    #[test]
    fn accepts_missing_padding() {
        let raw = decode("YWVzLTI1Ni1nY206ZXhhbXBsZS1wYXNzd29yZC1ub3QtcmVhbA").unwrap();
        assert_eq!(
            String::from_utf8(raw).unwrap(),
            "aes-256-gcm:example-password-not-real"
        );
    }

    #[test]
    fn rejects_misplaced_padding_mixed_alphabets_whitespace_and_nonzero_pad_bits() {
        // Padding only at the end, at most two, in a full quartet.
        for bad in [
            "AB=C", "A=BC", "AB==C", "A===", "====", "=", "==", "ABC==", "AB=", "AQI==",
        ] {
            assert!(decode(bad).is_err(), "{bad}");
        }
        // Standard and URL-safe alphabets must not mix.
        assert!(decode("AB+/").is_ok());
        assert!(decode("AB-_").is_ok());
        assert!(decode("AB+-").is_err());
        assert!(decode("AB/_").is_err());
        // Any ASCII whitespace is rejected.
        for bad in ["AB CD", "AB\tCD", "AB\nCD", " AB", "AB "] {
            assert!(decode(bad).is_err(), "{bad:?}");
        }
        // Unused low bits of the final symbol must be zero.
        assert!(decode("AB").is_err());
        assert!(decode("ABC").is_err());
        assert_eq!(decode("AQ").unwrap(), vec![1]);
        assert_eq!(decode("AQI").unwrap(), vec![1, 2]);
        assert_eq!(decode("AQ==").unwrap(), vec![1]);
        assert_eq!(decode("AQI=").unwrap(), vec![1, 2]);
        assert!(decode("AR==").is_err());
        assert!(decode("ABJ=").is_err());
    }
}
