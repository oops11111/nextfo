use super::*;
#[test]
fn drain_is_audited_and_rejects_old_protocol() {
    use crate::protocol::{audit_op_of, decode_request, encode_request, Decoded};
    let mut req = RequestLine::new(3, prepare());
    let raw = encode_request(&req);
    assert_eq!(audit_op_of(raw.as_bytes()), Some(AuditOp::PrepareUninstall));
    assert!(matches!(
        decode_request(raw.as_bytes()),
        Decoded::Request(_)
    ));
    req.v = PROTOCOL_VERSION - 1;
    assert!(!matches!(
        decode_request(encode_request(&req).as_bytes()),
        Decoded::Request(_)
    ));
}

fn prepare() -> Request {
    Request::PrepareUninstall {
        confirm: UNLOCK_CONFIRM.into(),
    }
}

#[test]
fn removal_only_drains_on_authorized_confirmed_request_and_never_unlocks() {
    let mut core = core_with_block();
    let mut user = hello_as(&mut core, Some(standard_user()));
    send(
        &mut core,
        &mut user,
        Request::Connect {
            params: params(false),
        },
    );
    assert_eq!(
        code(&send(&mut core, &mut user, prepare())),
        ErrorCode::ForbiddenNotElevatedAdmin
    );
    let mut admin = hello(&mut core);
    assert_eq!(
        code(&send(
            &mut core,
            &mut admin,
            Request::PrepareUninstall {
                confirm: String::new()
            }
        )),
        ErrorCode::ConfirmRequired
    );
    assert_eq!(core.session().disconnects, 0);
    for _ in 0..2 {
        assert_eq!(
            send(&mut core, &mut admin, prepare()).line.result,
            Some(Response::Disconnected { block_kept: true })
        );
    }
    assert_eq!(core.session().disconnects, 1);
    assert_eq!(core.guard().unlock_calls, 0);
    assert!(core.guard().installed);
    for r in [
        Request::Retry,
        Request::Connect {
            params: params(false),
        },
        unlock(),
    ] {
        assert!(send(&mut core, &mut admin, r).line.error.is_some());
    }
    assert_eq!(core.session().connects.len(), 1);
    assert!(send(&mut core, &mut admin, Request::Status)
        .line
        .result
        .is_some());
}

#[test]
fn retained_owner_retries_before_any_unlock() {
    let mut core = core_with_block();
    let mut admin = hello(&mut core);
    send(
        &mut core,
        &mut admin,
        Request::Connect {
            params: params(true),
        },
    );
    core.session.fail_disconnect = true;
    core.session.retain_failed_cleanup = true;
    assert!(send(&mut core, &mut admin, prepare()).line.error.is_some());
    assert!(core.session.cleanup_pending);
    assert_eq!(core.guard().unlock_calls, 0);
    core.session.fail_disconnect = false;
    assert!(send(&mut core, &mut admin, prepare()).line.error.is_none());
    assert!(!core.session.cleanup_pending);
    assert_eq!(core.guard().unlock_calls, 0);
}
