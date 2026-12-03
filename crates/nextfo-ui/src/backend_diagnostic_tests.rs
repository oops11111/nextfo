use crate::model::tests::{diagnostic, stamp};
use nextfo_service::diagnostics as d;

fn check_reply() -> Response {
    Response::Check { report: CheckReport { service: ServiceCheck::Ok, session: SessionState::Connected, guard: GuardCheck::Blocking,
        first_hop: FirstHopCheck::Pinned, egress: EgressCheck::MatchesLanding, egress_country: nextfo_service::protocol::CountryCode::parse("NL") } }
}

fn report_for(
    egress: EgressCheck,
    country: Option<nextfo_service::protocol::CountryCode>,
) -> CheckReport {
    CheckReport {
        service: ServiceCheck::Ok,
        guard: GuardCheck::Blocking,
        session: SessionState::Connected,
        first_hop: FirstHopCheck::Pinned,
        egress,
        egress_country: country,
    }
}

#[test]
fn preflight_rejects_every_missing_proof_without_issuing_active_check() {
    for mode in 0..9 {
        let mut read = diagnostic(1, 1);
        if let DiagnosticRead::Detailed(ref mut r) = read {
            match mode { 0 => r.freshness = d::Freshness::Stale, 1 => r.freshness = d::Freshness::IdentityUnavailable,
                2 => r.freshness = d::Freshness::ObservationUnavailable, 3 => r.stamp = None, 4 => r.session = d::DiagnosticSession::Idle,
                5 => r.cleanup_pending = true, 6 => r.guard = d::GuardObservation::Clean, 7 => r.process = d::ProcessObservation::Unknown, _ => {} }
        }
        if mode == 8 { read = unavailable_diagnostic(); }
        let mut fake = FakeBackend::default(); fake.diagnostics.push_back(read);
        assert_eq!(run_command(&mut fake, Command::Check, None), Outcome::Failed(Command::Check, Failure::StateUnconfirmed));
        assert!(fake.seen.is_empty());
    }
}

#[test]
fn postflight_same_stamp_and_full_gate_required_before_country_is_returned() {
    for mode in 0..8 {
        let mut after = diagnostic(1, 1);
        if let DiagnosticRead::Detailed(ref mut r) = after {
            match mode { 0 => r.stamp = Some(stamp(1, 2)), 1 => r.stamp = Some(stamp(2, 1)), 2 => r.freshness = d::Freshness::Stale,
                3 => r.guard = d::GuardObservation::Unreadable, 4 => r.process = d::ProcessObservation::Exited,
                5 => r.session = d::DiagnosticSession::CleanupPending, 6 => r.cleanup_pending = true, _ => {} }
        }
        if mode == 7 { after = unavailable_diagnostic(); }
        let mut fake = FakeBackend::default(); fake.diagnostics.extend([diagnostic(1, 1), after.clone()]); fake.replies.push_back(Ok(check_reply()));
        let mut observed = None;
        let result = run_command_observed(&mut fake, Command::Check, None, &mut |read| { observed = Some(read); true });
        assert_eq!(result, Outcome::Failed(Command::Check, Failure::StateUnconfirmed));
        assert_eq!(observed, Some(after));
        assert_eq!(fake.seen, [Request::Check { egress: true }]);
    }
}

