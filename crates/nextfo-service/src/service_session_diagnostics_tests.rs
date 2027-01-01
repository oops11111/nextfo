// Included in service_session::tests: only fake host calls, no system operations.
use crate::diagnostics as d;

#[test]
fn supervised_stop_retires_only_confirmed_owners_and_keeps_the_block() {
    use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
    use crate::protocol::{
        ErrorCode, Request, RequestLine, Response, PROTOCOL_VERSION, UNLOCK_CONFIRM,
    };
    for (network, fail) in [(false, false), (false, true), (true, false), (true, true)] {
        let admin = elevated_admin();
        let mut host = host_for(&admin.sid);
        let audit = crate::audit::MemorySink::default();
        host.fatal_probe = !network;
        host.invalid_plan = network;
        host.child_observation = Some(d::ProcessObservation::Running);
        if fail {
            host.stop_results.push_back(Err("unconfirmed".into()));
        }
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            ServiceSession::new(host),
        ).with_audit(audit.clone());
        let mut conn = Connection::with_caller(Some(admin));
        let mut id = 0;
        macro_rules! call {
            ($req:expr) => {{
                id += 1;
                core.handle(&mut conn, RequestLine::new(id, $req)).line
            }};
        }
        assert!(call!(Request::Hello {
            version: PROTOCOL_VERSION,
            client: "test".into()
        })
        .result
        .is_some());
        assert!(matches!(
            call!(Request::Connect { params: params() }).result,
            Some(Response::Connected)
        ));
        if network {
            core.on_network_change();
        }
        for _ in 0..3 {
            let _ = call!(Request::Status);
        }
        let stops =
            |s: &ServiceSession<FakeHost>| s.host.log.iter().filter(|v| *v == "stop").count();
        assert_eq!(stops(core.session()), 1);
        assert_eq!(
            audit.records().iter().filter(|row| row.op == crate::audit::AuditOp::TunHealth).count(),
            usize::from(!network)
        );
        assert_eq!(core.session().host.live_pins.get(), usize::from(fail));
        assert!(core.guard().installed);
        let Response::Diagnosed { report } = call!(Request::Diagnose).result.unwrap() else {
            panic!()
        };
        assert_eq!(report.cleanup_pending, fail);
        assert_eq!(
            report.session,
            if fail {
                d::DiagnosticSession::CleanupPending
            } else {
                d::DiagnosticSession::Idle
            }
        );
        assert_eq!(
            report.last_failure.unwrap().stage,
            if network {
                d::FailureStage::Prepare
            } else {
                d::FailureStage::Tun
            }
        );
        let unlock = || Request::Unlock {
            confirm: UNLOCK_CONFIRM.into(),
        };
        if fail {
            assert_eq!(
                call!(unlock()).error.unwrap().code,
                ErrorCode::DisconnectFirst
            );
            assert_eq!(core.guard().unlock_calls, 0);
            assert!(matches!(
                call!(Request::Disconnect).result,
                Some(Response::Disconnected { block_kept: true })
            ));
        }
        assert!(matches!(
            call!(unlock()).result,
            Some(Response::Unlocked { .. })
        ));
        assert_eq!(stops(core.session()), 1 + usize::from(fail));
        assert_eq!(core.guard().unlock_calls, 1);
        assert_eq!(core.session().host.live_pins.get(), 0);
    }
}

#[test]
fn emergency_unlock_before_poll_checks_health_only_after_authorization() {
    use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
    use crate::protocol::{
        ErrorCode, Request, RequestLine, Response, PROTOCOL_VERSION, UNLOCK_CONFIRM,
    };
    let user = standard_user();
    let mut host = host_for(&user.sid);
    host.fatal_probe = true;
    let mut core = ServiceCore::new(
        FakeGuard {
            installed: true,
            ..Default::default()
        },
        ServiceSession::new(host),
    );
    let mut conn = Connection::with_caller(Some(user));
    let hello = || {
        RequestLine::new(
            1,
            Request::Hello {
                version: PROTOCOL_VERSION,
                client: "test".into(),
            },
        )
    };
    core.handle(&mut conn, hello());
    let connected = core.handle(
        &mut conn,
        RequestLine::new(2, Request::Connect { params: params() }),
    );
    assert!(matches!(connected.line.result, Some(Response::Connected)));
    let unlock = || {
        RequestLine::new(
            3,
            Request::Unlock {
                confirm: UNLOCK_CONFIRM.into(),
            },
        )
    };
    assert_eq!(
        core.handle(&mut conn, unlock()).line.error.unwrap().code,
        ErrorCode::ForbiddenNotElevatedAdmin
    );
    assert_eq!(core.session().host.live_pins.get(), 1);
    let mut admin = Connection::with_caller(Some(elevated_admin()));
    core.handle(&mut admin, hello());
    assert!(matches!(
        core.handle(&mut admin, unlock()).line.result,
        Some(Response::Unlocked { .. })
    ));
    assert_eq!(core.session().host.live_pins.get(), 0);
    assert_eq!(core.guard().unlock_calls, 1);
}

