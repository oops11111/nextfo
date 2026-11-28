// Fixed service-side checks. No client-side Diagnose prerequisite, real I/O or payload output.
type ProbeFaultCore = crate::core::ServiceCore<crate::core::fakes::FakeGuard, ServiceSession<FakeHost>>;
fn probe_fault_core(state: u8, after_http: Option<u8>, connected: bool, blocking: bool, identity: bool) -> (ProbeFaultCore, crate::core::Connection) {
    use crate::protocol::{Request, RequestLine, Response, PROTOCOL_VERSION};
    let user = standard_user(); let mut host = host_for(&user.sid);
    host.process_state = Some(std::sync::Arc::new(std::sync::atomic::AtomicU8::new(state)));
    host.state_after_http = after_http;
    let server = landing_from_bytes(EXIT.as_bytes()).unwrap().landing.server;
    host.http.insert(CHECK_URL.into(), Ok(serde_json::to_vec(&serde_json::json!({"ip": server, "country_code": "NL"})).unwrap()));
    let mut core = crate::core::ServiceCore::new_with_instance(crate::core::fakes::FakeGuard { installed: blocking, ..Default::default() }, ServiceSession::new(host), identity.then(|| crate::diagnostics::InstanceId::from_bytes([3; 16])));
    let mut conn = crate::core::Connection::with_caller(Some(user));
    core.handle(&mut conn, RequestLine::new(1, Request::Hello { version: PROTOCOL_VERSION, client: "fixed-fault".into() }));
    if connected {
        let reply = core.handle(&mut conn, RequestLine::new(2, Request::Connect { params: params() }));
        assert!(matches!(reply.line.result, Some(Response::Connected)), "event=Connect expected=Connected actual=OtherFixedResult");
    }
    (core, conn)
}
fn direct_probe(core: &mut ProbeFaultCore, conn: &mut crate::core::Connection, id: u64) -> crate::protocol::CheckReport {
    use crate::protocol::{Request, RequestLine, Response};
    let reply = core.handle(conn, RequestLine::new(id, Request::Check { egress: true }));
    let Some(Response::Check { report }) = reply.line.result else { panic!("event=DirectCheck expected=CheckReport actual=OtherFixedResult"); };
    report
}
fn retained_probe_owner(core: &ProbeFaultCore) {
    assert!(core.session().cleanup_pending() && core.session().running.is_some() && core.session().host.live_pins.get() == 2,
        "event=ChildUnavailable expected=OwnerRetained actual=OwnerMissing");
    assert!(!core.session().host.log.iter().any(|e| e == "stop" || e == "refresh") && core.guard().unlock_calls == 0,
        "event=ObserveOwner expected=NoRestoreRefreshOrUnlock actual=SideEffectObserved");
}
#[test]
fn fixed_fault_direct_check_observes_dead_owner_without_a_diagnose_request() {
    for identity in [false, true] { for state in [1, 2] {
        let (mut core, mut conn) = probe_fault_core(state, None, true, true, identity);
        let before = core.revision();
        let report = direct_probe(&mut core, &mut conn, 3);
        assert!(core.session().host.fetched.is_empty() && core.session().host.probe_scopes == 0,
            "events=Connect,ChildUnavailable,DirectCheck expected=ZeroHttpAndProbe actual=HttpOrProbeObserved");
        assert!(report.egress == EgressCheck::NoSession && report.egress_country.is_none() && report.session == crate::protocol::SessionState::Idle && report.first_hop == FirstHopCheck::Unknown,
            "events=Connect,ChildUnavailable,DirectCheck expected=IdleUnknownHopNoSession actual=OtherFixedResult");
        retained_probe_owner(&core);
        assert!(core.revision() == before + 1, "event=OwnerInvalidated expected=RevisionAdvancedOnce actual=Mismatch");
        let revision = core.revision(); let _ = direct_probe(&mut core, &mut conn, 4);
        assert!(core.revision() == revision && core.session().host.fetched.is_empty(), "event=RepeatedCheck expected=NoRepeatOrHttp actual=Mismatch");
        let reply = core.handle(&mut conn, crate::protocol::RequestLine::new(5, crate::protocol::Request::Diagnose));
        let Some(crate::protocol::Response::Diagnosed { report }) = reply.line.result else { panic!("event=Diagnose expected=Report actual=Other"); };
        assert!(report.stamp.as_ref().map(|s| s.generation) == identity.then_some(2), "event=OwnerInvalidated expected=GenerationAdvancedOnce actual=Mismatch");
        assert!(report.last_failure == Some(crate::diagnostics::DiagnosticFailure { stage: crate::diagnostics::FailureStage::DataPlane, kind: if state == 1 { crate::diagnostics::FailureKind::Exited } else { crate::diagnostics::FailureKind::Unknown } }),
            "event=ChildUnavailable expected=FixedFailureKind actual=Mismatch");
    }}
}
#[test]
fn fixed_fault_direct_check_discards_http_success_if_child_exits_during_http() {
    for identity in [false, true] { for state in [1, 2] {
        let (mut core, mut conn) = probe_fault_core(0, Some(state), true, true, identity);
        let before = core.revision(); let report = direct_probe(&mut core, &mut conn, 3);
        assert!(report.egress == EgressCheck::NoSession && report.egress_country.is_none() && report.session == crate::protocol::SessionState::Idle && report.first_hop == FirstHopCheck::Unknown,
            "events=Connect,DirectCheck,HttpSuccess,ChildUnavailable expected=SuccessDiscarded actual=OldSuccessAccepted");
        assert!(core.session().host.fetched.len() == 1 && core.session().host.probe_scopes == 1 && core.revision() == before + 1,
            "event=PostProbeInvalidation expected=OneHttpAndOneRevision actual=Mismatch");
        retained_probe_owner(&core);
        let revision = core.revision(); let report = direct_probe(&mut core, &mut conn, 4);
        assert!(report.egress == EgressCheck::NoSession && core.session().host.fetched.len() == 1 && core.revision() == revision,
            "event=RepeatedCheck expected=NoOldSuccessOrExtraHttp actual=Mismatch");
    }}
}
#[test]
fn fixed_fault_direct_check_keeps_guard_and_no_session_gates_and_live_success() {
    for (connected, blocking) in [(false, true), (true, false), (true, true)] {
        let (mut core, mut conn) = probe_fault_core(0, None, connected, blocking, true);
        let before = core.revision(); let report = direct_probe(&mut core, &mut conn, 3);
        let success = connected && blocking;
        assert!(core.session().host.fetched.len() == usize::from(success) && core.session().host.probe_scopes == usize::from(success),
            "event=DirectCheck expected=ExistingGatesOnly actual=Mismatch");
        assert!(report.egress == if !connected { EgressCheck::NoSession } else if !blocking { EgressCheck::NotProtected } else { EgressCheck::MatchesLanding },
            "event=DirectCheck expected=ExistingFixedResult actual=Mismatch");
        assert!(report.egress_country == if success { crate::protocol::CountryCode::parse("NL") } else { None }, "event=DirectCheck expected=CountryOnlyForLiveSuccess actual=Mismatch");
        assert!(core.revision() == before && core.guard().unlock_calls == 0 && !core.session().cleanup_pending(), "event=HealthyCheck expected=NoInvalidationOrUnlock actual=Mismatch");
    }
}
