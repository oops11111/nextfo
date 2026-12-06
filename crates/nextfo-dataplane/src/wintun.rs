//! Official wintun.dll provenance, path resolution, and SHA-256 verification.
//!
//! The binary is never committed. See `docs/m3-wintun.md`.

use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Official Wintun site.
pub const WINTUN_OFFICIAL_SITE: &str = "https://www.wintun.net/";
/// Official 0.14.1 zip URL.
pub const WINTUN_OFFICIAL_ZIP_URL: &str = "https://www.wintun.net/builds/wintun-0.14.1.zip";
/// SHA-256 of the official 0.14.1 zip, as published on wintun.net.
pub const WINTUN_OFFICIAL_ZIP_SHA256: &str =
    "07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51";
/// Archive member for 64-bit Windows.
pub const WINTUN_OFFICIAL_AMD64_MEMBER: &str = "wintun/bin/amd64/wintun.dll";
/// SHA-256 of the official 0.14.1 amd64 `wintun.dll`.
pub const WINTUN_OFFICIAL_AMD64_SHA256: &str =
    "e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce";
/// Environment variable that may hold a path to a local official copy.
pub const WINTUN_DLL_ENV: &str = "NEXTFO_WINTUN_DLL";

/// Why a wintun.dll path was rejected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WintunError {
    /// No path was given and no default file exists.
    MissingPath,
    /// The path does not exist or is not a file.
    NotAFile(String),
    /// The file could not be read.
    Io(String),
    /// The digest did not match the expected official (or caller-pinned) value.
    ChecksumMismatch {
        /// Path that was hashed.
        path: String,
        /// Digest of the file (lowercase hex).
        actual: String,
        /// Digest that was required.
        expected: String,
    },
    /// The expected digest was not 64 lowercase or uppercase hex characters.
    BadExpectedDigest,
}

impl std::fmt::Display for WintunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WintunError::MissingPath => write!(
                f,
                "wintun.dll path not provided; pass --wintun-dll or set {WINTUN_DLL_ENV}. \
                 Download the official build from {WINTUN_OFFICIAL_SITE} and keep it outside \
                 the repository. The official amd64 SHA-256 is {WINTUN_OFFICIAL_AMD64_SHA256}."
            ),
            WintunError::NotAFile(p) => write!(f, "wintun.dll is not a file: {p}"),
            WintunError::Io(e) => write!(f, "failed to read wintun.dll: {e}"),
            WintunError::ChecksumMismatch {
                path,
                actual,
                expected,
            } => write!(
                f,
                "wintun.dll checksum mismatch for {path}: got {actual}, expected {expected}. \
                 Refusing to load. Use the official amd64 DLL from {WINTUN_OFFICIAL_SITE}."
            ),
            WintunError::BadExpectedDigest => {
                write!(
                    f,
                    "expected wintun SHA-256 must be 64 hexadecimal characters"
                )
            }
        }
    }
}

impl std::error::Error for WintunError {}

/// Resolves a DLL path: explicit argument, then `NEXTFO_WINTUN_DLL`, then
/// `%USERPROFILE%\.nextfo\wintun\wintun.dll` (or `$HOME` on non-Windows).
pub fn resolve_wintun_path(explicit: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return Some(p);
    }
    if let Some(p) = std::env::var_os(WINTUN_DLL_ENV) {
        return Some(PathBuf::from(p));
    }
    default_wintun_path()
}

/// Default on-disk location for a verified official copy (outside the repo).
pub fn default_wintun_path() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(
        PathBuf::from(home)
            .join(".nextfo")
            .join("wintun")
            .join("wintun.dll"),
    )
}

/// SHA-256 (lowercase hex) of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Bytes captured by one successful verification, never a path to reread.
/// Private fields prevent staging arbitrary unchecked bytes through this type.
pub(crate) struct VerifiedWintunDll {
    bytes: Vec<u8>,
}

impl VerifiedWintunDll {
    pub(crate) fn write_to(&self, writer: &mut impl std::io::Write) -> std::io::Result<()> {
        writer.write_all(&self.bytes)
    }
}

/// Reads `path` and checks it against `expected_hex` (default: official amd64).
pub fn verify_wintun_dll(path: &Path, expected_hex: Option<&str>) -> Result<(), WintunError> {
    read_verified_wintun_dll(path, expected_hex).map(|_| ())
}

