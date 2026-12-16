use super::*;
use crate::diagnostics as d;
use crate::protocol::ServiceCheck;
use std::{cell::{Cell, RefCell}, collections::VecDeque, rc::Rc};

#[derive(Clone)]
struct TestClock(Rc<Cell<Instant>>);
impl Clock for TestClock {
    fn now(&self) -> Instant { self.0.get() }
    fn sleep(&self, duration: Duration) { self.0.set(self.now() + duration); }
}
struct Script {
    open: Option<ReadFailure>, hello: Option<ReadFailure>, response: Result<Response, ReadFailure>, ms: [u64; 3],
}
impl Script { fn response(response: Result<Response, ReadFailure>) -> Self { Self { open: None, hello: None, response, ms: [0; 3] } } }
#[derive(Debug, PartialEq, Eq)]
enum Event { Open(usize, Instant), Hello(usize), Request(usize, PassiveRequest), Drop(usize) }
struct Factory { scripts: VecDeque<Script>, log: Rc<RefCell<Vec<Event>>>, clock: TestClock, count: usize }
struct Connection { id: usize, script: Script, log: Rc<RefCell<Vec<Event>>>, clock: TestClock }
impl Drop for Connection { fn drop(&mut self) { self.log.borrow_mut().push(Event::Drop(self.id)); } }
impl PassiveConnection for Connection {
    fn hello(&mut self, _: &str) -> Result<(), ReadFailure> {
        self.log.borrow_mut().push(Event::Hello(self.id)); self.clock.sleep(Duration::from_millis(self.script.ms[1]));
        self.script.hello.map_or(Ok(()), Err)
    }
    fn request(&mut self, request: PassiveRequest) -> Result<Response, ReadFailure> {
        self.log.borrow_mut().push(Event::Request(self.id, request)); self.clock.sleep(Duration::from_millis(self.script.ms[2]));
        self.script.response.clone()
    }
}
impl PassiveFactory for Factory {
    type Connection = Connection;
    fn open(&mut self, deadline: Instant) -> Result<Connection, ReadFailure> {
        let id = self.count; self.count += 1; self.log.borrow_mut().push(Event::Open(id, deadline));
        let script = self.scripts.pop_front().expect("unexpected extra connection");
        self.clock.sleep(Duration::from_millis(script.ms[0]));
        if let Some(error) = script.open { return Err(error); }
        Ok(Connection { id, script, log: self.log.clone(), clock: self.clock.clone() })
    }
}
fn fixture(scripts: Vec<Script>) -> Factory {
    Factory { scripts: scripts.into(), log: Default::default(), clock: TestClock(Rc::new(Cell::new(Instant::now()))), count: 0 }
}
fn status() -> Response {
    Response::Status { status: StatusReport { check_url_present: None, session: SessionState::Idle, guard: None, guard_error: Some("SENSITIVE_HOST_KEY_PATH".into()), audit_degraded: false, ui: UiState::Unprotected, revision: 4 } }
}
fn report() -> d::DiagnosticReport {
    d::DiagnosticReport { service: ServiceCheck::Ok, stamp: Some(d::SnapshotStamp { instance: d::InstanceId::from_bytes([9; 16]), generation: 1 }), freshness: d::Freshness::Current,
        guard: d::GuardObservation::Blocking, session: d::DiagnosticSession::Active, cleanup_pending: false, process: d::ProcessObservation::Running,
        tun: d::TunEvidence::RecordedReady, dns: d::DnsEvidence::RecordedApplied, last_failure: None }
}
fn run(factory: &mut Factory) -> DiagnosticRead { diagnose_with(factory, &factory.clock.clone(), "fixture") }

#[test]
fn detailed_success_uses_one_connection_and_drops_it() {
    let mut f = fixture(vec![Script::response(Ok(Response::Diagnosed { report: report() }))]);
    let start = f.clock.now();
    assert!(matches!(run(&mut f), DiagnosticRead::Detailed(_)));
    assert_eq!(*f.log.borrow(), [Event::Open(0, start + LOCAL_BUDGET), Event::Hello(0), Event::Request(0, PassiveRequest::Diagnose), Event::Drop(0)]);
}

