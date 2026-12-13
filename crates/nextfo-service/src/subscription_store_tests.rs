use super::*;
const SID: &str = "S-1-5-21-1000000001-1000000002-1000000003-1001";
const OTHER: &str = "S-1-5-21-1000000001-1000000002-1000000003-1002";
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let p = std::env::temp_dir().join(format!(
            "nextfo-subscription-store-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn store(&self) -> ConfigStore {
        ConfigStore::new(self.0.clone(), super::super::plain_dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let r = fs::remove_dir_all(&self.0);
        if !std::thread::panicking() {
            assert!(r.is_ok(), "temp cleanup failed");
        }
    }
}
fn checked_save(s: &ConfigStore, sid: &str, copy: &[u8], url: Option<&[u8]>) -> Result<(), Error> {
    let result = save(s, sid, copy, url);
    s.assert_subscription_faults_consumed();
    result
}
fn seed(s: &ConfigStore) {
    s.write(SID, StoreItem::SubscriptionCopy, b"old-copy")
        .unwrap();
    s.write(SID, StoreItem::SubscriptionUrl, b"old-url")
        .unwrap();
}
fn old_view(s: &ConfigStore) {
    assert!(s.read(SID, StoreItem::SubscriptionCopy).unwrap().as_deref() == Some(b"old-copy"));
    assert!(s.read(SID, StoreItem::SubscriptionUrl).unwrap().as_deref() == Some(b"old-url"));
}
fn new_view(s: &ConfigStore) {
    assert!(s.read(SID, StoreItem::SubscriptionCopy).unwrap().as_deref() == Some(b"new-copy"));
    assert!(s.read(SID, StoreItem::SubscriptionUrl).unwrap().as_deref() == Some(b"new-url"));
}
#[cfg(unix)]
#[test]
fn subscription_store_interrupted_publish_leaves_a_restricted_next_record() {
    use std::os::unix::fs::PermissionsExt;
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    s.inject_subscription_faults(&[Fault::PrepareRename]);
    assert!(checked_save(&s, SID, b"new-copy", Some(b"new-url")).is_err());
    let (_, next) = paths(&s, SID, false).unwrap();
    let mode = fs::metadata(&next).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    // The restricted record still heals on the next read.
    old_view(&s);
}

#[test]
fn subscription_store_orphan_next_record_heals_or_is_discarded() {
    // A well-formed orphaned .next record (publish interrupted before
    // the rename) completes on the next read: the trusted old pair is
    // visible, the journal file exists, and a retry settles and succeeds.
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    let j = Journal {
        version: 1,
        sid: SID.into(),
        phase: Phase::Prepared,
        old_copy: Some(Blob::new(b"old-copy")),
        old_url: Some(Blob::new(b"old-url")),
        new_copy_sha256: hash(b"new-copy"),
        new_url_sha256: Some(hash(b"new-url")),
    };
    let digest = hash(&serde_json::to_vec(&j).unwrap());
    let bytes = serde_json::to_vec(&Envelope {
        journal: j,
        sha256: digest,
    })
    .unwrap();
    let (journal, next) = paths(&s, SID, true).unwrap();
    fs::write(&next, &bytes).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&next, fs::Permissions::from_mode(0o644)).unwrap();
    }
    old_view(&s);
    assert!(journal.is_file());
    // C-22: healing tightens permissions before the rename, exactly
    // like publish; the journal never sits with inherited mode.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&journal).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    assert!(!next.exists());
    assert!(checked_save(&s, SID, b"new-copy", Some(b"new-url")).is_ok());
    new_view(&s);

    // C-23: a non-file orphan (directory) cannot be discarded by
    // remove_file; the failure is reported, not swallowed.
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    let (_, next) = paths(&s, SID, true).unwrap();
    fs::create_dir(&next).unwrap();
    assert!(s.read(SID, StoreItem::SubscriptionCopy).is_err());
    fs::remove_dir(&next).unwrap();
    old_view(&s);

    // A damaged orphan is deleted and the legacy values stay readable.
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    let (_, next) = paths(&s, SID, true).unwrap();
    fs::write(&next, b"malformed").unwrap();
    old_view(&s);
    assert!(!next.exists());
    assert!(load(&s, SID).unwrap().is_none());
}

