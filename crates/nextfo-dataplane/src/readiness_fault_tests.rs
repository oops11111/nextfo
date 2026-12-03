// Runs the production readiness functions with a virtual clock and fake Runner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReadyEvent { PartialThenReady, PartialOnly, ProbeOverruns, ExitBeforeProbe, ExitAfterProbe, StopBeforeNextProbe, LateLuid }
struct TimedReadiness<'a> {
    clock: &'a crate::test_clock::TestClock,
    outputs: Mutex<VecDeque<Output>>,
    cost: Duration,
    calls: Mutex<usize>,
    deadlines: Mutex<Vec<std::time::Instant>>,
}
impl Runner for TimedReadiness<'_> {
    fn run(&self, _: &str, _: &[&str]) -> std::io::Result<Output> {
        *self.calls.lock().unwrap() += 1;
        self.deadlines.lock().unwrap().push(crate::windows_helper::current_context().deadline());
        self.clock.advance(self.cost);
        Ok(self.outputs.lock().unwrap().pop_front().unwrap_or_else(|| out(0, &readiness(true, false, true, false), b"")))
    }
}
fn require_ready(event: ReadyEvent, invariant: &'static str, actual: bool) {
    assert!(actual, "event={event:?} invariant={invariant} expected=Pass actual=Fail");
}
#[test]
fn fixed_fault_readiness_sequences_charge_probe_time_and_never_accept_partial_or_dead_child() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use nextfo_core::operation::OperationContext;
    for event in [ReadyEvent::PartialThenReady, ReadyEvent::PartialOnly, ReadyEvent::ProbeOverruns, ReadyEvent::ExitBeforeProbe, ReadyEvent::ExitAfterProbe, ReadyEvent::StopBeforeNextProbe] {
        let clock = crate::test_clock::TestClock::default();
        let cancelled = Arc::new(AtomicBool::new(false)); let flag = cancelled.clone();
        let _scope = crate::windows_helper::enter_context(OperationContext::setup(Arc::new(move || flag.load(Ordering::SeqCst))));
        let first_ready = event == ReadyEvent::ExitAfterProbe;
        let outputs = [out(0, &readiness(true, first_ready, true, first_ready), b""), out(0, &readiness(true, event != ReadyEvent::PartialOnly, true, event != ReadyEvent::PartialOnly), b"")];
        let runner = TimedReadiness { clock: &clock, outputs: Mutex::new(outputs.into()), cost: Duration::from_millis(if event == ReadyEvent::ProbeOverruns { 31 } else { 20 }), calls: Mutex::new(0), deadlines: Mutex::new(Vec::new()) };
        let start = clock.now(); let mut alive = 0;
        let result = wait_tun_ready_with(&runner, Duration::from_millis(60), Duration::from_millis(10), &clock, &mut || {
            alive += 1;
            if event == ReadyEvent::ExitBeforeProbe || (event == ReadyEvent::ExitAfterProbe && alive == 2) { return Err("fixed child exit".into()); }
            if event == ReadyEvent::StopBeforeNextProbe && alive == 2 { cancelled.store(true, Ordering::SeqCst); }
            Ok(())
        });
        let calls = *runner.calls.lock().unwrap();
        require_ready(event, "only-fully-ready-live-child-succeeds", result.is_ok() == (event == ReadyEvent::PartialThenReady));
        require_ready(event, "expected-probe-admission", calls == match event { ReadyEvent::ExitBeforeProbe => 0, ReadyEvent::ExitAfterProbe | ReadyEvent::StopBeforeNextProbe => 1, _ => 2 });
        require_ready(event, "stage-deadline-never-renewed", runner.deadlines.lock().unwrap().windows(2).all(|pair| pair[0] == pair[1]));
        if event == ReadyEvent::PartialThenReady { require_ready(event, "probe-time-included", clock.now().duration_since(start) == Duration::from_millis(50)); }
        if event == ReadyEvent::PartialOnly { require_ready(event, "absolute-timeout-not-poll-count", clock.now().duration_since(start) == Duration::from_millis(60)); }
        if event == ReadyEvent::ProbeOverruns { require_ready(event, "late-ready-cannot-succeed", clock.now().duration_since(start) == Duration::from_millis(72)); }
    }
}
#[test]
fn fixed_fault_luid_late_appearance_counts_helper_cost_inside_the_same_stage() {
    let clock = crate::test_clock::TestClock::default();
    let runner = TimedReadiness { clock: &clock, outputs: Mutex::new([out(1, b"", b""), out(1, b"", b""), out(0, br#"{"count":1,"luid":"7","up":true}"#, b"")].into()), cost: Duration::from_millis(20), calls: Mutex::new(0), deadlines: Mutex::new(Vec::new()) };
    let start = clock.now();
    let result = tun_adapter_luid_with(&runner, crate::clashrs_config::TUN_ADAPTER_NAME, Duration::from_millis(100), Duration::from_millis(10), &clock);
    require_ready(ReadyEvent::LateLuid, "late-adapter-is-admitted-before-deadline", result == Ok(7));
    require_ready(ReadyEvent::LateLuid, "helper-and-pause-time-included", clock.now().duration_since(start) == Duration::from_millis(80));
    require_ready(ReadyEvent::LateLuid, "exact-helper-count", *runner.calls.lock().unwrap() == 3);
    require_ready(ReadyEvent::LateLuid, "one-absolute-deadline", runner.deadlines.lock().unwrap().windows(2).all(|pair| pair[0] == pair[1]));
}

#[test]
fn readiness_timeout_evidence_reports_partial_and_late_snapshots_without_accepting_them() {
    for (cost, expected_probes, expected_late, expected_elapsed) in [
        (20, 2, false, 60),
        (70, 1, true, 70),
    ] {
        let clock = crate::test_clock::TestClock::default();
        let all_ready = expected_late;
        let runner = TimedReadiness {
            clock: &clock,
            outputs: Mutex::new([out(0, &readiness(true, all_ready, true, all_ready), b"PRIVATE_STDERR_SENTINEL")].into()),
            cost: Duration::from_millis(cost),
            calls: Mutex::new(0),
            deadlines: Mutex::new(Vec::new()),
        };
        let result = wait_tun_ready_with(
            &runner, Duration::from_millis(60), Duration::from_millis(10), &clock, &mut || Ok(()),
        );
        let failure = result.unwrap_err();
        let text = failure.to_string();
        assert!(text.contains("Nextfo TUN readiness timeout;"));
        assert!(text.contains(&format!("probes={expected_probes}; elapsed_ms={expected_elapsed};")));
        assert!(text.contains(&format!("helper=snapshot; late={expected_late}; up=true; address={all_ready}; lower_route=true; upper_route={all_ready}")));
        assert!(!format!("{failure:?}").contains("PRIVATE_STDERR_SENTINEL"));
        assert_eq!(*runner.calls.lock().unwrap(), expected_probes);
    }
}

#[test]
fn readiness_timeout_evidence_categorizes_untrusted_helper_results_without_echoing_them() {
    use std::io;
    struct Untrusted<'a> { clock: &'a crate::test_clock::TestClock, kind: u8 }
    impl Runner for Untrusted<'_> {
        fn run(&self, _: &str, _: &[&str]) -> io::Result<Output> {
            self.clock.advance(Duration::from_millis(70));
            match self.kind {
                0 => Ok(out(7, b"PRIVATE_STDOUT_SENTINEL", b"PRIVATE_STDERR_SENTINEL")),
                1 => Ok(out(0, b"PRIVATE_STDOUT_SENTINEL", b"PRIVATE_STDERR_SENTINEL")),
                2 => Err(io::Error::new(io::ErrorKind::TimedOut, "PRIVATE_ERROR_SENTINEL")),
                _ => Err(io::Error::other("PRIVATE_ERROR_SENTINEL")),
            }
        }
    }
    for (kind, label) in [(0, "exit_failure"), (1, "invalid_output"), (2, "timeout"), (3, "io_failure")] {
        let clock = crate::test_clock::TestClock::default();
        let failure = wait_tun_ready_with(
            &Untrusted { clock: &clock, kind }, Duration::from_millis(60), Duration::from_millis(10), &clock, &mut || Ok(()),
        ).unwrap_err();
        let text = failure.to_string();
        assert!(text.contains(&format!("helper={label}; late=true; up=unknown; address=unknown; lower_route=unknown; upper_route=unknown")));
        assert!(!text.contains("PRIVATE"));
        assert!(!format!("{failure:?}").contains("PRIVATE"));
    }
    // A newer failed probe must clear the previous valid partial snapshot.
    let clock = crate::test_clock::TestClock::default();
    let runner = TimedReadiness {
        clock: &clock,
        outputs: Mutex::new([
            out(0, &readiness(true, false, true, false), b""),
            out(0, b"PRIVATE_INVALID_OUTPUT", b"PRIVATE_STDERR_SENTINEL"),
        ].into()),
        cost: Duration::from_millis(20),
        calls: Mutex::new(0),
        deadlines: Mutex::new(Vec::new()),
    };
    let failure = wait_tun_ready_with(&runner, Duration::from_millis(60), Duration::from_millis(10), &clock, &mut || Ok(())).unwrap_err();
    let text = failure.to_string();
    assert!(text.contains("probes=2; elapsed_ms=60; helper=invalid_output; late=false; up=unknown; address=unknown; lower_route=unknown; upper_route=unknown"));
    assert!(!format!("{failure:?}").contains("PRIVATE"));
}

#[test]
fn readiness_evidence_distinguishes_cancelled_from_late_and_unissued_probes() {
    use nextfo_core::operation::OperationContext;
    use std::sync::atomic::{AtomicBool, Ordering};
    let cancelled = Arc::new(AtomicBool::new(true)); let flag = cancelled.clone();
    let _scope = crate::windows_helper::enter_context(OperationContext::setup(Arc::new(move || flag.load(Ordering::SeqCst))));
    let clock = crate::test_clock::TestClock::default(); let runner = FakeRunner::default();
    let failure = wait_tun_ready_with(&runner, Duration::from_millis(60), Duration::from_millis(10), &clock, &mut || Ok(())).unwrap_err();
    assert!(failure.to_string().contains("readiness cancelled; probes=0; elapsed_ms=0; helper=not_run; late=false; up=unknown"));
    assert!(runner.calls().is_empty());
    cancelled.store(false, Ordering::SeqCst);
    let timed = TimedReadiness { clock: &clock, outputs: Mutex::new([out(0, &readiness(true, true, true, true), b"")].into()), cost: Duration::from_millis(20), calls: Mutex::new(0), deadlines: Mutex::new(Vec::new()) };
    let mut checks = 0;
    let failure = wait_tun_ready_with(&timed, Duration::from_millis(60), Duration::from_millis(10), &clock, &mut || { checks += 1; if checks == 2 { cancelled.store(true, Ordering::SeqCst); } Ok(()) }).unwrap_err();
    assert!(failure.to_string().contains("readiness cancelled; probes=1; elapsed_ms=20; helper=snapshot; late=false; up=true"));
}

#[test]
fn readiness_history_keeps_recorded_partial_separate_from_latest_failure() {
    let clock = crate::test_clock::TestClock::default();
    let runner = TimedReadiness {
        clock: &clock,
        outputs: Mutex::new([
            out(0, &readiness(true, false, true, false), b""),
            out(0, b"PRIVATE_INVALID_OUTPUT", b"PRIVATE_STDERR"),
        ].into()),
        cost: Duration::from_millis(20),
        calls: Mutex::new(0),
        deadlines: Mutex::new(Vec::new()),
    };
    let failure = wait_tun_ready_with(&runner, Duration::from_millis(60), Duration::from_millis(10), &clock, &mut || Ok(())).unwrap_err();
    let text = failure.to_string();
    assert!(text.contains("helper=invalid_output; late=false; up=unknown; address=unknown; lower_route=unknown; upper_route=unknown; evidence_version=2"));
    assert!(text.contains("count_snapshot=1; count_exit_failure=0; count_invalid_output=1; count_timeout=0; count_cancelled=0; count_io_failure=0"));
    assert!(text.contains("recorded=recorded; recorded_probe=1; recorded_elapsed_ms=20; recorded_age_ms=40; recorded_late=false; recorded_up=true; recorded_address=false; recorded_lower_route=true; recorded_upper_route=false"));
    assert!(!format!("{failure:?}").contains("PRIVATE"));
}
#[test]
fn readiness_history_all_invalid_has_no_recorded_snapshot_and_late_ready_is_rejected() {
    for (late, cost) in [(false, 20), (true, 70)] {
        let clock = crate::test_clock::TestClock::default();
        let bytes = if late { readiness(true, true, true, true) } else { b"PRIVATE_INVALID_OUTPUT".to_vec() };
        let runner = TimedReadiness { clock: &clock, outputs: Mutex::new([out(0, &bytes, b"PRIVATE_STDERR"), out(0, &bytes, b"")].into()), cost: Duration::from_millis(cost), calls: Mutex::new(0), deadlines: Mutex::new(Vec::new()) };
        let failure = wait_tun_ready_with(&runner, Duration::from_millis(60), Duration::from_millis(10), &clock, &mut || Ok(())).unwrap_err();
        let text = failure.to_string();
        if late {
            assert!(text.contains("count_snapshot=1;"));
            assert!(text.contains("recorded=recorded; recorded_probe=1; recorded_elapsed_ms=70; recorded_age_ms=0; recorded_late=true; recorded_up=true; recorded_address=true"));
        } else {
            assert!(text.contains("count_snapshot=0; count_exit_failure=0; count_invalid_output=2;"));
            assert!(text.contains("recorded=none; recorded_probe=unknown; recorded_elapsed_ms=unknown; recorded_age_ms=unknown; recorded_late=unknown; recorded_up=unknown"));
        }
        assert!(!text.contains("PRIVATE"));
    }
}
#[test]
fn readiness_history_cancelled_helper_has_own_count_and_recorded_cannot_authorize_ready() {
    let mut progress = ReadinessProgress::default();
    progress.begin_probe();
    progress.observe(&Ok(out(0, &readiness(true, true, true, true), b"")), false, Duration::from_millis(10));
    assert!(progress.current_ready());
    progress.begin_probe();
    progress.observe(&Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "PRIVATE_CANCEL_SENTINEL")), false, Duration::from_millis(20));
    assert!(!progress.current_ready());
    let failure = progress.failure(OperationFailure::Cancelled, Duration::from_millis(30));
    let text = failure.to_string();
    assert!(text.contains("readiness cancelled;"));
    assert!(text.contains("helper=cancelled; late=false; up=unknown;"));
    assert!(text.contains("count_cancelled=1;"));
    assert!(text.contains("recorded_probe=1; recorded_elapsed_ms=10; recorded_age_ms=20;"));
    assert!(!format!("{failure:?}").contains("PRIVATE"));
}
#[test]
fn readiness_history_counters_saturate_and_fixed_format_remains_bounded() {
    let mut progress = ReadinessProgress { probes: u32::MAX, counts: [u32::MAX; 6], ..Default::default() };
    progress.begin_probe();
    for result in [
        Ok(out(0, &readiness(true, false, false, false), b"")),
        Ok(out(1, b"PRIVATE", b"PRIVATE")),
        Ok(out(0, b"PRIVATE", b"PRIVATE")),
        Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "PRIVATE")),
        Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "PRIVATE")),
        Err(std::io::Error::other("PRIVATE")),
    ] {
        progress.observe(&result, true, Duration::MAX);
    }
    assert_eq!(progress.probes, u32::MAX);
    assert_eq!(progress.counts, [u32::MAX; 6]);
    assert!(!progress.current_ready());
    let failure = progress.failure(OperationFailure::Deadline, Duration::MAX);
    let text = failure.to_string();
    assert!(text.len() <= 1024);
    assert!(!text.contains("PRIVATE"));
}

