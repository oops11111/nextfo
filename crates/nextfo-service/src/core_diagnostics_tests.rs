// Included in core::tests; reuse fake guard/session/callers, never system I/O.
fn diagnostic_core(seed: u8) -> Core {
    ServiceCore::new_with_instance(FakeGuard { installed: true, ..Default::default() }, FakeSession::default(), Some(d::InstanceId::from_bytes([seed; 16])))
}
fn diagnostic_report(core: &mut Core, conn: &mut Connection) -> d::DiagnosticReport {
    let Response::Diagnosed { report } = send(core, conn, Request::Diagnose).line.result.unwrap() else { panic!() };
    report
}
fn backend_observation(stamp: Option<d::SnapshotStamp>, invalidated: bool) -> d::BackendObservation {
    d::BackendObservation { context: None, stamp, invalidated, process: d::ProcessObservation::Exited, tun: d::TunEvidence::RecordedReady, dns: d::DnsEvidence::RecordedApplied }
}

#[test]
fn passive_diagnose_requires_hello_and_does_not_invent_backend_health() {
    let mut core = diagnostic_core(1);
    assert_eq!(code(&send(&mut core, &mut Connection::new(), Request::Diagnose)), ErrorCode::HelloRequired);
    let mut conn = hello_as(&mut core, Some(standard_user()));
    let report = diagnostic_report(&mut core, &mut conn);
    assert_eq!(report.freshness, d::Freshness::ObservationUnavailable);
    assert_eq!(report.guard, d::GuardObservation::Blocking);
    assert_eq!(report.process, d::ProcessObservation::Unknown);
    assert_eq!(report.tun, d::TunEvidence::Unknown);
    assert_eq!(report.dns, d::DnsEvidence::Unknown);
    assert!(core.session.connects.is_empty()); assert_eq!(core.session.disconnects, 0); assert_eq!(core.session.probes, 0); assert_eq!(core.session.refreshes, 0); assert_eq!(core.guard.unlock_calls, 0);
    assert!(audit_op(&Request::Diagnose).is_none());
}

#[test]
fn denied_controls_cannot_advance_the_current_generation() {
    let mut core = diagnostic_core(1);
    let mut user = hello_as(&mut core, Some(standard_user()));
    let before = core.diagnostic_stamp();
    assert_eq!(code(&send(&mut core, &mut user, Request::Connect { params: params(true) })), ErrorCode::ForbiddenNotElevatedAdmin);
    assert_eq!(core.diagnostic_stamp(), before);
    let mut admin = hello(&mut core);
    assert!(send(&mut core, &mut admin, Request::Connect { params: params(true) }).line.error.is_none());
    let active = core.diagnostic_stamp();
    assert_eq!(active.as_ref().unwrap().generation, 1);
    assert_eq!(code(&send(&mut core, &mut user, Request::Disconnect)), ErrorCode::ForbiddenNotElevatedAdmin);
    assert_eq!(core.diagnostic_stamp(), active);
    assert!(send(&mut core, &mut admin, Request::Disconnect).line.error.is_none());
    assert_eq!(core.diagnostic_stamp().unwrap().generation, 2);
}

#[test]
fn failed_start_and_new_attempts_end_old_evidence_without_parsing_errors() {
    let mut core = diagnostic_core(1); core.session.fail_connect = true;
    let mut conn = hello(&mut core);
    assert!(send(&mut core, &mut conn, Request::Connect { params: params(false) }).line.error.is_some());
    let first = diagnostic_report(&mut core, &mut conn);
    assert_eq!(first.stamp.unwrap().generation, 2);
    assert_eq!(first.last_failure, Some(d::DiagnosticFailure { stage: d::FailureStage::Connect, kind: d::FailureKind::Failed }));
    assert!(send(&mut core, &mut conn, Request::Retry).line.error.is_some());
    assert_eq!(diagnostic_report(&mut core, &mut conn).stamp.unwrap().generation, 4);
}

