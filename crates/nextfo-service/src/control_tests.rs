use super::*;
use crate::authz::fakes::{elevated_admin, standard_user};
use crate::core::fakes::{FakeGuard, FakeSession};
use crate::protocol::{decode_response, encode_request, UNLOCK_CONFIRM};
fn fixture() -> Mutex<ServiceCore<FakeGuard, FakeSession>> {
    Mutex::new(ServiceCore::new(
        FakeGuard::default(),
        FakeSession::default(),
    ))
}
fn exchange(
    core: &Mutex<ServiceCore<FakeGuard, FakeSession>>,
    control: &Control,
    lane: Lane,
    request: Request,
) -> Vec<ResponseLine> {
    let mut out = vec![];
    let text = encode_request(&RequestLine::new(
        1,
        Request::Hello {
            version: PROTOCOL_VERSION,
            client: "fixture".into(),
        },
    )) + &encode_request(&RequestLine::new(2, request));
    serve_connection_on_lane(
        core,
        std::io::Cursor::new(text.as_bytes()),
        &mut out,
        || Ok(Some(elevated_admin())),
        || false,
        lane,
        control,
    )
    .unwrap();
    out.split(|b| *b == b'\n')
        .filter(|s| !s.is_empty())
        .map(|b| decode_response(b).unwrap())
        .collect()
}
#[test]
fn hello_and_status_never_queue_behind_the_owner() {
    let core = fixture();
    let control = Control::new();
    let _held = core.lock().unwrap();
    let lines = exchange(&core, &control, Lane::Status, Request::Status);
    assert!(matches!(lines[0].result, Some(Response::Hello { .. })));
    assert_eq!(lines[1].error.as_ref().unwrap().message, BUSY);
}
#[test]
fn status_lane_rejects_even_an_admin_mutation() {
    let core = fixture();
    let control = Control::new();
    let lines = exchange(
        &core,
        &control,
        Lane::Status,
        Request::Unlock {
            confirm: UNLOCK_CONFIRM.into(),
        },
    );
    assert!(lines[1].error.is_some());
    assert_eq!(core.lock().unwrap().guard().unlock_calls, 0);
}
#[test]
fn ordinary_unlock_never_waits_for_or_interrupts_the_owner() {
    use std::sync::{atomic::Ordering, mpsc};
    for lane in [Lane::Emergency, Lane::Normal] {
        let core = fixture();
        let ctl = Control::new();
        let held = core.lock().unwrap();
        let (tx, rx) = mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let lines = exchange(
                    &core,
                    &ctl,
                    lane,
                    Request::Unlock {
                        confirm: UNLOCK_CONFIRM.into(),
                    },
                );
                let _ = tx.send(lines);
            });
            let reply = rx.recv_timeout(Duration::from_secs(2));
            let cancelled = ctl.cancellation().load(Ordering::Acquire);
            drop(held);
            assert!(!cancelled);
            let lines = reply.expect("ordinary unlock queued behind the owner");
            assert_eq!(lines[1].error.as_ref().unwrap().message, BUSY);
        });
        assert_eq!(core.lock().unwrap().guard().unlock_calls, 0);
    }
}

#[test]
fn only_confirmed_elevated_release_can_interrupt_setup() {
    let mut conn = Connection::with_caller(Some(standard_user()));
    let hello = RequestLine::new(
        1,
        Request::Hello {
            version: PROTOCOL_VERSION,
            client: "test".into(),
        },
    );
    let req = RequestLine::new(
        2,
        Request::ReleaseProtection {
            confirm: UNLOCK_CONFIRM.into(),
        },
    );
    assert!(!conn.can_interrupt(&req));
    conn.fast_hello(&hello);
    assert!(!conn.can_interrupt(&req));
    conn.set_caller(Some(elevated_admin()));
    assert!(conn.can_interrupt(&req));
    assert!(!conn.can_interrupt(&RequestLine::new(
        2,
        Request::ReleaseProtection {
            confirm: "no".into()
        }
    )));
}
#[test]
fn changed_wakes_waiter_and_expiry_fails_closed() {
    let ctl = Control::new();
    let c = fixture();
    let out = exchange(&c, &ctl, Lane::Status, Request::ReadSnapshot);
    assert!(matches!(out[1].result, Some(Response::Snapshot { .. })));
    let seq = ctl.sequence();
    ctl.invalidate();
    assert_ne!(ctl.wait_change(seq), seq);
    let _held = c.lock().unwrap();
    assert!(exchange(&c, &ctl, Lane::Status, Request::ReadSnapshot)[1]
        .error
        .is_some());
}

