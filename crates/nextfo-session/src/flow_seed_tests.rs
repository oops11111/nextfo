mod flow_sim {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/support/fault_sequence.rs"
    ));
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
enum FlowCase {
    RouteFail,
    PartialFail,
    PhaseTwoFail,
    DnsFail,
    RouteRestoreFail,
    DnsRestoreTwice,
    StopKept,
    StopUnlocked,
    StopRestoreFail,
}
#[test]
fn seeded_flow_cases_use_real_start_stop_and_keep_failed_phase_one_protection() {
    const CASES: [FlowCase; 9] = [
        FlowCase::RouteFail,
        FlowCase::PartialFail,
        FlowCase::PhaseTwoFail,
        FlowCase::DnsFail,
        FlowCase::RouteRestoreFail,
        FlowCase::DnsRestoreTwice,
        FlowCase::StopKept,
        FlowCase::StopUnlocked,
        FlowCase::StopRestoreFail,
    ];
    let seeds = flow_sim::seeds();
    let mut counts = [0usize; CASES.len()];
    for seed in &seeds {
        let events = flow_sim::sequence(*seed, &CASES);
        for (index, case) in events.iter().copied().enumerate() {
            counts[case as usize] += 1;
            let trace = &events[..=index];
            let fault = match case {
                FlowCase::RouteFail | FlowCase::RouteRestoreFail => FaultEvent::RouteWriteFailed,
                FlowCase::PartialFail => FaultEvent::PartialTunFailed,
                FlowCase::PhaseTwoFail => FaultEvent::PhaseTwoFailed,
                FlowCase::DnsFail | FlowCase::DnsRestoreTwice => FaultEvent::DnsWriteFailed,
                _ => FaultEvent::ExplicitStop,
            };
            let failures = match case {
                FlowCase::RouteRestoreFail | FlowCase::StopRestoreFail => 1,
                FlowCase::DnsRestoreTwice => 2,
                _ => 0,
            };
            let mut steps = ScriptedSteps {
                failure: fault,
                restore_failures: failures,
                restores: 0,
            };
            let mut guard = FakeGuard::default();
            if case == FlowCase::PhaseTwoFail {
                guard.fail_apply_at = Some(1);
            }
            let l = landing("fixture.invalid");
            let hop = first_hop_input(&l, &[ip("203.0.113.10")], None);
            let started = start(
                &mut guard,
                &mut steps,
                &hop,
                &lan(),
                Debouncer::default(),
                &mut |_| {},
                &mut |_| {},
            );
            match started {
                Err(outcome) => {
                    flow_sim::check(
                        *seed,
                        trace,
                        "expected-start-failure",
                        matches!(outcome, Outcome::FailedBlockKept { .. })
                            && !matches!(
                                case,
                                FlowCase::StopKept
                                    | FlowCase::StopUnlocked
                                    | FlowCase::StopRestoreFail
                            ),
                    );
                    flow_sim::check(
                        *seed,
                        trace,
                        "start-failure-keeps-block",
                        guard.installed && guard.cleanups == 0,
                    );
                    for _ in 0..3 {
                        if steps.restore().is_ok() {
                            break;
                        }
                    }
                    flow_sim::check(
                        *seed,
                        trace,
                        "bounded-script-recovery-not-unlock",
                        steps.restore_failures == 0 && guard.installed && guard.cleanups == 0,
                    );
                }
                Ok(active) => {
                    flow_sim::check(
                        *seed,
                        trace,
                        "only-complete-start-has-owner",
                        matches!(
                            case,
                            FlowCase::StopKept | FlowCase::StopUnlocked | FlowCase::StopRestoreFail
                        ),
                    );
                    let unlock = case != FlowCase::StopKept;
                    let outcome = stop(
                        active,
                        &mut guard,
                        &mut steps,
                        unlock,
                        Ok(()),
                        &mut |_| {},
                        &mut |_| {},
                    );
                    flow_sim::check(
                        *seed,
                        trace,
                        "explicit-policy-only-after-restore",
                        match case {
                            FlowCase::StopKept => {
                                outcome == Outcome::StoppedBlockKept
                                    && guard.installed
                                    && guard.cleanups == 0
                            }
                            FlowCase::StopUnlocked => {
                                outcome == Outcome::StoppedUnlocked
                                    && !guard.installed
                                    && guard.cleanups == 1
                            }
                            FlowCase::StopRestoreFail => {
                                outcome == Outcome::RestoreFailedBlockKept
                                    && guard.installed
                                    && guard.cleanups == 0
                            }
                            _ => false,
                        },
                    );
                }
            }
        }
    }
    flow_sim::report("flow-cases-v1", seeds.len(), &CASES, &counts);
}