#[cfg(unix)]
#[test]
fn subscription_store_journal_symlink_is_refused_not_followed() {
    // C-4: a journal path that is a symlink to a well-formed record
    // elsewhere is refused on read and save; the target is untouched
    // and the legacy pair is not exposed through the link.
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    let j = Journal {
        version: 1,
        sid: SID.into(),
        phase: Phase::Prepared,
        old_copy: Some(Blob::new(b"old-copy")),
        old_url: Some(Blob::new(b"old-url")),
        new_copy_sha256: hash(b"new-copy"),
        new_url_sha256: Some(hash(b"new-url")),
    };
    let digest = hash(&serde_json::to_vec(&j).unwrap());
    let bytes = serde_json::to_vec(&Envelope {
        journal: j,
        sha256: digest,
    })
    .unwrap();
    let outside = t.0.join("outside.transaction");
    fs::write(&outside, &bytes).unwrap();
    let (journal, _) = paths(&s, SID, true).unwrap();
    std::os::unix::fs::symlink(&outside, &journal).unwrap();
    assert!(s.read(SID, StoreItem::SubscriptionCopy).is_err());
    assert!(checked_save(&s, SID, b"new-copy", Some(b"new-url")).is_err());
    assert_eq!(fs::read(&outside).unwrap(), bytes);
    fs::remove_file(&journal).unwrap();
    old_view(&s);
}

#[test]
fn subscription_store_success_and_legacy_compatibility() {
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    old_view(&s);
    assert!(checked_save(&s, SID, b"new-copy", Some(b"new-url")).is_ok());
    new_view(&s);
    assert!(load(&s, SID).unwrap().is_none());
    assert!(
        s.read_legacy(SID, StoreItem::SubscriptionCopy)
            .unwrap()
            .as_deref()
            == Some(b"new-copy")
    );
    assert!(checked_save(&s, SID, b"next-copy", None).is_ok());
    assert!(s.read(SID, StoreItem::SubscriptionUrl).unwrap().as_deref() == Some(b"new-url"));
}
#[test]
fn subscription_store_prepare_and_item_faults_never_expose_partial_pair() {
    for point in [
        Fault::PrepareWrite,
        Fault::PrepareRename,
        Fault::WriteUrl,
        Fault::WriteCopy,
    ] {
        let t = Temp::new();
        let s = t.store();
        seed(&s);
        s.inject_subscription_faults(&[point]);
        assert!(checked_save(&s, SID, b"new-copy", Some(b"new-url")).is_err());
        if point == Fault::PrepareRename {
            // The interrupted publish left an orphaned .next record; the
            // next read heals it (C-1) and the trusted old pair is
            // visible again. The canonical values were not touched.
            old_view(&s);
            let (journal, next) = paths(&s, SID, false).unwrap();
            assert!(journal.is_file());
            assert!(!next.exists());
            assert!(
                s.read_legacy(SID, StoreItem::SubscriptionCopy)
                    .unwrap()
                    .as_deref()
                    == Some(b"old-copy")
            );
        } else {
            old_view(&s);
        }
    }
}
#[test]
fn subscription_store_commit_failure_keeps_old_view_across_restart() {
    for point in [Fault::CommitWrite, Fault::CommitRename] {
        let t = Temp::new();
        let s = t.store();
        seed(&s);
        s.inject_subscription_faults(&[point]);
        assert_eq!(
            checked_save(&s, SID, b"new-copy", Some(b"new-url")),
            Err(Error::Unconfirmed)
        );
        old_view(&s);
        let restarted = t.store();
        old_view(&restarted);
        assert!(checked_save(&restarted, SID, b"new-copy", Some(b"new-url")).is_ok());
        new_view(&restarted);
    }
}
#[test]
fn subscription_store_restore_second_failure_retains_trusted_old_snapshot() {
    // The URL rollback fails first: the stored URL still holds the new
    // value, so the pair does not verify and the outcome is Unconfirmed
    // (C-2) even though the journal's old snapshot is intact. The
    // journal is retained, reads show the old pair, and a retry
    // settles it.
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    s.inject_subscription_faults(&[Fault::WriteCopy, Fault::RollbackUrl]);
    assert_eq!(
        checked_save(&s, SID, b"new-copy", Some(b"new-url")),
        Err(Error::Unconfirmed)
    );
    old_view(&s);
    let restarted = t.store();
    old_view(&restarted);
    assert!(load(&restarted, SID).unwrap().is_some());
    assert!(checked_save(&restarted, SID, b"new-copy", Some(b"new-url")).is_ok());
    new_view(&restarted);
}

