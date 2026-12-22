//! Subscription-only journal. Secret bytes never implement Debug or enter error text.
//! Serialized by the existing ServiceCore lock; not a general concurrent store/ACID API.
//!
//! Recovery from a damaged journal (S-8): if reads report the storage
//! outcome as unconfirmed and no update settles it, stop the service
//! and run `nextfo-cli service repair-subscription-journal --sid
//! <caller-SID> --i-understand` as Administrator: it quarantines
//! (renames, never deletes) `subscription.transaction[.next]` under
//! `%ProgramData%\Nextfo\config\<caller-SID>\`. Then restart and run
//! one subscription update before trusting the stored values: until
//! then the journal, not the legacy files, decides which pair is
//! current, and after quarantine the legacy pair may be stale.
use super::{open_no_follow_regular, refuse_link, ConfigStore};
use crate::fs_trust::MAX_CLIENT_FILE_BYTES;
use crate::service_session::StoreItem;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
#[cfg(any(windows, test))]
use std::fs::OpenOptions;
use std::io::Read;
#[cfg(any(windows, test))]
use std::io::Write;
use std::path::{Path, PathBuf};

const JOURNAL_LIMIT: u64 = MAX_CLIENT_FILE_BYTES * 4 + 4096;
const JOURNAL: &str = "subscription.transaction";
const NEXT: &str = "subscription.transaction.next";
type Pair = (Option<Vec<u8>>, Option<Vec<u8>>);
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Error {
    #[cfg(any(windows, test))]
    Failed,
    /// A previously committed pair is already current and only its
    /// journal cleanup failed during settle (S-40): the new pair, not
    /// the previous one, is what reads return.
    #[cfg(any(windows, test))]
    CommittedPairCurrent,
    Unconfirmed,
}
impl Error {
    pub(super) fn message(self) -> &'static str {
        match self {
            #[cfg(any(windows, test))]
            Self::Failed => "subscription update failed; previous copy and URL retained",
            #[cfg(any(windows, test))]
            Self::CommittedPairCurrent => {
                "subscription update failed; the previously committed copy and URL remain current"
            }
            Self::Unconfirmed => {
                "subscription storage outcome unconfirmed; stored values unavailable; if this persists, stop the service and run `nextfo-cli service repair-subscription-journal --sid <SID> --i-understand` as Administrator"
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    #[cfg(any(windows, test))]
    PrepareWrite,
    #[cfg(any(windows, test))]
    PrepareRename,
    JournalRead,
    #[cfg(any(windows, test))]
    WriteUrl,
    #[cfg(any(windows, test))]
    WriteCopy,
    #[cfg(any(windows, test))]
    CommitWrite,
    #[cfg(any(windows, test))]
    CommitRename,
    #[cfg(any(windows, test))]
    CommitRead,
    #[cfg(any(windows, test))]
    RollbackUrl,
    #[cfg(any(windows, test))]
    RollbackCopy,
    #[cfg(any(windows, test))]
    RemoveUrl,
    #[cfg(any(windows, test))]
    RemoveCopy,
    #[cfg(any(windows, test))]
    Cleanup,
    #[cfg(any(windows, test))]
    RestoreReadback,
}
fn fault(store: &ConfigStore, point: Fault) -> Result<(), Error> {
    #[cfg(test)]
    {
        let mut queue = store.subscription_faults.lock().unwrap();
        if queue.front() == Some(&point) {
            queue.pop_front();
            return Err(Error::Unconfirmed);
        }
    }
    let _ = (store, point);
    Ok(())
}
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Prepared,
    Committed,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Blob {
    hex: String,
    sha256: String,
}
impl Blob {
    #[cfg(any(windows, test))]
    fn new(bytes: &[u8]) -> Self {
        Self {
            hex: bytes.iter().map(|b| format!("{b:02x}")).collect(),
            sha256: hash(bytes),
        }
    }
    fn bytes(&self) -> Result<Vec<u8>, Error> {
        if self.hex.len() as u64 > MAX_CLIENT_FILE_BYTES * 2 || !self.hex.len().is_multiple_of(2) {
            return Err(Error::Unconfirmed);
        }
        let bytes = self
            .hex
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| {
                let digit = |b| match b {
                    b'0'..=b'9' => Ok(b - b'0'),
                    b'a'..=b'f' => Ok(b - b'a' + 10),
                    _ => Err(Error::Unconfirmed),
                };
                Ok((digit(p[0])? << 4) | digit(p[1])?)
            })
            .collect::<Result<Vec<_>, Error>>()?;
        if hash(&bytes) != self.sha256 {
            return Err(Error::Unconfirmed);
        }
        Ok(bytes)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    version: u32,
    sid: String,
    phase: Phase,
    old_copy: Option<Blob>,
    old_url: Option<Blob>,
    new_copy_sha256: String,
    new_url_sha256: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    journal: Journal,
    sha256: String,
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn digest_shape(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn paths(store: &ConfigStore, sid: &str, create: bool) -> Result<(PathBuf, PathBuf), Error> {
    let path = store
        .item_path(sid, StoreItem::SubscriptionCopy, create)
        .map_err(|_| Error::Unconfirmed)?;
    let dir = path.parent().ok_or(Error::Unconfirmed)?;
    let journal = dir.join(JOURNAL);
    let next = dir.join(NEXT);
    // C-4: these link checks are only the early refusal. Every read
    // below opens through `open_no_follow_regular`, which refuses a
    // link or identity swap at open time and pins the verified object
    // by handle; publish creates `.next` with create_new (never
    // follows a planted link), tightens it no-follow, and rename
    // replaces a swapped-in link itself rather than its target, which
    // the next load then refuses. Residual: swapping the per-SID
    // directory itself requires write access to it, which is
    // SYSTEM/Administrators-only in production -- the same trust
    // domain as writing the legacy files directly.
    refuse_link(&journal)
        .and_then(|_| refuse_link(&next))
        .map_err(|_| Error::Unconfirmed)?;
    Ok((journal, next))
}

/// Validates a serialized journal envelope: version, owning SID, digest
/// shapes, envelope digest, and the integrity hash of each stored blob.
fn validate_envelope(bytes: &[u8], sid: &str) -> Result<Journal, Error> {
    let envelope: Envelope = serde_json::from_slice(bytes).map_err(|_| Error::Unconfirmed)?;
    let j = envelope.journal;
    if j.version != 1
        || j.sid != sid
        || !digest_shape(&j.new_copy_sha256)
        || j.new_url_sha256
            .as_deref()
            .is_some_and(|s| !digest_shape(s))
        || hash(&serde_json::to_vec(&j).map_err(|_| Error::Unconfirmed)?) != envelope.sha256
    {
        return Err(Error::Unconfirmed);
    }
    if let Some(b) = &j.old_copy {
        b.bytes()?;
    }
    if let Some(b) = &j.old_url {
        b.bytes()?;
    }
    Ok(j)
}

/// Completes or discards an orphaned `.next` record left by a publish
/// interrupted between writing `.next` and renaming it over the journal
/// (C-1). A well-formed record is renamed into place, completing that
/// publish; a damaged record is deleted and the read falls back to the
/// legacy files. Returns true when a journal file now exists.
fn heal_orphan_next(journal: &Path, next: &Path, sid: &str) -> Result<bool, Error> {
    // C-23: every discard path reports a failed delete as Unconfirmed
    // instead of pretending the orphan is gone (a surviving `.next`
    // would make the next publish fail create_new forever), and the
    // record is read through a bounded take, never whole-file.
    fn discard(next: &Path) -> Result<bool, Error> {
        match fs::remove_file(next) {
            Ok(()) => Ok(false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(_) => Err(Error::Unconfirmed),
        }
    }
    let meta = match fs::symlink_metadata(next) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return Err(Error::Unconfirmed),
    };
    if !meta.is_file() || meta.len() > JOURNAL_LIMIT {
        return discard(next);
    }
    let bytes = match open_no_follow_regular(next) {
        Ok(file) => {
            let mut bytes = Vec::new();
            match file.take(JOURNAL_LIMIT + 1).read_to_end(&mut bytes) {
                Ok(_) => bytes,
                Err(_) => return discard(next),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(_) => return discard(next),
    };
    if bytes.len() as u64 > JOURNAL_LIMIT {
        return discard(next);
    }
    match validate_envelope(&bytes, sid) {
        Ok(_) => {
            // C-22: a healed record gets the same permission
            // tightening publish applies before rename; it must not
            // sit in place with inherited permissions.
            #[cfg(any(windows, test))]
            tighten_journal_record(next)?;
            match fs::rename(next, journal) {
                Ok(()) => Ok(true),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(_) => Err(Error::Unconfirmed),
            }
        }
        Err(_) => discard(next),
    }
}

fn load(store: &ConfigStore, sid: &str) -> Result<Option<Journal>, Error> {
    let (path, next) = paths(store, sid, false)?;
    fault(store, Fault::JournalRead)?;
    let file = match open_no_follow_regular(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if !heal_orphan_next(&path, &next, sid)? {
                return Ok(None);
            }
            open_no_follow_regular(&path).map_err(|_| Error::Unconfirmed)?
        }
        Err(_) => return Err(Error::Unconfirmed),
    };
    if file.metadata().map_err(|_| Error::Unconfirmed)?.len() > JOURNAL_LIMIT {
        return Err(Error::Unconfirmed);
    }
    let mut bytes = Vec::new();
    file.take(JOURNAL_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Unconfirmed)?;
    if bytes.len() as u64 > JOURNAL_LIMIT {
        return Err(Error::Unconfirmed);
    }
    let j = validate_envelope(&bytes, sid)?;
    Ok(Some(j))
}
#[cfg(any(windows, test))]
fn publish(store: &ConfigStore, sid: &str, journal: Journal) -> Result<String, Error> {
    let (path, next) = paths(store, sid, true)?;
    let committed = journal.phase == Phase::Committed;
    fault(
        store,
        if committed {
            Fault::CommitWrite
        } else {
            Fault::PrepareWrite
        },
    )?;
    let digest = hash(&serde_json::to_vec(&journal).map_err(|_| Error::Unconfirmed)?);
    let bytes = serde_json::to_vec(&Envelope {
        journal,
        sha256: digest.clone(),
    })
    .map_err(|_| Error::Unconfirmed)?;
    if bytes.len() as u64 > JOURNAL_LIMIT {
        return Err(Error::Unconfirmed);
    }
    let mut file = create_next_record(&next)?;
    // The journal carries the old pair in the clear: the hex encoding
    // is not encryption, and rollback needs the bytes, so storing only
    // hashes cannot replace them. Restrict the record before any of
    // those bytes are written (C-3): unix creates it 0600 outright,
    // Windows resets the empty file to the SYSTEM/Administrators-only
    // descriptor first, so the record never sits readable with
    // inherited permissions while it is written and synced. On failure
    // the record is deleted and the publish fails instead of leaving a
    // readable copy behind. The trust domain is the store directory
    // itself (SYSTEM/Administrators); the file must never leave it.
    if let Err(error) = tighten_journal_record(&next) {
        drop(file);
        let _ = remove_if_present(&next);
        return Err(error);
    }
    let written = file
        .write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| Error::Unconfirmed);
    drop(file);
    if let Err(error) = written {
        let _ = remove_if_present(&next);
        return Err(error);
    }
    fault(
        store,
        if committed {
            Fault::CommitRename
        } else {
            Fault::PrepareRename
        },
    )?;
    fs::rename(next, path).map_err(|_| Error::Unconfirmed)?;
    Ok(digest)
}
/// Creates the empty `.next` record with `create_new` (a pre-planted
/// file or link is never followed or truncated). On unix the mode is
/// 0600 from creation, before [`tighten_journal_record`] and before any
/// journal bytes are written (C-3); on Windows the caller resets the
/// ACL of the still-empty file before writing.
#[cfg(any(windows, test))]
fn create_next_record(next: &Path) -> Result<fs::File, Error> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(next).map_err(|_| Error::Unconfirmed)
}

/// Restricts a freshly created `.next` journal record before publish.
/// Production Windows resets it to the SYSTEM/Administrators-only
/// descriptor used for log files; unix test builds set 0600 instead.
/// Windows test builds skip the reset: the test process may not hold
/// the privilege to change a file's owner, and the tightening itself
/// is a production-only, compile-verified path (no Windows test run
/// exercises it).
#[cfg(any(windows, test))]
fn tighten_journal_record(next: &Path) -> Result<(), Error> {
    #[cfg(all(windows, not(test)))]
    {
        crate::windows::logdir::reset_acl_no_follow(next, false).map_err(|_| Error::Unconfirmed)
    }
    #[cfg(all(not(windows), test))]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(next, fs::Permissions::from_mode(0o600)).map_err(|_| Error::Unconfirmed)
    }
    #[cfg(all(windows, test))]
    {
        let _ = next;
        Ok(())
    }
}

#[cfg(any(windows, test))]
fn read_published(store: &ConfigStore, sid: &str, expected: &str) -> Result<Journal, Error> {
    let journal = load(store, sid)?.ok_or(Error::Unconfirmed)?;
    if hash(&serde_json::to_vec(&journal).map_err(|_| Error::Unconfirmed)?) != expected {
        return Err(Error::Unconfirmed);
    }
    Ok(journal)
}
fn expected_new(store: &ConfigStore, sid: &str, j: &Journal) -> Result<Pair, Error> {
    let copy = store
        .read_legacy(sid, StoreItem::SubscriptionCopy)
        .map_err(|_| Error::Unconfirmed)?
        .ok_or(Error::Unconfirmed)?;
    let url = store
        .read_legacy(sid, StoreItem::SubscriptionUrl)
        .map_err(|_| Error::Unconfirmed)?;
    if hash(&copy) != j.new_copy_sha256 || url.as_deref().map(hash) != j.new_url_sha256 {
        return Err(Error::Unconfirmed);
    }
    Ok((Some(copy), url))
}
fn remove_if_present(path: &std::path::Path) -> Result<(), Error> {
    refuse_link(path).map_err(|_| Error::Unconfirmed)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(Error::Unconfirmed),
    }
}
fn cleanup(store: &ConfigStore, sid: &str) -> Result<(), Error> {
    #[cfg(any(windows, test))]
    fault(store, Fault::Cleanup)?;
    let (path, next) = paths(store, sid, false)?;
    // Never remove the trusted view before an incomplete next record is removed.
    remove_if_present(&next)?;
    remove_if_present(&path)
}
#[cfg(any(windows, test))]
fn old_pair_matches(store: &ConfigStore, sid: &str, j: &Journal) -> Result<(), Error> {
    let actual_copy = store
        .read_legacy(sid, StoreItem::SubscriptionCopy)
        .map_err(|_| Error::Unconfirmed)?;
    let actual_url = store
        .read_legacy(sid, StoreItem::SubscriptionUrl)
        .map_err(|_| Error::Unconfirmed)?;
    if actual_copy != j.old_copy.as_ref().map(Blob::bytes).transpose()?
        || actual_url != j.old_url.as_ref().map(Blob::bytes).transpose()?
    {
        return Err(Error::Unconfirmed);
    }
    Ok(())
}
#[cfg(any(windows, test))]
fn failure_outcome(
    store: &ConfigStore,
    sid: &str,
    j: &Journal,
    expected: &str,
    restored: bool,
) -> Error {
    match load(store, sid) {
        Ok(Some(saved)) if saved.phase == Phase::Prepared => {
            match read_published(store, sid, expected) {
                // A digest match alone does not prove the rollback: the
                // stored pair itself must equal the journal's old pair,
                // or the outcome stays Unconfirmed and the journal is
                // retained for retry.
                Ok(current) if current.phase == Phase::Prepared => {
                    if old_pair_matches(store, sid, j).is_ok() {
                        Error::Failed
                    } else {
                        Error::Unconfirmed
                    }
                }
                _ => Error::Unconfirmed,
            }
        }
        Ok(None) if restored || old_pair_matches(store, sid, j).is_ok() => Error::Failed,
        _ => Error::Unconfirmed,
    }
}
#[cfg(any(windows, test))]
fn restore(store: &ConfigStore, sid: &str, j: &Journal) -> Result<(), Error> {
    for (item, old, write_fault, remove_fault) in [
        (
            StoreItem::SubscriptionUrl,
            &j.old_url,
            Fault::RollbackUrl,
            Fault::RemoveUrl,
        ),
        (
            StoreItem::SubscriptionCopy,
            &j.old_copy,
            Fault::RollbackCopy,
            Fault::RemoveCopy,
        ),
    ] {
        match old {
            Some(blob) => {
                fault(store, write_fault)?;
                store
                    .write_legacy(sid, item, &blob.bytes()?)
                    .map_err(|_| Error::Unconfirmed)?;
            }
            None => {
                fault(store, remove_fault)?;
                remove_if_present(
                    &store
                        .item_path(sid, item, false)
                        .map_err(|_| Error::Unconfirmed)?,
                )?;
            }
        }
    }
    fault(store, Fault::RestoreReadback)?;
    old_pair_matches(store, sid, j)?;
    cleanup(store, sid)
}
pub(super) fn read_view(
    store: &ConfigStore,
    sid: &str,
    item: StoreItem,
) -> Result<Option<Option<Vec<u8>>>, Error> {
    let Some(j) = load(store, sid)? else {
        return Ok(None);
    };
    match j.phase {
        Phase::Prepared => Ok(Some(match item {
            StoreItem::SubscriptionCopy => j.old_copy.as_ref().map(Blob::bytes).transpose()?,
            StoreItem::SubscriptionUrl => j.old_url.as_ref().map(Blob::bytes).transpose()?,
            StoreItem::Landing | StoreItem::ExitList => return Err(Error::Unconfirmed),
        })),
        Phase::Committed => {
            let (copy, url) = expected_new(store, sid, &j)?;
            // C-3: the legacy pair is hash-verified as the committed
            // pair, so the journal (which still carries the old pair
            // in the clear) has nothing left to protect: remove it on
            // the read path instead of retaining it until the next
            // save. Best-effort: a failed removal keeps the journal
            // for the next read/save to retry and does not change the
            // verified pair being returned. Crash safety: cleanup
            // runs only after verification, removes `.next` before
            // the journal, and a crash in between just re-verifies
            // and retries on the next read. Callers are serialized
            // by the ServiceCore lock (see module docs), so no save
            // can be publishing while this runs.
            let _ = cleanup(store, sid);
            Ok(Some(match item {
                StoreItem::SubscriptionCopy => copy,
                StoreItem::SubscriptionUrl => url,
                StoreItem::Landing | StoreItem::ExitList => return Err(Error::Unconfirmed),
            }))
        }
    }
}
pub(super) fn require_legacy_write(store: &ConfigStore, sid: &str) -> Result<(), Error> {
    if load(store, sid)?.is_some() {
        return Err(Error::Unconfirmed);
    }
    Ok(())
}
#[cfg(any(windows, test))]
pub(super) fn save(
    store: &ConfigStore,
    sid: &str,
    copy: &[u8],
    new_url: Option<&[u8]>,
) -> Result<(), Error> {
    if copy.len() as u64 > MAX_CLIENT_FILE_BYTES
        || new_url.is_some_and(|u| u.len() as u64 > MAX_CLIENT_FILE_BYTES)
    {
        return Err(Error::Failed);
    }
    // A restarted process must settle its existing protected record before a new update.
    if let Some(j) = load(store, sid)? {
        match j.phase {
            Phase::Prepared => {
                // S-40: Failed claims the previous pair is retained;
                // only report it when the stored pair actually matches
                // the journal's old pair, else the outcome is
                // Unconfirmed and the journal stays for retry.
                if restore(store, sid, &j).is_err() {
                    return Err(if old_pair_matches(store, sid, &j).is_ok() {
                        Error::Failed
                    } else {
                        Error::Unconfirmed
                    });
                }
            }
            Phase::Committed => {
                expected_new(store, sid, &j)?;
                if cleanup(store, sid).is_err() {
                    return Err(Error::CommittedPairCurrent);
                }
            }
        }
    }
    let old_copy = store
        .read_legacy(sid, StoreItem::SubscriptionCopy)
        .map_err(|_| Error::Unconfirmed)?;
    let old_url = store
        .read_legacy(sid, StoreItem::SubscriptionUrl)
        .map_err(|_| Error::Unconfirmed)?;
    let url = new_url.map(|u| u.to_vec()).or_else(|| old_url.clone());
    let mut j = Journal {
        version: 1,
        sid: sid.into(),
        phase: Phase::Prepared,
        old_copy: old_copy.as_deref().map(Blob::new),
        old_url: old_url.as_deref().map(Blob::new),
        new_copy_sha256: hash(copy),
        new_url_sha256: url.as_deref().map(hash),
    };
    let prepared_digest = publish(store, sid, j)?;
    j = read_published(store, sid, &prepared_digest)?;
    if j.phase != Phase::Prepared {
        return Err(Error::Unconfirmed);
    }
    let writes = (|| {
        if let Some(u) = new_url {
            fault(store, Fault::WriteUrl)?;
            store
                .write_legacy(sid, StoreItem::SubscriptionUrl, u)
                .map_err(|_| Error::Unconfirmed)?;
        }
        fault(store, Fault::WriteCopy)?;
        store
            .write_legacy(sid, StoreItem::SubscriptionCopy, copy)
            .map_err(|_| Error::Unconfirmed)?;
        expected_new(store, sid, &j)
    })();
    if writes.is_err() {
        // Known failure requires THIS old view, or confirmed restoration of THIS pair.
        let restored = restore(store, sid, &j).is_ok();
        return Err(failure_outcome(store, sid, &j, &prepared_digest, restored));
    }
    j.phase = Phase::Committed;
    // Error/unknown at the only commit point must not be called confirmed rollback.
    let committed_digest = publish(store, sid, j)?;
    fault(store, Fault::CommitRead)?;
    let committed = read_published(store, sid, &committed_digest)?;
    if committed.phase != Phase::Committed {
        return Err(Error::Unconfirmed);
    }
    expected_new(store, sid, &committed)?;
    // Cleanup is housekeeping AFTER confirmed commit: never turn it into ordinary Failed.
    let _ = cleanup(store, sid);
    Ok(())
}
#[cfg(test)]
#[path = "subscription_store_tests.rs"]
mod tests;
