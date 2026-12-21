#[test]
fn mixed_tree_preflight_does_not_return_u09_or_remove_unmanaged_files() {
    let base = temp("mixed");
    let root = base.join("Nextfo");
    let managed = [
        "service.json",
        "logs/audit.log",
        "run/first-hop-cache.txt",
        "config/S-1-5-21-1/landing.yaml",
        "config/S-1-5-21-2/landing.yaml",
    ];
    let retained = [
        "归档.yaml",
        "logs/audit.log.5",
        "config/S-1-5-21-1/backup.yaml",
    ];
    for name in managed.iter().chain(retained.iter()) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"saved").unwrap();
    }
    let pre = inventory(&base, |_| true)
        .map(drop)
        .map_err(crate::preflight_failure);
    let intact = managed
        .iter()
        .chain(retained.iter())
        .all(|p| root.join(p).is_file());
    let result = clean_at(&base, |_| true);
    let kept = retained
        .iter()
        .all(|p| fs::read(root.join(p)).unwrap() == b"saved");
    let removed = managed.iter().all(|p| !root.join(p).exists())
        && !root.join("run").exists()
        && !root.join("config/S-1-5-21-2").exists();
    fs::remove_dir_all(base).unwrap();
    assert_eq!(pre, Ok(()));
    assert!(intact && kept && removed);
    assert_eq!(result, Ok(Completion::Preserved));
}

#[test]
fn orphan_checkpoint_denies_recovery_and_cleanup() {
    let base = temp("orphan-next");
    let run = base.join("Nextfo/run");
    fs::create_dir_all(&run).unwrap();
    let staging = run.join("network-restore.pending.next");
    fs::write(&staging, b"orphan").unwrap();
    let denied = fence_at(&base, |_| true).is_err();
    assert!(!run
        .join(nextfo_service::windows::session_host::SESSION_PENDING)
        .exists());
    assert!(clean_at(&base, |_| true).is_err());
    assert_eq!(fs::read(staging).unwrap(), b"orphan");
    fs::remove_dir_all(base).unwrap();
    assert!(denied, "the recovery fence must fail before unlock");
}

pub(crate) fn preflight_synthetic(base: &Path) -> Result<(), crate::Failure> {
    inventory(base, |_| true)
        .map(drop)
        .map_err(crate::preflight_failure)
}

pub(crate) fn fence_synthetic(base: &Path) -> Result<Vec<File>, crate::Failure> {
    fence_at(base, |_| true).map_err(|_| crate::Failure::Restore)
}

#[test]
fn dangerous_names_are_never_preservable_files() {
    for name in [
        "network-restore.pending",
        "NETWORK-RESTORE.PENDING.NEXT",
        "network-restore.pending. ",
        "NETWOR~1.PEN",
        "NEA00C~2.NEX",
    ] {
        assert!(reserved_recovery(name));
        assert!(!ordinary_name(Kind::Run, name));
    }
    for name in [
        "普通~临时文件",
        "odd.",
        "odd ",
        "NUL.txt",
        "LPT1",
        "com².txt",
        "a:stream",
        "x/y",
        "FIRST-HOP-CACHE.TXT",
    ] {
        assert!(!reserved_recovery(name));
        assert!(!ordinary_name(Kind::Run, name));
    }
}