#[test]
fn worker_publishes_after_proof_before_checked_with_matching_ticket() {
    struct Check { sender: mpsc::Sender<Ticketed<Job>>, calls: Vec<&'static str> }
    impl Backend for Check {
        fn diagnose(&mut self) -> DiagnosticRead { self.calls.push("diagnose"); diagnostic(1, 2) }
        fn call(&mut self, request: Request) -> Result<Response, Failure> {
            assert_eq!(request, Request::Check { egress: true }); self.calls.push("check");
            self.sender.send(Ticketed { ticket: 7, value: Job::Stop }).unwrap(); Ok(check_reply())
        }
    }
    let (tx, rx) = mpsc::channel(); let (up, updates) = mpsc::channel();
    tx.send(Ticketed { ticket: 7, value: Job::Run(Command::Check) }).unwrap();
    let mut backend = Check { sender: tx, calls: Vec::new() };
    run_worker(&mut backend, &rx, &up, &|| {}, Duration::ZERO);
    assert_eq!(backend.calls, ["diagnose", "check", "diagnose"]);
    let out: Vec<_> = updates.try_iter().collect();
    assert!(matches!(&out[..], [Ticketed { ticket: 7, value: Update::Diagnostic(_) }, Ticketed { ticket: 7, value: Update::Diagnostic(_) }, Ticketed { ticket: 7, value: Update::Outcome(Outcome::Checked(_, _)) }]));
    if let Update::Outcome(Outcome::Checked(report, _)) = &out[2].value {
        assert!(report.egress_country.is_some());
    } else {
        panic!("third update is not a check outcome");
    }
    assert!(matches!(&out[0].value, Update::Diagnostic(read) if eligible_stamp(read) == Some(stamp(1, 2))));
}

#[test]
fn queued_stop_prevents_all_reads_and_stop_during_diagnose_prevents_status() {
    struct Stopping { sender: mpsc::Sender<Ticketed<Job>>, diagnostics: usize }
    impl Backend for Stopping {
        fn diagnose(&mut self) -> DiagnosticRead { self.diagnostics += 1; self.sender.send(tag(Job::Stop)).unwrap(); diagnostic(1, 1) }
        fn call(&mut self, _: Request) -> Result<Response, Failure> { panic!("known stop must prevent status") }
    }
    for queued in [true, false] {
        let (tx, rx) = mpsc::channel(); let (up, _) = mpsc::channel();
        if queued { tx.send(tag(Job::Stop)).unwrap(); }
        let mut backend = Stopping { sender: tx, diagnostics: 0 };
        // Keep receiver alive so the between-read stop check is exercised.
        let (up, updates) = if queued { (up, None) } else { let (up, rx) = mpsc::channel(); (up, Some(rx)) };
        run_worker(&mut backend, &rx, &up, &|| {}, Duration::ZERO);
        assert_eq!(backend.diagnostics, usize::from(!queued)); drop(updates);
    }
}

#[test]
fn ordinary_round_is_diagnostic_then_fixed_status_and_never_leaks_raw_error() {
    struct Round { sender: mpsc::Sender<Ticketed<Job>>, calls: Vec<&'static str> }
    impl Backend for Round {
        fn diagnose(&mut self) -> DiagnosticRead { self.calls.push("diagnose"); unavailable_diagnostic() }
        fn call(&mut self, request: Request) -> Result<Response, Failure> {
            assert_eq!(request, Request::Status); self.calls.push("status"); self.sender.send(tag(Job::Stop)).unwrap();
            let mut status = status(UiState::Unprotected, 1); status.guard_error = Some("SENSITIVE_NODE_KEY_URL_PATH".into());
            Ok(Response::Status { status })
        }
    }
    let (tx, rx) = mpsc::channel(); let (up, updates) = mpsc::channel();
    let mut backend = Round { sender: tx, calls: Vec::new() };
    run_worker(&mut backend, &rx, &up, &|| {}, Duration::ZERO);
    assert_eq!(backend.calls, ["diagnose", "status"]);
    let out: Vec<_> = updates.try_iter().collect();
    assert!(matches!(&out[..], [Ticketed { value: Update::Diagnostic(_), .. }, Ticketed { value: Update::Status(Ok(_)), .. }]));
    assert!(!format!("{out:?}").contains("SENSITIVE"));
}

#[test]
fn preflight_is_published_and_clears_old_country_while_active_check_is_still_blocked() {
    struct Blocking { stop: mpsc::Sender<Ticketed<Job>>, entered: mpsc::Sender<()>, release: mpsc::Receiver<()> }
    impl Backend for Blocking {
        fn diagnose(&mut self) -> DiagnosticRead { diagnostic(1, 2) }
        fn call(&mut self, request: Request) -> Result<Response, Failure> {
            assert_eq!(request, Request::Check { egress: true });
            self.entered.send(()).unwrap();
            self.release.recv().unwrap();
            self.stop.send(Ticketed { ticket: 1, value: Job::Stop }).unwrap();
            Ok(check_reply())
        }
    }
    let (jobs, rx) = mpsc::channel(); let (up, updates) = mpsc::channel();
    let (entered, waiting) = mpsc::channel(); let (release, released) = mpsc::channel();
    jobs.send(Ticketed { ticket: 1, value: Job::Run(Command::Check) }).unwrap();
    let thread = std::thread::spawn(move || {
        run_worker(&mut Blocking { stop: jobs, entered, release: released }, &rx, &up, &|| {}, Duration::ZERO);
    });
    if waiting.recv_timeout(Duration::from_secs(2)).is_err() {
        let _ = release.send(()); let _ = thread.join(); panic!("fake check did not enter wait");
    }
    let before = updates.try_recv();
    let mut vm = ViewModel::new(); vm.apply_status(Some(status(UiState::Protected, 1)));
    vm.apply_diagnostic(vm.ticket(), diagnostic(1, 1));
    vm.apply_outcome(Outcome::Checked(report_for(EgressCheck::MatchesLanding, nextfo_service::protocol::CountryCode::parse("NL")), stamp(1, 1)), 0);
    vm.start_ticketed(Command::Check).unwrap();
    if let Ok(Ticketed { ticket, value: Update::Diagnostic(read) }) = before { vm.apply_diagnostic(ticket, read); }
    else { release.send(()).unwrap(); thread.join().unwrap(); panic!("preflight was not published before entering check"); }
    let cleared = vm.exit_card().unwrap().country.is_none();
    release.send(()).unwrap(); thread.join().unwrap();
    assert!(cleared);
}

#[test]
fn lost_update_receiver_after_preflight_prevents_an_active_check() {
    let mut fake = FakeBackend::default(); fake.diagnostics.push_back(diagnostic(1, 1));
    let (jobs, rx) = mpsc::channel(); let (up, updates) = mpsc::channel(); drop(updates);
    jobs.send(tag(Job::Run(Command::Check))).unwrap();
    run_worker(&mut fake, &rx, &up, &|| {}, Duration::ZERO);
    assert!(fake.seen.is_empty());
}
