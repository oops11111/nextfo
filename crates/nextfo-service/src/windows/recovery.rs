//! The marker is also the MSI fence. Never create a gap by removing the
//! old file before publishing a checkpoint. Only the service account can
//! unseal a record. A legacy, unreadable or unconfirmed marker stays pending.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    },
    Storage::FileSystem::{
        GetFileInformationByHandle, MoveFileExW, BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_SHARE_WRITE, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    },
};

pub const SESSION_PENDING: &str = "network-restore.pending";
const NEXT: &str = "network-restore.pending.next";
const DOMAIN: &[u8] = b"NextfoGuard/network-restore/v1";
const MAX_BYTES: usize = 64 * 1024;
const MAX_SEALED: usize = MAX_BYTES + 16384;

fn refused() -> io::Error {
    io::Error::other("network recovery record unavailable")
}

fn blob(input: &[u8]) -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: input.len() as u32,
        pbData: input.as_ptr().cast_mut(),
    }
}

fn dpapi(input: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    if input.is_empty() || input.len() > MAX_SEALED {
        return Err(refused());
    }
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: both input slices stay live and immutable for this synchronous
    // call. No optional UI, description or machine-wide decryption scope.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &blob(input),
                null(),
                &blob(DOMAIN),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &blob(input),
                null_mut(),
                &blob(DOMAIN),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    if ok == 0 || out.pbData.is_null() {
        return Err(refused());
    }
    // SAFETY: DPAPI allocated exactly cbData bytes on success. The buffer
    // belongs to this function until LocalFree on both length paths.
    unsafe {
        let len = out.cbData as usize;
        let result = if (1..=MAX_SEALED).contains(&len) {
            let output = std::slice::from_raw_parts_mut(out.pbData, len);
            let bytes = output.to_vec();
            output.fill(0);
            Ok(bytes)
        } else {
            Err(refused())
        };
        LocalFree(out.pbData.cast());
        result
    }
}

fn seal(bytes: &[u8]) -> io::Result<Vec<u8>> {
    if bytes.len() > MAX_BYTES {
        return Err(refused());
    }
    let mut frame = Sha256::digest(bytes).to_vec();
    frame.extend_from_slice(bytes);
    let result = dpapi(&frame, true);
    frame.fill(0);
    result
}

fn open_record(bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut frame = dpapi(bytes, false)?;
    if !(32..=MAX_BYTES + 32).contains(&frame.len())
        || frame[..32] != Sha256::digest(&frame[32..])[..]
    {
        return Err(refused());
    }
    Ok(frame.split_off(32))
}

// The run directory and its parents have already passed secure_service_dirs.
// Pin the directory against replacement, and never follow a final reparse point.
fn checked(path: &Path, dir: bool) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(if dir {
            FILE_SHARE_READ | FILE_SHARE_WRITE
        } else {
            FILE_SHARE_READ
        })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: live file handle and a valid writable metadata buffer.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || file.metadata()?.is_dir() != dir
        || (!dir && info.nNumberOfLinks != 1)
    {
        return Err(refused());
    }
    Ok(file)
}

fn read_sealed(dir: &Path) -> io::Result<Vec<u8>> {
    read_bounded(checked(&dir.join(SESSION_PENDING), false)?)
}