#[test]
fn only_diagnose_explicit_unsupported_gets_that_label_and_fallback_is_fresh() {
    for failure in [ReadFailure::Rejected(ErrorCode::Unsupported), ReadFailure::Rejected(ErrorCode::BadRequest), timeout(FailureStage::Read), protocol(), ReadFailure::Transport(ClientFailure { stage: FailureStage::Read, kind: FailureKind::Unreachable, outcome_unknown: false })] {
        let mut f = fixture(vec![Script::response(Err(failure)), Script::response(Ok(status()))]);
        let read = run(&mut f);
        let DiagnosticRead::Fallback { compatibility, status, .. } = &read else { panic!() };
        assert_eq!(*compatibility, if failure == ReadFailure::Rejected(ErrorCode::Unsupported) { Compatibility::ExplicitUnsupported } else { Compatibility::Unconfirmed });
        assert_eq!(status.as_ref().unwrap().guard, d::GuardObservation::Unreadable);
        assert!(!format!("{read:?}").contains("SENSITIVE"));
        let log = f.log.borrow();
        assert!(matches!(&log[..], [Event::Open(0, _), Event::Hello(0), Event::Request(0, PassiveRequest::Diagnose), Event::Drop(0), Event::Open(1, _), Event::Hello(1), Event::Request(1, PassiveRequest::Status), Event::Drop(1)]));
    }
}

#[test]
fn hello_unsupported_is_unconfirmed_and_status_requires_its_own_successful_hello() {
    let mut first = Script::response(Ok(status())); first.hello = Some(ReadFailure::Rejected(ErrorCode::Unsupported));
    let mut second = Script::response(Ok(status())); second.hello = Some(protocol());
    let mut f = fixture(vec![first, second]);
    assert!(matches!(run(&mut f), DiagnosticRead::Fallback { compatibility: Compatibility::Unconfirmed, status: Err(_), .. }));
    assert!(!f.log.borrow().iter().any(|e| matches!(e, Event::Request(..))));
}

#[test]
fn open_failure_never_issues_hello_or_request_on_failed_connection() {
    let mut first = Script::response(Ok(status())); first.open = Some(timeout(FailureStage::Open));
    let mut f = fixture(vec![first, Script::response(Ok(status()))]);
    assert!(matches!(run(&mut f), DiagnosticRead::Fallback { status: Ok(_), .. }));
    assert!(!f.log.borrow().iter().any(|e| matches!(e, Event::Hello(0) | Event::Request(0, _))));
}

#[test]
fn open_hello_and_request_share_deadline_and_fallback_cannot_extend_total() {
    let mut first = Script::response(Err(protocol())); first.ms = [600, 800, 700];
    let mut second = Script::response(Ok(status())); second.ms = [600, 800, 500];
    let mut f = fixture(vec![first, second]); let start = f.clock.now();
    let read = run(&mut f);
    assert!(matches!(read, DiagnosticRead::Fallback { status: Err(ReadFailure::Transport(ClientFailure { kind: FailureKind::Timeout, .. })), .. }));
    let deadlines: Vec<_> = f.log.borrow().iter().filter_map(|e| if let Event::Open(_, d) = e { Some(*d) } else { None }).collect();
    assert_eq!(deadlines, [start + LOCAL_BUDGET, start + DIAGNOSTIC_BUDGET]);
    assert_eq!(f.clock.now(), start + DIAGNOSTIC_BUDGET);
}

#[test]
fn expired_open_or_hello_cannot_start_a_new_request_or_reset_budget() {
    for stage in [0, 1] {
        let mut first = Script::response(Ok(status())); first.ms[stage] = 2000;
        let mut second = Script::response(Ok(status())); second.ms[0] = 2000;
        let mut f = fixture(vec![first, second]);
        assert!(matches!(run(&mut f), DiagnosticRead::Fallback { status: Err(_), .. }));
        assert!(!f.log.borrow().iter().any(|e| matches!(e, Event::Request(..))));
    }
    let mut first = Script::response(Ok(status())); first.ms[0] = 4000;
    let mut f = fixture(vec![first]); run(&mut f);
    assert_eq!(f.count, 1, "no open after aggregate expiry");
}