/// Retains exactly the bytes whose digest matched, for later session staging.
pub(crate) fn read_verified_wintun_dll(
    path: &Path,
    expected_hex: Option<&str>,
) -> Result<VerifiedWintunDll, WintunError> {
    if !path.is_file() {
        return Err(WintunError::NotAFile(path.display().to_string()));
    }
    let expected = normalize_digest(expected_hex.unwrap_or(WINTUN_OFFICIAL_AMD64_SHA256))?;
    let bytes = fs::read(path).map_err(|e| WintunError::Io(e.to_string()))?;
    let actual = sha256_hex(&bytes);
    if actual != expected {
        return Err(WintunError::ChecksumMismatch {
            path: path.display().to_string(),
            actual,
            expected,
        });
    }
    Ok(VerifiedWintunDll { bytes })
}

fn normalize_digest(raw: &str) -> Result<String, WintunError> {
    let s = raw.trim().to_ascii_lowercase();
    if s.len() != 64 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(WintunError::BadExpectedDigest);
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn official_digests_are_hex() {
        assert_eq!(WINTUN_OFFICIAL_AMD64_SHA256.len(), 64);
        assert_eq!(WINTUN_OFFICIAL_ZIP_SHA256.len(), 64);
        assert!(WINTUN_OFFICIAL_AMD64_SHA256
            .chars()
            .all(|c| c.is_ascii_hexdigit()));
        assert!(normalize_digest(WINTUN_OFFICIAL_AMD64_SHA256).is_ok());
        assert!(normalize_digest("not-a-digest").is_err());
    }

    #[test]
    fn verify_accepts_matching_bytes_and_rejects_mismatch() {
        let dir = std::env::temp_dir().join(format!(
            "nextfo-wintun-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("wintun.dll");
        let payload = b"nextfo-wintun-fixture-not-a-real-dll";
        fs::write(&path, payload).unwrap();
        let digest = sha256_hex(payload);
        verify_wintun_dll(&path, Some(&digest)).unwrap();
        let err = verify_wintun_dll(&path, Some(WINTUN_OFFICIAL_AMD64_SHA256)).unwrap_err();
        assert!(matches!(err, WintunError::ChecksumMismatch { .. }));
        // The official digest is not accidentally the fixture.
        assert_ne!(digest, WINTUN_OFFICIAL_AMD64_SHA256);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn verified_wintun_snapshot_retains_bytes_after_source_change() {
        let dir = std::env::temp_dir().join(format!(
            "nextfo-wintun-snapshot-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("synthetic-input");
        let original = b"synthetic verified bytes, not a DLL";
        fs::write(&path, original).unwrap();
        let verified = read_verified_wintun_dll(&path, Some(&sha256_hex(original))).unwrap();
        fs::write(&path, b"changed synthetic bytes").unwrap();
        let mut output = Vec::new();
        verified.write_to(&mut output).unwrap();
        assert_eq!(output, original);
        assert!(matches!(
            read_verified_wintun_dll(&path, Some(&sha256_hex(original))),
            Err(WintunError::ChecksumMismatch { .. })
        ));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn verified_wintun_snapshot_propagates_partial_writer_failure() {
        struct FailingWriter {
            calls: usize,
        }
        impl std::io::Write for FailingWriter {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.calls += 1;
                if self.calls == 1 {
                    Ok(bytes.len().min(1))
                } else {
                    Err(std::io::Error::from(std::io::ErrorKind::WriteZero))
                }
            }
            fn flush(&mut self) -> std::io::Result<()> {
                panic!("no implicit flush")
            }
        }
        // Module-private constructor only to isolate the writer failure policy.
        let verified = VerifiedWintunDll {
            bytes: b"synthetic".to_vec(),
        };
        let mut writer = FailingWriter { calls: 0 };
        assert_eq!(
            verified.write_to(&mut writer).unwrap_err().kind(),
            std::io::ErrorKind::WriteZero
        );
        assert_eq!(writer.calls, 2);
    }

    #[test]
    fn missing_file_is_an_error() {
        let err = verify_wintun_dll(Path::new("no-such-wintun-file.dll"), None).unwrap_err();
        assert!(matches!(err, WintunError::NotAFile(_)));
    }
}
