//! Audit log for state-changing pipe requests.
//!
//! Every `connect` / `disconnect` / `unlock` that reaches the service
//! (including ones rejected by the decoder, by authorization, or by the state
//! machine) produces one [`AuditRecord`]: UTC timestamp, caller SID, op,
//! outcome. Records are built only from enums, counts, and the sanitized SID;
//! request payloads (paths, node names, front ids, hosts, addresses) and
//! error messages are never copied in, so nothing sensitive can reach the log.
//!
//! The Windows service writes them with [`RotatingFileSink`] to
//! `%ProgramData%\Nextfo\logs\audit.log` (JSON lines, size-based rotation).
//! Tests use [`MemorySink`] or a temp dir.
//!
//! A failing sink never blocks a request. Instead [`AuditSink::degraded`]
//! turns true and the `status` reply carries `audit_degraded: true`. The
//! file sink refuses to write through a symlink / reparse point (checked
//! before every write, and on Windows the file is opened with
//! `FILE_FLAG_OPEN_REPARSE_POINT` so a link swapped in afterwards is not
//! followed). If the log directory cannot be secured at startup the service
//! uses [`DisabledSink`] (see [`crate::logdir_policy`]).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::authz::sanitize_sid;
use crate::protocol::ErrorCode;

/// Audited operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditOp {
    TunHealth,
    /// `connect`.
    Connect,
    /// `disconnect`.
    Disconnect,
    /// Administrative session drain, separate from WFP removal.
    PrepareUninstall,
    /// `unlock`.
    Unlock,
    /// `retry` (v2).
    Retry,
    /// `import_landing` (v2).
    ImportLanding,
    SavedLanding,
    /// `check` (v2).
    Check,
    /// `open_log_dir` (v2).
    OpenLogDir,
    /// `update_subscription` (PR-e2). The URL is never recorded.
    UpdateSubscription,
    /// Local read; never audit path or content.
    ImportSubscription,
    /// `list_fronts` (M6 PR-c). Only the count is recorded, never names or ids.
    ListFronts,
    WatchFront,
    ListExits,
    SelectExit,
    RemoveExit,
    ImportExits,
    /// An over-long line whose request type could not be recovered from
    /// its first 512 bytes (S-4). Fixed category only: no line content,
    /// length beyond the limit, or guessed type is recorded, so a
    /// rejected over-long privilege attempt still leaves an audit record
    /// instead of none.
    OversizedLine,
    /// Caller identity resolution for a connection (S-10). Recorded only
    /// when it fails and the connection is refused; fixed category, no
    /// OS error text or token detail.
    CallerIdentity,
}

/// Outcome of an audited request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "outcome")]
pub enum AuditOutcome {
    TunFailure {
        evidence: Option<TunEvidence>,
    },
    /// Session started.
    Connected,
    /// Session stopped.
    Disconnected {
        /// The WFP block stayed.
        block_kept: bool,
    },
    /// WFP objects removed.
    Unlocked {
        /// Filters deleted.
        filters_deleted: usize,
    },
    /// A landing was imported (no name, server or secrets).
    Imported {
        /// The landing can be used for connect.
        connect_ready: bool,
    },
    /// A subscription was fetched and stored (counts only).
    SubscriptionUpdated {
        /// Usable fronts.
        usable_fronts: usize,
    },
    /// `list_exits` / `select_exit` answered (count only).
    ExitsListed {
        count: usize,
    },
    /// `list_fronts` answered (count only; no names or ids).
    FrontsListed {
        /// Usable fronts returned.
        count: usize,
    },
    /// `check` answered (the report itself is not logged).
    Checked,
    FrontWatch {
        state: crate::protocol::FrontHealth,
    },
    /// The log directory path was returned.
    LogDirReturned,
    /// Rejected or failed; only the error code is kept.
    Error {
        /// The code returned to the client.
        code: ErrorCode,
    },
    /// The caller's identity could not be established and the connection
    /// was refused without serving any request (S-10).
    CallerIdentityUnresolved,
}

