//! What the UI remembers locally about the landing file and the
//! acceleration subscription (M6 PR-c), for the main-window meta rows and
//! the panels.
//!
//! The service keeps the real copies (per caller SID, in its protected
//! config) and never returns file names, times, addresses, keys or the
//! subscription URL. The UI therefore records, when its own calls succeed
//! or fail: the exit file's **name** (no directory), its protocol family,
//! the import time, the last subscription update time, the usable node
//! count, whether the last update failed, and the opaque front id the user
//! picked (`list_fronts`). Nothing here is a secret; it lives in
//! `%LOCALAPPDATA%\Nextfo\ui\meta.txt` as `key=value` lines.

use std::ffi::OsStr;
use std::path::PathBuf;

/// UI-local metadata.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Meta {
    pub group: Vec<String>,
    pub route_exit: Option<String>,
    pub route_saved: Option<String>,
    /// Per-user opt-out. Older completed profiles default to connecting at sign-in.
    pub auto_connect_off: bool,
    /// Exit file name (no directory).
    pub landing_file: Option<String>,
    /// Protocol family reported by `import_landing`.
    pub landing_protocol: Option<String>,
    /// Unix seconds of the last successful import through this UI.
    pub landing_imported_at: Option<u64>,
    /// Unix seconds of the last successful subscription update.
    pub sub_updated_at: Option<u64>,
    /// Usable nodes after the last update / list.
    pub sub_usable: Option<usize>,
    /// The last subscription update failed (the service kept the previous
    /// copy; the UI says it does not fall back to direct).
    pub sub_failed: bool,
    /// Opaque front id from `list_fronts`; `None` = no acceleration
    /// (straight to the VPS, the default).
    pub front_ref: Option<String>,
    /// Whether the imported exit is known to carry a check address:
    /// reported by the service in the import reply and in `status`
    /// while a session runs (P0-3); `None` means unknown (no import
    /// yet, or a service predating the field), in which case a check
    /// that runs still teaches it (`NoCheckUrl` / a probe outcome).
    pub check_url_present: Option<bool>,
}

/// Existing UI-local metadata limit, enforced on bytes actually read.
#[cfg(any(windows, test))]
const MAX_META_BYTES: u64 = 16 * 1024;

/// Longest value kept (file names are short; anything longer is dropped).
const MAX_VALUE_CHARS: usize = 120;

fn clean(v: &str) -> Option<String> {
    let v = v.trim();
    (!v.is_empty() && v.chars().count() <= MAX_VALUE_CHARS && !v.chars().any(char::is_control))
        .then(|| v.to_string())
}

impl Meta {
    /// `key=value` lines.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let mut put = |k: &str, v: Option<String>| {
            if let Some(v) = v.as_deref().and_then(clean) {
                out.push_str(k);
                out.push('=');
                out.push_str(&v);
                out.push('\n');
            }
        };
        put("landing_file", self.landing_file.clone());
        put(
            "auto_connect_off",
            self.auto_connect_off.then(|| "1".to_owned()),
        );
        put("landing_protocol", self.landing_protocol.clone());
        put(
            "landing_imported_at",
            self.landing_imported_at.map(|t| t.to_string()),
        );
        put("sub_updated_at", self.sub_updated_at.map(|t| t.to_string()));
        put("sub_usable", self.sub_usable.map(|n| n.to_string()));
        put("sub_failed", self.sub_failed.then(|| "1".to_string()));
        put("front_ref", self.front_ref.clone());
        put("route_exit", self.route_exit.clone());
        put("route_saved", self.route_saved.clone());
        for id in self.group.iter().take(150) {
            put("boost_member", Some(id.clone()));
        }
        put(
            "check_url_present",
            self.check_url_present
                .map(|b| if b { "1" } else { "0" }.to_string()),
        );
        out
    }

    /// Parses [`Meta::to_text`]; unknown keys and bad values are ignored.
    pub fn from_text(text: &str) -> Self {
        let mut m = Meta::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            if k.trim() == "auto_connect_off" {
                m.auto_connect_off |= v != "0";
                continue;
            }
            if k.trim() == "front_ref" && (m.front_ref.is_some() || clean(v).is_none()) {
                m.auto_connect_off = true;
            }
            let Some(v) = clean(v) else { continue };
            match k.trim() {
                "landing_file" => m.landing_file = Some(v),
                "landing_protocol" => m.landing_protocol = Some(v),
                "landing_imported_at" => m.landing_imported_at = v.parse().ok(),
                "sub_updated_at" => m.sub_updated_at = v.parse().ok(),
                "sub_usable" => m.sub_usable = v.parse().ok(),
                "sub_failed" => m.sub_failed = v == "1",
                "check_url_present" => {
                    m.check_url_present = match v.as_str() {
                        "1" => Some(true),
                        "0" => Some(false),
                        _ => None,
                    }
                }
                "front_ref" => m.front_ref = Some(v),
                "route_exit" => m.route_exit = Some(v),
                "route_saved" => m.route_saved = Some(v),
                "boost_member" if m.group.len() < 150 && !m.group.contains(&v) => m.group.push(v),
                _ => {}
            }
        }
        m
    }

    /// Read one opened input within the existing size limit. A growing input
    /// cannot bypass the bound; oversized, unreadable or non-UTF-8 data keeps
    /// the existing best-effort default. This is not an atomic content snapshot.
    #[cfg(any(windows, test))]
    pub(crate) fn read_bounded(reader: impl std::io::Read) -> Self {
        use std::io::Read;
        let mut text = String::new();
        if reader
            .take(MAX_META_BYTES + 1)
            .read_to_string(&mut text)
            .is_err()
            || text.len() > MAX_META_BYTES as usize
        {
            Self::default()
        } else {
            Self::from_text(&text)
        }
    }

    /// Whether a subscription is known to be stored (the UI saw it).
    /// A failed update is not a subscription: only a recorded success
    /// (time or usable count) means a stored link exists. `sub_failed`
    /// is kept separately for the failure note; it never implies one.
    pub fn has_subscription(&self) -> bool {
        self.sub_updated_at.is_some() || self.sub_usable.is_some()
    }
}

