//! Pure worker flow only: no OS child, installed pipe, clock or live entry.
#[path = "../examples/support/control_interleave.rs"]
pub mod measurement;
use measurement::*;
use nextfo_service::client::{ClientError, ClientFailure, FailureKind, FailureStage};
use nextfo_service::protocol::{
    ErrorCode, ProtocolError, Request, Response, SessionState, StatusReport, UiState,
    UNLOCK_CONFIRM,
};
use std::io::{self, Cursor, Write};
const TOKEN: &str = "11111111111111111111111111111111";
struct FakeClock {
    frequency: Option<u64>,
    marks: std::vec::IntoIter<Option<u64>>,
}
impl Clock for FakeClock {
    fn frequency(&self) -> Option<u64> {
        self.frequency
    }
    fn now(&mut self) -> Option<u64> {
        self.marks.next().expect("exactly two clock marks")
    }
}
fn clock(start: Option<u64>, end: Option<u64>) -> FakeClock {
    FakeClock {
        frequency: Some(10_000_000),
        marks: vec![start, end].into_iter(),
    }
}
fn selected(role: Role) -> Mode {
    Mode {
        role,
        token: TOKEN.into(),
    }
}
fn input(role: Role) -> Cursor<Vec<u8>> {
    Cursor::new(format!("HELLO 1 {} {TOKEN}\nGO 1 {}\n", role.text(), role.text()).into_bytes())
}
fn status() -> Response {
    Response::Status {
        status: StatusReport {
            check_url_present: None,
            session: SessionState::Idle,
            guard: None,
            guard_error: Some("PRIVATE_STATUS".into()),
            audit_degraded: false,
            ui: UiState::Unprotected,
            revision: 1,
        },
    }
}
fn unlocked() -> Response {
    Response::Unlocked {
        filters_deleted: 1,
        was_noop: false,
    }
}
#[test]
fn only_exact_explicit_role_and_unlock_ack_select_live_work() {
    for args in [
        vec![],
        vec!["--help"],
        vec!["--run-live-control-interleave", "unlock", TOKEN],
        vec![
            "--run-live-control-interleave",
            "status",
            TOKEN,
            "--i-understand",
        ],
        vec![
            "--run-live-control-interleave",
            "unlock",
            "bad",
            "--i-understand",
        ],
        vec!["--run-live-control-interleave", "other", TOKEN],
    ] {
        assert!(mode(&args.into_iter().map(str::to_owned).collect::<Vec<_>>()).is_none());
    }
    assert_eq!(
        mode(&[
            "--run-live-control-interleave".into(),
            "status".into(),
            TOKEN.into()
        ])
        .unwrap()
        .role,
        Role::Status
    );
    assert_eq!(
        mode(&[
            "--run-live-control-interleave".into(),
            "unlock".into(),
            TOKEN.into(),
            "--i-understand".into()
        ])
        .unwrap()
        .role,
        Role::Unlock
    );
}
#[test]
fn actual_worker_requires_handshake_and_go_before_any_call() {
    for text in [
        "",
        "HELLO 1 unlock wrong\n",
        &format!("HELLO 1 status {TOKEN}\nGO 1 unlock\n"),
        &format!("HELLO 1 status {TOKEN}\n"),
    ] {
        let mut calls = 0;
        assert!(worker(
            &selected(Role::Status),
            &mut Cursor::new(text),
            &mut Vec::new(),
            &mut clock(Some(1), Some(2)),
            |_| {
                calls += 1;
                Ok(status())
            }
        )
        .is_err());
        assert_eq!(calls, 0);
    }
}
#[test]
fn each_actual_worker_calls_production_request_shape_once_and_emits_only_fixed_rows() {
    for role in [Role::Status, Role::Unlock] {
        let mut calls = 0;
        let mut output = Vec::new();
        let mut reader = input(role);
        let sample = worker(
            &selected(role),
            &mut reader,
            &mut output,
            &mut clock(Some(10), Some(20)),
            |request| {
                calls += 1;
                match (role, request) {
                    (Role::Status, Request::Status) => Ok(status()),
                    (Role::Unlock, Request::Unlock { confirm }) => {
                        assert_eq!(confirm, UNLOCK_CONFIRM);
                        Ok(unlocked())
                    }
                    _ => panic!("unexpected request"),
                }
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(sample.class.outcome, "ok");
        assert!(sample.clock_valid());
        let text = String::from_utf8(output).unwrap();
        assert_eq!(text.lines().count(), 2);
        assert!(!text.contains(TOKEN));
        assert!(!text.contains("PRIVATE_STATUS"));
        assert!(text.len() < 512);
    }
}
#[test]
fn invalid_pre_call_clock_refuses_before_mutation_and_post_call_failure_keeps_outcome() {
    for (start, frequency) in [(None, Some(1)), (Some(1), None), (Some(1), Some(0))] {
        let mut c = clock(start, Some(20));
        c.frequency = frequency;
        let mut calls = 0;
        assert!(worker(
            &selected(Role::Unlock),
            &mut input(Role::Unlock),
            &mut Vec::new(),
            &mut c,
            |_| {
                calls += 1;
                Ok(unlocked())
            }
        )
        .is_err());
        assert_eq!(calls, 0);
    }
    for end in [None, Some(9)] {
        let mut calls = 0;
        let s = worker(
            &selected(Role::Unlock),
            &mut input(Role::Unlock),
            &mut Vec::new(),
            &mut clock(Some(10), end),
            |_| {
                calls += 1;
                Ok(unlocked())
            },
        )
        .unwrap()
        .unwrap();
        assert!(!s.clock_valid());
        assert_eq!(s.class.outcome, "ok");
        assert!(!s.class.unknown);
        assert_eq!(calls, 1);
    }
}
#[test]
fn transport_unknown_and_rejection_remain_typed_without_private_strings() {
    for unknown in [false, true] {
        let mut output = Vec::new();
        let mut calls = 0;
        let s = worker(
            &selected(Role::Unlock),
            &mut input(Role::Unlock),
            &mut output,
            &mut clock(Some(1), Some(20)),
            |_| {
                calls += 1;
                Err(ClientError::Failed(ClientFailure {
                    stage: FailureStage::Read,
                    kind: FailureKind::Timeout,
                    outcome_unknown: unknown,
                }))
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(s.class.unknown, unknown);
        assert_eq!(s.class.outcome, if unknown { "unknown" } else { "timeout" });
    }
    let mut output = Vec::new();
    let s = worker(
        &selected(Role::Unlock),
        &mut input(Role::Unlock),
        &mut output,
        &mut clock(Some(1), Some(2)),
        |_| {
            Err(ClientError::Rejected(ProtocolError::new(
                ErrorCode::ForbiddenNotElevatedAdmin,
                "PRIVATE_ERROR",
            )))
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(s.class.code, "forbidden_not_elevated_admin");
    assert!(!String::from_utf8(output).unwrap().contains("PRIVATE_ERROR"));
    assert_eq!(classify(Role::Unlock, &Ok(status())).outcome, "protocol");
    assert_eq!(classify(Role::Status, &Ok(unlocked())).outcome, "protocol");
}
#[test]
fn interval_certification_requires_same_positive_frequency_and_more_than_one_tick() {
    let class = classify(Role::Unlock, &Ok(unlocked()));
    let a = Sample {
        frequency: Some(10),
        start: Some(10),
        end: Some(20),
        class,
    };
    for (start, end, want) in [
        (15, 25, Some(5)),
        (19, 25, None),
        (20, 30, None),
        (21, 30, None),
        (25, 20, None),
    ] {
        assert_eq!(
            intersection(
                a,
                Sample {
                    start: Some(start),
                    end: Some(end),
                    ..a
                }
            ),
            want
        );
    }
    assert_eq!(
        intersection(
            a,
            Sample {
                frequency: Some(11),
                ..a
            }
        ),
        None
    );
    assert_eq!(
        intersection(
            a,
            Sample {
                frequency: None,
                ..a
            }
        ),
        None
    );
    assert_eq!(intersection(a, Sample { start: None, ..a }), None);
    let failed = Sample {
        class: Class {
            outcome: "unknown",
            unknown: true,
            ..class
        },
        ..a
    };
    assert_eq!(intersection(a, failed), Some(10)); // geometry is not functional acceptance.
}
#[test]
fn bounded_reader_rejects_partial_oversized_and_nonascii_without_unbounded_allocation() {
    for text in [
        vec![b'x'; LINE_LIMIT + 1],
        b"partial".to_vec(),
        vec![0xff, b'\n'],
    ] {
        assert!(line(&mut Cursor::new(text)).is_err());
    }
    assert_eq!(
        line(&mut Cursor::new("GO 1 status\r\n")).unwrap(),
        Some("GO 1 status".into())
    );
}
struct FailingWriter {
    flushes: usize,
}
impl Write for FailingWriter {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.flushes > 0 {
            Err(io::ErrorKind::BrokenPipe.into())
        } else {
            Ok(b.len())
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        self.flushes += 1;
        Ok(())
    }
}
#[test]
fn output_failure_after_call_cannot_replay_the_mutation() {
    let mut calls = 0;
    let mut writer = FailingWriter { flushes: 0 };
    assert!(worker(
        &selected(Role::Unlock),
        &mut input(Role::Unlock),
        &mut writer,
        &mut clock(Some(1), Some(2)),
        |_| {
            calls += 1;
            Ok(unlocked())
        }
    )
    .is_err());
    assert_eq!(calls, 1);
}
#[test]
fn existing_request_specific_budgets_are_preserved() {
    use nextfo_service::client::{request_budget, BUSINESS_BUDGET, LOCAL_BUDGET};
    assert_eq!(request_budget(&Role::Status.request()), LOCAL_BUDGET);
    assert_eq!(LOCAL_BUDGET.as_secs(), 2);
    assert_eq!(request_budget(&Role::Unlock.request()), BUSINESS_BUDGET);
}

#[test]
fn maximum_width_sample_has_its_own_fixed_output_bound() {
    let mut c = clock(Some(u64::MAX - 1), Some(u64::MAX));
    c.frequency = Some(u64::MAX);
    let mut output = Vec::new();
    worker(
        &selected(Role::Unlock),
        &mut input(Role::Unlock),
        &mut output,
        &mut c,
        |_| {
            Err(ClientError::Rejected(ProtocolError::new(
                ErrorCode::ForbiddenNotElevatedAdmin,
                "PRIVATE",
            )))
        },
    )
    .unwrap();
    let text = String::from_utf8(output).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert!(text.lines().all(|line| line.len() < 512));
    assert!(!text.contains("PRIVATE"));
}
