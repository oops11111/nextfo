//! Pure contract only: no process, pipe, GUI, service or live entry is run.
#[path = "../examples/support/overlap_measurement.rs"]
pub mod measurement;

use measurement::*;
use nextfo_service::client::{ClientError, ClientFailure, FailureKind, FailureStage};
use nextfo_service::protocol::{
    ErrorCode, ProtocolError, Response, SessionState, StatusReport, UiState,
};

fn sample(round: usize, start: u64, end: u64) -> Sample {
    Sample {
        round,
        start,
        end,
        class: Class {
            outcome: Outcome::Ok,
            stage: "none",
            kind: "none",
            code: "none",
            unknown: false,
        },
    }
}

#[test]
fn default_and_invalid_arguments_do_not_select_live_work() {
    for args in [
        vec![],
        vec!["--help"],
        vec!["--run-live-status-baseline", "extra"],
        vec!["--live-status-worker", "A", "bad"],
        vec![
            "--live-status-worker",
            "other",
            "11111111111111111111111111111111",
        ],
    ] {
        assert_eq!(
            mode(&args.into_iter().map(str::to_owned).collect::<Vec<_>>()),
            Mode::Usage
        );
    }
    assert_eq!(mode(&["--run-live-status-baseline".into()]), Mode::Parent);
}

#[test]
fn strict_intersections_preserve_touching_and_cross_process_uncertainty() {
    let a = [
        sample(0, 10, 20),
        sample(1, 30, 40),
        sample(2, 50, 60),
        sample(3, 70, 80),
    ];
    let b = [
        sample(0, 15, 25),
        sample(1, 40, 45),
        sample(2, 59, 65),
        sample(3, 81, 90),
    ];
    let overlap = analyze(&a, &b).unwrap();
    assert_eq!(overlap.paired, 4);
    assert_eq!(overlap.strict, 2);
    assert_eq!(overlap.ambiguous, 1);
    assert_eq!(overlap.certified_ticks, [5]);
}

#[test]
fn duplicate_missing_reversed_and_nonmonotonic_rounds_are_rejected() {
    let a = [sample(0, 10, 20), sample(1, 40, 50)];
    assert!(analyze(&a, &a[..1]).is_err());
    for bad in [
        [sample(0, 10, 20), sample(0, 40, 50)],
        [sample(0, 10, 20), sample(2, 40, 50)],
        [sample(0, 20, 10), sample(1, 40, 50)],
        [sample(0, 10, 20), sample(1, 19, 30)],
    ] {
        assert!(analyze(&a, &bad).is_err());
    }
}

#[test]
fn cooldown_checks_actual_request_gaps_and_ceil_frequency() {
    assert!(cooldown_valid(
        &[sample(0, 1, 10), sample(1, 111, 120)],
        1001
    ));
    assert!(!cooldown_valid(
        &[sample(0, 1, 10), sample(1, 110, 120)],
        1001
    ));
    assert!(!cooldown_valid(&[sample(0, 1, 10), sample(1, 9, 20)], 1000));
    assert!(!cooldown_valid(&[], 0));
}

#[test]
fn classification_keeps_fixed_stages_kinds_and_unknown() {
    for (kind, outcome) in [
        (FailureKind::Busy, Outcome::Busy),
        (FailureKind::Unreachable, Outcome::Unreachable),
        (FailureKind::Timeout, Outcome::Timeout),
        (FailureKind::Protocol, Outcome::Protocol),
    ] {
        let result = Err(ClientError::Failed(ClientFailure {
            stage: FailureStage::Write,
            kind,
            outcome_unknown: false,
        }));
        let classified = classify(&result);
        assert_eq!(classified.outcome, outcome);
        assert_eq!(classified.stage, "write");
    }
    let result = Err(ClientError::Failed(ClientFailure {
        stage: FailureStage::Read,
        kind: FailureKind::Timeout,
        outcome_unknown: true,
    }));
    assert_eq!(classify(&result).outcome, Outcome::Unknown);
}

