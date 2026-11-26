//! Base64 (standard and URL-safe) decoder with optional padding.

use thiserror::Error;

/// A Base64 decoding failure.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum Base64Error {
    /// An input character was not in the Base64 alphabet.
    #[error("invalid base64")]
    Invalid,
}

/// Decodes standard or URL-safe Base64, ignoring ASCII whitespace and
/// accepting missing padding.
pub fn decode(input: &str) -> Result<Vec<u8>, Base64Error> {
    let mut symbols = Vec::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' => symbols.push(byte - b'A'),
            b'a'..=b'z' => symbols.push(byte - b'a' + 26),
            b'0'..=b'9' => symbols.push(byte - b'0' + 52),
            b'+' | b'-' => symbols.push(62),
            b'/' | b'_' => symbols.push(63),
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => {}
            _ => return Err(Base64Error::Invalid),
        }
    }

    let len = symbols.len();
    if len % 4 == 1 {
        return Err(Base64Error::Invalid);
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
}