#[test]
fn subscription_store_restore_copy_failure_with_verified_pair_is_failed() {
    // The URL rollback succeeds and the copy was never overwritten
    // (the write faulted first), so the stored pair verifies against
    // the journal's old pair and the outcome is Failed.
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    s.inject_subscription_faults(&[Fault::WriteCopy, Fault::RollbackCopy]);
    assert_eq!(
        checked_save(&s, SID, b"new-copy", Some(b"new-url")),
        Err(Error::Failed)
    );
    old_view(&s);
    let restarted = t.store();
    old_view(&restarted);
    assert!(load(&restarted, SID).unwrap().is_some());
    assert!(checked_save(&restarted, SID, b"new-copy", Some(b"new-url")).is_ok());
    new_view(&restarted);
}
#[test]
fn subscription_store_none_snapshot_and_failed_removal_stay_none() {
    // The URL removal fails: the new URL file is still present, so the
    // stored pair (absent copy, new URL) does not match the empty old
    // snapshot and the outcome is Unconfirmed (C-2). Reads still show
    // nothing, and a retry settles it.
    let t = Temp::new();
    let s = t.store();
    s.inject_subscription_faults(&[Fault::WriteCopy, Fault::RemoveUrl]);
    assert_eq!(
        checked_save(&s, SID, b"new-copy", Some(b"new-url")),
        Err(Error::Unconfirmed)
    );
    let restarted = t.store();
    assert!(restarted
        .read(SID, StoreItem::SubscriptionCopy)
        .unwrap()
        .is_none());
    assert!(restarted
        .read(SID, StoreItem::SubscriptionUrl)
        .unwrap()
        .is_none());
    assert!(checked_save(&restarted, SID, b"new-copy", Some(b"new-url")).is_ok());
    new_view(&restarted);
}

#[test]
fn subscription_store_none_snapshot_and_failed_copy_removal_is_failed() {
    // The URL removal succeeds and the copy was never written, so the
    // stored pair (both absent) matches the empty old snapshot and the
    // outcome is Failed.
    let t = Temp::new();
    let s = t.store();
    s.inject_subscription_faults(&[Fault::WriteCopy, Fault::RemoveCopy]);
    assert_eq!(
        checked_save(&s, SID, b"new-copy", Some(b"new-url")),
        Err(Error::Failed)
    );
    let restarted = t.store();
    assert!(restarted
        .read(SID, StoreItem::SubscriptionCopy)
        .unwrap()
        .is_none());
    assert!(restarted
        .read(SID, StoreItem::SubscriptionUrl)
        .unwrap()
        .is_none());
    assert!(checked_save(&restarted, SID, b"new-copy", Some(b"new-url")).is_ok());
    new_view(&restarted);
}
#[test]
fn subscription_store_confirmed_commit_cleanup_failure_is_success_not_failed() {
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    s.inject_subscription_faults(&[Fault::Cleanup]);
    assert!(checked_save(&s, SID, b"new-copy", Some(b"new-url")).is_ok());
    // The committed journal survives the failed save cleanup...
    assert!(load(&s, SID).unwrap().is_some());
    // ...but the first read that verifies the committed pair removes
    // it (C-3) instead of retaining the old pair in the clear until
    // the next save; the verified pair stays readable afterwards.
    new_view(&s);
    assert!(load(&s, SID).unwrap().is_none());
    let restarted = t.store();
    new_view(&restarted);
    assert!(checked_save(&restarted, SID, b"new-copy", Some(b"new-url")).is_ok());
    new_view(&restarted);
}

