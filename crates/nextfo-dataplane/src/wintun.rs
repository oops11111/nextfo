//! Official wintun.dll provenance, path resolution, and SHA-256 verification.
//!
//! The binary is never committed. See `docs/m3-wintun.md`.

use std::fs;
use std::io::{self, Read};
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
/// Largest accepted wintun.dll size. The official amd64 DLL is well
/// under 1 MiB; this cap is an order of magnitude above it and exists
/// so a caller-supplied path to an oversized or sparse file cannot
/// exhaust memory or I/O time in the service context before the digest
/// check rejects it (G-7).
pub const MAX_WINTUN_DLL_BYTES: u64 = 4 * 1024 * 1024;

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
    /// The file is larger than [`MAX_WINTUN_DLL_BYTES`]; rejected before
    /// its contents are read into memory or hashed.
    TooLarge {
        /// Path that was rejected.
        path: String,
        /// Observed length in bytes.
        len: u64,
        /// The cap that was exceeded.
        max: u64,
    },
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
            WintunError::TooLarge { path, len, max } => write!(
                f,
                "wintun.dll at {path} is {len} bytes, over the {max}-byte limit; \
                 refusing to read it. Use the official amd64 DLL from {WINTUN_OFFICIAL_SITE}."
            ),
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

/// Rejects a file whose metadata length exceeds the cap, before any
/// contents are read. The bounded reads below still enforce the cap
/// while reading, so a file that grows after this check (or lies
/// about its length) is caught too.
fn check_wintun_size(path: &Path) -> Result<(), WintunError> {
    let len = fs::metadata(path)
        .map_err(|e| WintunError::Io(e.to_string()))?
        .len();
    if len > MAX_WINTUN_DLL_BYTES {
        return Err(WintunError::TooLarge {
            path: path.display().to_string(),
            len,
            max: MAX_WINTUN_DLL_BYTES,
        });
    }
    Ok(())
}

/// Reads `path` and checks it against `expected_hex` (default: official amd64).
pub fn verify_wintun_dll(path: &Path, expected_hex: Option<&str>) -> Result<(), WintunError> {
    if !path.is_file() {
        return Err(WintunError::NotAFile(path.display().to_string()));
    }
    let expected = normalize_digest(expected_hex.unwrap_or(WINTUN_OFFICIAL_AMD64_SHA256))?;
    check_wintun_size(path)?;
    let mut file = fs::File::open(path).map_err(|e| WintunError::Io(e.to_string()))?;
    let actual = sha256_reader(&mut file, MAX_WINTUN_DLL_BYTES).map_err(|e| {
        if e.kind() == io::ErrorKind::InvalidData {
            WintunError::TooLarge {
                path: path.display().to_string(),
                len: MAX_WINTUN_DLL_BYTES + 1,
                max: MAX_WINTUN_DLL_BYTES,
            }
        } else {
            WintunError::Io(e.to_string())
        }
    })?;
    if actual != expected {
        return Err(WintunError::ChecksumMismatch {
            path: path.display().to_string(),
            actual,
            expected,
        });
    }
    Ok(())
}

const HASH_BUFFER_BYTES: usize = 8192;