#[test]
fn receipt_is_not_success_and_duplicate_receipts_poison_client() {
    use crate::client::{Client, ClientError};
    use crate::protocol::encode_response;
    let one = encode_response(&ResponseLine::ok(
        1,
        Response::Hello {
            version: PROTOCOL_VERSION,
            server: "fake".into(),
        },
    ));
    let ack = encode_response(&ResponseLine::ok(2, Response::TaskAccepted { task_id: 41 }));
    for suffix in [
        "".to_string(),
        ack.clone(),
        encode_response(&ResponseLine::ok(
            2,
            Response::Disconnected { block_kept: true },
        )),
    ] {
        let wire = one.clone() + &ack + &suffix;
        let mut c = Client::new(std::io::Cursor::new(wire.as_bytes()), Vec::<u8>::new());
        c.hello("test +tasks/1").unwrap();
        let mut seen = None;
        let result = c.call_with_receipt(Request::Disconnect, |id| seen = Some(id));
        assert_eq!(seen, Some(41));
        if suffix.is_empty() || suffix == ack {
            assert!(matches!(result,Err(ClientError::Failed(f)) if f.outcome_unknown));
            assert!(c.call(Request::Status).is_err());
        } else {
            assert_eq!(result.unwrap(), Response::Disconnected { block_kept: true });
        }
    }
}

#[test]
fn receipt_precedes_completion_and_emergency_supersedes_queued_work() {
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    };
    let core = Arc::new(fixture());
    let ctl = Arc::new(Control::new());
    let done = Arc::new(AtomicBool::new(false));
    let stop = done.clone();
    let worker = ctl
        .spawn(core.clone(), move || stop.load(Ordering::Acquire))
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let held = core.lock().unwrap();
    std::thread::scope(|s| {
        let pending = s.spawn(|| {
            let mut conn = Connection::with_caller(Some(elevated_admin()));
            conn.fast_hello(&RequestLine::new(
                1,
                Request::Hello {
                    version: PROTOCOL_VERSION,
                    client: "test".into(),
                },
            ));
            let mut d = control::Dispatch {
                core: &core,
                conn: &mut conn,
                lane: Lane::Normal,
                stopping: &|| false,
            };
            ctl.dispatch(&mut d, RequestLine::new(2, Request::Retry), |id, n| {
                tx.send((id, n)).unwrap();
                Ok(())
            })
            .unwrap()
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), (2, 1));
        let again = exchange(&core, &ctl, Lane::Normal, Request::Disconnect);
        assert_eq!(again[1].error.as_ref().unwrap().message, BUSY);
        let urgent = s.spawn(|| {
            exchange(
                &core,
                &ctl,
                Lane::Emergency,
                Request::ReleaseProtection {
                    confirm: UNLOCK_CONFIRM.into(),
                },
            )
        });
        let deadline = Instant::now() + Duration::from_secs(2);
        while !ctl.cancellation().load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::yield_now();
        }
        let interrupted = ctl.cancellation().load(Ordering::Acquire);
        drop(held);
        assert!(interrupted);
        assert_eq!(pending.join().unwrap().line.error.unwrap().message, BUSY);
        // Clean idle is not proof that a release actually ran.
        assert!(urgent.join().unwrap()[1].error.is_some());
    });
    assert!(!ctl.cancellation().load(Ordering::Acquire));
    assert_eq!(core.lock().unwrap().guard().unlock_calls, 0);
    done.store(true, Ordering::Release);
    worker.join().unwrap();
}

#[test]
fn change_waiter_never_consumes_both_status_slots() {
    let ctl = Control::new();
    let core = fixture();
    let seq = ctl.sequence();
    std::thread::scope(|s| {
        let waiter = s.spawn(|| {
            exchange(
                &core,
                &ctl,
                Lane::Status,
                Request::WaitChange { after: seq },
            )
        });
        let deadline = Instant::now() + Duration::from_millis(600);
        while !ctl.watching() && Instant::now() < deadline {
            std::thread::yield_now()
        }
        assert!(ctl.watching());
        assert!(exchange(
            &core,
            &ctl,
            Lane::Status,
            Request::WaitChange { after: seq }
        )[1]
        .error
        .is_some());
        assert!(matches!(
            exchange(&core, &ctl, Lane::Status, Request::Status)[1].result,
            Some(Response::Status { .. })
        ));
        ctl.invalidate();
        let response = waiter.join().unwrap();
        assert!(matches!(response[1].result,Some(Response::Change{sequence}) if sequence!=seq));
    });
}
