//! Platform-independent transaction flow for apply and cleanup.
//!
//! The Windows engine implements [`Backend`] on top of real WFP calls; the
//! unit tests below implement it with an in-memory fake so every failure
//! path (begin, cleanup, provider, filter N, before-commit, commit) is
//! exercised on every platform without touching WFP.
//!
//! Rules this module enforces (PR #9 review items 1 and 2):
//!
//! * Any failure after `begin` calls [`Backend::abort`] — including a failed
//!   `FwpmTransactionCommit0`.
//! * If a Nextfo policy was already installed before the attempt, a failed
//!   re-apply only aborts. WFP restores the previous policy, which stays in
//!   force (fail-closed). No cleanup runs, so a failed re-apply never opens
//!   the network.
//! * Only a failed **first** install (nothing of Nextfo present before)
//!   runs a follow-up cleanup in a fresh transaction, so no partial state
//!   can linger.

use crate::engine::{ApplyReport, GuardError};
use crate::rules::Rule;
use crate::unlock::CleanupReport;

/// Minimal set of engine operations the flow needs.
pub(crate) trait Backend {
    /// Whether any Nextfo object (provider, sublayer or filter) is
    /// currently committed. Called inside the apply transaction,
    /// before any staged change (G-19), so a concurrent administrator
    /// cannot install a policy between the probe and the decision
    /// that depends on it.
    fn nextfo_installed(&mut self) -> Result<bool, GuardError>;
    /// `FwpmTransactionBegin0`.
    fn begin(&mut self) -> Result<(), GuardError>;
    /// `FwpmTransactionCommit0`.
    fn commit(&mut self) -> Result<(), GuardError>;
    /// `FwpmTransactionAbort0`. A failure is reported (G-24), never
    /// silently dropped: the caller cannot claim the transaction was
    /// discarded.
    fn abort(&mut self) -> Result<(), GuardError>;
    /// Deletes every Nextfo object inside the open transaction.
    fn cleanup_in_txn(&mut self) -> Result<CleanupReport, GuardError>;
    /// Adds the Nextfo provider and sublayer inside the open transaction.
    fn add_provider_and_sublayer(&mut self) -> Result<(), GuardError>;
    /// Adds one filter inside the open transaction.
    fn add_filter(&mut self, rule: &Rule) -> Result<(), GuardError>;
}

/// Runs `body` inside a transaction. Commits on success; aborts on any
/// error, including a failed commit.
fn in_txn<B: Backend, T>(
    backend: &mut B,
    body: impl FnOnce(&mut B) -> Result<T, GuardError>,
) -> Result<T, GuardError> {
    backend.begin()?;
    let result = body(backend).and_then(|value| backend.commit().map(|()| value));
    match result {
        Ok(value) => Ok(value),
        Err(cause) => match backend.abort() {
            Ok(()) => Err(cause),
            Err(abort) => Err(GuardError::AbortFailed {
                cause: Box::new(cause),
                abort: Box::new(abort),
            }),
        },
    }
}

/// Adds auxiliary filters (inbound recv-accept set, boot-time set)
/// in their own transaction, after the outbound set has committed.
/// A failure aborts only this transaction: the outbound fail-closed
/// set stays installed, and the caller reports the auxiliary failure
/// instead of claiming the whole apply failed or silently degrading.
#[cfg(any(windows, test))]
pub(crate) fn add_auxiliary<B: Backend>(
    backend: &mut B,
    rules: &[Rule],
) -> Result<usize, GuardError> {
    if rules.is_empty() {
        return Ok(0);
    }
    in_txn(backend, |b| {
        for rule in rules {
            b.add_filter(rule)?;
        }
        Ok(rules.len())
    })
}

/// Deletes every Nextfo object in one transaction.
pub(crate) fn cleanup<B: Backend>(backend: &mut B) -> Result<CleanupReport, GuardError> {
    in_txn(backend, |b| b.cleanup_in_txn())
}

