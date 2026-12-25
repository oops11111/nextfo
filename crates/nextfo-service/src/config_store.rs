//! Per-caller protected config store (M5 PR-e1), platform-independent.
//!
//! Layout: `<base>\<SID>\<item>` with `<base>` =
//! `%ProgramData%\Nextfo\config`, created / reset to SYSTEM +
//! Administrators at service start (the per-SID directories inherit that
//! DACL). Each caller only ever reaches its own directory: the SID comes
//! from the pipe client's token and must be well-formed
//! ([`crate::service_session::store_dir_name`]).
//!
//! Reparse points are refused at every level (base, SID directory, item).
//! Writes go to a temporary file in the same directory and are then
//! renamed over the item, so a reader never sees half a file.
//!
//! Tests use a temp base and a plain directory maker; they never touch
//! the real `%ProgramData%`.

#[path = "subscription_store.rs"]
mod subscription;
#[cfg(test)]
pub(crate) use subscription::Fault as SubscriptionFault;

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use nextfo_core::secret::SecretBytes;

use crate::audit::is_link;
use crate::exit_list::{ExitError, ExitId, ExitKind, ExitList};
use crate::fs_trust::MAX_CLIENT_FILE_BYTES;
use crate::protocol::CountryCode;
use crate::service_session::{store_dir_name, StoreItem};

/// What is known about an exit before it has an id.
pub struct NewExit<'a> {
    pub kind: ExitKind,
    pub name: &'a str,
    pub protocol: &'a str,
    pub country: Option<CountryCode>,
    pub imported_at: u64,
}

impl NewExit<'_> {
    fn add_to(&self, list: &mut ExitList) -> Result<ExitId, ExitError> {
        list.add(
            self.kind,
            self.name,
            self.protocol,
            self.country,
            self.imported_at,
        )
    }
}

fn exit_blob_name(id: ExitId) -> String {
    format!("exit-{id}.yaml")
}

/// Whether `name` is the credential file of one exit (`exit-e<N>.yaml`).
pub fn is_exit_blob_name(name: &str) -> bool {
    name.strip_prefix("exit-")
        .and_then(|s| s.strip_suffix(".yaml"))
        .and_then(ExitId::parse)
        .is_some()
}

/// Creates one directory level (Windows: with the protected DACL).
pub type DirMaker = fn(&Path) -> io::Result<()>;

/// Plain `create_dir` (tests, non-Windows).
pub fn plain_dir(p: &Path) -> io::Result<()> {
    std::fs::create_dir(p)
}

/// The store under `base`.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    base: PathBuf,
    make_dir: DirMaker,
    #[cfg(test)]
    subscription_faults:
        std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<subscription::Fault>>>,
}

/// Opens the regular file at `path` without following a link (C-4).
///
/// The path check and the open are one decision: on Windows the object
/// is opened with `FILE_FLAG_OPEN_REPARSE_POINT` and refused through
/// its handle if it is a reparse point or directory; elsewhere the
/// link metadata, the opened handle and a post-open link metadata
/// must all name the same regular file (device + inode on unix), so a
/// link or file swapped in between check and open is refused, and the
/// returned handle pins the verified object for the read. A missing
/// file stays `NotFound` for the callers that treat it as absent.
///
/// Residual: swapping a parent directory still needs write access to
/// the per-SID directory (SYSTEM/Administrators-only in production),
/// the same trust domain as writing the stored files directly.
fn open_no_follow_regular(path: &Path) -> io::Result<std::fs::File> {
    #[cfg(windows)]
    {
        crate::windows::fs_trust::open_regular_no_follow(path)
    }
    #[cfg(not(windows))]
    {
        let meta = std::fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "link or not a regular file",
            ));
        }
        let file = std::fs::File::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let opened = file.metadata()?;
            let now = std::fs::symlink_metadata(path)?;
            if now.file_type().is_symlink()
                || !now.is_file()
                || now.dev() != opened.dev()
                || now.ino() != opened.ino()
                || meta.dev() != opened.dev()
                || meta.ino() != opened.ino()
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "file identity changed while opening",
                ));
            }
        }
        Ok(file)
    }
}

