use super::*;

fn release() -> Request {
    Request::ReleaseProtection {
        confirm: UNLOCK_CONFIRM.into(),
    }
}

#[test]
fn release_protection_requires_authorization_before_side_effects() {
    for caller in [None, Some(standard_user()), Some(filtered_admin())] {
        let sink = MemorySink::default();
        let mut core = core_with_block().with_audit(sink.clone());
        let mut conn = hello_as(&mut core, caller);
        assert_eq!(
            code(&send(&mut core, &mut conn, release())),
            ErrorCode::ForbiddenNotElevatedAdmin
        );
        assert_eq!(
            (
                core.session.disconnects,
                core.guard.unlock_calls,
                core.guard.status_calls
            ),
            (0, 0, 0)
        );
        let records = sink.records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].op, AuditOp::Unlock);
        assert_eq!(
            records[0].outcome,
            AuditOutcome::Error {
                code: ErrorCode::ForbiddenNotElevatedAdmin
            }
        );
    }
}

#[test]
fn wire_confirmation_version_and_rejected_audit_are_strict() {
    use crate::client::{mutates, request_budget, BUSINESS_BUDGET};
    use crate::protocol::{audit_op_of, decode_request, encode_request, request_mutates, Decoded};
    let mut line = RequestLine::new(4, release());
    assert!(request_mutates(&line.request) && mutates(&line.request));
    assert_eq!(request_budget(&line.request), BUSINESS_BUDGET);
    let encoded = encode_request(&line);
    assert!(matches!(
        decode_request(encoded.as_bytes()),
        Decoded::Request(_)
    ));
    assert_eq!(audit_op_of(encoded.as_bytes()), Some(AuditOp::Unlock));
    line.v -= 1;
    assert!(matches!(
        decode_request(encode_request(&line).as_bytes()),
        Decoded::Reject {
            error: ProtocolError {
                code: ErrorCode::VersionMismatch,
                ..
            },
            ..
        }
    ));
    for raw in [
        br#"{"v":2,"id":1,"request":{"type":"release_protection"}}"#.as_slice(),
        br#"{"v":2,"id":1,"request":{"type":"release_protection","confirm":"true"}}"#,
        br#"{"v":2,"id":1,"request":{"type":"release_protection","confirm":true}}"#,
    ] {
        assert_eq!(audit_op_of(raw), Some(AuditOp::Unlock));
        assert!(matches!(
            decode_request(raw),
            Decoded::Reject {
                error: ProtocolError {
                    code: ErrorCode::ConfirmRequired,
                    ..
                },
                ..
            }
        ));
    }
    let mut core = core_with_block();
    let mut admin = hello(&mut core);
    let bad = Request::ReleaseProtection {
        confirm: "wrong".into(),
    };
    assert_eq!(
        code(&send(&mut core, &mut admin, bad)),
        ErrorCode::ConfirmRequired
    );
    assert_eq!(
        (
            core.guard.status_calls,
            core.guard.unlock_calls,
            core.session.disconnects
        ),
        (0, 0, 0)
    );
}

#[test]
fn release_blocks_duplicate_and_reconnect_for_idle_and_both_connected_modes() {
    for mode in [None, Some(false), Some(true)] {
        let sink = MemorySink::default();
        let mut core = core_with_block().with_audit(sink.clone());
        let mut admin = hello(&mut core);
        if let Some(auto) = mode {
            let request = Request::Connect {
                params: params(auto),
            };
            let mut owner = if auto {
                hello(&mut core)
            } else {
                hello_as(&mut core, Some(standard_user()))
            };
            assert_eq!(
                send(&mut core, &mut owner, request).line.result,
                Some(Response::Connected)
            );
        }
        let before = core.guard.status_calls;
        let response = send(&mut core, &mut admin, release());
        assert_eq!(
            response.line.result,
            Some(Response::Unlocked {
                filters_deleted: 5,
                was_noop: false
            })
        );
        assert_eq!(core.guard.status_calls, before + 2);
        assert_eq!(core.state(), SessionState::Idle);
        assert!(matches!(core.session_owner, SessionOwner::None));
        assert!(!core.unlock_on_exit && !core.session.cleanup_pending());
        let audits = sink.records();
        assert_eq!(audits.len(), usize::from(mode.is_some()) + 1);
        let record = audits.last().unwrap();
        assert_eq!(record.op, AuditOp::Unlock);
        assert_eq!(
            record.outcome,
            AuditOutcome::Unlocked { filters_deleted: 5 }
        );
        assert_eq!(
            code(&send(&mut core, &mut admin, release())),
            ErrorCode::Failed
        );
        assert_eq!(
            code(&send(&mut core, &mut admin, Request::Retry)),
            ErrorCode::NothingToRetry
        );
        assert_eq!(core.guard.unlock_calls, 1);
        assert_eq!(core.session.connects.len(), usize::from(mode.is_some()));
        assert_eq!(core.session.disconnects, usize::from(mode.is_some()));
    }
}