/// `%LOCALAPPDATA%\Nextfo\ui\meta.txt`.
pub fn meta_path(local_app_data: Option<&OsStr>) -> Option<PathBuf> {
    let base = PathBuf::from(local_app_data?);
    base.is_absolute()
        .then(|| base.join("Nextfo").join("ui").join("meta.txt"))
}

/// Civil date and time (UTC) of Unix seconds: (year, month, day, hour, minute).
pub fn civil_utc(unix: u64) -> (i64, u32, u32, u32, u32) {
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d, (secs / 3600) as u32, ((secs % 3600) / 60) as u32)
}

/// `YYYY-MM-DD HH:MM` from civil parts.
pub fn format_civil(y: i64, mo: u32, d: u32, h: u32, mi: u32) -> String {
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TrackedReader<'a> {
        bytes: &'a [u8],
        consumed: usize,
        chunk: usize,
        fail_after: Option<usize>,
    }
    impl<'a> TrackedReader<'a> {
        fn new(bytes: &'a [u8]) -> Self {
            Self {
                bytes,
                consumed: 0,
                chunk: usize::MAX,
                fail_after: None,
            }
        }
    }
    impl std::io::Read for TrackedReader<'_> {
        fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
            if self.fail_after.is_some_and(|at| self.consumed >= at) {
                return Err(std::io::Error::other("synthetic read failure"));
            }
            let until_error = self.fail_after.map_or(usize::MAX, |at| at - self.consumed);
            let count = output
                .len()
                .min(self.chunk)
                .min(self.bytes.len() - self.consumed)
                .min(until_error);
            output[..count].copy_from_slice(&self.bytes[self.consumed..self.consumed + count]);
            self.consumed += count;
            Ok(count)
        }
    }
    fn sample_meta() -> Meta {
        Meta {
            landing_file: Some("synthetic.yaml".into()),
            front_ref: Some("opaque-synthetic".into()),
            ..Meta::default()
        }
    }

    #[test]
    fn bounded_reader_preserves_legal_metadata() {
        let expected = sample_meta();
        let text = expected.to_text();
        let mut reader = TrackedReader::new(text.as_bytes());
        assert_eq!(Meta::read_bounded(&mut reader), expected);
        assert_eq!(reader.consumed, text.len());
    }

    #[test]
    fn bounded_reader_empty_is_default() {
        let mut reader = TrackedReader::new(b"");
        assert_eq!(Meta::read_bounded(&mut reader), Meta::default());
        assert_eq!(reader.consumed, 0);
    }

    #[test]
    fn bounded_reader_accepts_exact_limit() {
        let expected = sample_meta();
        let mut text = expected.to_text();
        text.extend(std::iter::repeat_n(
            ' ',
            MAX_META_BYTES as usize - text.len(),
        ));
        let mut reader = TrackedReader::new(text.as_bytes());
        assert_eq!(Meta::read_bounded(&mut reader), expected);
        assert_eq!(reader.consumed, MAX_META_BYTES as usize);
    }

    #[test]
    fn bounded_reader_rejects_oversize_without_reading_past_limit_plus_one() {
        for length in [MAX_META_BYTES as usize + 1, MAX_META_BYTES as usize * 8] {
            let mut text = sample_meta().to_text();
            text.extend(std::iter::repeat_n(' ', length - text.len()));
            let mut reader = TrackedReader::new(text.as_bytes());
            assert_eq!(Meta::read_bounded(&mut reader), Meta::default());
            assert_eq!(reader.consumed, MAX_META_BYTES as usize + 1);
        }
    }

    #[test]
    fn bounded_reader_handles_short_reads() {
        let expected = sample_meta();
        let text = expected.to_text();
        for chunk in [1, 2, 3] {
            let mut reader = TrackedReader::new(text.as_bytes());
            reader.chunk = chunk;
            assert_eq!(Meta::read_bounded(&mut reader), expected);
            assert_eq!(reader.consumed, text.len());
        }
    }

    #[test]
    fn bounded_reader_discards_partial_data_after_error() {
        let prefix = sample_meta().to_text();
        let text = format!("{prefix}unused tail");
        let mut reader = TrackedReader::new(text.as_bytes());
        reader.fail_after = Some(prefix.len());
        assert_eq!(Meta::read_bounded(&mut reader), Meta::default());
        assert_eq!(reader.consumed, prefix.len());
    }

    #[test]
    fn bounded_reader_invalid_utf8_is_default() {
        let mut bytes = sample_meta().to_text().into_bytes();
        bytes.push(0xff);
        let mut reader = TrackedReader::new(&bytes);
        assert_eq!(Meta::read_bounded(&mut reader), Meta::default());
        assert!(reader.consumed <= MAX_META_BYTES as usize + 1);
    }

    #[test]
    fn login_preference_defaults_on_and_fails_closed_for_invalid_values() {
        let mut m = Meta::from_text("landing_imported_at=17\n");
        assert!(!m.auto_connect_off);
        m.auto_connect_off = true;
        assert_eq!(Meta::from_text(&m.to_text()), m);
        assert!(Meta::from_text("auto_connect_off=?\n").auto_connect_off);
    }

    #[test]
    fn round_trips_and_ignores_junk() {
        let m = Meta {
            group: vec!["0a1b2c3d4e5f-3".into()],
            route_exit: None,
            route_saved: None,
            landing_file: Some("vps-exit.yaml".into()),
            auto_connect_off: true,
            landing_protocol: Some("vless-reality".into()),
            landing_imported_at: Some(1_790_000_000),
            sub_updated_at: Some(1_790_000_100),
            sub_usable: Some(24),
            sub_failed: true,
            front_ref: Some("0a1b2c3d4e5f-3".into()),
            check_url_present: Some(false),
        };
        assert_eq!(Meta::from_text(&m.to_text()), m);
        assert_eq!(Meta::from_text(""), Meta::default());
        let junk = "x=1\nlanding_imported_at=soon\nsub_failed=yes\nno equals\nfront_ref=\n";
        assert_eq!(
            Meta::from_text(junk),
            Meta {
                auto_connect_off: true,
                ..Default::default()
            }
        );
        // Control characters or overlong values are not kept.
        let bad = Meta {
            landing_file: Some("a\u{7}b.yaml".into()),
            front_ref: Some("x".repeat(500)),
            ..Meta::default()
        };
        assert_eq!(bad.to_text(), "");
        assert!(!Meta::default().has_subscription());
        assert!(m.has_subscription());
    }

    #[test]
    fn a_failed_update_alone_is_not_a_subscription() {
        let m = Meta {
            sub_failed: true,
            ..Meta::default()
        };
        assert!(!m.has_subscription());
        assert_eq!(Meta::from_text(&m.to_text()), m);
        // A past success still counts after a later failure.
        let m = Meta {
            sub_updated_at: Some(1),
            sub_failed: true,
            ..Meta::default()
        };
        assert!(m.has_subscription());
    }

    #[test]
    fn path_is_under_local_app_data() {
        let base = if cfg!(windows) {
            r"C:\Users\me\AppData\Local"
        } else {
            "/home/me/.local"
        };
        let p = meta_path(Some(OsStr::new(base))).unwrap();
        assert!(p.ends_with(std::path::Path::new("Nextfo").join("ui").join("meta.txt")));
        assert_eq!(meta_path(Some(OsStr::new("rel"))), None);
        assert_eq!(meta_path(None), None);
    }

    #[test]
    fn civil_dates() {
        assert_eq!(civil_utc(0), (1970, 1, 1, 0, 0));
        // 2026-11-26 15:40 UTC.
        assert_eq!(civil_utc(1_795_707_600), (2026, 11, 26, 15, 40));
        // Leap day.
        assert_eq!(civil_utc(951_782_400), (2000, 2, 29, 0, 0));
        assert_eq!(format_civil(2026, 1, 2, 3, 4), "2026-01-02 03:04");
    }
}