fn refuse_link(p: &Path) -> Result<(), String> {
    match is_link(p) {
        Ok(false) => Ok(()),
        Ok(true) => Err("the config store contains a reparse point; refused".into()),
        Err(_) => Err("the config store could not be inspected".into()),
    }
}

/// Creates a fresh temporary file next to `path` with an unpredictable
/// name (C-24). Existing names are never reused or followed.
fn create_temp_item(path: &Path) -> Result<(PathBuf, std::fs::File), String> {
    static NEXT_TEMP_ITEM: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let parent = path.parent().ok_or("could not write the config item")?;
    let stem = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "item".to_string());
    for _ in 0..64 {
        let counter = NEXT_TEMP_ITEM.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut state = (nanos as u64)
            ^ ((nanos >> 64) as u64)
            ^ u64::from(std::process::id()).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            ^ counter.wrapping_mul(0xbf58_476d_1ce4_e5b9);
        // xorshift64*: enough to make the name unguessable in practice;
        // create_new is the actual safety property.
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let token = state.wrapping_mul(0x2545_f491_4f6c_dd1d);
        let tmp = parent.join(format!(".{stem}.{token:016x}.tmp"));
        refuse_link(&tmp)?;
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(file) => return Ok((tmp, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err("could not write the config item".into()),
        }
    }
    Err("could not write the config item".into())
}

impl ConfigStore {
    /// A store under `base` (which must already exist and be protected).
    pub fn new(base: PathBuf, make_dir: DirMaker) -> Self {
        Self {
            base,
            make_dir,
            #[cfg(test)]
            subscription_faults: Default::default(),
        }
    }

    /// The base directory.
    pub fn base(&self) -> &Path {
        &self.base
    }

    fn item_path(&self, sid: &str, item: StoreItem, create: bool) -> Result<PathBuf, String> {
        self.named_path(sid, item.file_name(), create)
    }

    /// `file` must be a name this module builds, never caller input.
    fn named_path(&self, sid: &str, file: &str, create: bool) -> Result<PathBuf, String> {
        let name = store_dir_name(sid).ok_or("caller identity is not a valid SID")?;
        refuse_link(&self.base)?;
        let dir = self.base.join(name);
        refuse_link(&dir)?;
        if create && !dir.is_dir() {
            (self.make_dir)(&dir).map_err(|_| "could not create the per-user config directory")?;
            refuse_link(&dir)?;
        }
        let path = dir.join(file);
        refuse_link(&path)?;
        Ok(path)
    }

    /// Replaces `item` for `sid`. Subscription pairs use the private journal.
    pub fn write(&self, sid: &str, item: StoreItem, bytes: &[u8]) -> Result<(), String> {
        if item.is_subscription() {
            subscription::require_legacy_write(self, sid).map_err(|e| e.message().to_string())?;
        }
        self.write_legacy(sid, item, bytes)
    }

    fn write_legacy(&self, sid: &str, item: StoreItem, bytes: &[u8]) -> Result<(), String> {
        self.write_named(sid, item.file_name(), bytes)
    }