#[cfg(unix)]
#[test]
fn subscription_store_next_record_is_restricted_from_creation() {
    // C-3: the empty .next record is 0600 from creation, before any
    // journal bytes (the old pair in the clear) are written into it,
    // even under a permissive umask inherited mode.
    use std::os::unix::fs::PermissionsExt;
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    let (_, next) = paths(&s, SID, true).unwrap();
    let file = create_next_record(&next).unwrap();
    assert_eq!(fs::metadata(&next).unwrap().len(), 0);
    let mode = fs::metadata(&next).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    drop(file);
    // create_new: a second create refuses instead of truncating.
    assert!(create_next_record(&next).is_err());
    fs::remove_file(&next).unwrap();
    old_view(&s);
}
#[test]
fn subscription_store_settle_failures_report_the_actual_pair() {
    // S-40 committed settle: cleanup failure reports the committed
    // pair as current, never "previous retained".
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    s.inject_subscription_faults(&[Fault::Cleanup]);
    assert!(checked_save(&s, SID, b"new-copy", Some(b"new-url")).is_ok());
    assert!(load(&s, SID).unwrap().is_some());
    s.inject_subscription_faults(&[Fault::Cleanup]);
    assert_eq!(
        checked_save(&s, SID, b"next-copy", Some(b"next-url")),
        Err(Error::CommittedPairCurrent)
    );
    new_view(&s);
    // Retry without the fault settles and succeeds.
    assert!(checked_save(&s, SID, b"next-copy", Some(b"next-url")).is_ok());

    // S-40 prepared settle: restore failure with a mixed legacy pair
    // is Unconfirmed, not Failed.
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    let j = Journal {
        version: 1,
        sid: SID.into(),
        phase: Phase::Prepared,
        old_copy: Some(Blob::new(b"old-copy")),
        old_url: Some(Blob::new(b"old-url")),
        new_copy_sha256: hash(b"new-copy"),
        new_url_sha256: Some(hash(b"new-url")),
    };
    let digest = hash(&serde_json::to_vec(&j).unwrap());
    let bytes = serde_json::to_vec(&Envelope {
        journal: j,
        sha256: digest,
    })
    .unwrap();
    let (journal, _) = paths(&s, SID, true).unwrap();
    fs::write(&journal, &bytes).unwrap();
    // Mixed legacy pair: copy already new, url still old.
    fs::write(
        s.item_path(SID, StoreItem::SubscriptionCopy, false)
            .unwrap(),
        b"new-copy",
    )
    .unwrap();
    s.inject_subscription_faults(&[Fault::RollbackCopy]);
    assert_eq!(
        checked_save(&s, SID, b"next-copy", Some(b"next-url")),
        Err(Error::Unconfirmed)
    );
    // Journal retained; retry settles to the old pair then succeeds.
    assert!(journal.is_file());
    assert!(checked_save(&s, SID, b"next-copy", Some(b"next-url")).is_ok());
}

#[test]
fn subscription_store_unknown_post_commit_read_is_not_confirmed_rollback() {
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    s.inject_subscription_faults(&[Fault::CommitRead]);
    assert_eq!(
        checked_save(&s, SID, b"new-copy", Some(b"new-url")),
        Err(Error::Unconfirmed)
    );
    // While the committed journal is present, a tampered legacy pair
    // is refused: only the complete verified new pair is visible.
    let restarted = t.store();
    let copy_path = restarted
        .item_path(SID, StoreItem::SubscriptionCopy, false)
        .unwrap();
    fs::write(&copy_path, b"partial").unwrap();
    assert!(restarted.read(SID, StoreItem::SubscriptionUrl).is_err());
    assert!(restarted.read(SID, StoreItem::SubscriptionCopy).is_err());
    assert!(load(&restarted, SID).unwrap().is_some());
    // Restoring the verified pair lets the read succeed and cleans
    // the journal up (C-3).
    fs::write(&copy_path, b"new-copy").unwrap();
    new_view(&restarted);
    assert!(load(&restarted, SID).unwrap().is_none());
}
#[test]
fn subscription_store_corruption_size_and_wrong_caller_never_fall_back() {
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    s.inject_subscription_faults(&[Fault::WriteCopy, Fault::RollbackUrl]);
    assert!(checked_save(&s, SID, b"new-copy", Some(b"new-url")).is_err());
    let (journal, _) = paths(&s, SID, false).unwrap();
    let bytes = fs::read(&journal).unwrap();
    s.write(OTHER, StoreItem::SubscriptionCopy, b"other")
        .unwrap();
    let (foreign, _) = paths(&s, OTHER, false).unwrap();
    fs::write(&foreign, &bytes).unwrap();
    assert!(s.read(OTHER, StoreItem::SubscriptionCopy).is_err());
    old_view(&s);
    fs::write(&journal, b"malformed").unwrap();
    assert!(s.read(SID, StoreItem::SubscriptionCopy).is_err());
    assert!(checked_save(&s, SID, b"new-copy", Some(b"new-url")).is_err());
    let oversized = OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&journal)
        .unwrap();
    oversized.set_len(JOURNAL_LIMIT + 1).unwrap();
    drop(oversized);
    assert!(s.read(SID, StoreItem::SubscriptionCopy).is_err());
}
#[test]
fn subscription_store_inaccessible_journal_and_legacy_writes_refuse() {
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    s.inject_subscription_faults(&[Fault::WriteCopy, Fault::RollbackUrl]);
    assert!(checked_save(&s, SID, b"new-copy", Some(b"new-url")).is_err());
    assert!(s.write(SID, StoreItem::SubscriptionUrl, b"bypass").is_err());
    s.inject_subscription_faults(&[Fault::JournalRead]);
    assert!(s.read(SID, StoreItem::SubscriptionCopy).is_err());
    s.assert_subscription_faults_consumed();
    old_view(&s);
}