#[test]
fn current_exit_event_invalidates_once_and_discards_cross_generation_snapshot() {
    let mut core = diagnostic_core(1); let mut conn = hello(&mut core);
    send(&mut core, &mut conn, Request::Connect { params: params(false) });
    core.session.observation = Some(d::BackendObservation { context: Some(core.observation_context.clone()), ..backend_observation(core.diagnostic_stamp(), true) });
    let report = diagnostic_report(&mut core, &mut conn);
    assert_eq!(report.stamp.unwrap().generation, 2);
    assert_eq!(report.freshness, d::Freshness::Stale);
    assert_eq!(report.session, d::DiagnosticSession::CleanupPending);
    assert_eq!(report.tun, d::TunEvidence::Unknown);
    assert_eq!(report.dns, d::DnsEvidence::Unknown);
    assert_eq!(core.session.disconnects, 0); assert_eq!(core.guard.unlock_calls, 0);
    let Response::Check { report } = send(&mut core, &mut conn, Request::Check { egress: true }).line.result.unwrap() else { panic!() };
    assert_eq!(report.egress, EgressCheck::NoSession); assert_eq!(core.session.probes, 0);
    assert_eq!(diagnostic_report(&mut core, &mut conn).stamp.unwrap().generation, 2);
}

#[test]
fn stale_or_foreign_invalidation_cannot_change_an_active_session_or_probe_gate() {
    for foreign in [false, true] {
        let mut core = diagnostic_core(1); let mut conn = hello(&mut core);
        send(&mut core, &mut conn, Request::Connect { params: params(false) });
        let stamp = core.diagnostic_stamp(); let revision = core.revision; let reason = core.block_reason; let state = core.state;
        let stale = Some(d::SnapshotStamp { instance: d::InstanceId::from_bytes([if foreign { 2 } else { 1 }; 16]), generation: if foreign { 1 } else { 0 } });
        core.session.observation = Some(backend_observation(stale, true));
        let report = diagnostic_report(&mut core, &mut conn);
        assert_eq!(report.freshness, d::Freshness::Stale);
        assert_eq!(core.diagnostic_stamp(), stamp); assert_eq!(core.revision, revision); assert_eq!(core.block_reason, reason); assert_eq!(core.state, state);
        assert!(!core.session.cleanup_pending); assert_eq!(core.session.disconnects, 0); assert_eq!(core.session.connects.len(), 1); assert_eq!(core.session.probes, 0);
        send(&mut core, &mut conn, Request::Check { egress: true });
        assert_eq!(core.session.probes, 1);
    }
}

#[test]
fn instance_changes_make_restarted_counter_observations_stale_and_missing_rng_is_honest() {
    let a = diagnostic_core(1); let mut b = diagnostic_core(2); let mut conn = hello(&mut b);
    assert_ne!(a.diagnostic_stamp(), b.diagnostic_stamp());
    b.session.observation = Some(backend_observation(a.diagnostic_stamp(), false));
    assert_eq!(diagnostic_report(&mut b, &mut conn).freshness, d::Freshness::Stale);
    let mut unknown = core_with_block(); let mut conn = hello(&mut unknown);
    assert_eq!(diagnostic_report(&mut unknown, &mut conn).freshness, d::Freshness::IdentityUnavailable);
    assert!(send(&mut unknown, &mut conn, unlock()).line.error.is_none(), "RNG unavailability cannot remove emergency unlock");
}

#[test]
fn generation_exhaustion_cannot_wrap_or_prevent_cleanup() {
    let mut core = diagnostic_core(1); let mut conn = hello(&mut core);
    core.generation = u64::MAX;
    assert!(send(&mut core, &mut conn, Request::Connect { params: params(false) }).line.error.is_some());
    assert!(core.session.connects.is_empty()); assert_eq!(core.generation, u64::MAX); assert!(core.diagnostic_stamp().is_none());
    assert_eq!(diagnostic_report(&mut core, &mut conn).last_failure.unwrap().kind, d::FailureKind::Exhausted);
    core.state = SessionState::Connected;
    assert!(send(&mut core, &mut conn, Request::Disconnect).line.error.is_none());
    assert_eq!(core.session.disconnects, 1); assert_eq!(core.generation, u64::MAX);
}