// Verification-only callers need a digest, not a retained staging snapshot.
// The temporary buffer is fixed and the total input is capped at
// `max_bytes`: reading stops with InvalidData as soon as the stream
// exceeds the cap, so total length and I/O time stay bounded (G-7).
fn sha256_reader(reader: &mut impl Read, max_bytes: u64) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; HASH_BUFFER_BYTES];
    let mut total: u64 = 0;
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                total = total.saturating_add(n as u64);
                if total > max_bytes {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "wintun.dll exceeds the size limit",
                    ));
                }
                hasher.update(&buffer[..n]);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    let mut out = String::with_capacity(64);
    for b in hasher.finalize() {
        out.push_str(&format!("{b:02x}"));
    }
    Ok(out)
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
    check_wintun_size(path)?;
    // Bounded read: at most cap+1 bytes ever enter memory, so an
    // oversized or sparse file is rejected instead of being read whole
    // before the digest check (G-7).
    let mut file = fs::File::open(path).map_err(|e| WintunError::Io(e.to_string()))?;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(MAX_WINTUN_DLL_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| WintunError::Io(e.to_string()))?;
    if bytes.len() as u64 > MAX_WINTUN_DLL_BYTES {
        return Err(WintunError::TooLarge {
            path: path.display().to_string(),
            len: bytes.len() as u64,
            max: MAX_WINTUN_DLL_BYTES,
        });
    }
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

    struct ObservedReader<R> {
        inner: R,
        chunk: usize,
        interrupt_once: bool,
        fail_after: Option<usize>,
        consumed: usize,
        max_request: usize,
        calls: usize,
    }

    impl<R: Read> ObservedReader<R> {
        fn new(inner: R, chunk: usize) -> Self {
            Self {
                inner,
                chunk,
                interrupt_once: false,
                fail_after: None,
                consumed: 0,
                max_request: 0,
                calls: 0,
            }
        }
    }

    impl<R: Read> Read for ObservedReader<R> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.calls += 1;
            self.max_request = self.max_request.max(buffer.len());
            assert!(buffer.len() <= HASH_BUFFER_BYTES);
            if std::mem::take(&mut self.interrupt_once) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if self.fail_after == Some(self.consumed) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "synthetic read failure",
                ));
            }
            let remaining = self
                .fail_after
                .map_or(usize::MAX, |end| end - self.consumed);
            let len = buffer.len().min(self.chunk).min(remaining);
            let n = self.inner.read(&mut buffer[..len])?;
            self.consumed += n;
            Ok(n)
        }
    }

    #[test]
    fn reader_hash_matches_bytes_and_empty_stream() {
        for bytes in [b"".as_slice(), b"synthetic verification input".as_slice()] {
            let mut reader = bytes;
            assert_eq!(
                sha256_reader(&mut reader, MAX_WINTUN_DLL_BYTES).unwrap(),
                sha256_hex(bytes)
            );
        }
    }

    #[test]
    fn reader_hash_consumes_short_reads_until_eof() {
        let bytes = b"short reads must not truncate the digest";
        let mut reader = ObservedReader::new(bytes.as_slice(), 3);
        assert_eq!(
            sha256_reader(&mut reader, MAX_WINTUN_DLL_BYTES).unwrap(),
            sha256_hex(bytes)
        );
        assert_eq!(reader.consumed, bytes.len());
        assert!(reader.calls > 2);
        assert_eq!(reader.max_request, HASH_BUFFER_BYTES);
    }

    #[test]
    fn reader_hash_retries_interrupted_read() {
        let bytes = b"interrupted read is not eof";
        let mut reader = ObservedReader::new(bytes.as_slice(), 4);
        reader.interrupt_once = true;
        assert_eq!(
            sha256_reader(&mut reader, MAX_WINTUN_DLL_BYTES).unwrap(),
            sha256_hex(bytes)
        );
        assert_eq!(reader.consumed, bytes.len());
        assert!(!reader.interrupt_once);
    }

    #[test]
    fn reader_hash_returns_partial_read_error_without_digest() {
        let mut reader = ObservedReader::new(b"partial synthetic input".as_slice(), 3);
        reader.fail_after = Some(5);
        let error = sha256_reader(&mut reader, MAX_WINTUN_DLL_BYTES).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(error.to_string(), "synthetic read failure");
        assert_eq!(reader.consumed, 5);
        assert_eq!(reader.calls, 3);
    }

    #[test]
    fn reader_hash_large_generated_input_uses_fixed_buffer() {
        let len = 2 * 1024 * 1024;
        let mut reader = ObservedReader::new(io::repeat(b'a').take(len as u64), usize::MAX);
        // SHA-256 of 2 MiB of ASCII 'a'; the reader generates bytes without a Vec.
        assert_eq!(
            sha256_reader(&mut reader, MAX_WINTUN_DLL_BYTES).unwrap(),
            "5256ec18f11624025905d057d6befb03d77b243511ac5f77ed5e0221ce6d84b5"
        );
        assert_eq!(reader.consumed, len);
        assert_eq!(reader.max_request, HASH_BUFFER_BYTES);
        assert_eq!(reader.calls, len / HASH_BUFFER_BYTES + 1);
    }

    #[test]
    fn reader_hash_rejects_stream_over_the_cap_without_draining_it() {
        // G-7: the streaming hash stops at the cap instead of reading
        // an unbounded stream to EOF.
        let mut reader = ObservedReader::new(io::repeat(b'a'), usize::MAX);
        let error = sha256_reader(&mut reader, 1024).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(
            reader.consumed <= 1024 + HASH_BUFFER_BYTES,
            "consumed {} bytes for a 1024-byte cap",
            reader.consumed
        );
        // Exactly at the cap still hashes.
        let bytes = vec![b'a'; 1024];
        let mut reader = bytes.as_slice();
        assert_eq!(
            sha256_reader(&mut reader, 1024).unwrap(),
            sha256_hex(&bytes)
        );
    }

    #[test]
    fn oversized_file_is_rejected_before_hashing_or_snapshotting() {
        // G-7: a sparse file over the cap is refused by both entry
        // points without its contents entering memory.
        let dir = std::env::temp_dir().join(format!(
            "nextfo-wintun-oversized-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("wintun.dll");
        let file = fs::File::create(&path).unwrap();
        file.set_len(MAX_WINTUN_DLL_BYTES + 1).unwrap();
        drop(file);
        let expected = WintunError::TooLarge {
            path: path.display().to_string(),
            len: MAX_WINTUN_DLL_BYTES + 1,
            max: MAX_WINTUN_DLL_BYTES,
        };
        assert_eq!(verify_wintun_dll(&path, None), Err(expected.clone()));
        assert_eq!(
            read_verified_wintun_dll(&path, None).map(|_| ()),
            Err(expected)
        );
        fs::remove_dir_all(dir).unwrap();
    }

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
        verify_wintun_dll(&path, Some(&format!(" {} ", digest.to_uppercase()))).unwrap();
        assert_eq!(
            verify_wintun_dll(&path, Some("invalid")),
            Err(WintunError::BadExpectedDigest)
        );
        let err = verify_wintun_dll(&path, Some(WINTUN_OFFICIAL_AMD64_SHA256)).unwrap_err();
        assert_eq!(
            err,
            WintunError::ChecksumMismatch {
                path: path.display().to_string(),
                actual: digest.clone(),
                expected: WINTUN_OFFICIAL_AMD64_SHA256.to_owned(),
            }
        );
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
        let path = Path::new("no-such-wintun-file.dll");
        assert_eq!(
            verify_wintun_dll(path, Some("invalid")),
            Err(WintunError::NotAFile(path.display().to_string()))
        );
    }
}