#[test]
fn commit_rechecks_each_unsafe_tree_before_any_deletion() {
    let base = temp("late");
    let root = base.join("Nextfo");
    let run = root.join("run");
    fs::create_dir_all(&run).unwrap();
    let known = root.join("service.json");
    let other = root.join("backup.yaml");
    fs::write(&known, b"managed").unwrap();
    fs::write(&other, b"saved").unwrap();
    let ready = || inventory(&base, |_| true).unwrap();
    let refused = || {
        assert_eq!(clean_at(&base, |_| true), Err(Problem::Refused));
        assert_eq!(fs::read(&known).unwrap(), b"managed");
        assert_eq!(fs::read(&other).unwrap(), b"saved");
    };
    let plan = ready();
    assert!(fs::rename(&other, root.join("moved")).is_err());
    assert!(fs::rename(&root, base.join("moved")).is_err());
    drop(plan);
    // A late foreign directory, a hard-linked unknown file or a pending
    // checkpoint all invalidate a previously successful inventory.
    let foreign = run.join("foreign");
    fs::create_dir(&foreign).unwrap();
    refused();
    fs::remove_dir(foreign).unwrap();
    drop(ready());
    let link = run.join("foreign.txt");
    fs::hard_link(&other, &link).unwrap();
    refused();
    fs::remove_file(link).unwrap();
    for name in [
        "network-restore.pending",
        "network-restore.pending.next",
        "NETWORK-RESTORE.PENDING.NEXT",
        "普通~临时文件",
    ] {
        drop(ready());
        let unexpected = run.join(name);
        fs::write(&unexpected, b"pending").unwrap();
        refused();
        assert_eq!(fence_at(&base, |_| true).is_err(), reserved_recovery(name));
        fs::remove_file(unexpected).unwrap();
    }
    // Simulate an untrusted owner/ACL on the unknown file only.
    assert_eq!(
        clean_at(&base, |pin| pin.metadata().unwrap().is_dir()
            || pin.metadata().unwrap().len() != 5),
        Err(Problem::Refused)
    );
    assert!(known.exists());
    assert_eq!(clean_at(&base, |_| true), Ok(Completion::Preserved));
    assert_eq!(clean_at(&base, |_| true), Ok(Completion::Preserved));
    assert!(!known.exists());
    assert_eq!(fs::read(&other).unwrap(), b"saved");
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn shared_conflict_retries_and_cannot_be_confused_with_permission_denial() {
    let base = temp("occupied");
    let root = base.join("Nextfo");
    fs::create_dir_all(&root).unwrap();
    let managed = root.join("service.json");
    fs::write(&managed, b"managed").unwrap();
    let lock = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&managed)
        .unwrap();
    assert_eq!(preflight_synthetic(&base), Err(crate::Failure::DataBusy));
    assert_eq!(
        clean_at(&base, |_| true).map_err(crate::cleanup_failure),
        Err(crate::Failure::CleanupBusy)
    );
    assert!(managed.exists());
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(80));
        drop(lock);
    });
    assert_eq!(clean_at(&base, |_| true), Ok(Completion::Removed));
    release.join().unwrap();
    assert!(!root.exists());
    fs::remove_dir(base).unwrap();
    let mut attempts = 0;
    let denied = retry_busy(|| {
        attempts += 1;
        Err::<(), _>(Problem::from(io::Error::from_raw_os_error(5)))
    });
    assert_eq!(attempts, 1);
    assert_eq!(
        denied.map_err(crate::preflight_failure),
        Err(crate::Failure::PreflightRefused)
    );
    assert_eq!(
        denied.map_err(crate::cleanup_failure),
        Err(crate::Failure::Data)
    );
}

#[test]
fn retained_parent_cannot_mask_delete_pending_on_a_shared_file() {
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_WRITE};
    let base = temp("late-delete");
    let root = base.join("Nextfo");
    fs::create_dir(&root).unwrap();
    let managed = root.join("service.json");
    let retained = root.join("backup.yaml");
    fs::write(&managed, b"managed").unwrap();
    fs::write(&retained, b"saved").unwrap();
    let reader = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(&managed)
        .unwrap();
    let first = clean_at(&base, |_| true);
    let pending = open(&managed, 0).err().and_then(|e| e.raw_os_error());
    drop(reader);
    assert_eq!(clean_at(&base, |_| true), Ok(Completion::Preserved));
    assert_eq!(fs::read(&retained).unwrap(), b"saved");
    assert!(!managed.exists());
    fs::remove_dir_all(base).unwrap();
    assert_eq!(
        first,
        Err(Problem::Refused),
        "post-disposition error: {pending:?}"
    );
}