#[test]
fn already_pending_requires_separate_cleanup_and_failure_never_unlocks() {
    for pending_at_start in [false, true] {
        let mut core = core_with_block();
        let mut admin = hello(&mut core);
        send(
            &mut core,
            &mut admin,
            Request::Connect {
                params: params(false),
            },
        );
        core.session.cleanup_pending = pending_at_start;
        core.session.fail_disconnect = true;
        core.session.retain_failed_cleanup = true;
        for _ in 0..2 {
            assert_eq!(
                code(&send(&mut core, &mut admin, release())),
                ErrorCode::Failed
            );
        }
        assert!(core.session.cleanup_pending && core.guard.installed);
        assert_eq!(core.guard.unlock_calls, 0);
        assert_eq!(core.session.disconnects, usize::from(!pending_at_start));
        core.session.fail_disconnect = false;
        assert_eq!(
            send(&mut core, &mut admin, Request::Disconnect).line.result,
            Some(Response::Disconnected { block_kept: true })
        );
        assert!(core.guard.installed);
    }
}

#[test]
fn disconnect_success_with_pending_resources_still_denies_unlock() {
    struct Pending(bool);
    impl SessionBackend for Pending {
        fn connect(
            &mut self,
            _: &ConnectParams,
            _: Option<&CallerIdentity>,
        ) -> Result<(), SessionError> {
            Ok(())
        }
        fn disconnect(&mut self) -> Result<(), SessionError> {
            self.0 = true;
            Ok(())
        }
        fn cleanup_pending(&self) -> bool {
            self.0
        }
    }
    let mut core = ServiceCore::new(
        FakeGuard {
            installed: true,
            ..Default::default()
        },
        Pending(false),
    );
    let mut conn = Connection::with_caller(Some(elevated_admin()));
    conn.hello = true;
    core.handle(
        &mut conn,
        RequestLine::new(
            2,
            Request::Connect {
                params: params(false),
            },
        ),
    );
    assert_eq!(
        code(&core.handle(&mut conn, RequestLine::new(3, release()))),
        ErrorCode::Failed
    );
    assert!(core.session.cleanup_pending() && core.guard.installed);
    assert_eq!(core.guard.unlock_calls, 0);
}

#[test]
fn failed_preflight_cleanup_or_post_unlock_readback_cannot_report_success() {
    for (fail_at, fail_unlock, disconnects, unlocks) in [
        (Some(1), false, 0, 0),
        (None, true, 1, 1),
        (Some(2), false, 1, 1),
    ] {
        let mut core = core_with_block();
        let mut admin = hello(&mut core);
        send(
            &mut core,
            &mut admin,
            Request::Connect {
                params: params(false),
            },
        );
        core.guard.fail_status_at = fail_at.map(|n| core.guard.status_calls + n);
        core.guard.fail_unlock = fail_unlock;
        let reply = send(&mut core, &mut admin, release());
        assert_eq!(code(&reply), ErrorCode::Failed);
        assert_eq!(
            (core.session.disconnects, core.guard.unlock_calls),
            (disconnects, unlocks)
        );
        assert_eq!(core.session.connects.len(), 1);
    }
}

#[test]
fn residual_guard_objects_make_even_a_successful_unlock_fail_verification() {
    struct Residue(bool);
    impl GuardBackend for Residue {
        fn status(&mut self) -> Result<GuardSummary, String> {
            Ok(GuardSummary {
                provider_present: true,
                sublayer_present: !self.0,
                block_filters: if self.0 { 0 } else { 2 },
                ..Default::default()
            })
        }
        fn unlock(&mut self) -> Result<UnlockSummary, String> {
            self.0 = true;
            Ok(UnlockSummary {
                filters_deleted: 2,
                was_noop: false,
            })
        }
    }
    let mut core = ServiceCore::new(Residue(false), FakeSession::default());
    let mut conn = Connection::with_caller(Some(elevated_admin()));
    conn.hello = true;
    let reply = core.handle(&mut conn, RequestLine::new(2, release()));
    assert!(core.guard.0);
    assert_eq!(code(&reply), ErrorCode::Failed);
}

#[test]
fn client_rejects_mixed_or_wrong_success_frames_and_never_retries() {
    use crate::client::{Client, ClientError};
    use crate::protocol::encode_response;
    for reply in [
        Response::Disconnected { block_kept: false },
        Response::Unlocked {
            filters_deleted: 1,
            was_noop: true,
        },
    ] {
        let encoded = encode_response(&ResponseLine::ok(1, reply));
        let mut sent = Vec::new();
        let mut client = Client::new(encoded.as_bytes(), &mut sent);
        assert!(matches!(client.call(release()),Err(ClientError::Failed(f)) if f.outcome_unknown));
        assert!(client.call(release()).is_err());
        assert_eq!(sent.iter().filter(|&&b| b == b'\n').count(), 1);
    }
}
