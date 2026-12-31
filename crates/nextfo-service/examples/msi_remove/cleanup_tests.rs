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

#[test]
fn repair_root_policy_refuses_unknown_trees_before_any_write() {
    // Unknown content under the known root is refused and left untouched.
    // The test user cannot read a rewritten exact-policy tree, so only the
    // refusal paths are exercised here; the restore itself is covered by
    // the elevated installation check.
    let refuse = temp("repair-unknown");
    let r2 = refuse.join("Nextfo");
    fs::create_dir_all(r2.join("run")).unwrap();
    fs::write(r2.join("stranger.txt"), b"keep").unwrap();
    // An unknown directory or link is refused; a plain file is ordinary
    // service content and is preserved by cleanup, so it is allowed here.
    fs::create_dir_all(r2.join("stranger-dir")).unwrap();
    assert!(repair_root_policy_at(&refuse, private_to_service).is_err());
    assert_eq!(fs::read(r2.join("stranger.txt")).unwrap(), b"keep");

    // No tree: nothing to repair.
    let base = temp("repair-none");
    assert_eq!(repair_root_policy_at(&base, private_to_service), Ok(false));

    // A root without its run directory is not a complete service tree.
    let partial = temp("repair-partial");
    fs::create_dir_all(partial.join("Nextfo")).unwrap();
    assert!(repair_root_policy_at(&partial, private_to_service).is_err());

    // The service's own subdirectories belong to the known layout and must
    // not be refused as unknown content. The rewrite itself is not exercised
    // here: the test user cannot read a tree whose policy was reset.
    let known = temp("repair-known");
    let k = known.join("Nextfo");
    fs::create_dir_all(k.join("run")).unwrap();
    fs::create_dir_all(k.join("logs")).unwrap();
    fs::create_dir_all(k.join("config")).unwrap();
    let err = repair_root_policy_at(&known, private_to_service).unwrap_err();
    assert!(
        !matches!(
            err,
            "unexpected-entry" | "unexpected-dir" | "unexpected-reparse"
        ),
        "known service subdirectories must be accepted, got {err}"
    );
    // This tree is owned by the test user, which may or may not be an
    // elevated administrator (the GitHub runner runs as one, a desktop
    // session does not). Either way the reset keeps the owner, so the tree
    // is refused before any write: not-admin when the token may not repair,
    // root-policy when it may but the owner would still be refused.
    assert!(
        matches!(err, "not-admin" | "root-policy"),
        "unexpected refusal {err}"
    );

    // Classification of the directory policy the install-time repair acts
    // on: only a protected Administrators-owned DACL is "Private"; a
    // SYSTEM-owned directory or one that lets another principal write is
    // refused by the uninstall preflight; only an Administrators-owned
    // directory with inherited foreign write grants is repairable.
    let policy = temp("policy");
    let d = policy.join("dir");
    fs::create_dir(&d).unwrap();
    let file = policy_handle(&d).unwrap();
    // I08: Policy::Other alone cannot distinguish an untrusted owner from
    // ERROR_ACCESS_DENIED when reading the descriptor.
    let mut sd = null_mut();
    // SAFETY: live temporary fixture, matching descriptor allocation and free.
    unsafe {
        let status = GetSecurityInfo(file.as_raw_handle(),SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            null_mut(),null_mut(),null_mut(),null_mut(),&mut sd);
        assert_eq!(status,0);
        assert!(!sd.is_null());
        LocalFree(sd);
    }
    // A desktop user owns the directory (Other); a runner's elevated admin
    // token creates it owned by Administrators with inherited write grants.
    // Either way it is not the exact service-private policy.
    assert!(
        matches!(classify_policy(&file), Policy::Other | Policy::InheritedWrite),
        "unexpected policy {:?}",
        classify_policy(&file)
    );
    drop(file);
}

#[test]
fn repair_refuses_before_rewriting_a_root_with_a_system_owned_subdirectory() {
    // The install-time repair walks the known subdirectories before it
    // rewrites the root, so a refused subdirectory leaves the root untouched.
    // The order is observable through the root's policy: the test user owns
    // this tree, so the root itself is never "repairable", but the scan of
    // the root entries must still run first (not-admin is the identity
    // gate). With a token that may repair, the subdirectory is reached first.
    let base = temp("repair-order");
    let root = base.join("Nextfo");
    fs::create_dir_all(root.join("run")).unwrap();
    fs::create_dir_all(root.join("logs")).unwrap();
    let err = repair_root_policy_at(&base, repairable_policy).unwrap_err();
    assert!(
        !matches!(err, "unexpected-entry" | "unexpected-dir"),
        "known layout entries must not be refused, got {err}"
    );
    // A non-elevated token is stopped by the identity gate before any scan
    // or rewrite; an elevated admin on a runner reaches the owner precheck,
    // which refuses because the reset keeps the test user as owner. Nothing
    // under the root may change either way.
    assert!(
        matches!(err, "not-admin" | "root-policy"),
        "unexpected refusal {err}"
    );
    let logs = open(&root.join("logs"), READ_CONTROL).unwrap();
    assert!(
        matches!(classify_policy(&logs), Policy::Other | Policy::InheritedWrite),
        "unexpected policy {:?}",
        classify_policy(&logs)
    );
}

