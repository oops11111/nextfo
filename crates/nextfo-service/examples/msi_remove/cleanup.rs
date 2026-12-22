//! Last, retryable phase of full removal. The caller must first confirm
//! recovery, service/process absence and a clean guard. No import path is read.
use nextfo_service::config_store::is_exit_blob_name;
use nextfo_service::{fs_trust, service_session::store_dir_name, StoreItem};
use std::{
    ffi::{c_void, OsString},
    fs::{self, File, OpenOptions},
    io,
    mem::size_of,
    os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::{
    core::GUID,
    Win32::{
        Foundation::{LocalFree, ERROR_FILE_NOT_FOUND, HANDLE},
        Security::{
            Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
            GetAce, IsValidAcl, IsValidSid, IsWellKnownSid, WinBuiltinAdministratorsSid,
            WinLocalSystemSid, ACCESS_ALLOWED_ACE, ACE_HEADER, DACL_SECURITY_INFORMATION,
            OWNER_SECURITY_INFORMATION, PSID,
        },
        Storage::FileSystem::{
            FileDispositionInfo, GetFileInformationByHandle, SetFileInformationByHandle,
            BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY,
            FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, READ_CONTROL,
        },
    },
};

// Bind only the two shell/allocator functions absent from the service feature set.
#[link(name = "shell32")]
extern "system" {
    fn SHGetKnownFolderPath(id: *const GUID, flags: u32, token: HANDLE, path: *mut *mut u16)
        -> i32;
}
#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(ptr: *mut c_void);
}

fn program_data() -> Result<PathBuf, ()> {
    const PROGRAM_DATA: GUID = GUID::from_u128(0x62ab5d82_fdc1_4dc3_a9dd_070d1d495d97);
    const KF_FLAG_DONT_VERIFY: u32 = 0x4000;
    let mut p = null_mut();
    // SAFETY: the shell supplies a terminated string on success. Free any
    // allocation even when the call failed. Do not ask the shell to create it.
    unsafe {
        let hr = SHGetKnownFolderPath(&PROGRAM_DATA, KF_FLAG_DONT_VERIFY, null_mut(), &mut p);
        let data = (hr >= 0 && !p.is_null()).then(|| {
            let mut len = 0;
            while *p.add(len) != 0 {
                len += 1;
            }
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(p, len)))
        });
        CoTaskMemFree(p.cast());
        data.ok_or(())
    }
}

// Service directories are private to Administrators and LocalSystem. Reject
// foreign owners, NULL DACLs and unfamiliar grants; never repair permissions.
fn private_to_service(file: &File) -> bool {
    let mut owner = null_mut();
    let mut acl = null_mut();
    let mut sd = null_mut();
    // SAFETY: the file stays open. All returned pointers are borrowed from
    // the descriptor through the end of the checks, then released together.
    unsafe {
        let status = GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut sd,
        );
        let admin = |sid: PSID| {
            !sid.is_null()
                && IsValidSid(sid) != 0
                && (IsWellKnownSid(sid, WinLocalSystemSid) != 0
                    || IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0)
        };
        let ok = status == 0
            && !sd.is_null()
            && admin(owner)
            && !acl.is_null()
            && IsValidAcl(acl) != 0
            && (*acl).AceCount == 2
            && (0..2).all(|i| {
                let mut ace = null_mut();
                if GetAce(acl, i, &mut ace) == 0 || ace.is_null() {
                    return false;
                }
                let header = &*ace.cast::<ACE_HEADER>();
                // ACCESS_ALLOWED_ACE_TYPE only. A valid simple allow ACE
                // carries an inline SID at SidStart.
                header.AceType == 0
                    && usize::from(header.AceSize) >= size_of::<ACCESS_ALLOWED_ACE>()
                    && admin(
                        std::ptr::addr_of_mut!((*ace.cast::<ACCESS_ALLOWED_ACE>()).SidStart).cast(),
                    )
            });
        if !sd.is_null() {
            LocalFree(sd);
        }
        ok
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Product,
    Logs,
    Config,
    Account,
    Run,
    Session,
    File,
}

