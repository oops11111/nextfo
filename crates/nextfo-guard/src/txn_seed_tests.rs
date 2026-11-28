mod txn_sim {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/support/fault_sequence.rs"
    ));
}
#[derive(Debug, Clone, Copy)]
#[repr(usize)]
enum TxnEvent {
    Apply,
    ProbeFail,
    BeginFail,
    CleanupFail,
    ProviderFail,
    FirstFilterFail,
    LaterFilterFail,
    CommitFail,
    InjectBeforeCommit,
    ExplicitCleanup,
}
#[test]
fn seeded_transactions_keep_committed_state_on_failure_and_release_each_transaction() {
    const EVENTS: [TxnEvent; 10] = [
        TxnEvent::Apply,
        TxnEvent::ProbeFail,
        TxnEvent::BeginFail,
        TxnEvent::CleanupFail,
        TxnEvent::ProviderFail,
        TxnEvent::FirstFilterFail,
        TxnEvent::LaterFilterFail,
        TxnEvent::CommitFail,
        TxnEvent::InjectBeforeCommit,
        TxnEvent::ExplicitCleanup,
    ];
    let seeds = txn_sim::seeds();
    let mut counts = [0usize; EVENTS.len()];
    for seed in &seeds {
        let mut backend = installed();
        let events = txn_sim::sequence(*seed, &EVENTS);
        for (index, event) in events.iter().copied().enumerate() {
            counts[event as usize] += 1;
            let trace = &events[..=index];
            backend.fail = match event {
                TxnEvent::ProbeFail => Some(Fail::Probe),
                TxnEvent::BeginFail => Some(Fail::Begin),
                TxnEvent::CleanupFail => Some(Fail::Cleanup),
                TxnEvent::ProviderFail => Some(Fail::Provider),
                TxnEvent::FirstFilterFail => Some(Fail::Filter(0)),
                TxnEvent::LaterFilterFail => Some(Fail::Filter(2)),
                TxnEvent::CommitFail => Some(Fail::Commit),
                _ => None,
            };
            let before = backend.committed.clone();
            let result = if matches!(event, TxnEvent::ExplicitCleanup) {
                cleanup(&mut backend).map(|_| ())
            } else {
                apply(
                    &mut backend,
                    &new_rules(),
                    matches!(event, TxnEvent::InjectBeforeCommit).then_some(new_rules().len()),
                )
                .map(|_| ())
            };
            if result.is_err() {
                txn_sim::check(
                    *seed,
                    trace,
                    "failed-transaction-keeps-committed-snapshot",
                    backend.committed == before,
                );
            } else if matches!(event, TxnEvent::ExplicitCleanup) {
                txn_sim::check(
                    *seed,
                    trace,
                    "explicit-cleanup-is-clean",
                    backend.committed.is_clean(),
                );
            } else {
                txn_sim::check(
                    *seed,
                    trace,
                    "success-is-complete-policy",
                    backend.committed.provider
                        && backend.committed.sublayer
                        && backend.committed.filters.len() == new_rules().len(),
                );
            }
            txn_sim::check(
                *seed,
                trace,
                "no-open-transaction-after-return",
                backend.staged.is_none(),
            );
        }
    }
    txn_sim::report("txn-v1", seeds.len(), &EVENTS, &counts);
}
