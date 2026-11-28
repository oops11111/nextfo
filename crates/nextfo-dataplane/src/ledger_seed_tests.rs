mod ledger_sim {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/support/fault_sequence.rs"
    ));
}
#[derive(Debug, Clone, Copy)]
#[repr(usize)]
enum LedgerEvent {
    Ensure,
    EnsureOther,
    EnsureForeign,
    Dns,
    DnsUnknown,
    RouteUnknown,
    Restore,
    RestoreDnsFail,
    RestoreRouteFail,
    Conflict,
    Repair,
    ExternalRemove,
}
#[test]
fn seeded_ledger_sequences_preserve_foreign_routes_and_retry_owned_steps() {
    use LedgerEvent::*;
    let events = [
        Ensure,
        EnsureOther,
        EnsureForeign,
        Dns,
        DnsUnknown,
        RouteUnknown,
        Restore,
        RestoreDnsFail,
        RestoreRouteFail,
        Conflict,
        Repair,
        ExternalRemove,
    ];
    let seeds = ledger_sim::seeds();
    let mut counts = [0; 12];
    for seed in seeds.iter().copied() {
        let runner = Arc::new(FixtureRunner::default());
        let foreign = Row {
            identity: route(9, 99),
            metric: 42,
            protocol: "Dhcp",
        };
        runner.0.lock().unwrap().rows.push(foreign.clone());
        let mut owner = guard(runner.clone());
        let mut trace = Vec::new();
        for event in ledger_sim::sequence(seed, &events) {
            counts[event as usize] += 1;
            trace.push(event);
            match event {
                Ensure | EnsureOther | EnsureForeign | RouteUnknown => {
                    let identity = match event {
                        EnsureOther => route(10, 12),
                        EnsureForeign => foreign.identity.clone(),
                        _ => route(9, 12),
                    };
                    if matches!(event, RouteUnknown) {
                        runner.0.lock().unwrap().fail_create_after_write = true;
                    }
                    let before = runner.0.lock().unwrap().creates;
                    let _ = add(&mut owner, identity);
                    ledger_sim::check(
                        seed,
                        &trace,
                        "at-most-one-create-per-ensure",
                        runner.0.lock().unwrap().creates <= before + 1,
                    );
                    // Fault belongs only to this issued operation, not a future session.
                    runner.0.lock().unwrap().fail_create_after_write = false;
                }
                Dns | DnsUnknown => {
                    runner.0.lock().unwrap().fail_dns_after_write = matches!(event, DnsUnknown);
                    let _ = owner.apply_physical_dns_hijack_target();
                }
                Restore | RestoreDnsFail | RestoreRouteFail => {
                    {
                        let mut table = runner.0.lock().unwrap();
                        table.fail_dns_restore = matches!(event, RestoreDnsFail);
                        table.fail_remove = matches!(event, RestoreRouteFail).then(|| route(9, 12));
                    }
                    let restored = owner.restore();
                    ledger_sim::check(
                        seed,
                        &trace,
                        "restore-result-agrees-with-retained-ledger",
                        restored.is_ok() != owner.has_cleanup_resources(),
                    );
                    if restored.is_ok() {
                        ledger_sim::check(
                            seed,
                            &trace,
                            "successful-restore-resets-dns",
                            !runner.0.lock().unwrap().dns_modified,
                        );
                    }
                    let mut table = runner.0.lock().unwrap();
                    table.fail_dns_restore = false;
                    table.fail_remove = None;
                }
                Conflict | Repair => {
                    for row in &mut runner.0.lock().unwrap().rows {
                        if row.identity.interface == 12 {
                            row.metric = if matches!(event, Conflict) { 7 } else { 1 };
                        }
                    }
                }
                ExternalRemove => {
                    runner
                        .0
                        .lock()
                        .unwrap()
                        .rows
                        .retain(|row| row.identity.interface != 12);
                }
            }
            ledger_sim::check(
                seed,
                &trace,
                "foreign-route-untouched",
                runner.0.lock().unwrap().rows.contains(&foreign),
            );
            // A completed owner is replaced only at a real lifecycle boundary.
            if owner.restored {
                owner = guard(runner.clone());
            }
        }
        // End with resolvable fake state; uncertain writes are proven absent, never adopted.
        runner
            .0
            .lock()
            .unwrap()
            .rows
            .retain(|row| row.identity.interface != 12);
        runner.0.lock().unwrap().fail_dns_restore = false;
        ledger_sim::check(
            seed,
            &trace,
            "final-confirmed-absence-cleans-ledger",
            owner.restore().is_ok() && !owner.has_cleanup_resources(),
        );
    }
    ledger_sim::report("ledger-v1", seeds.len(), &events, &counts);
}