fn observation_context(identity: bool) -> d::ObservationContext {
    d::ObservationContext::new(identity.then(|| d::SnapshotStamp {
        instance: d::InstanceId::from_bytes([1; 16]), generation: 1,
    }))
}
fn diagnostic_session(identity: bool) -> ServiceSession<FakeHost> {
    let user = standard_user();
    let mut s = ServiceSession::new(host_for(&user.sid));
    s.set_observation_context(observation_context(identity));
    s.host.child_observation = Some(d::ProcessObservation::Running);
    s.connect(&params(), Some(&user)).unwrap();
    s
}

#[test]
fn passive_recorded_setup_is_partial_until_both_steps_completed_and_never_does_work() {
    for (tun, dns) in [(false, false), (true, false), (true, true)] {
        let mut s = diagnostic_session(true);
        s.host.recorded = (tun, dns);
        let log = s.host.log.clone();
        for _ in 0..3 {
            let o = s.passive_observation();
            assert_eq!(o.process, d::ProcessObservation::Running);
            assert_eq!(o.tun, if tun { d::TunEvidence::RecordedReady } else { d::TunEvidence::RecordedIncomplete });
            assert_eq!(o.dns, if dns { d::DnsEvidence::RecordedApplied } else { d::DnsEvidence::NotApplied });
            assert!(!o.invalidated);
        }
        assert_eq!(s.host.log, log);
        assert!(s.host.fetched.is_empty());
        assert_eq!(s.host.resolved, 0);
        assert_eq!(s.host.live_pins.get(), 1);
    }
}

#[test]
fn stale_epoch_or_foreign_owner_cannot_clear_active_probe_or_claim_cleanup() {
    for foreign_owner in [false, true] {
        let mut s = diagnostic_session(false); // None == None must not grant authority.
        let owner = if foreign_owner { d::OwnerKey::default() } else { s.owner.clone().unwrap() };
        let context = if foreign_owner { s.observation_context.clone().unwrap() } else { observation_context(false) };
        s.host.observed = Some(d::RunningObservation { owner, context, process: d::ProcessObservation::Exited,
            tun: d::TunEvidence::RecordedReady, dns: d::DnsEvidence::RecordedApplied, tun_cleanup: true, dns_cleanup: true });
        let before = s.probe_target.clone();
        for _ in 0..2 {
            assert!(s.passive_observation().context.is_none());
            assert!(s.is_running());
            assert!(!s.cleanup_pending());
            assert_eq!(s.probe_target, before);
        }
        assert!(!s.host.log.iter().any(|l| l == "stop" || l == "refresh"));
    }
}

#[test]
fn current_exit_and_inspection_error_without_public_identity_invalidate_once_retain_owner() {
    for process in [d::ProcessObservation::Exited, d::ProcessObservation::Unknown, d::ProcessObservation::NotStarted] {
        let mut s = diagnostic_session(false);
        s.host.child_observation = Some(process);
        let context = s.observation_context.clone().unwrap();
        let first = s.passive_observation();
        assert!(first.invalidated);
        assert!(first.context.unwrap().same(&context));
        assert!(!s.is_running());
        assert!(s.cleanup_pending() && s.running.is_some());
        assert!(s.probe_target.is_none());
        assert!(!s.passive_observation().invalidated);
        assert_eq!(s.egress_probe(), (EgressCheck::NoSession, None));
        assert!(s.host.fetched.is_empty());
        assert_eq!(s.host.live_pins.get(), 1);
        assert!(!s.host.log.iter().any(|l| l == "stop"));
        s.disconnect().unwrap();
        assert_eq!(s.host.live_pins.get(), 0);
        assert_eq!(s.host.log.iter().filter(|l| *l == "stop").count(), 1);
    }
}

#[test]
fn failed_start_profile_only_or_routes_only_does_not_invent_dns_recovery() {
    for dirty in [(false, false), (true, false), (true, true)] {
        let user = standard_user();
        let mut h = host_for(&user.sid);
        h.start_error = Some("fixture start failure".into());
        h.retain_failed_start = true;
        h.child_observation = Some(d::ProcessObservation::NotStarted);
        h.dirty = dirty;
        let mut s = ServiceSession::new(h);
        s.set_observation_context(observation_context(true));
        assert!(s.connect(&params(), Some(&user)).is_err());
        // End-of-attempt advances context; retained owner can be freshly read.
        let next = observation_context(true);
        s.set_observation_context(next.clone());
        let log = s.host.log.clone();
        let o = s.passive_observation();
        assert!(o.context.unwrap().same(&next));
        assert!(!o.invalidated);
        assert_eq!(o.tun, if dirty.0 { d::TunEvidence::RestorePending } else { d::TunEvidence::Unknown });
        assert_eq!(o.dns, if dirty.1 { d::DnsEvidence::RestorePending } else { d::DnsEvidence::NotApplied });
        assert_eq!(s.host.log, log);
        assert!(s.running.is_some());
    }
}

