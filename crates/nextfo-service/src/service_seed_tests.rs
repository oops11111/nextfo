mod service_sim {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/support/fault_sequence.rs"
    ));
}
#[derive(Default)]
struct SeedHostFaults {
    start: std::sync::atomic::AtomicBool,
    restore: std::sync::atomic::AtomicBool,
    http_exit: std::sync::atomic::AtomicU8,
}
#[derive(Debug, Clone, Copy)]
#[repr(usize)]
enum CoreEvent {
    Connect,
    Retry,
    Disconnect,
    Status,
    Diagnose,
    Check,
    Network,
    Stop,
    ChildExit,
    ChildUnknown,
    ArmStartFail,
    ArmRestoreFail,
    ArmHttpExit,
    OldOwner,
}
#[test]
fn seeded_core_sequences_exercise_actual_owner_probe_and_cleanup_gates() {
    use crate::{
        core::{fakes::FakeGuard, Connection, ServiceCore},
        diagnostics as d,
        protocol::{Request, Response, PROTOCOL_VERSION},
    };
    use std::sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Mutex,
    };
    use CoreEvent::*;
    let events = [
        Connect,
        Retry,
        Disconnect,
        Status,
        Diagnose,
        Check,
        Network,
        Stop,
        ChildExit,
        ChildUnknown,
        ArmStartFail,
        ArmRestoreFail,
        ArmHttpExit,
        OldOwner,
    ];
    let seeds = service_sim::seeds();
    let mut counts = [0; 14];
    let mut stale_injections = 0;
    let mut http_calls = 0;
    let mut check_gates = [0usize; 4]; // inactive, guard clean, child unavailable, eligible
    let mut starts = 0;
    for seed in seeds.iter().copied() {
        let user = standard_user();
        let mut host = host_for(&user.sid);
        let child = Arc::new(AtomicU8::new(0));
        let faults = Arc::new(SeedHostFaults::default());
        let mailbox = Arc::new(Mutex::new(None));
        host.process_state = Some(child.clone());
        host.seed_faults = Some(faults.clone());
        host.observation_mailbox = Some(mailbox.clone());
        host.retain_failed_start = true;
        let server = landing_from_bytes(EXIT.as_bytes()).unwrap().landing.server;
        host.http.insert(
            CHECK_URL.into(),
            Ok(serde_json::to_vec(&serde_json::json!({"ip":server,"country_code":"NL"})).unwrap()),
        );
        let blocking = seed & 1 == 0;
        let mut core = ServiceCore::new_with_instance(
            FakeGuard {
                installed: blocking,
                ..Default::default()
            },
            ServiceSession::new(host),
            (seed & 2 != 0).then(|| d::InstanceId::from_bytes([7; 16])),
        );
        let mut conn = Connection::with_caller(Some(user));
        let mut id = 0;
        let mut trace = Vec::new();
        let mut history: Vec<d::RunningObservation> = Vec::new();
        fixed_service_call(
            &mut core,
            &mut conn,
            &mut id,
            Request::Hello {
                version: PROTOCOL_VERSION,
                client: "seeded-fixture".into(),
            },
        );
        for event in service_sim::sequence(seed, &events) {
            counts[event as usize] += 1;
            trace.push(event);
            let before_http = core.session().host.fetched.len();
            let before_starts = core.session().host.started.len();
            let before_running = core.session().is_running();
            let before_owner = core.session().running.is_some();
            let before_child = child.load(Ordering::SeqCst);
            let before_stops = core
                .session()
                .host
                .log
                .iter()
                .filter(|entry| entry.as_str() == "stop")
                .count();
            let before_refreshes = core
                .session()
                .host
                .log
                .iter()
                .filter(|entry| entry.as_str() == "refresh")
                .count();
            let before_pins = core.session().host.live_pins.get();
            let before_unlocks = core.guard().unlock_calls;
            match event {
                Connect | Retry | Disconnect | Status | Diagnose | Check => {
                    let request = match event {
                        Connect => Request::Connect { params: params() },
                        Retry => Request::Retry,
                        Disconnect => Request::Disconnect,
                        Status => Request::Status,
                        Diagnose => Request::Diagnose,
                        _ => Request::Check { egress: true },
                    };
                    let reply = fixed_service_call(&mut core, &mut conn, &mut id, request);
                    if matches!(event, Check) {
                        check_gates[if !before_running {
                            0
                        } else if !blocking {
                            1
                        } else if before_child != 0 {
                            2
                        } else {
                            3
                        }] += 1;
                        let Some(Response::Check { report }) = reply.result else {
                            service_sim::check(seed, &trace, "check-has-fixed-report", false);
                            unreachable!()
                        };
                        let delta = core.session().host.fetched.len() - before_http;
                        service_sim::check(
                            seed,
                            &trace,
                            "unavailable-owner-or-clean-guard-has-zero-http",
                            if !before_running || !blocking || before_child != 0 {
                                delta == 0
                            } else {
                                delta <= 1
                            },
                        );
                        service_sim::check(
                            seed,
                            &trace,
                            "only-live-owner-keeps-egress-evidence",
                            if !core.session().is_running() {
                                report.egress_country.is_none()
                                    && report.egress != EgressCheck::MatchesLanding
                            } else {
                                true
                            },
                        );
                    }
                    if matches!(event, Diagnose) {
                        service_sim::check(
                            seed,
                            &trace,
                            "diagnose-never-cleans-or-fetches",
                            core.session().host.fetched.len() == before_http
                                && core.session().host.started.len() == before_starts
                                && core.session().host.live_pins.get() == before_pins
                                && core.session().running.is_some() == before_owner
                                && core.guard().unlock_calls == before_unlocks
                                && core
                                    .session()
                                    .host
                                    .log
                                    .iter()
                                    .filter(|entry| entry.as_str() == "stop")
                                    .count()
                                    == before_stops
                                && core
                                    .session()
                                    .host
                                    .log
                                    .iter()
                                    .filter(|entry| entry.as_str() == "refresh")
                                    .count()
                                    == before_refreshes,
                        );
                    }
                }
                Network => {
                    core.on_network_change();
                }
                Stop => {
                    core.on_stop();
                } // Core API sequence, not SCM post-stop admission.
                ChildExit => child.store(1, Ordering::SeqCst),
                ChildUnknown => child.store(2, Ordering::SeqCst),
                ArmStartFail => faults.start.store(true, Ordering::SeqCst),
                ArmRestoreFail => faults.restore.store(true, Ordering::SeqCst),
                ArmHttpExit => faults.http_exit.store(1, Ordering::SeqCst),
                OldOwner => {
                    if let Some(old) = history
                        .iter()
                        .find(|old| {
                            core.session()
                                .owner
                                .as_ref()
                                .is_some_and(|current| !current.same(&old.owner))
                        })
                        .cloned()
                    {
                        let revision = core.revision();
                        let pending = core.session().cleanup_pending();
                        let probe = core.session().probe_target.clone();
                        let owner = core.session().owner.clone().unwrap();
                        *mailbox.lock().unwrap() = Some(old);
                        fixed_service_call(&mut core, &mut conn, &mut id, Request::Diagnose);
                        service_sim::check(
                            seed,
                            &trace,
                            "old-owner-cannot-mutate-current-facts",
                            core.revision() == revision
                                && core.session().cleanup_pending() == pending
                                && core.session().probe_target == probe
                                && core
                                    .session()
                                    .owner
                                    .as_ref()
                                    .is_some_and(|current| current.same(&owner)),
                        );
                        *mailbox.lock().unwrap() = None;
                        stale_injections += 1;
                    }
                }
            }
            service_sim::check(
                seed,
                &trace,
                "pins-exactly-follow-real-retained-owner",
                core.session().host.live_pins.get()
                    == if core.session().running.is_some() {
                        2
                    } else {
                        0
                    },
            );
            service_sim::check(
                seed,
                &trace,
                "pending-owner-cannot-be-active-or-probe",
                !core.session().cleanup_pending()
                    || (!core.session().is_running() && core.session().probe_target.is_none()),
            );
            service_sim::check(
                seed,
                &trace,
                "only-explicit-connect-or-retry-may-start",
                core.session().host.started.len() == before_starts
                    || matches!(event, Connect | Retry)
                        && core.session().host.started.len() == before_starts + 1,
            );
            service_sim::check(
                seed,
                &trace,
                "connect-never-replaces-retained-owner",
                !matches!(event, Connect)
                    || !before_owner
                    || core.session().host.started.len() == before_starts,
            );
            service_sim::check(
                seed,
                &trace,
                "active-retry-does-not-replay",
                !matches!(event, Retry)
                    || !before_running
                    || core.session().host.started.len() == before_starts,
            );
            service_sim::check(
                seed,
                &trace,
                "no-implicit-guard-unlock",
                core.guard().unlock_calls == 0 && core.guard().installed == blocking,
            );
            if let (Some(owner), Some(context)) =
                (&core.session().owner, &core.session().observation_context)
            {
                if !history.iter().any(|old| old.owner.same(owner)) {
                    history.push(d::RunningObservation {
                        owner: owner.clone(),
                        context: context.clone(),
                        process: d::ProcessObservation::Exited,
                        tun: d::TunEvidence::RecordedReady,
                        dns: d::DnsEvidence::RecordedApplied,
                        tun_cleanup: true,
                        dns_cleanup: true,
                    });
                }
            }
        }
        http_calls += core.session().host.fetched.len();
        starts += core.session().host.started.len();
    }
    service_sim::report("core-owner-v1", seeds.len(), &events, &counts);
    println!("adapter=core-owner-v1 stale_injections={stale_injections} http_calls={http_calls} starts={starts} check_gates={check_gates:?}");
}