#[test]
fn subscription_store_restore_readback_failure_preserves_journal() {
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    s.inject_subscription_faults(&[Fault::WriteCopy, Fault::RestoreReadback]);
    assert_eq!(
        checked_save(&s, SID, b"new-copy", Some(b"new-url")),
        Err(Error::Failed)
    );
    old_view(&s);
    assert!(load(&s, SID).unwrap().is_some());
    let restarted = t.store();
    old_view(&restarted);
    assert!(checked_save(&restarted, SID, b"new-copy", Some(b"new-url")).is_ok());
}
#[test]
fn subscription_store_readback_binds_this_exact_published_record() {
    let t = Temp::new();
    let s = t.store();
    seed(&s);
    let j = |old: &[u8]| Journal {
        version: 1,
        sid: SID.into(),
        phase: Phase::Prepared,
        old_copy: Some(Blob::new(old)),
        old_url: Some(Blob::new(b"old-url")),
        new_copy_sha256: hash(b"new-copy"),
        new_url_sha256: Some(hash(b"new-url")),
    };
    let expected = publish(&s, SID, j(b"old-copy")).unwrap();
    let different = publish(&s, SID, j(b"other-self-consistent-copy")).unwrap();
    assert!(read_published(&s, SID, &expected).is_err());
    assert!(read_published(&s, SID, &different).is_ok());
    let original = j(b"old-copy");
    assert_eq!(
        failure_outcome(&s, SID, &original, &expected, false),
        Error::Unconfirmed
    );
    cleanup(&s, SID).unwrap();
    assert_eq!(
        failure_outcome(&s, SID, &original, &expected, false),
        Error::Failed
    );
    s.write_legacy(SID, StoreItem::SubscriptionCopy, b"unconfirmed-partial")
        .unwrap();
    assert_eq!(
        failure_outcome(&s, SID, &original, &expected, false),
        Error::Unconfirmed
    );
}
#[test]
fn subscription_store_pending_none_recovery_removal_failure_masks_existing_new_files() {
    for remove in [Fault::RemoveUrl, Fault::RemoveCopy] {
        let t = Temp::new();
        let s = t.store();
        s.inject_subscription_faults(&[Fault::CommitRename]);
        assert_eq!(
            checked_save(&s, SID, b"new-copy", Some(b"new-url")),
            Err(Error::Unconfirmed)
        );
        assert!(s
            .read_legacy(SID, StoreItem::SubscriptionCopy)
            .unwrap()
            .is_some());
        let restarted = t.store();
        restarted.inject_subscription_faults(&[remove]);
        assert!(checked_save(&restarted, SID, b"next-copy", Some(b"next-url")).is_err());
        assert!(restarted
            .read(SID, StoreItem::SubscriptionCopy)
            .unwrap()
            .is_none());
        assert!(restarted
            .read(SID, StoreItem::SubscriptionUrl)
            .unwrap()
            .is_none());
        assert!(load(&restarted, SID).unwrap().is_some());
        assert!(checked_save(&t.store(), SID, b"new-copy", Some(b"new-url")).is_ok());
    }
}