#[test]
fn a_new_generation_does_not_relabel_old_recorded_readiness() {
    let mut core = diagnostic_core(1); let mut conn = hello(&mut core);
    core.session.observation = Some(d::BackendObservation { context: Some(core.observation_context.clone()), ..backend_observation(core.diagnostic_stamp(), false) });
    assert_eq!(diagnostic_report(&mut core, &mut conn).freshness, d::Freshness::Current);
    send(&mut core, &mut conn, Request::Connect { params: params(false) });
    let report = diagnostic_report(&mut core, &mut conn);
    assert_eq!(report.freshness, d::Freshness::ObservationUnavailable);
    assert_eq!(report.tun, d::TunEvidence::Unknown);
    core.on_stop();
    assert_eq!(core.diagnostic_stamp().unwrap().generation, 2);
}

#[test]
fn same_public_stamp_wrong_epoch_cannot_invalidate_or_be_restamped_by_fake() {
    for identity in [false, true] {
        let mut core = if identity { diagnostic_core(1) } else { core_with_block() };
        let mut conn = hello(&mut core);
        send(&mut core, &mut conn, Request::Connect { params: params(false) });
        let stamp = core.diagnostic_stamp();
        let revision = core.revision;
        let context = core.observation_context.clone();
        core.session.observation = Some(d::BackendObservation {
            context: Some(d::ObservationContext::new(stamp.clone())),
            ..backend_observation(stamp.clone(), true)
        });
        let report = diagnostic_report(&mut core, &mut conn);
        assert_eq!(report.freshness, if identity { d::Freshness::Stale } else { d::Freshness::IdentityUnavailable });
        assert_eq!(core.diagnostic_stamp(), stamp);
        assert_eq!(core.revision, revision);
        assert!(core.observation_context.same(&context));
        assert!(!core.session.cleanup_pending);
        send(&mut core, &mut conn, Request::Check { egress: true });
        assert_eq!(core.session.probes, 1);
        core.session.set_observation_context(d::ObservationContext::new(stamp));
        assert!(core.session.observation.is_none());
    }
}

#[test]
fn diagnostics_cannot_serialize_or_debug_raw_guard_errors() {
    struct NoisyGuard;
    impl GuardBackend for NoisyGuard {
        fn status(&mut self) -> Result<GuardSummary, String> { Err("SENSITIVE_HOST_UUID_KEY_PATH".into()) }
        fn unlock(&mut self) -> Result<UnlockSummary, String> { panic!("diagnose must not unlock") }
    }
    let mut core = ServiceCore::new_with_instance(NoisyGuard, FakeSession::default(), Some(d::InstanceId::from_bytes([1; 16])));
    let mut conn = Connection::new();
    core.handle(&mut conn, RequestLine::new(1, Request::Hello { version: 2, client: "fixture".into() }));
    let reply = core.handle(&mut conn, RequestLine::new(2, Request::Diagnose));
    let Response::Diagnosed { report } = reply.line.result.as_ref().unwrap() else { panic!() };
    assert_eq!(report.guard, d::GuardObservation::Unreadable);
    assert!(!serde_json::to_string(&reply.line).unwrap().contains("SENSITIVE"));
    assert!(!format!("{reply:?}").contains("SENSITIVE"));
}

#[test]
fn cleanup_failure_is_a_fixed_restore_category_and_retry_cannot_start_a_new_session() {
    let mut core = diagnostic_core(1); let mut conn = hello(&mut core);
    send(&mut core, &mut conn, Request::Connect { params: params(false) });
    core.session.fail_disconnect = true; core.session.retain_failed_cleanup = true;
    assert!(send(&mut core, &mut conn, Request::Disconnect).line.error.is_some());
    let report = diagnostic_report(&mut core, &mut conn);
    assert_eq!(report.last_failure, Some(d::DiagnosticFailure { stage: d::FailureStage::Restore, kind: d::FailureKind::Failed }));
    assert!(report.cleanup_pending);
    assert!(send(&mut core, &mut conn, Request::Retry).line.error.is_some());
    assert_eq!(core.session.connects.len(), 1);
}