#[test]
fn diagnose_root_entries_lists_unknown_directories_with_policy_codes() {
    // The install log names only the shape of an unknown entry, never a
    // path; the known layout (run/logs/config and plain files) is skipped.
    let base = temp("diag-entries");
    let root = base.join("Nextfo");
    fs::create_dir_all(root.join("run")).unwrap();
    fs::create_dir_all(root.join("logs")).unwrap();
    fs::create_dir_all(root.join("config")).unwrap();
    fs::create_dir_all(root.join("stray-dir")).unwrap();
    fs::write(root.join("stray.txt"), b"x").unwrap();
    let entries = diagnose_root_entries_for(&root);
    // The policy code depends on the token: a desktop user owns the stray
    // directory (other), while a runner's elevated admin token creates it
    // with owner Administrators and inherited write grants (inherited-write).
    assert_eq!(entries.len(), 1);
    assert!(
        matches!(
            entries[0].as_str(),
            "stray-dir;dir;other" | "stray-dir;dir;inherited-write"
        ),
        "unexpected entry code {}",
        entries[0]
    );
}

#[test]
fn repair_collection_covers_files_and_refuses_uninstall_blockers() {
    // I-22: collection mirrors the uninstall trusted-check walk. Policy
    // verdicts are substituted; layout and read-only refusal are real.
    let base = temp("repair-tree");
    let root = base.join("Nextfo");
    fs::create_dir_all(root.join("run")).unwrap();
    fs::create_dir_all(root.join("logs")).unwrap();
    fs::write(root.join("logs/audit.log"), b"x").unwrap();
    fs::write(root.join("notes.txt"), b"keep").unwrap();
    let mut targets = Vec::new();
    let mut seen = 0;
    collect_repair_targets(
        &root,
        Kind::Product,
        |_| true,
        &|_| true,
        &mut targets,
        &mut seen,
    )
    .unwrap();
    // Root, run, logs, the log file and the ordinary file are all visited;
    // none is service-private under temp permissions, so all are targets.
    assert_eq!(seen, 5);
    assert_eq!(targets.len(), 5);
    let file_id = |file: &File| {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the borrowed file is open and the output buffer is writable.
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
        assert_ne!(ok, 0);
        (
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        )
    };
    let mut actual: Vec<_> = targets
        .iter()
        .filter(|target| !target.dir)
        .map(|target| file_id(&target.file))
        .collect();
    let mut expected = ["logs/audit.log", "notes.txt"]
        .map(|name| file_id(&open(&root.join(name), READ_CONTROL).unwrap()));
    actual.sort_unstable();
    expected.sort_unstable();
    assert_eq!(actual, expected);
    drop(targets);

    // A read-only managed file would refuse every uninstall; repair must
    // refuse it up front instead of installing over it.
    let mut perms = fs::metadata(root.join("logs/audit.log"))
        .unwrap()
        .permissions();
    perms.set_readonly(true);
    fs::set_permissions(root.join("logs/audit.log"), perms).unwrap();
    let mut targets = Vec::new();
    let mut seen = 0;
    assert_eq!(
        collect_repair_targets(&root, Kind::Product, |_| true, &|_| true, &mut targets, &mut seen),
        Err("tree-readonly")
    );
    drop(targets);
    let mut perms = fs::metadata(root.join("logs/audit.log"))
        .unwrap()
        .permissions();
    perms.set_readonly(false);
    fs::set_permissions(root.join("logs/audit.log"), perms).unwrap();

    // Unknown nested directory: refused, not silently skipped.
    fs::create_dir_all(root.join("config/stray")).unwrap();
    let mut targets = Vec::new();
    let mut seen = 0;
    assert_eq!(
        collect_repair_targets(&root, Kind::Product, |_| true, &|_| true, &mut targets, &mut seen),
        Err("tree-unexpected")
    );
    drop(targets);
    fs::remove_dir_all(base).unwrap();
}

#[test]
fn foreign_write_counts_write_attributes_and_inheritance() {
    // I-23: FILE_WRITE_ATTRIBUTES alone is a foreign write.
    assert!(ace_grants_foreign_write(0x0000_0100, 0, false));
    assert!(ace_grants_foreign_write(0x0000_0100, 0, true));
    // Read-only grants stay harmless.
    assert!(!ace_grants_foreign_write(0x0000_0080, 0x03, true));
    // Inherit-only grants nothing on a file, but hands write to children
    // of a directory when an inherit flag is present.
    assert!(!ace_grants_foreign_write(0x0000_0002, 0x08, false));
    assert!(!ace_grants_foreign_write(0x0000_0002, 0x08, true));
    assert!(ace_grants_foreign_write(0x0000_0002, 0x08 | 0x01, true));
    assert!(ace_grants_foreign_write(0x0000_0002, 0x08 | 0x02, true));
    // A grant applying to the object itself counts with or without
    // inheritance flags.
    assert!(ace_grants_foreign_write(0x0000_0002, 0x03, false));
}
