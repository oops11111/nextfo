//! In-memory contracts only; never opens the installed pipe or starts a process.
#[path = "../examples/support/client_phases.rs"]
pub mod phases;
use nextfo_service::client::{ClientError, ClientFailure, FailureKind, FailureStage};
use nextfo_service::protocol::{ErrorCode, ProtocolError};
use phases::*;
use std::cell::RefCell;
use std::rc::Rc;
struct Fake {
    marks: std::vec::IntoIter<Option<Mark>>,
    outcomes: std::vec::IntoIter<Class>,
    events: Rc<RefCell<Vec<&'static str>>>,
    trace_marks: bool,
}
impl Calls for Fake {
    type Result = Class;
    fn mark(&mut self) -> Option<Mark> {
        if self.trace_marks {
            self.events.borrow_mut().push("mark");
        }
        self.marks.next().flatten()
    }
    fn call(&mut self, p: Phase) -> Class {
        self.events.borrow_mut().push(p.text());
        self.outcomes.next().unwrap()
    }
    fn classify(&mut self, result: Class) -> Class {
        self.events.borrow_mut().push("classify");
        result
    }
    fn close(&mut self) {
        self.events.borrow_mut().push("closed");
    }
}
fn fake(outcomes: Vec<Class>) -> Fake {
    Fake {
        marks: (0..6)
            .map(|n| {
                Some(Mark {
                    qpc: n * 10,
                    ns: n * 100,
                })
            })
            .collect::<Vec<_>>()
            .into_iter(),
        outcomes: outcomes.into_iter(),
        events: Rc::default(),
        trace_marks: false,
    }
}
fn timeout(stage: FailureStage) -> Class {
    classify(&Err(ClientError::Failed(ClientFailure {
        stage,
        kind: FailureKind::Timeout,
        outcome_unknown: false,
    })))
}
#[test]
fn args_require_explicit_gate_and_exact_worker_contract() {
    for args in [
        vec![],
        vec!["--help"],
        vec!["--run-live-client-phases", "extra"],
        vec!["--client-phases-worker", "A", "bad"],
    ] {
        assert_eq!(
            mode(&args.into_iter().map(String::from).collect::<Vec<_>>()),
            Mode::Usage
        );
    }
    assert_eq!(mode(&["--run-live-client-phases".into()]), Mode::Parent);
    assert!(matches!(
        mode(&["--client-phases-worker".into(), "B".into(), "a".repeat(32)]),
        Mode::Worker(Role::B, _)
    ));
}
#[test]
fn no_emit_between_phases_and_connection_closed_before_emit() {
    let mut f = fake(vec![OK; 3]);
    f.trace_marks = true;
    let events = f.events.clone();
    assert_eq!(
        collect_attempt(&mut f, 0, |a| {
            events.borrow_mut().push("emit");
            assert!(valid_attempt(&a, 0));
            true
        }),
        Ok(true)
    );
    assert_eq!(
        *events.borrow(),
        [
            "mark", "open", "mark", "classify", "mark", "hello", "mark", "classify", "mark",
            "status", "mark", "classify", "closed", "emit"
        ]
    );
}
#[test]
fn failures_skip_without_replay_and_keep_typed_stage() {
    for failed in 0..3 {
        let mut outcomes = vec![OK; failed];
        outcomes.push(timeout(
            [FailureStage::Open, FailureStage::Hello, FailureStage::Read][failed],
        ));
        let mut f = fake(outcomes);
        let mut observed = None;
        collect_attempt(&mut f, 1, |a| {
            observed = Some(a);
            true
        })
        .unwrap();
        let a = observed.unwrap();
        assert!(valid_attempt(&a, 1));
        assert_eq!(a.phases.iter().flatten().count(), failed + 1);
        assert_eq!(a.remaining.is_some(), failed == 2);
        assert_eq!(f.events.borrow().len(), 2 * (failed + 1) + 1); // issued calls/classification then close
    }
}
#[test]
fn budget_is_only_creation_bracket_and_saturates_without_new_deadline() {
    assert_eq!(
        remaining_bounds(100, 300, 800),
        Some((BUDGET_NS - 700, BUDGET_NS - 500))
    );
    assert_eq!(remaining_bounds(0, 1, BUDGET_NS + 5), Some((0, 0)));
    assert_eq!(
        remaining_bounds(0, BUDGET_NS, BUDGET_NS + 1),
        Some((0, BUDGET_NS - 1))
    );
    assert_eq!(remaining_bounds(2, 1, 3), None);
    let a = run_attempt(&mut fake(vec![OK; 3]), 0).unwrap();
    assert_eq!(a.remaining, Some((BUDGET_NS - 300, BUDGET_NS - 200)));
    assert_eq!(a.phases[2].unwrap().start, 40); // first Status, no extra handshake
}
#[test]
fn clock_failure_closes_owner_and_does_not_emit_fake_sample() {
    let mut f = fake(vec![OK; 3]);
    f.marks = vec![None].into_iter();
    assert_eq!(
        collect_attempt(&mut f, 0, |_| panic!("must not emit")),
        Err("clock_unconfirmed")
    );
    assert_eq!(*f.events.borrow(), ["closed"]);
    let mut f = fake(vec![OK; 3]);
    f.marks = vec![Some(Mark { qpc: 2, ns: 0 }), Some(Mark { qpc: 1, ns: 1 })].into_iter();
    assert_eq!(
        collect_attempt(&mut f, 0, |_| panic!("must not emit")),
        Err("clock_nonmonotonic")
    );
    assert_eq!(*f.events.borrow(), ["open", "classify", "closed"]);
}
#[test]
fn fixed_slots_order_skips_and_cooldown_are_validated() {
    let mut all = Vec::new();
    for round in 0..ROUNDS {
        let mut a = run_attempt(&mut fake(vec![OK; 3]), round).unwrap();
        for s in a.phases.iter_mut().flatten() {
            s.start += round as u64 * 150;
            s.end += round as u64 * 150;
        }
        all.push(a);
    }
    assert!(cooldown_valid(&all, 1000));
    assert!(!cooldown_valid(&all, 1001));
    all[1].phases[0].as_mut().unwrap().start = 0;
    assert!(!cooldown_valid(&all, 1000));
    let mut a = all[0];
    a.phases[1] = None;
    assert!(!valid_attempt(&a, 0));
    let mut a = all[0];
    a.remaining = None;
    assert!(!valid_attempt(&a, 0));
    assert_eq!(
        run_attempt(&mut fake(vec![OK; 3]), ROUNDS),
        Err("round_invalid")
    );
}
#[test]
fn protocol_is_fixed_bounded_and_rejects_malformed_fields() {
    let a = run_attempt(&mut fake(vec![OK; 3]), 0).unwrap();
    for (p, s) in Phase::ALL.into_iter().zip(a.phases) {
        let line = phase_line(Role::A, p, 0, s);
        assert!(line.len() < shared::LINE_LIMIT);
        assert_eq!(parse_wire(&line), Some(Wire::Phase(Role::A, p, s, 0)));
    }
    assert_eq!(
        parse_wire(&budget_line(Role::B, 2, None)),
        Some(Wire::Budget(Role::B, 2, None))
    );
    assert_eq!(
        parse_wire("SKIP 1 A 0 hello"),
        Some(Wire::Phase(Role::A, Phase::Hello, None, 0))
    );
    for bad in [
        "FAILED 1 A sensitive",
        "BUDGET 1 A 3 null null",
        "BUDGET 1 A 0 20 10",
        "BUDGET 1 A 0 null 0",
        "BUDGET 1 A 0 0 2000000001",
        "PHASE other SAMPLE 1 A 0 0 1 ok none none none 0",
        "DONE 1 A extra",
    ] {
        assert_eq!(parse_wire(bad), None);
    }
}
#[test]
fn privacy_classification_keeps_rejected_and_transport_separate() {
    let secret = "SECRET_NODE_URL_PATH";
    let c = classify(&Err(ClientError::Rejected(ProtocolError {
        code: ErrorCode::BlockedNoSession,
        message: secret.into(),
    })));
    assert_eq!(c.outcome, Outcome::Rejected);
    assert!(!format!("{c:?}").contains(secret));
    let c = timeout(FailureStage::Read);
    assert_eq!(c.stage, "read");
    assert_eq!(c.outcome, Outcome::Timeout);
    assert_eq!(parse_wire(&format!("FAILED 1 A {secret}")), None);
}
#[test]
fn full_stream_then_malformed_tail_is_sticky_even_if_notification_lost() {
    let mut bytes = Vec::new();
    for round in 0..ROUNDS {
        bytes.extend_from_slice(b"READY 1 A 1000\n");
        let a = run_attempt(&mut fake(vec![OK; 3]), round).unwrap();
        for (p, s) in Phase::ALL.into_iter().zip(a.phases) {
            bytes.extend_from_slice(format!("{}\n", phase_line(Role::A, p, round, s)).as_bytes());
        }
        bytes.extend_from_slice(
            format!("{}\n", budget_line(Role::A, round, a.remaining)).as_bytes(),
        );
    }
    bytes.extend_from_slice(b"DONE 1 A\n");
    for tail in [&b"partial"[..], &[255, b'\n'][..], &b"DONE 1 A\n"[..]] {
        let mut input = bytes.clone();
        input.extend_from_slice(tail);
        let mut count = 0;
        let d = read_worker_output(std::io::Cursor::new(input), |row| {
            if row.is_some() {
                count += 1;
                true
            } else {
                false
            }
        });
        assert_eq!(count, 16);
        assert!(d.failed);
    }
    let d = read_worker_output(std::io::Cursor::new(bytes), |_| true);
    assert!(!d.failed);
    assert_eq!(d.bytes, 0);
}