#[test]
fn new_capture_context_does_not_relabel_old_recorded_ready() {
    let mut s = diagnostic_session(true);
    s.host.recorded = (true, true);
    assert_eq!(s.passive_observation().tun, d::TunEvidence::RecordedReady);
    s.set_observation_context(observation_context(true));
    let o = s.passive_observation();
    assert_eq!(o.tun, d::TunEvidence::Unknown);
    assert_eq!(o.dns, d::DnsEvidence::Unknown);
    assert!(s.is_running());
}

#[test]
fn core_without_public_identity_invalidates_current_owner_and_never_probes_after_exit() {
    use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
    use crate::protocol::{Request, RequestLine, Response, SessionState, PROTOCOL_VERSION};
    for identity in [false, true] {
        let user = standard_user();
        let mut host = host_for(&user.sid);
        host.child_observation = Some(d::ProcessObservation::Exited);
        let mut core = ServiceCore::new_with_instance(FakeGuard { installed: true, ..Default::default() }, ServiceSession::new(host), identity.then(|| d::InstanceId::from_bytes([3; 16])));
        let mut conn = Connection::with_caller(Some(user));
        let mut next = 0;
        let mut call = |request| { next += 1; core.handle(&mut conn, RequestLine::new(next, request)).line };
        call(Request::Hello { version: PROTOCOL_VERSION, client: "fixture".into() });
        call(Request::Connect { params: params() });
        let Response::Diagnosed { report } = call(Request::Diagnose).result.unwrap() else { panic!() };
        assert_eq!(report.freshness, if identity { d::Freshness::Stale } else { d::Freshness::IdentityUnavailable });
        assert_eq!(report.session, d::DiagnosticSession::CleanupPending);
        assert_eq!(report.last_failure.unwrap().kind, d::FailureKind::Exited);
        let Response::Status { status: before } = call(Request::Status).result.unwrap() else { panic!() };
        assert_eq!(before.session, SessionState::Idle);
        call(Request::Diagnose);
        let Response::Status { status: after } = call(Request::Status).result.unwrap() else { panic!() };
        assert_eq!(before.revision, after.revision);
        let Response::Check { report } = call(Request::Check { egress: true }).result.unwrap() else { panic!() };
        assert_eq!(report.egress, EgressCheck::NoSession);
        assert!(core.session().host.fetched.is_empty());
        assert!(core.session().running.is_some());
        assert!(!core.session().host.log.iter().any(|s| s == "stop" || s == "refresh"));
    }
}

#[test]
fn health_stop_retries_only_retained_resources_and_never_unlocks() {
    use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
    use crate::protocol::{Request, RequestLine, Response, PROTOCOL_VERSION};
    use std::time::{Duration, Instant};
    for failures in 1..=3 {
        let user = elevated_admin();
        let mut host = host_for(&user.sid);
        host.fatal_probe = true;
        host.child_observation = Some(d::ProcessObservation::Running);
        for _ in 0..failures {
            host.stop_results
                .push_back(Err("pending DNS and route".into()));
        }
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            ServiceSession::new(host),
        );
        let mut conn = Connection::with_caller(Some(user));
        core.handle(
            &mut conn,
            RequestLine::new(
                1,
                Request::Hello {
                    version: PROTOCOL_VERSION,
                    client: "fixture".into(),
                },
            ),
        );
        assert_eq!(
            core.handle(
                &mut conn,
                RequestLine::new(2, Request::Connect { params: params() })
            )
            .line
            .result,
            Some(Response::Connected)
        );
        let before = Instant::now();
        core.reap_exited_child();
        assert!(core.session().cleanup_pending());
        assert!(core.retry_supervised_restore(before));
        assert_eq!(
            core.session()
                .host
                .log
                .iter()
                .filter(|e| *e == "stop")
                .count(),
            1
        );
        for delay in [10, 20, 30, 40] {
            core.retry_supervised_restore(before + Duration::from_secs(delay));
        }
        assert_eq!(
            core.session()
                .host
                .log
                .iter()
                .filter(|e| *e == "stop")
                .count(),
            (failures + 1).min(3)
        );
        assert_eq!(core.session().cleanup_pending(), failures == 3);
        assert_eq!(
            core.session().host.live_pins.get(),
            usize::from(failures == 3)
        );
        assert!(core.guard().installed);
        assert_eq!(core.guard().unlock_calls, 0);
    }
}
