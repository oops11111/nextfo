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

use std::io;
use std::path::{Path, PathBuf};

use crate::audit::is_link;
use crate::fs_trust::MAX_CLIENT_FILE_BYTES;
use crate::service_session::{store_dir_name, StoreItem};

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

fn refuse_link(p: &Path) -> Result<(), String> {
    match is_link(p) {
        Ok(false) => Ok(()),
        Ok(true) => Err("the config store contains a reparse point; refused".into()),
        Err(_) => Err("the config store could not be inspected".into()),
    }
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
        let name = store_dir_name(sid).ok_or("caller identity is not a valid SID")?;
        refuse_link(&self.base)?;
        let dir = self.base.join(name);
        refuse_link(&dir)?;
        if create && !dir.is_dir() {
            (self.make_dir)(&dir).map_err(|_| "could not create the per-user config directory")?;
            refuse_link(&dir)?;
        }
        let path = dir.join(item.file_name());
        refuse_link(&path)?;
        Ok(path)
    }

    /// Replaces `item` for `sid`. Subscription pairs use the private journal.
    pub fn write(&self, sid: &str, item: StoreItem, bytes: &[u8]) -> Result<(), String> {
        if item != StoreItem::Landing {
            subscription::require_legacy_write(self, sid).map_err(|e| e.message().to_string())?;
        }
        self.write_legacy(sid, item, bytes)
    }

    fn write_legacy(&self, sid: &str, item: StoreItem, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() as u64 > MAX_CLIENT_FILE_BYTES {
            return Err("item too large".into());
        }
        let path = self.item_path(sid, item, true)?;
        let tmp = path.with_extension("tmp");
        refuse_link(&tmp)?;
        let _ = std::fs::remove_file(&tmp);
        std::fs::write(&tmp, bytes).map_err(|_| "could not write the config item")?;
        std::fs::rename(&tmp, &path).map_err(|_| {
            let _ = std::fs::remove_file(&tmp);
            "could not replace the config item".to_string()
        })
    }

    /// Reads `item` for `sid`; `Ok(None)` if it was never written.
    pub fn read(&self, sid: &str, item: StoreItem) -> Result<Option<Vec<u8>>, String> {
        if item != StoreItem::Landing {
            if let Some(view) =
                subscription::read_view(self, sid, item).map_err(|e| e.message().to_string())?
            {
                return Ok(view);
            }
        }
        self.read_legacy(sid, item)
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
        let path = self.item_path(sid, item, false)?;
        match std::fs::metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("could not read the config item".into()),
            Ok(m) if m.len() > MAX_CLIENT_FILE_BYTES => return Err("config item too large".into()),
            Ok(_) => {}
        }
        std::fs::read(&path)
            .map(Some)
            .map_err(|_| "could not read the config item".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SID_A: &str = "S-1-5-21-1000000001-1000000002-1000000003-1001";
    const SID_B: &str = "S-1-5-21-1000000001-1000000002-1000000003-1002";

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
