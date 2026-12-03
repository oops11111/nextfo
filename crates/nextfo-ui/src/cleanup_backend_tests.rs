#[test]
fn cleanup_click_fresh_preflight_prevents_disconnect_if_state_changed_or_is_unconfirmed() {
    struct Fresh { sender: mpsc::Sender<Ticketed<Job>>, read: DiagnosticRead, seen: Vec<Request>, result: Result<Response, Failure> }
    impl Backend for Fresh {
        fn diagnose(&mut self) -> DiagnosticRead {
            if !cleanup_pending_confirmed(&self.read) { self.sender.send(tag(Job::Stop)).unwrap(); }
            self.read.clone()
        }
        fn call(&mut self, request: Request) -> Result<Response, Failure> { self.seen.push(request); self.sender.send(tag(Job::Stop)).unwrap(); self.result.clone() }
    }
    for mode in 0..10 {
        let mut read = diagnostic(1, 1);
        if let DiagnosticRead::Detailed(r) = &mut read {
            r.session = d::DiagnosticSession::CleanupPending; r.cleanup_pending = true; r.guard = d::GuardObservation::Clean;
            match mode {
                1 => { r.stamp = None; r.freshness = d::Freshness::IdentityUnavailable; },
                2 => r.session = d::DiagnosticSession::Active,
                3 => r.cleanup_pending = false,
                4 => r.freshness = d::Freshness::Stale,
                5 => r.stamp = None,
                6 => r.freshness = d::Freshness::ObservationUnavailable,
                _ => {},
            }
        }
        if mode == 7 { read = unavailable_diagnostic(); }
        let (tx, jobs) = mpsc::channel(); let (up, updates) = mpsc::channel();
        tx.send(tag(Job::Cleanup)).unwrap();
        let denied = Failure::Rejected(ErrorCode::ForbiddenNotElevatedAdmin);
        let mut backend = Fresh { sender: tx, read, seen: Vec::new(), result: if mode == 8 { Err(denied) } else if mode == 9 { Err(Failure::Unknown) } else { Ok(Response::Disconnected { block_kept: mode != 1 }) } };
        run_worker(&mut backend, &jobs, &up, &|| {}, Duration::ZERO);
        assert_eq!(backend.seen, if mode <= 1 || mode >= 8 { vec![Request::Disconnect] } else { vec![] });
        let out: Vec<_> = updates.try_iter().map(|u|u.value).collect();
        assert!(matches!(out.first(), Some(Update::Diagnostic(_))));
        if mode == 8 { assert!(out.contains(&Update::Outcome(Outcome::Failed(Command::Disconnect, denied)))); }
        else if mode == 9 { assert!(out.contains(&Update::Outcome(Outcome::Failed(Command::Disconnect, Failure::Unknown)))); }
        else if mode == 1 {
            // The reply dropped the block: not a success, even on the
            // cleanup path (this assertion used to expect Done).
            assert!(out.contains(&Update::Outcome(Outcome::Failed(Command::Disconnect, Failure::Protocol))));
        }
        else if mode == 0 { assert!(out.contains(&Update::Outcome(Outcome::Done(Command::Disconnect)))); }
        else { assert!(out.contains(&Update::Outcome(Outcome::Failed(Command::Disconnect, Failure::StateUnconfirmed)))); }
    }
}

#[test]
fn normal_disconnect_does_not_gain_a_cleanup_preflight() {
    struct Normal;
    impl Backend for Normal {
        fn diagnose(&mut self) -> DiagnosticRead { panic!("normal disconnect must not change semantics") }
        fn call(&mut self, request: Request) -> Result<Response, Failure> { assert_eq!(request, Request::Disconnect); Ok(Response::Disconnected { block_kept: true }) }
    }
    assert_eq!(run_command(&mut Normal, Command::Disconnect, None), Outcome::Done(Command::Disconnect));
}