fn account_item(name: &str) -> bool {
    if matches!(
        name,
        "subscription.transaction" | "subscription.transaction.next"
    ) {
        return true;
    }
    let temp = name
        .strip_prefix('.')
        .and_then(|s| s.strip_suffix(".tmp"))
        .and_then(|s| s.rsplit_once('.'));
    let known = |candidate: &str| {
        [
            StoreItem::Landing,
            StoreItem::SubscriptionUrl,
            StoreItem::SubscriptionCopy,
            StoreItem::ExitList,
        ]
        .into_iter()
        .any(|item| candidate == item.file_name())
            || is_exit_blob_name(candidate)
    };
    known(name)
        || temp.is_some_and(|(stem, token)| {
            known(stem)
                && token.len() == 16
                && token
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

fn account(name: &str) -> bool {
    if store_dir_name(name).is_none() {
        return false;
    }
    let mut fields = name[4..].split('-');
    let Some("5" | "12") = fields.next() else {
        return false;
    };
    (1..=15).contains(&fields.clone().count())
        && fields.all(|f| f.parse::<u32>().is_ok_and(|n| n.to_string() == f))
}

fn session(name: &str) -> bool {
    name.split_once('-').is_some_and(|(pid, nonce)| {
        pid.parse::<u32>()
            .is_ok_and(|n| n != 0 && n.to_string() == pid)
            && nonce.len() == 19
            && nonce.bytes().all(|b| b.is_ascii_digit())
            && !nonce.starts_with('0')
    })
}

// Only this exact layout is eligible for deletion. Directory traversal
// is bounded to three levels below Nextfo.
fn child(parent: Kind, name: &str) -> Option<Kind> {
    use Kind::*;
    match (parent, name) {
        (Product, "logs") => Some(Logs),
        (Product, "config") => Some(Config),
        (Product, "run") => Some(Run),
        (Product, "service.json") => Some(File),
        (Logs, "audit.log" | "audit.log.1" | "audit.log.2" | "audit.log.3" | "audit.log.4") => {
            Some(File)
        }
        (Config, sid) if account(sid) => Some(Account),
        (Account, item) if account_item(item) => Some(File),
        (Run, "first-hop-cache.txt" | "first-hop-cache.txt.tmp") => Some(File),
        (Run, dir) if session(dir) => Some(Session),
        (Session, "clash-rs.exe" | "config.yaml") => Some(File),
        _ => None,
    }
}

pub(super) fn open(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES | access)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

fn safe(info: &BY_HANDLE_FILE_INFORMATION, dir: bool) -> bool {
    info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0
        && (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) == dir
        && (dir || info.nNumberOfLinks == 1)
        && (info.nFileIndexHigh != 0 || info.nFileIndexLow != 0)
}

pub(super) fn check(file: &File, dir: bool) -> Result<(), ()> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: live handle and writable POD output buffer.
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    (ok != 0 && safe(&info, dir)).then_some(()).ok_or(())
}

fn absent(error: &io::Error) -> bool {
    error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Problem {
    Busy,
    Refused,
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Self {
        use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};
        match error.raw_os_error().map(|code| code as u32) {
            Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION) => Self::Busy,
            _ => Self::Refused,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Completion {
    Removed,
    Preserved,
}

type Checked<T> = Result<T, Problem>;

fn retry_busy<T>(mut attempt: impl FnMut() -> Checked<T>) -> Checked<T> {
    // Each failed inventory drops all pins before the next complete scan.
    for delay in [50, 100, 200, 400] {
        match attempt() {
            Err(Problem::Busy) => std::thread::sleep(std::time::Duration::from_millis(delay)),
            other => return other,
        }
    }
    attempt()
}

fn reserved_recovery(name: &str) -> bool {
    // Also refuse ambiguous suffixes and DOS short-name lookalikes.
    let folded = name.to_uppercase().to_lowercase();
    folded.starts_with(nextfo_service::windows::session_host::SESSION_PENDING)
        || folded.split_once('.').is_some_and(|(stem, ext)| {
            // 8.3 names may shorten the prefix and include a hash.
            stem.starts_with("ne")
                && stem.len() <= 8
                && stem.contains('~')
                && matches!(ext, "pen" | "nex")
        })
}

fn ordinary_name(parent: Kind, name: &str) -> bool {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.contains('~')
        || reserved_recovery(name)
        || name.contains([':', '/', '\\', '<', '>', '"', '|', '?', '*'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    // Never resolve device names or case variants of a managed path.
    let upper = name.to_uppercase();
    let stem = upper.split('.').next().unwrap_or_default().trim_end();
    !matches!(stem, "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$")
        && !["COM", "LPT"].into_iter().any(|p| {
            stem.strip_prefix(p).is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
        && child(parent, &upper.to_lowercase()).is_none()
        && child(parent, &upper).is_none()
}

#[derive(Default)]
struct Plan {
    // Postorder. Kept files and their ancestors stay pinned through disposal.
    remove: Vec<(File, bool, PathBuf)>,
    keep: Vec<File>,
    _ancestors: Vec<File>,
}

// Return true when a descendant must survive. Never descend into an
// unrecognised directory or request data/delete access for an unknown file.
fn plan_owned(
    path: &Path,
    kind: Kind,
    trusted: fn(&File) -> bool,
    plan: &mut Plan,
) -> Checked<bool> {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_READONLY};
    let pin = match open(path, DELETE | READ_CONTROL) {
        Ok(file) => file,
        Err(e) if kind == Kind::Product && absent(&e) => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let dir = kind != Kind::File;
    check(&pin, dir).map_err(|_| Problem::Refused)?;
    if !trusted(&pin) || (!dir && pin.metadata()?.file_attributes() & FILE_ATTRIBUTE_READONLY != 0)
    {
        return Err(Problem::Refused);
    }
    let mut keep = false;
    if dir {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().ok_or(Problem::Refused)?;
            if let Some(next) = child(kind, name) {
                // Never short-circuit inspection of later siblings.
                keep |= plan_owned(&entry.path(), next, trusted, plan)?;
                continue;
            }
            let meta = entry.metadata()?;
            if !ordinary_name(kind, name)
                || !meta.is_file()
                || meta.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE)
                    != 0
            {
                return Err(Problem::Refused);
            }
            let retained = open(&entry.path(), READ_CONTROL)?;
            check(&retained, false).map_err(|_| Problem::Refused)?;
            if !trusted(&retained) {
                return Err(Problem::Refused);
            }
            plan.keep.push(retained);
            keep = true;
        }
    }
    if keep {
        plan.keep.push(pin);
    } else {
        plan.remove.push((pin, dir, path.to_owned()));
    }
    Ok(keep)
}

fn dispose(pin: File, dir: bool) -> Checked<()> {
    check(&pin, dir).map_err(|_| Problem::Refused)?;
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: delete the exact checked object while all ancestors are still
    // pinned. The filesystem also enforces emptiness for directories.
    let ok = unsafe {
        SetFileInformationByHandle(
            pin.as_raw_handle(),
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

pub(super) fn pin_ancestors(data: &Path) -> Result<Vec<File>, ()> {
    checked_ancestors(data).map_err(|_| ())
}

fn checked_ancestors(data: &Path) -> Checked<Vec<File>> {
    let text = data.to_str().ok_or(Problem::Refused)?;
    fs_trust::check_path_text(text).map_err(|_| Problem::Refused)?;
    let mut ancestors = Vec::new();
    for prefix in fs_trust::component_prefixes(text) {
        if prefix.ends_with(['.', ' ']) {
            return Err(Problem::Refused);
        }
        let pin = open(Path::new(&prefix), 0)?;
        check(&pin, true).map_err(|_| Problem::Refused)?;
        ancestors.push(pin);
    }
    Ok(ancestors)
}

// Exclusive creation is shared with WindowsHost. A live session, failed
// restoration or crash leaves the marker present. Never overwrite one.
// The MSI handle is delete-on-close, including on cancellation or process loss.
pub(super) fn fence() -> Result<Vec<File>, ()> {
    fence_at(&program_data()?, private_to_service)
}
fn fence_at(data: &Path, trusted: fn(&File) -> bool) -> Result<Vec<File>, ()> {
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
    let mut pins = pin_ancestors(data)?;
    let root = data.join("Nextfo");
    let run = root.join("run");
    for p in [&root, &run] {
        let file = match open(p, READ_CONTROL) {
            Ok(f) => f,
            Err(e) if absent(&e) => return Ok(pins),
            Err(_) => return Err(()),
        };
        check(&file, true)?;
        if !trusted(&file) {
            return Err(());
        }
        pins.push(file);
    }
    // A staging record alone is still an unresolved network transaction.
    // Check aliases too before creating our own exclusive marker.
    for entry in fs::read_dir(&run).map_err(|_| ())? {
        let name = entry.map_err(|_| ())?.file_name();
        if reserved_recovery(name.to_str().ok_or(())?) {
            return Err(());
        }
    }
    let marker = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_DELETE_ON_CLOSE)
        .open(run.join(nextfo_service::windows::session_host::SESSION_PENDING))
        .map_err(|_| ())?;
    // Recheck staging without following links while the primary is fenced.
    // A sharing error, denial, directory or reparse point is not absence.
    let staged = format!(
        "{}.next",
        nextfo_service::windows::session_host::SESSION_PENDING
    );
    if !matches!(open(&run.join(staged), 0), Err(e) if absent(&e)) {
        return Err(());
    }
    pins.push(marker);
    Ok(pins)
}
fn inventory(data: &Path, trusted: fn(&File) -> bool) -> Checked<Plan> {
    retry_busy(|| {
        let mut plan = Plan {
            _ancestors: checked_ancestors(data)?,
            ..Plan::default()
        };
        plan_owned(&data.join("Nextfo"), Kind::Product, trusted, &mut plan)?;
        Ok(plan)
    })
}

fn clean_at(data: &Path, trusted: fn(&File) -> bool) -> Checked<Completion> {
    // Build a fresh plan even if preflight already succeeded. Once disposal
    // begins, a late error requires a new removal, never replay a partial plan.
    let plan = inventory(data, trusted)?;
    for (file, dir, path) in plan.remove {
        dispose(file, dir)?;
        // Disposition can succeed while another reader still holds a
        // delete-pending object. Verify each name while its parent is pinned,
        // including beneath a retained directory that will never be removed.
        require_absent(&path)?;
    }
    if !plan.keep.is_empty() {
        return Ok(Completion::Preserved);
    }
    require_absent(&data.join("Nextfo"))?;
    Ok(Completion::Removed)
}

fn require_absent(path: &Path) -> Checked<()> {
    match open(path, 0) {
        Err(e) if absent(&e) => Ok(()),
        Err(e) => Err(e.into()),
        Ok(_) => Err(Problem::Refused),
    }
}

pub(super) fn preflight() -> Checked<()> {
    inventory(
        &program_data().map_err(|_| Problem::Refused)?,
        private_to_service,
    )
    .map(drop)
}

pub(super) fn cleanup() -> Checked<Completion> {
    clean_at(
        &program_data().map_err(|_| Problem::Refused)?,
        private_to_service,
    )
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    include!("cleanup_tests.rs");

    pub(crate) fn temp(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "nextfo-cleanup-{}-{label}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        dir
    }

    #[test]
    fn stale_session_blocks_uninstall_and_fence_blocks_reconnect_until_drop() {
        let base = temp("fence");
        let run = base.join("Nextfo/run");
        fs::create_dir_all(&run).unwrap();
        let marker = run.join(nextfo_service::windows::session_host::SESSION_PENDING);
        fs::write(&marker, b"pending").unwrap();
        assert!(fence_at(&base, |_| true).is_err());
        assert_eq!(fs::read(&marker).unwrap(), b"pending");
        fs::remove_file(&marker).unwrap();
        assert!(fence_at(&base, |_| false).is_err());
        let pins = fence_at(&base, |_| true).unwrap();
        assert!(File::create_new(&marker).is_err());
        assert!(fence_at(&base, |_| true).is_err());
        drop(pins);
        assert!(!marker.exists());
        clean_at(&base, |_| true).unwrap();
        fs::remove_dir(&base).unwrap();
    }
    #[test]
    fn only_exact_names_in_their_own_directory() {
        for (parent, name) in [
            (Kind::Logs, "audit.log.5"),
            (Kind::Run, "1-2"),
            (Kind::Run, "config.yaml"),
            (Kind::Config, "S-1-5--10"),
            (Kind::Config, "S-1-5-21-1."),
            (Kind::Account, ".landing.yaml.X.tmp"),
            (Kind::Account, "source.yaml"),
            (Kind::Product, "service.json:stream"),
            (Kind::Session, "wintun.dll"),
        ] {
            assert_eq!(child(parent, name), None);
        }
    }

    #[test]
    fn exit_credentials_and_only_their_exact_temp_names_are_accounted() {
        assert!(account_item("exit-e1.yaml"));
        assert!(account_item("exit-e42.yaml"));
        assert!(account_item(".exit-e42.yaml.abcdef0123456789.tmp"));
        assert!(!account_item("exit-e01.yaml"));
        assert!(!account_item("exit-e42.yml"));
        assert!(!account_item(".exit-e42.yaml.abcdef012345678g.tmp"));
        assert!(!account_item(".exit-e42.yaml.abcdef01234567890.tmp"));
    }

    #[test]
    fn reparse_points_of_either_kind_are_refused() {
        for attrs in [0, FILE_ATTRIBUTE_DIRECTORY] {
            let mut info = BY_HANDLE_FILE_INFORMATION {
                dwFileAttributes: attrs,
                nFileIndexLow: 1,
                nNumberOfLinks: 1,
                ..Default::default()
            };
            assert!(safe(&info, attrs != 0));
            info.dwFileAttributes |= FILE_ATTRIBUTE_REPARSE_POINT;
            assert!(!safe(&info, attrs != 0));
        }
    }

    #[test]
    fn synthetic_multiple_accounts_and_retry_leave_original_intact() {
        let base = temp("accounts");
        let root = base.join("Nextfo");
        let source = base.join("landing.yaml");
        fs::write(&source, b"original").unwrap();
        for name in [
            "service.json",
            "logs/audit.log.4",
            "run/first-hop-cache.txt.tmp",
            "run/1234-1700000000000000000/config.yaml",
            "config/S-1-5-21-1-2-3-1001/landing.yaml",
            "config/S-1-5-21-1-2-3-1002/subscription.url",
            "config/S-1-5-21-1-2-3-1002/.subscription.yaml.123456781234abcd.tmp",
            "config/S-1-5-21-1-2-3-1002/subscription.transaction.next",
        ] {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::copy(&source, path).unwrap();
        }
        // Fixtures use normal temp permissions, substituting only the ACL verdict.
        assert!(clean_at(&base, |_| false).is_err());
        assert!(root.join("service.json").exists());
        clean_at(&base, |_| true).unwrap();
        clean_at(&base, |_| true).unwrap();
        assert!(!root.exists());
        assert_eq!(fs::read(&source).unwrap(), b"original");
        fs::remove_file(source).unwrap();
        fs::remove_dir(base).unwrap();
    }

    #[test]
    fn synthetic_hardlinks_unknown_files_and_busy_objects_remain_retryable() {
        let base = temp("retry");
        let root = base.join("Nextfo");
        fs::create_dir_all(root.join("logs")).unwrap();
        let source = base.join("source");
        let linked = root.join("service.json");
        let busy = root.join("logs/audit.log");
        let other = root.join("other");
        let managed = root.join("logs/audit.log.1");
        for path in [&source, &busy, &other, &managed] {
            fs::write(path, b"data").unwrap();
        }
        fs::hard_link(&source, &linked).unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&busy)
            .unwrap();
        assert!(clean_at(&base, |_| true).is_err());
        drop(lock);
        assert_eq!(
            fs::read(&managed).unwrap(),
            b"data",
            "refused tree must stay intact"
        );
        assert!(busy.exists() && linked.exists() && other.exists());
        fs::remove_file(linked).unwrap();
        fs::remove_file(other).unwrap();
        clean_at(&base, |_| true).unwrap();
        assert!(!managed.exists());
        assert_eq!(fs::read(&source).unwrap(), b"data");
        fs::remove_file(source).unwrap();
        fs::remove_dir(base).unwrap();
    }
}