/// Boolean observations only. None means no usable path sample.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunEvidence {
    pub adapter_up: bool,
    pub gateway_address: bool,
    pub lower_split: bool,
    pub upper_split: bool,
}

/// One audit line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditRecord {
    /// UTC, RFC 3339 with milliseconds.
    pub ts: String,
    /// Caller SID, or `unknown`.
    pub sid: String,
    /// Operation.
    pub op: AuditOp,
    /// Outcome.
    #[serde(flatten)]
    pub outcome: AuditOutcome,
}

impl AuditRecord {
    /// Builds a record stamped now. `sid` is sanitized.
    pub fn now(sid: Option<&str>, op: AuditOp, outcome: AuditOutcome) -> Self {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        Self::at(ms, sid, op, outcome)
    }

    /// Builds a record for a given Unix time in milliseconds.
    pub fn at(unix_ms: u64, sid: Option<&str>, op: AuditOp, outcome: AuditOutcome) -> Self {
        Self {
            ts: rfc3339_utc(unix_ms),
            sid: sid.map(sanitize_sid).unwrap_or_else(|| "unknown".into()),
            op,
            outcome,
        }
    }

    /// One JSON line including `\n`.
    pub fn to_line(&self) -> String {
        let mut s = serde_json::to_string(self).expect("audit record serializes");
        s.push('\n');
        s
    }
}

/// Where audit records go. Failures to write must not change the outcome of
/// the request (the request already happened); sinks swallow them.
pub trait AuditSink: Send {
    /// Records one entry.
    fn record(&mut self, rec: &AuditRecord);
    /// True once a record could not be written (or logging is disabled).
    fn degraded(&self) -> bool {
        false
    }
}

/// File logging disabled at startup (log directory could not be secured).
/// Always degraded.
#[derive(Debug, Clone)]
pub struct DisabledSink {
    /// Why (no paths of user data; e.g. `log directory is a reparse point`).
    pub reason: String,
}

impl AuditSink for DisabledSink {
    fn record(&mut self, _rec: &AuditRecord) {}
    fn degraded(&self) -> bool {
        true
    }
}

/// Discards records.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullSink;

impl AuditSink for NullSink {
    fn record(&mut self, _rec: &AuditRecord) {}
}

/// Keeps records in memory (tests); clones share the buffer. Can be told to
/// fail, to exercise `audit_degraded`.
#[derive(Debug, Default, Clone)]
pub struct MemorySink {
    records: Arc<Mutex<Vec<AuditRecord>>>,
    failing: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
}

impl MemorySink {
    /// A copy of the records so far.
    pub fn records(&self) -> Vec<AuditRecord> {
        self.records
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// From now on, drop records and report degraded.
    pub fn set_failing(&self, failing: bool) {
        self.failing.store(failing, Ordering::SeqCst);
    }
}

impl AuditSink for MemorySink {
    fn record(&mut self, rec: &AuditRecord) {
        if self.failing.load(Ordering::SeqCst) {
            self.failed.store(true, Ordering::SeqCst);
            return;
        }
        self.records
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(rec.clone());
    }

    fn degraded(&self) -> bool {
        self.failed.load(Ordering::SeqCst)
    }
}

/// Default rotation: 5 files of at most 1 MiB.
pub const DEFAULT_MAX_BYTES: u64 = 1024 * 1024;
/// Default number of files kept (`audit.log` + `audit.log.1..4`).
pub const DEFAULT_MAX_FILES: usize = 5;
/// Active file name.
pub const AUDIT_FILE: &str = "audit.log";
/// DACL of `%ProgramData%\Nextfo` and `…\logs`: SYSTEM and Administrators
/// full control (inherited by files), nobody else.
pub const LOG_DIR_SDDL: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";

/// JSON-lines file with size-based rotation: before a write would push
/// `audit.log` past `max_bytes`, `audit.log.{n-2}` → `.{n-1}`, …,
/// `audit.log` → `audit.log.1`; the oldest is dropped.
#[derive(Debug)]
pub struct RotatingFileSink {
    dir: PathBuf,
    max_bytes: u64,
    max_files: usize,
    write_errors: u64,
}

impl RotatingFileSink {
    /// A sink in `dir` (must exist). `max_files` ≥ 1, `max_bytes` ≥ 1.
    pub fn new(dir: impl Into<PathBuf>, max_bytes: u64, max_files: usize) -> Self {
        Self {
            dir: dir.into(),
            max_bytes: max_bytes.max(1),
            max_files: max_files.max(1),
            write_errors: 0,
        }
    }