/// Replaces any Nextfo objects with `rules` in one transaction.
///
/// `fault` injects [`GuardError::Injected`] before adding the filter at that
/// index; `Some(rules.len())` fails just before commit.
pub(crate) fn apply<B: Backend>(
    backend: &mut B,
    rules: &[Rule],
    fault: Option<usize>,
) -> Result<ApplyReport, GuardError> {
    // G-19: probe inside the transaction. Probing before begin left
    // a window where another administrator could install a policy
    // after a clean probe; the failed-first-install cleanup would
    // then delete that policy. BFE serializes write transactions,
    // so the in-transaction probe and the cleanup decision are
    // atomic against other writers. A begin/probe failure changed
    // nothing and reports the raw cause (state unknown, not
    // classified as kept or rolled back).
    let mut had_previous: Option<bool> = None;
    let attempt = in_txn(backend, |b| {
        had_previous = Some(b.nextfo_installed()?);
        let replaced = b.cleanup_in_txn()?;
        b.add_provider_and_sublayer()?;
        for (i, rule) in rules.iter().enumerate() {
            if fault == Some(i) {
                return Err(GuardError::Injected);
            }
            b.add_filter(rule)?;
        }
        if fault == Some(rules.len()) {
            return Err(GuardError::Injected);
        }
        Ok(ApplyReport {
            replaced,
            filters_added: rules.len(),
        })
    });
    match attempt {
        Ok(report) => Ok(report),
        // G-24: the abort failed, so the staged state is unknown; do
        // not run the kept-previous / first-install classification
        // (and especially not a cleanup that assumes a clean abort).
        Err(cause @ GuardError::AbortFailed { .. }) => Err(cause),
        Err(cause) if had_previous == Some(true) => {
            // G-15: do not claim the previous policy is still enforced
            // on the strength of the pre-attempt probe alone. Re-probe
            // after the abort: if the policy is gone (removed
            // externally), report RolledBack so callers do not assert
            // a block that no longer exists. A failed re-probe keeps
            // the conservative KeptPrevious claim.
            match backend.nextfo_installed() {
                Ok(false) => {
                    let cleanup = cleanup(backend).map_err(Box::new);
                    Err(GuardError::RolledBack {
                        cause: Box::new(cause),
                        cleanup,
                    })
                }
                _ => Err(GuardError::KeptPrevious {
                    cause: Box::new(cause),
                }),
            }
        }
        Err(cause) if had_previous.is_none() => Err(cause),
        Err(cause) => {
            let cleanup = cleanup(backend).map_err(Box::new);
            Err(GuardError::RolledBack {
                cause: Box::new(cause),
                cleanup,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    include!("txn_seed_tests.rs");
    use super::*;
    use crate::policy::Prefix;
    use crate::rules::{Action, Condition, Direction, Family, RuleKind, Tier};

    /// Where the fake fails.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Fail {
        Probe,
        Begin,
        Cleanup,
        Provider,
        Filter(usize),
        Commit,
        Abort,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq)]
    struct State {
        provider: bool,
        sublayer: bool,
        filters: Vec<&'static str>,
    }

    impl State {
        fn is_clean(&self) -> bool {
            !self.provider && !self.sublayer && self.filters.is_empty()
        }
    }

    /// In-memory WFP: `committed` is what the kernel enforces, `staged` is
    /// the open transaction.
    #[derive(Default)]
    struct Fake {
        committed: State,
        staged: Option<State>,
        fail: Option<Fail>,
        filters_added_in_txn: usize,
        aborts: usize,
        commits: usize,
        begins: usize,
        cleanups: usize,
        remove_on_abort: bool,
    }

    fn wfp(op: &'static str) -> GuardError {
        GuardError::Wfp {
            op,
            code: 0x8032_0001,
        }
    }

    impl Fake {
        fn trip(&self, at: Fail, op: &'static str) -> Result<(), GuardError> {
            if self.fail == Some(at) {
                Err(wfp(op))
            } else {
                Ok(())
            }
        }
        fn staged(&mut self) -> &mut State {
            self.staged
                .as_mut()
                .expect("operation outside a transaction")
        }
    }

    impl Backend for Fake {
        fn nextfo_installed(&mut self) -> Result<bool, GuardError> {
            self.trip(Fail::Probe, "probe")?;
            // Inside the apply transaction the staged state still
            // equals committed at probe time (no staged change yet).
            let state = self.staged.as_ref().unwrap_or(&self.committed);
            Ok(!state.is_clean())
        }
        fn begin(&mut self) -> Result<(), GuardError> {
            assert!(self.staged.is_none(), "nested transaction");
            self.begins += 1;
            self.trip(Fail::Begin, "FwpmTransactionBegin0")?;
            self.staged = Some(self.committed.clone());
            self.filters_added_in_txn = 0;
            Ok(())
        }
        fn commit(&mut self) -> Result<(), GuardError> {
            self.trip(Fail::Commit, "FwpmTransactionCommit0")?;
            self.commits += 1;
            self.committed = self.staged.take().expect("commit without txn");
            Ok(())
        }
        fn abort(&mut self) -> Result<(), GuardError> {
            self.aborts += 1;
            self.trip(Fail::Abort, "FwpmTransactionAbort0")?;
            self.staged = None;
            if self.remove_on_abort {
                // Another administrator removed the policy externally.
                self.committed = State::default();
            }
            Ok(())
        }
        fn cleanup_in_txn(&mut self) -> Result<CleanupReport, GuardError> {
            self.cleanups += 1;
            self.trip(Fail::Cleanup, "FwpmFilterDeleteByKey0")?;
            let s = self.staged();
            let report = CleanupReport {
                filters_deleted: s.filters.len(),
                sublayer_deleted: s.sublayer,
                provider_deleted: s.provider,
            };
            *s = State::default();
            Ok(report)
        }
        fn add_provider_and_sublayer(&mut self) -> Result<(), GuardError> {
            self.trip(Fail::Provider, "FwpmProviderAdd0")?;
            let s = self.staged();
            s.provider = true;
            s.sublayer = true;
            Ok(())
        }
        fn add_filter(&mut self, rule: &Rule) -> Result<(), GuardError> {
            let n = self.filters_added_in_txn;
            self.trip(Fail::Filter(n), "FwpmFilterAdd0")?;
            self.filters_added_in_txn += 1;
            self.staged().filters.push(rule.label);
            Ok(())
        }
    }

    fn rule(index: u16, label: &'static str) -> Rule {
        Rule {
            index,
            action: Action::Block,
            family: Family::V4,
            direction: Direction::Outbound,
            boot_time: false,
            tier: Tier::DefaultBlock,
            kind: RuleKind::Default,
            label,
            conditions: vec![Condition::RemotePrefix(
                "203.0.113.0/24".parse::<Prefix>().unwrap(),
            )],
        }
    }

    fn old_rules() -> Vec<Rule> {
        vec![rule(0, "old-a"), rule(1, "old-b")]
    }

    fn new_rules() -> Vec<Rule> {
        vec![rule(0, "new-a"), rule(1, "new-b"), rule(2, "new-c")]
    }

    fn installed() -> Fake {
        let mut f = Fake::default();
        apply(&mut f, &old_rules(), None).expect("seed install");
        f.aborts = 0;
        f.commits = 0;
        f.begins = 0;
        f.cleanups = 0;
        f
    }

    fn old_state() -> State {
        State {
            provider: true,
            sublayer: true,
            filters: vec!["old-a", "old-b"],
        }
    }

    #[test]
    fn first_install_commits_all_filters() {
        let mut f = Fake::default();
        let report = apply(&mut f, &new_rules(), None).unwrap();
        assert_eq!(report.filters_added, 3);
        assert!(report.replaced.was_noop());
        assert_eq!(f.committed.filters, vec!["new-a", "new-b", "new-c"]);
        assert_eq!((f.commits, f.aborts), (1, 0));
    }

    #[test]
    fn auxiliary_failure_aborts_only_itself() {
        // G-8/G-9: the auxiliary (inbound/boot) transaction failing
        // must leave the already-committed outbound set untouched.
        let mut f = installed();
        let aux = vec![rule(0, "aux-a"), rule(1, "aux-b")];
        f.fail = Some(Fail::Filter(1));
        assert!(add_auxiliary(&mut f, &aux).is_err());
        assert_eq!(f.committed, old_state());
        f.fail = None;
        assert_eq!(add_auxiliary(&mut f, &aux).unwrap(), 2);
        assert_eq!(
            f.committed.filters,
            vec!["old-a", "old-b", "aux-a", "aux-b"]
        );
        assert_eq!(add_auxiliary(&mut f, &[]).unwrap(), 0);
    }

    #[test]
    fn reapply_replaces_in_one_transaction() {
        let mut f = installed();
        let report = apply(&mut f, &new_rules(), None).unwrap();
        assert_eq!(report.replaced.filters_deleted, 2);
        assert_eq!(f.committed.filters, vec!["new-a", "new-b", "new-c"]);
        assert_eq!((f.begins, f.commits, f.aborts), (1, 1, 0));
    }

    /// Review item 1: a failed re-apply aborts and keeps the old policy.
    #[test]
    fn failed_reapply_keeps_previous_policy_on_every_fault_point() {
        let faults = [
            Fail::Begin,
            Fail::Cleanup,
            Fail::Provider,
            Fail::Filter(0),
            Fail::Filter(2),
            Fail::Commit,
        ];
        for fail in faults {
            let mut f = installed();
            f.fail = Some(fail);
            let err = apply(&mut f, &new_rules(), None).expect_err("must fail");
            if fail == Fail::Begin {
                // G-19: begin failed before the in-transaction probe,
                // so the state is unclassified; nothing changed.
                assert!(matches!(err, GuardError::Wfp { .. }), "{err:?}");
            } else {
                assert!(
                    matches!(err, GuardError::KeptPrevious { .. }),
                    "{fail:?}: {err:?}"
                );
            }
            assert_eq!(f.committed, old_state(), "{fail:?}: old policy lost");
            assert_eq!(f.commits, 0, "{fail:?}");
            // Only the apply transaction ran; no follow-up cleanup txn.
            assert_eq!(f.begins, 1, "{fail:?}: cleanup must not run");
            if fail != Fail::Begin {
                assert_eq!(f.aborts, 1, "{fail:?}");
            }
            assert!(f.staged.is_none());
            if fail != Fail::Begin {
                assert!(err.to_string().contains("previous Nextfo policy"), "{err}");
            }
        }
    }

    #[test]
    fn fixed_fault_failed_reapply_then_recovery_can_begin_a_new_transaction() {
        for fault in [
            Fail::Probe,
            Fail::Begin,
            Fail::Cleanup,
            Fail::Provider,
            Fail::Filter(0),
            Fail::Filter(2),
            Fail::Commit,
        ] {
            let mut f = installed();
            f.fail = Some(fault);
            let result = apply(&mut f, &new_rules(), None);
            assert!(
                result.is_err(),
                "event={fault:?} expected=Rejected actual=Accepted"
            );
            assert!(
                f.committed == old_state() && f.staged.is_none(),
                "event={fault:?} expected=OldPolicyAndNoTransaction actual=Mismatch"
            );
            f.fail = None;
            let recovered = apply(&mut f, &new_rules(), None);
            assert!(
                recovered.is_ok()
                    && f.staged.is_none()
                    && f.committed.filters.len() == new_rules().len(),
                "event={fault:?} expected=NextTransactionCommitted actual=Mismatch"
            );
            let removed = cleanup(&mut f);
            assert!(
                removed.is_ok() && f.staged.is_none() && f.committed.is_clean(),
                "event={fault:?} expected=ExplicitCleanupSucceeded actual=Mismatch"
            );
        }
    }

    #[test]
    fn injected_fault_on_reapply_keeps_previous_policy() {
        for at in [0, 1, new_rules().len()] {
            let mut f = installed();
            let err = apply(&mut f, &new_rules(), Some(at)).expect_err("fault");
            match err {
                GuardError::KeptPrevious { cause } => assert_eq!(*cause, GuardError::Injected),
                other => panic!("unexpected {other:?}"),
            }
            assert_eq!(f.committed, old_state());
            assert_eq!((f.begins, f.aborts), (1, 1));
        }
    }

    /// Review item 1: only a failed FIRST install runs cleanup.
    #[test]
    fn failed_first_install_aborts_then_cleans_up() {
        let faults = [
            Fail::Begin,
            Fail::Provider,
            Fail::Filter(0),
            Fail::Filter(1),
            Fail::Commit,
        ];
        for fail in faults {
            let mut f = Fake {
                fail: Some(fail),
                ..Default::default()
            };
            let err = apply(&mut f, &new_rules(), None).expect_err("must fail");
            if fail == Fail::Begin {
                // G-19: nothing was staged, no cleanup transaction.
                assert!(matches!(err, GuardError::Wfp { .. }), "{err:?}");
                assert!(f.committed.is_clean());
                assert_eq!(f.begins, 1);
                assert!(f.staged.is_none());
                continue;
            }
            match &err {
                GuardError::RolledBack { cause, cleanup } => {
                    assert!(matches!(**cause, GuardError::Wfp { .. }), "{fail:?}");
                    // Begin / commit failures also fail the cleanup txn in the
                    // fake (same fault); the others clean up fine.
                    if !matches!(fail, Fail::Begin | Fail::Commit) {
                        assert!(cleanup.as_ref().unwrap().was_noop(), "{fail:?}");
                    }
                }
                other => panic!("{fail:?}: unexpected {other:?}"),
            }
            assert!(f.committed.is_clean(), "{fail:?}: partial state left");
            assert_eq!(f.begins, 2, "{fail:?}: cleanup txn must run");
            assert!(f.staged.is_none());
        }
    }

    #[test]
    fn injected_fault_on_first_install_cleans_up() {
        for at in [0, 2, new_rules().len()] {
            let mut f = Fake::default();
            let err = apply(&mut f, &new_rules(), Some(at)).expect_err("fault");
            match err {
                GuardError::RolledBack { cause, cleanup } => {
                    assert_eq!(*cause, GuardError::Injected);
                    assert!(cleanup.unwrap().was_noop());
                }
                other => panic!("unexpected {other:?}"),
            }
            assert!(f.committed.is_clean());
            assert_eq!((f.begins, f.commits, f.aborts), (2, 1, 1));
        }
    }

    /// Review item 2: a failed commit is followed by an explicit abort.
    #[test]
    fn commit_failure_calls_abort() {
        let mut f = Fake {
            fail: Some(Fail::Commit),
            ..Default::default()
        };
        let err = cleanup(&mut f).expect_err("commit fails");
        assert!(matches!(
            err,
            GuardError::Wfp {
                op: "FwpmTransactionCommit0",
                ..
            }
        ));
        assert_eq!((f.begins, f.commits, f.aborts), (1, 0, 1));
        assert!(f.staged.is_none());

        let mut f = installed();
        f.fail = Some(Fail::Commit);
        let _ = apply(&mut f, &new_rules(), None).expect_err("commit fails");
        assert_eq!(f.aborts, 1);
        assert!(f.staged.is_none());
        assert_eq!(f.committed, old_state());
    }

    #[test]
    fn probe_failure_changes_nothing() {
        let mut f = installed();
        f.fail = Some(Fail::Probe);
        let err = apply(&mut f, &new_rules(), None).expect_err("probe fails");
        assert!(matches!(err, GuardError::Wfp { .. }));
        // G-19: probe runs inside the transaction; its failure aborts.
        assert_eq!((f.begins, f.aborts), (1, 1));
        assert!(f.staged.is_none());
        assert_eq!(f.committed, old_state());
    }

    #[test]
    fn failed_reapply_after_external_removal_does_not_claim_kept_previous() {
        // G-15: previous policy existed at probe time but was removed
        // externally during the attempt; the error must not claim it
        // is still enforced.
        let mut f = installed();
        f.fail = Some(Fail::Filter(0));
        f.remove_on_abort = true;
        let err = apply(&mut f, &new_rules(), None).expect_err("must fail");
        assert!(
            matches!(err, GuardError::RolledBack { .. }),
            "must not claim kept previous: {err:?}"
        );
        assert!(f.committed.is_clean());
    }

    #[test]
    fn cleanup_is_idempotent_and_safe_when_empty() {
        let mut f = Fake::default();
        assert!(cleanup(&mut f).unwrap().was_noop());
        let mut f = installed();
        let r = cleanup(&mut f).unwrap();
        assert_eq!(r.filters_deleted, 2);
        assert!(f.committed.is_clean());
        assert!(cleanup(&mut f).unwrap().was_noop());
    }

    #[test]
    fn abort_failure_is_reported_not_classified() {
        // G-24: a failed abort surfaces as AbortFailed carrying both
        // errors; it is neither KeptPrevious nor RolledBack, and no
        // follow-up cleanup transaction runs on a dirty abort.
        let mut f = installed();
        f.fail = Some(Fail::Abort);
        let err = apply(&mut f, &new_rules(), Some(0)).expect_err("fault + abort failure");
        match &err {
            GuardError::AbortFailed { cause, abort } => {
                assert_eq!(**cause, GuardError::Injected);
                assert!(matches!(
                    **abort,
                    GuardError::Wfp {
                        op: "FwpmTransactionAbort0",
                        ..
                    }
                ));
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(err.to_string().contains("state is unknown"), "{err}");
        assert_eq!(f.begins, 1, "no cleanup txn after a failed abort");
        // Cleanup path reports it the same way.
        let mut f = Fake {
            fail: Some(Fail::Abort),
            ..Default::default()
        };
        // Force the body to fail so abort is attempted: commit fault
        // would mask the abort fault in the fake's single-fault model,
        // so use apply on a clean fake instead.
        let err = apply(&mut f, &new_rules(), Some(1)).expect_err("fault + abort failure");
        assert!(matches!(err, GuardError::AbortFailed { .. }), "{err:?}");
    }
}