#[test]
fn response_and_rejection_private_strings_never_enter_sample_output() {
    let result = Ok(Response::Status {
        status: StatusReport {
            check_url_present: None,
            session: SessionState::Idle,
            guard: None,
            guard_error: Some("SENSITIVE_RAW_STATUS".into()),
            audit_degraded: false,
            ui: UiState::Unprotected,
            revision: 1,
        },
    });
    let line = sample_line(
        Role::A,
        Sample {
            class: classify(&result),
            ..sample(0, 10, 20)
        },
    );
    assert!(!line.contains("SENSITIVE"));
    let rejected = Err(ClientError::Rejected(ProtocolError {
        code: ErrorCode::Failed,
        message: "SENSITIVE_RAW_REJECTION".into(),
    }));
    let c = classify(&rejected);
    assert_eq!(c.outcome, Outcome::Rejected);
    assert!(!sample_line(
        Role::B,
        Sample {
            class: c,
            ..sample(0, 10, 20)
        }
    )
    .contains("SENSITIVE"));
}

#[test]
fn fixed_wire_rejects_unknown_fields_duplicates_and_extra_payload() {
    let s = sample(99, 10, 20);
    assert_eq!(
        parse_wire(&sample_line(Role::A, s)),
        Some(Wire::Sample(Role::A, s))
    );
    for bad in [
        "READY 1 A 0",
        "READY 1 A 10 extra",
        "READY 2 A 10",
        "DONE 1 other",
        "SAMPLE 1 A 100 10 20 ok none none none 0",
        "SAMPLE 1 A 0 20 10 ok none none none 0",
        "SAMPLE 1 A 0 10 20 ok write protocol none 0",
        "SAMPLE 1 A 0 10 20 ok none none none 1",
        "SAMPLE 1 A 0 10 20 sensitive none none none 0",
    ] {
        assert_eq!(parse_wire(bad), None);
    }
}

#[test]
fn bounded_lines_reject_partial_overlong_non_utf8_and_handle_crlf() {
    assert_eq!(
        bounded_line(&mut std::io::Cursor::new(b"READY 1 A 10\r\n"))
            .unwrap()
            .as_deref(),
        Some("READY 1 A 10")
    );
    assert!(bounded_line(&mut std::io::Cursor::new(b"partial")).is_err());
    assert!(bounded_line(&mut std::io::Cursor::new(vec![b'x'; LINE_LIMIT + 1])).is_err());
    assert!(bounded_line(&mut std::io::Cursor::new(vec![255, b'\n'])).is_err());
    assert_eq!(bounded_line(&mut std::io::Cursor::new(b"")).unwrap(), None);
}

#[test]
fn distribution_is_derived_after_integer_interval_comparison() {
    assert_eq!(micros(1, 10_000_000), Some(0));
    assert_eq!(micros(10, 0), None);
    assert_eq!(distribution(&mut [3, 1, 2]), Some((2, 3, 3)));
    assert_eq!(distribution(&mut []), None);
}

#[test]
fn malformed_tail_after_done_stays_failed_when_notification_is_lost() {
    let mut prefix = b"READY 1 A 1000\n".to_vec();
    for round in 0..ROUNDS {
        prefix.extend_from_slice(
            sample_line(
                Role::A,
                sample(round, round as u64 * 200, round as u64 * 200 + 10),
            )
            .as_bytes(),
        );
        prefix.push(b'\n');
        if round + 1 != ROUNDS {
            prefix.extend_from_slice(b"READY 1 A 1000\n");
        }
    }
    prefix.extend_from_slice(b"DONE 1 A\n");
    for tail in [&[255, b'\n'][..], &b"partial-eof"[..]] {
        let mut bytes = prefix.clone();
        bytes.extend_from_slice(tail);
        let mut frames = 0;
        let mut done = false;
        let report = read_worker_output(std::io::Cursor::new(bytes), |wire| match wire {
            Some(w) => {
                frames += 1;
                done |= matches!(w, Wire::Done(Role::A));
                true
            }
            None => {
                assert!(done);
                false
            } // finish already dropped its receiver
        });
        assert_eq!(frames, 2 * ROUNDS + 1);
        assert_eq!(report.bytes, 0); // the invalid tail was already consumed
        assert!(report.failed);
    }
}