    /// Number of failed writes so far.
    pub fn write_errors(&self) -> u64 {
        self.write_errors
    }

    fn path(&self, index: usize) -> PathBuf {
        if index == 0 {
            self.dir.join(AUDIT_FILE)
        } else {
            self.dir.join(format!("{AUDIT_FILE}.{index}"))
        }
    }

    fn rotate(&self) -> io::Result<()> {
        let last = self.max_files - 1;
        if last == 0 {
            return remove_if_exists(&self.path(0));
        }
        remove_if_exists(&self.path(last))?;
        for i in (0..last).rev() {
            let from = self.path(i);
            if from.exists() {
                fs::rename(&from, self.path(i + 1))?;
            }
        }
        Ok(())
    }

    fn write(&self, line: &str) -> io::Result<()> {
        if is_link(&self.dir)? || is_link(&self.path(0))? {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "refusing to write the audit log through a link / reparse point",
            ));
        }
        let current = fs::symlink_metadata(self.path(0))
            .map(|m| m.len())
            .unwrap_or(0);
        if current > 0 && current + line.len() as u64 > self.max_bytes {
            self.rotate()?;
        }
        let mut f: File = open_append_no_follow(&self.path(0))?;
        f.write_all(line.as_bytes())?;
        f.flush()
    }
}

/// `FILE_FLAG_OPEN_REPARSE_POINT`.
pub const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
/// `FILE_ATTRIBUTE_REPARSE_POINT`.
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