#[test]
fn unexpected_response_and_fallback_failure_are_fixed_and_not_unsupported() {
    let mut f = fixture(vec![Script::response(Ok(status())), Script::response(Err(protocol()))]);
    assert!(matches!(run(&mut f), DiagnosticRead::Fallback { compatibility: Compatibility::Unconfirmed, diagnostic_failure: ReadFailure::Transport(ClientFailure { stage: FailureStage::Decode, kind: FailureKind::Protocol, .. }), status: Err(_), .. }));
    let rejected = ClientError::Rejected(crate::protocol::ProtocolError { code: ErrorCode::BadRequest, message: "SENSITIVE_NODE_URL_UUID".into() });
    assert!(!format!("{:?}", ReadFailure::from(rejected)).contains("SENSITIVE"));
}

#[test]
fn late_errors_at_every_stage_are_timeout_not_explicit_unsupported() {
    for stage in 0..3 {
        let rejection = ReadFailure::Rejected(ErrorCode::Unsupported);
        let mut first = Script::response(Err(rejection));
        if stage == 0 { first.open = Some(rejection); }
        if stage == 1 { first.hello = Some(rejection); }
        first.ms[stage] = 2000;
        let mut f = fixture(vec![first, Script::response(Ok(status()))]);
        assert!(matches!(run(&mut f), DiagnosticRead::Fallback { compatibility: Compatibility::Unconfirmed,
            diagnostic_failure: ReadFailure::Transport(ClientFailure { kind: FailureKind::Timeout, .. }), status: Ok(_), .. }));
    }
}

#[test]
fn expired_transport_preserves_known_stage_and_clears_mutation_uncertainty() {
    for stage in [FailureStage::Open, FailureStage::Write, FailureStage::Read] {
        let failure = ReadFailure::Transport(ClientFailure { stage, kind: FailureKind::Timeout, outcome_unknown: true });
        let mut first = Script::response(Err(failure)); first.ms[2] = 2000;
        let mut f = fixture(vec![first, Script::response(Ok(status()))]);
        let DiagnosticRead::Fallback { compatibility, diagnostic_failure, .. } = run(&mut f) else { panic!() };
        assert_eq!(compatibility, Compatibility::Unconfirmed);
        assert_eq!(diagnostic_failure, timeout(stage));
    }
    // Open/hello late transport errors also preserve their original detail.
    for operation in [0, 1] {
        let failure = ReadFailure::Transport(ClientFailure { stage: FailureStage::Write, kind: FailureKind::Protocol, outcome_unknown: false });
        let mut first = Script::response(Ok(status())); first.ms[operation] = 2000;
        if operation == 0 { first.open = Some(failure); } else { first.hello = Some(failure); }
        let mut f = fixture(vec![first, Script::response(Ok(status()))]);
        assert!(matches!(run(&mut f), DiagnosticRead::Fallback { diagnostic_failure: ReadFailure::Transport(ClientFailure { stage: FailureStage::Write, kind: FailureKind::Timeout, outcome_unknown: false }), .. }));
    }
}

#[test]
fn startup_never_falls_back_after_open_hello_or_snapshot_failure() {
    for phase in 0..3 {
        let mut s = Script::response(Ok(status()));
        if phase == 0 { s.open = Some(protocol()); }
        if phase == 1 { s.hello = Some(protocol()); }
        let mut f = fixture(vec![s]);
        let clock = f.clock.clone();
        let deadline = clock.now() + Duration::from_millis(75);
        assert!(startup_exchange(&mut f, &clock, "fixture", deadline).is_err());
        assert_eq!(f.count, 1);
        assert_eq!(f.log.borrow()[0], Event::Open(0, deadline));
        assert_eq!(f.log.borrow().iter().any(|e| matches!(e, Event::Request(..))), phase == 2);
    }
}