// Candidate budget exercises the production readiness loop with virtual time.
#[test]
fn candidate_usable_tun_budget_accepts_sixteen_second_partial_then_ready() {
    let clock = crate::test_clock::TestClock::default();
    let _scope = crate::windows_helper::enter_context(nextfo_core::operation::OperationContext::setup(Arc::new(|| false)));
    let runner = TimedReadiness { clock: &clock, outputs: Mutex::new([out(0, &readiness(true, false, false, false), b""), out(0, &readiness(true, true, true, true), b"")].into()), cost: Duration::from_secs(8), calls: Mutex::new(0), deadlines: Mutex::new(Vec::new()) };
    let started = clock.now();
    assert!(wait_tun_ready_with(&runner, crate::clashrs_sidecar::WINDOWS_USABLE_TUN_READY_TIMEOUT, Duration::ZERO, &clock, &mut || Ok(())).is_ok());
    assert_eq!(clock.now().duration_since(started), Duration::from_secs(16));
    assert_eq!(*runner.calls.lock().unwrap(), 2);
}
#[test]
fn candidate_usable_tun_budget_rejects_partial_at_thirty_seconds() {
    let clock = crate::test_clock::TestClock::default();
    let _scope = crate::windows_helper::enter_context(nextfo_core::operation::OperationContext::setup(Arc::new(|| false)));
    let runner = TimedReadiness { clock: &clock, outputs: Mutex::new(VecDeque::new()), cost: Duration::from_secs(5), calls: Mutex::new(0), deadlines: Mutex::new(Vec::new()) };
    let started = clock.now();
    let error = wait_tun_ready_with(&runner, crate::clashrs_sidecar::WINDOWS_USABLE_TUN_READY_TIMEOUT, Duration::ZERO, &clock, &mut || Ok(())).unwrap_err();
    assert!(error.to_string().contains("readiness timeout"));
    assert_eq!(clock.now().duration_since(started), Duration::from_secs(30));
    assert_eq!(*runner.calls.lock().unwrap(), 6);
}
#[test]
fn candidate_usable_tun_budget_cannot_outlive_earlier_parent_deadline() {
    let clock = crate::test_clock::TestClock::default();
    let parent = nextfo_core::operation::OperationContext::with_budget(Duration::from_secs(15), Arc::new(|| false));
    let parent_deadline = parent.deadline();
    let _scope = crate::windows_helper::enter_context(parent);
    let runner = TimedReadiness { clock: &clock, outputs: Mutex::new([out(0, &readiness(false, false, false, false), b""), out(0, &readiness(true, true, true, true), b"")].into()), cost: Duration::from_secs(8), calls: Mutex::new(0), deadlines: Mutex::new(Vec::new()) };
    let error = wait_tun_ready_with(&runner, crate::clashrs_sidecar::WINDOWS_USABLE_TUN_READY_TIMEOUT, Duration::ZERO, &clock, &mut || Ok(())).unwrap_err();
    assert!(error.to_string().contains("readiness timeout"));
    assert!(runner.deadlines.lock().unwrap().iter().all(|d| *d == parent_deadline));
}
#[test]
fn candidate_usable_tun_budget_cancellation_rejects_ready_snapshot() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let clock = crate::test_clock::TestClock::default();
    let cancelled = Arc::new(AtomicBool::new(false)); let flag = cancelled.clone();
    let _scope = crate::windows_helper::enter_context(nextfo_core::operation::OperationContext::setup(Arc::new(move || flag.load(Ordering::SeqCst))));
    let runner = TimedReadiness { clock: &clock, outputs: Mutex::new([out(0, &readiness(true, true, true, true), b"")].into()), cost: Duration::from_secs(8), calls: Mutex::new(0), deadlines: Mutex::new(Vec::new()) };
    let mut checks = 0;
    let result = wait_tun_ready_with(&runner, crate::clashrs_sidecar::WINDOWS_USABLE_TUN_READY_TIMEOUT, Duration::ZERO, &clock, &mut || { checks += 1; if checks == 2 { cancelled.store(true, Ordering::SeqCst); } Ok(()) });
    assert!(result.unwrap_err().to_string().contains("readiness cancelled"));
    assert_eq!(*runner.calls.lock().unwrap(), 1);
}
#[test]
fn candidate_usable_tun_budget_child_exit_rejects_ready_snapshot() {
    let clock = crate::test_clock::TestClock::default();
    let _scope = crate::windows_helper::enter_context(nextfo_core::operation::OperationContext::setup(Arc::new(|| false)));
    let runner = TimedReadiness { clock: &clock, outputs: Mutex::new([out(0, &readiness(true, true, true, true), b"")].into()), cost: Duration::from_secs(8), calls: Mutex::new(0), deadlines: Mutex::new(Vec::new()) };
    let mut checks = 0;
    let result = wait_tun_ready_with(&runner, crate::clashrs_sidecar::WINDOWS_USABLE_TUN_READY_TIMEOUT, Duration::ZERO, &clock, &mut || { checks += 1; if checks == 2 { Err("fixed child exit".into()) } else { Ok(()) } });
    assert!(result.is_err());
    assert_eq!(*runner.calls.lock().unwrap(), 1);
}