/// Whether `p` is a symlink, junction or other reparse point (not followed).
/// A missing path is not a link.
pub fn is_link(p: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(p) {
        Ok(m) => Ok(metadata_is_link(&m)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(windows)]
fn metadata_is_link(m: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_type().is_symlink() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn metadata_is_link(m: &fs::Metadata) -> bool {
    m.file_type().is_symlink()
}

fn open_append_no_follow(p: &Path) -> io::Result<File> {
    let mut o = OpenOptions::new();
    o.create(true).append(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    o.open(p)
}

fn remove_if_exists(p: &Path) -> io::Result<()> {
    match fs::remove_file(p) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

impl AuditSink for RotatingFileSink {
    fn record(&mut self, rec: &AuditRecord) {
        if self.write(&rec.to_line()).is_err() {
            self.write_errors += 1;
        }
    }

    fn degraded(&self) -> bool {
        self.write_errors > 0
    }
}

/// `YYYY-MM-DDTHH:MM:SS.mmmZ` for a Unix time in milliseconds.
pub fn rfc3339_utc(unix_ms: u64) -> String {
    let secs = unix_ms / 1000;
    let ms = unix_ms % 1000;
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

// Howard Hinnant's days-to-civil algorithm (public domain).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// True when `text` contains something shaped like an IPv4 address
/// (four dot-separated digit groups) or an IPv6 address (hex groups with
/// `::` or at least three `:`). Used by the redaction tests.
pub fn contains_ip_like(text: &str) -> bool {
    let bytes = text.as_bytes();
    // IPv4
    for start in 0..bytes.len() {
        if start > 0 && bytes[start - 1].is_ascii_digit() {
            continue;
        }
        let mut i = start;
        let mut groups = 0;
        loop {
            let s = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i == s || i - s > 3 {
                break;
            }
            groups += 1;
            if groups == 4 {
                return true;
            }
            if i < bytes.len() && bytes[i] == b'.' {
                i += 1;
            } else {
                break;
            }
        }
    }
    // IPv6: hex groups separated by ':' with at least two colons in a run.
    // A run with `::`, or with three or more `:` (so `HH:MM:SS` times do not
    // count).
    text.split(|c: char| !(c.is_ascii_hexdigit() || c == ':'))
        .any(|tok| {
            (tok.contains("::") || tok.matches(':').count() >= 3)
                && tok.chars().any(|c| c.is_ascii_hexdigit())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nextfo-audit-test-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn tun_fault_keeps_only_flags_and_distinguishes_no_sample() {
        for evidence in [
            None,
            Some(TunEvidence {
                adapter_up: true,
                gateway_address: true,
                lower_split: false,
                upper_split: true,
            }),
        ] {
            let line = AuditRecord::at(
                0,
                None,
                AuditOp::TunHealth,
                AuditOutcome::TunFailure { evidence },
            )
            .to_line();
            let parsed: serde_json::Value = serde_json::from_str(&line).unwrap();
            assert_eq!(parsed["op"], "tun_health");
            assert_eq!(parsed["outcome"], "tun_failure");
            assert_eq!(parsed["evidence"], serde_json::to_value(evidence).unwrap());
            if let Some(fields) = parsed["evidence"].as_object() {
                assert_eq!(fields.len(), 4);
                assert!(fields.values().all(|v| v.is_boolean()));
            }
        }
    }

    fn rec(i: usize) -> AuditRecord {
        AuditRecord::at(
            1_700_000_000_000 + i as u64,
            Some("S-1-5-21-1-2-3-1001"),
            AuditOp::Unlock,
            AuditOutcome::Unlocked {
                filters_deleted: 100 + i,
            },
        )
    }

    #[test]
    fn log_dir_dacl_is_system_and_admins_only() {
        let (flags, aces) = crate::pipe_security::parse_dacl(LOG_DIR_SDDL).unwrap();
        assert_eq!(flags, "P");
        let trustees: Vec<&str> = aces.iter().map(|a| a.trustee.as_str()).collect();
        assert_eq!(trustees, ["SY", "BA"]);
    }

    #[test]
    fn timestamp_format() {
        assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(rfc3339_utc(951_782_400_123), "2000-02-29T00:00:00.123Z");
        assert_eq!(rfc3339_utc(1_795_824_000_000), "2026-11-28T00:00:00.000Z");
        assert!(!contains_ip_like(&rfc3339_utc(1_795_824_000_999)));
    }

    #[test]
    fn record_line_shape() {
        let r = AuditRecord::at(
            0,
            Some("S-1-5-18"),
            AuditOp::Disconnect,
            AuditOutcome::Disconnected { block_kept: true },
        );
        assert_eq!(
            r.to_line(),
            "{\"ts\":\"1970-01-01T00:00:00.000Z\",\"sid\":\"S-1-5-18\",\"op\":\"disconnect\",\"outcome\":\"disconnected\",\"block_kept\":true}\n"
        );
        let e = AuditRecord::at(
            0,
            None,
            AuditOp::Unlock,
            AuditOutcome::Error {
                code: ErrorCode::ForbiddenNotElevatedAdmin,
            },
        );
        assert!(e.to_line().contains("\"sid\":\"unknown\""));
        assert!(e.to_line().contains("forbidden_not_elevated_admin"));
        let back: AuditRecord = serde_json::from_str(e.to_line().trim_end()).unwrap();
        assert_eq!(back, e);
    }

    #[test]
    fn sid_is_sanitized() {
        let r = AuditRecord::at(
            0,
            Some("203.0.113.9"),
            AuditOp::Connect,
            AuditOutcome::Connected,
        );
        assert_eq!(r.sid, "unknown");
    }

    #[test]
    fn rotation_keeps_n_files_of_at_most_m_bytes() {
        let dir = temp_dir("rot");
        let line_len = rec(0).to_line().len() as u64;
        let mut sink = RotatingFileSink::new(&dir, line_len * 3, 3);
        for i in 0..20 {
            sink.record(&rec(i));
        }
        assert_eq!(sink.write_errors(), 0);
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["audit.log", "audit.log.1", "audit.log.2"]);
        for n in &names {
            let len = fs::metadata(dir.join(n)).unwrap().len();
            assert!(len <= line_len * 3, "{n}: {len}");
        }
        // Newest record is in audit.log, older ones shifted out in order.
        let active = fs::read_to_string(dir.join("audit.log")).unwrap();
        assert!(active.contains("\"filters_deleted\":119"));
        let oldest = fs::read_to_string(dir.join("audit.log.2")).unwrap();
        assert!(oldest.contains("\"filters_deleted\":112"), "{oldest}");
        assert!(!oldest.contains("\"filters_deleted\":111"), "{oldest}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn single_file_rotation_truncates() {
        let dir = temp_dir("one");
        let line_len = rec(0).to_line().len() as u64;
        let mut sink = RotatingFileSink::new(&dir, line_len, 1);
        sink.record(&rec(1));
        sink.record(&rec(2));
        let text = fs::read_to_string(dir.join(AUDIT_FILE)).unwrap();
        assert_eq!(text.lines().count(), 1);
        assert!(text.contains("\"filters_deleted\":102"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn write_errors_are_counted_not_raised() {
        let dir = temp_dir("missing").join("does-not-exist");
        let mut sink = RotatingFileSink::new(&dir, 1024, 2);
        assert!(!sink.degraded());
        sink.record(&rec(0));
        assert_eq!(sink.write_errors(), 1);
        assert!(sink.degraded());
    }

    #[test]
    fn healthy_file_sink_is_not_degraded() {
        let dir = temp_dir("ok");
        let mut sink = RotatingFileSink::new(&dir, 1024, 2);
        sink.record(&rec(0));
        assert!(!sink.degraded());
        assert!(!is_link(&dir.join(AUDIT_FILE)).unwrap());
        assert!(!is_link(&dir.join("missing")).unwrap());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn disabled_and_failing_sinks_are_degraded() {
        let mut d = DisabledSink {
            reason: "log directory is a reparse point".into(),
        };
        d.record(&rec(0));
        assert!(d.degraded());
        assert!(!NullSink.degraded());
        let mut m = MemorySink::default();
        m.record(&rec(0));
        assert!(!m.degraded());
        m.set_failing(true);
        m.record(&rec(1));
        assert!(m.degraded());
        assert_eq!(m.records().len(), 1);
    }

    // Creating links on Windows needs a privilege or changes outside the
    // temp dir, so the link refusal runs on Unix (the Ubuntu CI job); the
    // Windows path uses the same check plus FILE_FLAG_OPEN_REPARSE_POINT.
    #[cfg(unix)]
    #[test]
    fn refuses_to_write_through_a_symlinked_file() {
        let dir = temp_dir("link");
        let target = dir.join("elsewhere.txt");
        fs::write(&target, "").unwrap();
        std::os::unix::fs::symlink(&target, dir.join(AUDIT_FILE)).unwrap();
        let mut sink = RotatingFileSink::new(&dir, 1024, 2);
        sink.record(&rec(0));
        assert!(sink.degraded());
        assert_eq!(fs::read_to_string(&target).unwrap(), "");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_symlinked_log_dir() {
        let base = temp_dir("linkdir");
        let real = base.join("real");
        fs::create_dir(&real).unwrap();
        let link = base.join("logs");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(is_link(&link).unwrap());
        let mut sink = RotatingFileSink::new(&link, 1024, 2);
        sink.record(&rec(0));
        assert!(sink.degraded());
        assert!(fs::read_dir(&real).unwrap().next().is_none());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn ip_detector() {
        for yes in [
            "203.0.113.7",
            "x 10.0.0.1:443",
            "2001:db8::1",
            "fe80::1%3",
            "::1",
        ] {
            assert!(contains_ip_like(yes), "{yes}");
        }
        for no in [
            "S-1-5-21-1-2-3-1001",
            "2026-11-28T00:00:00.000Z",
            "1.2.3",
            "{\"op\":\"unlock\"}",
            "C:\\nextfo\\exit.yaml",
        ] {
            assert!(!contains_ip_like(no), "{no}");
        }
    }
}