fn read_bounded(file: File) -> io::Result<Vec<u8>> {
    if file.metadata()?.len() > MAX_SEALED as u64 {
        return Err(refused());
    }
    let mut bytes = Vec::new();
    file.take(MAX_SEALED as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.is_empty() || bytes.len() > MAX_SEALED {
        return Err(refused());
    }
    Ok(bytes)
}

fn create(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if let Err(error) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

fn discard_staging(dir: &Path) -> io::Result<()> {
    let path = dir.join(NEXT);
    match checked(&path, false) {
        Ok(file) => {
            // Refuse an unrelated or truncated file even at our reserved name.
            open_record(&read_bounded(file)?)?.fill(0);
            fs::remove_file(path)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn replace(temp: &Path, dest: &Path) -> io::Result<()> {
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    // SAFETY: both paths are fixed names under the same pinned directory.
    if unsafe {
        MoveFileExW(
            wide(temp).as_ptr(),
            wide(dest).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(refused());
    }
    Ok(())
}

pub(super) struct RestoreMarker {
    dir: PathBuf,
    _pin: File,
    current: Mutex<[u8; 32]>,
}

impl RestoreMarker {
    pub(super) fn pending(dir: &Path) -> bool {
        [SESSION_PENDING, NEXT].iter().any(|name| {
            !matches!(fs::symlink_metadata(dir.join(name)), Err(e) if e.kind() == io::ErrorKind::NotFound)
        })
    }

    pub(super) fn begin(dir: &Path) -> io::Result<Arc<Self>> {
        let pin = checked(dir, true)?;
        if Self::pending(dir) {
            return Err(refused());
        }
        // An authenticated empty intent is the only marker that proves
        // no network mutation has yet been issued. Zero-byte legacy files do not.
        let bytes = seal(&[])?;
        create(&dir.join(SESSION_PENDING), &bytes)?;
        Ok(Arc::new(Self {
            dir: dir.into(),
            _pin: pin,
            current: Mutex::new(Sha256::digest(&bytes).into()),
        }))
    }

    fn verify(&self) -> io::Result<std::sync::MutexGuard<'_, [u8; 32]>> {
        let digest = self.current.lock().map_err(|_| refused())?;
        if digest[..] != Sha256::digest(read_sealed(&self.dir)?)[..] {
            return Err(refused());
        }
        Ok(digest)
    }

    pub(super) fn checkpoint(&self, data: &[u8]) -> io::Result<()> {
        if data.is_empty() {
            return Err(refused());
        }
        let bytes = seal(data)?;
        let mut current = self.verify()?;
        let next = self.dir.join(NEXT);
        create(&next, &bytes)?;
        if let Err(error) = replace(&next, &self.dir.join(SESSION_PENDING)) {
            let _ = fs::remove_file(next);
            return Err(error);
        }
        *current = Sha256::digest(&bytes).into();
        Ok(())
    }

    pub(super) fn clear(&self) -> Result<(), String> {
        let remove = || -> io::Result<()> {
            let _current = self.verify()?;
            discard_staging(&self.dir)?;
            fs::remove_file(self.dir.join(SESSION_PENDING))
        };
        remove().map_err(|_| "cleanup confirmation unavailable".to_owned())
    }

    pub(super) fn recover(
        dir: &Path,
        apply: impl FnOnce(&[u8], nextfo_dataplane::tun_windows::RecoveryWriter) -> bool,
    ) -> io::Result<()> {
        let pin = checked(dir, true)?;
        let bytes = read_sealed(dir)?;
        let mut data = open_record(&bytes)?;
        let owner = Arc::new(Self {
            dir: dir.into(),
            _pin: pin,
            current: Mutex::new(Sha256::digest(&bytes).into()),
        });
        // A session directory that survived startup cleanup may still have
        // live pins. Never replay over a potentially running data plane.
        for item in fs::read_dir(dir)? {
            let kind = item?.file_type()?;
            if !kind.is_file() {
                return Err(refused());
            }
        }
        discard_staging(dir)?;
        let checkpoint = owner.clone();
        let confirmed =
            data.is_empty() || apply(&data, Arc::new(move |record| checkpoint.checkpoint(record)));
        data.fill(0);
        if !confirmed {
            return Err(refused());
        }
        owner.clear().map_err(|_| refused())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Temp {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("nextfo-marker-{}-{name}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn missing_legacy_and_untrusted_files_never_authorize_changes() {
        let temp = Temp::new("untrusted");
        let dir = &temp.0;
        let file = dir.join(SESSION_PENDING);
        assert!(!RestoreMarker::pending(dir));
        fs::write(&file, []).unwrap();
        assert!(RestoreMarker::pending(dir));
        assert!(RestoreMarker::begin(dir).is_err());
        assert!(RestoreMarker::recover(dir, |_, _| panic!()).is_err());
        assert!(file.is_file());
        fs::write(&file, vec![0; MAX_SEALED + 1]).unwrap();
        assert!(read_sealed(dir).is_err());
        fs::write(&file, b"fixture").unwrap();
        fs::hard_link(&file, dir.join("other")).unwrap();
        assert!(read_sealed(dir).is_err());
        assert!(RestoreMarker::recover(dir, |_, _| panic!()).is_err());
    }

    #[test]
    #[ignore = "explicit DPAPI roundtrip using synthetic bytes and a test directory"]
    fn native_checkpoint_recovers_after_owner_loss_and_preserves_failed_work() {
        let temp = Temp::new("recover");
        let dir = &temp.0;
        let marker = RestoreMarker::begin(dir).unwrap();
        assert!(RestoreMarker::begin(dir).is_err());
        drop(marker);
        RestoreMarker::recover(dir, |_, _| panic!()).unwrap();
        let marker = RestoreMarker::begin(dir).unwrap();
        let sample = b"private synthetic network state";
        marker.checkpoint(b"prior").unwrap();
        marker.checkpoint(sample).unwrap();
        assert!(marker.checkpoint(&[]).is_err());
        assert!(marker.checkpoint(&vec![0; MAX_BYTES + 1]).is_err());
        let raw = read_sealed(dir).unwrap();
        assert!(!raw.windows(sample.len()).any(|b| b == sample));
        drop(marker);
        fs::create_dir(dir.join("unconfirmed")).unwrap();
        assert!(RestoreMarker::recover(dir, |_, _| panic!()).is_err());
        fs::remove_dir(dir.join("unconfirmed")).unwrap();
        assert!(RestoreMarker::recover(dir, |data, _| {
            assert_eq!(data, sample);
            false
        })
        .is_err());
        assert_eq!(read_sealed(dir).unwrap(), raw);
        create(&dir.join(NEXT), &seal(b"uncommitted").unwrap()).unwrap();
        assert!(RestoreMarker::recover(dir, |data, checkpoint| {
            assert_eq!(data, sample);
            checkpoint(b"remaining").unwrap();
            false
        })
        .is_err());
        RestoreMarker::recover(dir, |data, _| data == b"remaining").unwrap();
        assert!(!RestoreMarker::pending(dir));
    }

    #[test]
    #[ignore = "synthetic interrupted pre-mutation session and Windows DPAPI only"]
    fn native_checkpoint_startup_through_service_retains_legacy_fence() {
        use crate::core::{fakes::FakeGuard, ServiceCore, SessionBackend};
        use crate::service_session::ServiceSession;
        use crate::windows::session_host::WindowsHost;
        let temp = Temp::new("host");
        let dir = &temp.0;
        let start = || {
            ServiceCore::new(
                FakeGuard {
                    installed: true,
                    ..Default::default()
                },
                ServiceSession::new(WindowsHost::new(Some(dir.clone()))),
            )
        };
        drop(RestoreMarker::begin(dir).unwrap());
        let mut core = start();
        assert!(core.session().cleanup_pending());
        core.recover_at_startup();
        assert!(!core.session().cleanup_pending());
        assert!(!RestoreMarker::pending(dir));
        assert_eq!(core.guard().unlock_calls, 0);
        drop(core);
        fs::write(dir.join(SESSION_PENDING), []).unwrap();
        let mut legacy = start();
        legacy.recover_at_startup();
        assert!(legacy.session().cleanup_pending());
        assert!(RestoreMarker::pending(dir));
        assert_eq!(legacy.guard().unlock_calls, 0);
    }

    #[test]
    #[ignore = "explicit DPAPI tamper and changed generation checks on synthetic state"]
    fn native_checkpoint_refuses_changed_generation_and_corruption() {
        let temp = Temp::new("invalid");
        let dir = &temp.0;
        let marker = RestoreMarker::begin(dir).unwrap();
        create(&dir.join(NEXT), b"unrelated").unwrap();
        assert!(marker.clear().is_err());
        assert_eq!(fs::read(dir.join(NEXT)).unwrap(), b"unrelated");
        fs::remove_file(dir.join(NEXT)).unwrap();
        let mut bytes = seal(b"other generation").unwrap();
        fs::write(dir.join(SESSION_PENDING), &bytes).unwrap();
        assert!(marker.checkpoint(b"new").is_err());
        assert!(marker.clear().is_err());
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        fs::write(dir.join(SESSION_PENDING), &bytes).unwrap();
        assert!(RestoreMarker::recover(dir, |_, _| panic!()).is_err());
        assert!(RestoreMarker::pending(dir));
    }
}