    fn write_named(&self, sid: &str, file_name: &str, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() as u64 > MAX_CLIENT_FILE_BYTES {
            return Err("item too large".into());
        }
        let path = self.named_path(sid, file_name, true)?;
        // C-24: the temporary name is unpredictable and created with
        // create_new, so a pre-planted file or link at a guessed name
        // is never followed or truncated; a failed cleanup of our own
        // temporary is reported instead of swallowed.
        let (tmp, mut file) = create_temp_item(&path)?;
        let written = file
            .write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|_| "could not write the config item".to_string());
        drop(file);
        if let Err(error) = written {
            return match std::fs::remove_file(&tmp) {
                Ok(()) => Err(error),
                Err(_) => Err("could not write the config item or remove its temporary".into()),
            };
        }
        std::fs::rename(&tmp, &path).map_err(|_| {
            let _ = std::fs::remove_file(&tmp);
            "could not replace the config item".to_string()
        })
    }

    /// Reads `item` for `sid`; `Ok(None)` if it was never written.
    pub fn read(&self, sid: &str, item: StoreItem) -> Result<Option<Vec<u8>>, String> {
        if item.is_subscription() {
            if let Some(view) =
                subscription::read_view(self, sid, item).map_err(|e| e.message().to_string())?
            {
                return Ok(view);
            }
        }
        if item == StoreItem::Landing {
            return self.read_active_exit(sid);
        }
        self.read_legacy(sid, item)
    }

    /// The exit `connect` uses. The selected entry of the exit list is the
    /// source of truth. `landing.yaml`, while it exists, is an exit that has
    /// been written but not selected yet (a new import, or the file of an
    /// earlier version) and wins until [`Self::activate_exit`] removes it.
    fn read_active_exit(&self, sid: &str) -> Result<Option<Vec<u8>>, String> {
        if let Some(bytes) = self.read_legacy(sid, StoreItem::Landing)? {
            return Ok(Some(bytes));
        }
        let list = self.load_exit_list(sid)?;
        let Some(id) = list.selected().map(|entry| entry.id) else {
            return Ok(None);
        };
        match self.read_exit_blob(sid, id)? {
            Some(bytes) => Ok(Some(bytes)),
            // Never fall back to some other exit.
            None => Err("the selected exit's credentials are missing".into()),
        }
    }

    /// The caller's exit list; empty if none was ever saved. A damaged file
    /// is an error, never silently an empty list.
    pub fn load_exit_list(&self, sid: &str) -> Result<ExitList, String> {
        let Some(bytes) = self.read(sid, StoreItem::ExitList)? else {
            return Ok(ExitList::new());
        };
        ExitList::from_json(&bytes).map_err(|e| e.to_string())
    }

    /// Replaces the caller's exit list.
    pub fn save_exit_list(&self, sid: &str, list: &ExitList) -> Result<(), String> {
        let bytes = list.to_json().map_err(|e| e.to_string())?;
        self.write(sid, StoreItem::ExitList, &bytes)
    }

    /// Stores one exit's credential file, then lists it. The file is written
    /// first: a crash in between leaves an unlisted file that the next add
    /// overwrites, never a listed exit without its credentials. Callers are
    /// serialized by the `ServiceCore` lock.
    pub fn add_exit(&self, sid: &str, exit: NewExit<'_>, blob: &[u8]) -> Result<ExitId, String> {
        let mut list = self.load_exit_list(sid)?;
        let added = exit.add_to(&mut list);
        let id = added.map_err(|e| e.to_string())?;
        self.write_named(sid, &exit_blob_name(id), blob)?;
        self.save_exit_list(sid, &list)?;
        Ok(id)
    }

    /// One exit's credential file; `Ok(None)` if it does not exist.
    pub fn read_exit_blob(&self, sid: &str, id: ExitId) -> Result<Option<Vec<u8>>, String> {
        self.read_named(sid, &exit_blob_name(id))
    }

    /// Removes an exit from the list, then deletes its credential file. In
    /// that order a crash cannot leave a listed exit without credentials.
    /// The exit `connect` currently reads is refused: removing it would leave
    /// its file in use while the list no longer shows it.
    pub fn remove_exit(&self, sid: &str, id: ExitId) -> Result<(), String> {
        let (mut list, active) = self.list_exits(sid)?;
        if active == Some(id) {
            return Err("switch to another exit before removing this one".into());
        }
        list.remove(id).map_err(|e| e.to_string())?;
        self.save_exit_list(sid, &list)?;
        let path = self.named_path(sid, &exit_blob_name(id), false)?;
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("could not remove the exit credentials".into()),
        }
    }

    /// Adds an exit file to the list unless an entry already holds the same
    /// bytes, and returns its id. If it is the file just written to
    /// `landing.yaml`, it becomes the selected exit.
    /// Returns the id and whether a new entry was added (`false` when the
    /// same bytes were already listed, S-45).
    pub fn record_exit(
        &self,
        sid: &str,
        exit: NewExit<'_>,
        blob: &[u8],
    ) -> Result<(ExitId, bool), String> {
        let list = self.load_exit_list(sid)?;
        let (id, added) = match self.find_exit(sid, &list, blob)? {
            Some(id) => (id, false),
            None => (self.add_exit(sid, exit, blob)?, true),
        };
        let pending = self.read_legacy(sid, StoreItem::Landing)?;
        if pending.map(SecretBytes::from).as_deref() == Some(blob) {
            self.activate_exit(sid, id)?;
        }
        Ok((id, added))
    }

    /// The list and the entry `connect` would use now.
    pub fn list_exits(&self, sid: &str) -> Result<(ExitList, Option<ExitId>), String> {
        let list = self.load_exit_list(sid)?;
        let pending = self.read_legacy(sid, StoreItem::Landing)?;
        let active = match pending.map(SecretBytes::from) {
            Some(bytes) => self.find_exit(sid, &list, &bytes)?,
            None => list.selected().map(|entry| entry.id),
        };
        Ok((list, active))
    }

    /// Selects a listed exit. The list is saved first; removing
    /// `landing.yaml` afterwards is what makes the selection take effect, so a
    /// crash in between leaves the previous exit in use.
    pub fn activate_exit(&self, sid: &str, id: ExitId) -> Result<(), String> {
        let mut list = self.load_exit_list(sid)?;
        list.select(id).map_err(|e| e.to_string())?;
        if self.read_exit_blob(sid, id)?.is_none() {
            return Err("the exit's credentials are missing".into());
        }
        self.save_exit_list(sid, &list)?;
        let path = self.named_path(sid, StoreItem::Landing.file_name(), false)?;
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("could not switch to the selected exit".into()),
        }
    }

    fn find_exit(&self, sid: &str, list: &ExitList, blob: &[u8]) -> Result<Option<ExitId>, String> {
        for entry in list.entries() {
            let stored = self.read_exit_blob(sid, entry.id)?.map(SecretBytes::from);
            if stored.as_deref() == Some(blob) {
                return Ok(Some(entry.id));
            }
        }
        Ok(None)
    }

    #[cfg(any(windows, test))]
    pub(crate) fn write_subscription(
        &self,
        sid: &str,
        copy: &[u8],
        new_url: Option<&[u8]>,
    ) -> Result<(), String> {
        subscription::save(self, sid, copy, new_url).map_err(|e| e.message().to_string())
    }

    #[cfg(test)]
    pub(crate) fn inject_subscription_faults(&self, faults: &[SubscriptionFault]) {
        self.subscription_faults
            .lock()
            .unwrap()
            .extend(faults.iter().copied());
    }

    #[cfg(test)]
    pub(crate) fn assert_subscription_faults_consumed(&self) {
        assert!(
            self.subscription_faults.lock().unwrap().is_empty(),
            "subscription fault point was not reached"
        );
    }

    fn read_legacy(&self, sid: &str, item: StoreItem) -> Result<Option<Vec<u8>>, String> {
        self.read_named(sid, item.file_name())
    }

    fn read_named(&self, sid: &str, file_name: &str) -> Result<Option<Vec<u8>>, String> {
        let path = self.named_path(sid, file_name, false)?;
        // C-24: bounded take from the opened file; a size check on a
        // separate metadata call cannot bound a swapped-in larger file.
        // C-4: the open itself refuses links / identity swaps.
        let file = match open_no_follow_regular(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("could not read the config item".into()),
        };
        let mut bytes = Vec::new();
        file.take(MAX_CLIENT_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "could not read the config item".to_string())?;
        if bytes.len() as u64 > MAX_CLIENT_FILE_BYTES {
            return Err("config item too large".into());
        }
        Ok(Some(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SID_A: &str = "S-1-5-21-1000000001-1000000002-1000000003-1001";
    const SID_B: &str = "S-1-5-21-1000000001-1000000002-1000000003-1002";

    #[test]
    fn exit_list_round_trips_and_is_per_sid() {
        let base = temp_base("exits");
        let s = ConfigStore::new(base.clone(), plain_dir);
        assert!(s.load_exit_list(SID_A).unwrap().is_empty());

        let mut list = ExitList::new();
        let kind = ExitKind::LandingFile;
        let added = list.add(kind, "tokyo", "ss-aead", None, 1);
        list.select(added.unwrap()).unwrap();
        s.save_exit_list(SID_A, &list).unwrap();

        assert_eq!(s.load_exit_list(SID_A).unwrap(), list);
        assert!(s.load_exit_list(SID_B).unwrap().is_empty());
        assert!(base.join(SID_A).join("exits.json").is_file());
        // Selected but without its file: an error, not some other exit.
        assert!(s.read(SID_A, StoreItem::Landing).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    fn link_exit(name: &str) -> NewExit<'_> {
        NewExit {
            kind: ExitKind::LinkNode,
            name,
            protocol: "ss-aead",
            country: None,
            imported_at: 1,
        }
    }

    #[test]
    fn exit_blobs_are_stored_per_id_and_removed_with_their_entry() {
        let base = temp_base("exit-blobs");
        let s = ConfigStore::new(base.clone(), plain_dir);
        let a = s.add_exit(SID_A, link_exit("a"), b"secret-a").unwrap();
        let b = s.add_exit(SID_A, link_exit("b"), b"secret-b").unwrap();
        let read = s.read_exit_blob(SID_A, a).unwrap();
        assert_eq!(read.as_deref(), Some(&b"secret-a"[..]));
        assert_eq!(s.read_exit_blob(SID_B, a).unwrap(), None);

        s.remove_exit(SID_A, a).unwrap();
        assert_eq!(s.read_exit_blob(SID_A, a).unwrap(), None);
        assert!(s.read_exit_blob(SID_A, b).unwrap().is_some());
        assert_eq!(s.load_exit_list(SID_A).unwrap().len(), 1);
        assert!(s.remove_exit(SID_A, a).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn recording_is_deduplicated_and_activation_switches_the_landing() {
        let base = temp_base("activate");
        let s = ConfigStore::new(base.clone(), plain_dir);
        let (a, added) = s.record_exit(SID_A, link_exit("a"), b"exit-a").unwrap();
        assert!(added);
        let (b, _) = s.record_exit(SID_A, link_exit("b"), b"exit-b").unwrap();
        let (again, added) = s.record_exit(SID_A, link_exit("c"), b"exit-a").unwrap();
        assert_eq!(again, a);
        assert!(!added, "duplicate bytes are not a new exit");
        assert_eq!(s.list_exits(SID_A).unwrap().0.len(), 2);
        assert_eq!(s.list_exits(SID_A).unwrap().1, None);

        s.activate_exit(SID_A, b).unwrap();
        let landing = s.read(SID_A, StoreItem::Landing).unwrap();
        assert_eq!(landing.as_deref(), Some(&b"exit-b"[..]));
        assert_eq!(s.list_exits(SID_A).unwrap().1, Some(b));

        assert!(s.remove_exit(SID_A, b).is_err());
        assert_eq!(s.list_exits(SID_A).unwrap().0.len(), 2);

        // A landing written elsewhere is reflected, not overridden.
        s.write(SID_A, StoreItem::Landing, b"exit-a").unwrap();
        assert_eq!(s.list_exits(SID_A).unwrap().1, Some(a));

        s.remove_exit(SID_A, b).unwrap();
        assert!(s.activate_exit(SID_A, b).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn the_selected_exit_is_the_truth_once_an_import_is_consumed() {
        let base = temp_base("truth");
        let s = ConfigStore::new(base.clone(), plain_dir);
        let pending = base.join(SID_A).join("landing.yaml");

        s.write(SID_A, StoreItem::Landing, b"file-a").unwrap();
        let (a, _) = s.record_exit(SID_A, link_exit("a"), b"file-a").unwrap();
        assert!(!pending.exists());
        let used = s.read(SID_A, StoreItem::Landing).unwrap();
        assert_eq!(used.as_deref(), Some(&b"file-a"[..]));

        // Adding another exit does not switch to it.
        let (b, _) = s.record_exit(SID_A, link_exit("b"), b"node-b").unwrap();
        assert_eq!(s.list_exits(SID_A).unwrap().1, Some(a));
        s.activate_exit(SID_A, b).unwrap();
        let used = s.read(SID_A, StoreItem::Landing).unwrap();
        assert_eq!(used.as_deref(), Some(&b"node-b"[..]));

        // A newly written file wins until it is recorded.
        s.write(SID_A, StoreItem::Landing, b"file-c").unwrap();
        let used = s.read(SID_A, StoreItem::Landing).unwrap();
        assert_eq!(used.as_deref(), Some(&b"file-c"[..]));
        assert_eq!(s.list_exits(SID_A).unwrap().1, None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn exit_blob_names_are_recognised_exactly() {
        assert!(is_exit_blob_name("exit-e1.yaml"));
        assert!(is_exit_blob_name("exit-e42.yaml"));
        for other in "exit-.yaml|exit-e01.yaml|exit-1.yaml|exit-e1.yml|exits.json".split('|') {
            assert!(!is_exit_blob_name(other), "{other}");
        }
    }

    #[test]
    fn a_damaged_exit_list_is_an_error_not_an_empty_list() {
        let base = temp_base("exits-bad");
        let s = ConfigStore::new(base.clone(), plain_dir);
        s.write(SID_A, StoreItem::ExitList, b"junk").unwrap();
        assert!(s.load_exit_list(SID_A).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    fn temp_base(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "nextfo-store-test-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn items_are_per_sid_and_separate() {
        let base = temp_base("sep");
        let s = ConfigStore::new(base.clone(), plain_dir);
        assert_eq!(s.read(SID_A, StoreItem::Landing).unwrap(), None);
        s.write(SID_A, StoreItem::Landing, b"landing-a").unwrap();
        s.write(SID_A, StoreItem::Landing, b"landing-a2").unwrap();
        assert_eq!(
            s.read(SID_A, StoreItem::Landing).unwrap().as_deref(),
            Some(&b"landing-a2"[..])
        );
        assert_eq!(s.read(SID_A, StoreItem::SubscriptionUrl).unwrap(), None);
        assert_eq!(s.read(SID_B, StoreItem::Landing).unwrap(), None);
        assert!(base.join(SID_A).join("landing.yaml").is_file());
        assert!(!base.join(SID_A).join("landing.tmp").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn malformed_sids_never_reach_the_filesystem() {
        let base = temp_base("sid");
        let s = ConfigStore::new(base.clone(), plain_dir);
        for bad in ["", "..", "unknown", r"S-1-5-18\..\x", "S-1-5-18/x"] {
            assert!(s.write(bad, StoreItem::Landing, b"x").is_err(), "{bad}");
            assert!(s.read(bad, StoreItem::Landing).is_err(), "{bad}");
        }
        assert_eq!(std::fs::read_dir(&base).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn oversized_items_are_refused() {
        let base = temp_base("big");
        let s = ConfigStore::new(base.clone(), plain_dir);
        let big = vec![b'a'; MAX_CLIENT_FILE_BYTES as usize + 1];
        assert!(s.write(SID_A, StoreItem::Landing, &big).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn oversized_stored_item_read_is_bounded_and_no_temp_left() {
        // C-24: a swapped-in oversized file is refused by the bounded
        // read, and writes leave no temporary behind.
        let base = temp_base("bounded");
        let s = ConfigStore::new(base.clone(), plain_dir);
        s.write(SID_A, StoreItem::Landing, b"landing-a").unwrap();
        let dir = base.join(SID_A);
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        std::fs::write(
            dir.join("landing.yaml"),
            vec![b'a'; MAX_CLIENT_FILE_BYTES as usize + 1],
        )
        .unwrap();
        assert!(s.read(SID_A, StoreItem::Landing).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn open_no_follow_regular_refuses_links_dirs_and_missing() {
        // C-4: the handle-based open used for journal and legacy
        // reads refuses a symlink even when its target is a regular
        // file, refuses directories, and keeps NotFound distinct.
        use std::io::Read as _;
        let base = temp_base("nofollow");
        let real = base.join("real.bin");
        std::fs::write(&real, b"payload").unwrap();
        let mut opened = open_no_follow_regular(&real).unwrap();
        let mut bytes = Vec::new();
        opened.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"payload");
        let link = base.join("link.bin");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(
            open_no_follow_regular(&link).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            open_no_follow_regular(&base).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            open_no_follow_regular(&base.join("missing.bin"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn links_are_refused() {
        let base = temp_base("link");
        let target = temp_base("link-target");
        std::os::unix::fs::symlink(&target, base.join(SID_A)).unwrap();
        let s = ConfigStore::new(base.clone(), plain_dir);
        assert!(s.write(SID_A, StoreItem::Landing, b"x").is_err());
        assert!(s.read(SID_A, StoreItem::Landing).is_err());
        assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&target);
    }
}
