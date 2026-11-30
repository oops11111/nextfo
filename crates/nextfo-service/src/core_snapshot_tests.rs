// Included in core::tests. Real handle/DTO paths with fake backends only.
fn snapshot_setup(mode: u8) -> Core {
    let mut c = diagnostic_core(3);
    match mode {
        1 => c.state = SessionState::Connected,
        2 => c.session.cleanup_pending = true,
        3 => c.guard.fail_status = true,
        4 => { c.generation_exhausted = true; c.instance = None; },
        5 => c.connecting = true,
        6 => c.guard.installed = false,
        7 | 8 => {
            if mode==8 { c.generation=u64::MAX; }
            c.state = SessionState::Connected;
            c.session.observation = Some(d::BackendObservation {
                context: Some(c.observation_context.clone()), stamp: c.diagnostic_stamp(), invalidated: true,
                process: d::ProcessObservation::Exited, ..Default::default()
            });
        }
        9 => {
            let sink=MemorySink::default();sink.set_failing(true);
            c=c.with_audit(sink);c.audit.record(&AuditRecord::now(None,AuditOp::Unlock,AuditOutcome::Error{code:ErrorCode::Failed}));
        }
        _ => {}
    }
    c
}
#[test]
fn combined_snapshot_matches_both_existing_views_with_one_guard_capture() {
    for mode in 0..10 {
        let mut combined = snapshot_setup(mode);
        let mut legacy = snapshot_setup(mode);
        let mut conn = hello_as(&mut combined, Some(standard_user()));
        let mut old_conn = hello_as(&mut legacy, Some(standard_user()));
        let Response::Snapshot { diagnostic, status } = send(&mut combined, &mut conn, Request::ReadSnapshot).line.result.unwrap() else { panic!() };
        let expected = diagnostic_report(&mut legacy, &mut old_conn);
        let Response::Status { status: old_status } = send(&mut legacy, &mut old_conn, Request::Status).line.result.unwrap() else { panic!() };
        assert_eq!(diagnostic, expected, "mode {mode}");
        assert_eq!(status, old_status, "mode {mode}");
        assert_eq!(combined.guard.status_calls, 1);
        assert_eq!(legacy.guard.status_calls, 2);
        assert_eq!(combined.session.probes, 0);
        assert_eq!(combined.session.disconnects, 0);
        assert_eq!(combined.guard.unlock_calls, 0);
        assert_eq!(combined.diagnostic_stamp(), legacy.diagnostic_stamp());
        assert_eq!(combined.revision(), legacy.revision());
    }
}
#[test]
fn combined_snapshot_retains_hello_authorization_and_no_audit_mutation() {
    let mut c = diagnostic_core(1);
    assert_eq!(code(&send(&mut c, &mut Connection::new(), Request::ReadSnapshot)), ErrorCode::HelloRequired);
    let mut unknown = hello_as(&mut c, None);
    assert!(matches!(send(&mut c, &mut unknown, Request::ReadSnapshot).line.result, Some(Response::Snapshot { .. })));
    assert!(send(&mut c, &mut unknown, Request::Diagnose).line.result.is_some());
    assert_eq!(c.guard.status_calls, 2);
    assert!(audit_op(&Request::ReadSnapshot).is_none());
}
#[test]
fn combined_snapshot_adds_only_new_v2_tags_and_roundtrips_original_dtos() {
    let mut c = diagnostic_core(1); let mut conn = hello(&mut c);
    let reply = send(&mut c, &mut conn, Request::ReadSnapshot).line;
    let encoded = crate::protocol::encode_response(&reply);
    assert_eq!(crate::protocol::decode_response(encoded.trim().as_bytes()).unwrap(), reply);
    let request = br#"{"v":2,"id":4,"request":{"type":"read_snapshot","unexpected":true}}"#;
    assert!(matches!(crate::protocol::decode_request(request), crate::protocol::Decoded::Reject { error, .. } if error.code == ErrorCode::BadRequest));
    let valid = serde_json::to_value(&reply).unwrap();
    for path in [vec![], vec!["result"], vec!["result", "diagnostic"], vec!["result", "status"]] {
        let mut unknown = valid.clone();
        let mut target = &mut unknown;
        for key in path { target = &mut target[key]; }
        target.as_object_mut().unwrap().insert("unexpected".into(), serde_json::json!(true));
        assert!(crate::protocol::decode_response(&serde_json::to_vec(&unknown).unwrap()).is_err());
    }
    for (request, tag) in [(Request::Status,"status"),(Request::Diagnose,"diagnose"),(Request::ReadSnapshot,"read_snapshot")] {
        let value = serde_json::to_value(RequestLine::new(4,request.clone())).unwrap();
        assert_eq!(value, serde_json::json!({"v":2,"id":4,"request":{"type":tag}}));
        assert_eq!(serde_json::from_value::<RequestLine>(value).unwrap().request, request);
    }
}