#[test]
fn startup_rejects_late_snapshot_and_redacts_timely_snapshot() {
    for ms in [74, 75] {
        let mut s = Script::response(Ok(snapshot_reply()));
        s.ms = [10, 10, ms - 20];
        let mut f = fixture(vec![s]);
        let clock = f.clock.clone();
        let deadline = clock.now() + Duration::from_millis(75);
        let result = startup_exchange(&mut f, &clock, "fixture", deadline);
        if ms == 75 {
            assert_eq!(result.unwrap_err(), timeout(FailureStage::Read));
        } else {
            assert!(!format!("{:?}", result.unwrap()).contains("SENSITIVE"));
        }
        assert_eq!(f.count, 1);
    }
}

fn run_snapshot(f: &mut Factory) -> SnapshotRead { let clock=f.clock.clone(); snapshot_with(f,&clock,"fixture") }
fn snapshot_reply() -> Response {
    let Response::Status { status } = status() else { unreachable!() };
    Response::Snapshot { diagnostic: report(), status }
}
#[test]
fn snapshot_success_one_exchange_and_sanitized_both_views() {
    let mut f = fixture(vec![Script::response(Ok(snapshot_reply()))]);
    let read = run_snapshot(&mut f);
    assert!(matches!(read.diagnostic, DiagnosticRead::Detailed(_)));
    assert!(read.status.is_some()); assert!(read.snapshot_failure.is_none());
    assert!(!format!("{read:?}").contains("SENSITIVE"));
    assert!(matches!(&f.log.borrow()[..], [Event::Open(0, _), Event::Hello(0), Event::Request(0, PassiveRequest::ReadSnapshot), Event::Drop(0)]));
}
#[test]
fn snapshot_stateless_fallback_preserves_failure_and_only_legacy_unsupported_label() {
    for failure in [ReadFailure::Rejected(ErrorCode::BadRequest), ReadFailure::Rejected(ErrorCode::Unsupported), timeout(FailureStage::Read), protocol()] {
        let mut f = fixture(vec![Script::response(Err(failure)), Script::response(Err(ReadFailure::Rejected(ErrorCode::BadRequest))), Script::response(Ok(status()))]);
        let read = run_snapshot(&mut f);
        assert_eq!(read.snapshot_failure, Some(failure)); assert!(read.status.is_none());
        assert!(matches!(read.diagnostic, DiagnosticRead::Fallback { compatibility: Compatibility::Unconfirmed, status: Ok(_), .. }));
        assert_eq!(f.count, 3);
        // No capability latch: the same factory's next poll tries combined again.
        f.scripts.push_back(Script::response(Ok(snapshot_reply())));
        assert!(run_snapshot(&mut f).status.is_some());
    }
}
#[test]
fn snapshot_fallback_never_extends_original_diagnostic_total() {
    let mut first = Script::response(Err(ReadFailure::Rejected(ErrorCode::BadRequest))); first.ms=[500,500,999];
    let mut legacy = Script::response(Ok(Response::Diagnosed { report:report() })); legacy.ms=[500,500,1001];
    let mut f=fixture(vec![first,legacy]); let began=f.clock.now();
    let read=run_snapshot(&mut f);
    assert!(matches!(read.diagnostic,DiagnosticRead::Fallback {status:Err(_),..}));
    let opens:Vec<_>=f.log.borrow().iter().filter_map(|e|if let Event::Open(_,deadline)=e{Some(*deadline)}else{None}).collect();
    assert_eq!(opens,[began+LOCAL_BUDGET,began+DIAGNOSTIC_BUDGET-Duration::from_millis(1)]);
    assert_eq!(f.count,2); // Exhausted fallback cannot open a third connection.
}
#[test]
fn snapshot_hello_failure_does_not_issue_combined_and_wrong_reply_is_not_capability() {
    let mut first=Script::response(Ok(snapshot_reply())); first.hello=Some(ReadFailure::Rejected(ErrorCode::Unsupported));
    for script in [first,Script::response(Ok(status()))] {
        let mut f=fixture(vec![script,Script::response(Ok(Response::Diagnosed{report:report()}))]);
        let read=run_snapshot(&mut f);
        assert!(read.status.is_none()); assert!(read.snapshot_failure.is_some());
        assert!(matches!(read.diagnostic,DiagnosticRead::Detailed(_)));
        if f.log.borrow().iter().any(|e|matches!(e,Event::Request(0,_))){assert_eq!(read.snapshot_failure,Some(protocol()));}
    }
}
