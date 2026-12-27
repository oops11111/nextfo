use nextfo_service::diagnostic_client::{DiagnosticRead, Compatibility, ReadFailure};
use nextfo_service::diagnostics::{Freshness, DiagnosticSession};

fn checked(generation: u64) -> Outcome { Outcome::Checked(report(EgressCheck::MatchesLanding, CountryCode::parse("NL")), stamp(1, generation)) }
fn fallback() -> DiagnosticRead { DiagnosticRead::Fallback { compatibility: Compatibility::Unconfirmed, diagnostic_failure: ReadFailure::Rejected(ErrorCode::BadRequest), status: Err(ReadFailure::Rejected(ErrorCode::BadRequest)) } }
fn confirmed_vm() -> ViewModel {
    let mut vm = vm_in(UiState::Protected);
    vm.apply_ticketed_outcome(vm.ticket(), checked(1), 0);
    assert!(vm.exit_card().unwrap().country.is_some());
    vm
}

#[test]
fn an_unconfirmed_diagnostic_does_not_drop_the_cleanup_confirmation() {
    let mut vm = vm_in(UiState::Unprotected);
    let ticket = vm.ticket();
    let mut pending = diagnostic(1, 1);
    if let DiagnosticRead::Detailed(ref mut r) = pending {
        r.session = DiagnosticSession::CleanupPending;
        r.cleanup_pending = true;
    }
    vm.apply_diagnostic(ticket, pending);
    assert!(vm.cleanup_ready());
    vm.open_cleanup_confirmation();
    assert!(vm.cleanup_confirmation().is_some());
    // A fallback read says nothing about cleanup: the overlay stays.
    vm.apply_diagnostic(ticket, fallback());
    assert!(vm.cleanup_confirmation().is_some());
    // A stale detailed read also says nothing conclusive.
    let mut stale = diagnostic(1, 1);
    if let DiagnosticRead::Detailed(ref mut r) = stale {
        r.freshness = Freshness::Stale;
        r.cleanup_pending = false;
        r.session = DiagnosticSession::Active;
    }
    vm.apply_diagnostic(ticket, stale);
    assert!(vm.cleanup_confirmation().is_some());
    // A fresh read showing cleanup no longer pending dismisses it.
    vm.apply_diagnostic(ticket, diagnostic(1, 1));
    assert!(vm.cleanup_confirmation().is_none());
}

#[test]
fn unconfirmed_diagnostic_cannot_be_overwritten_by_a_same_ticket_late_check() {
    for mode in 0..5 {
        let mut vm = confirmed_vm(); let ticket = vm.ticket();
        let mut read = diagnostic(1, 1);
        if let DiagnosticRead::Detailed(ref mut r) = read {
            match mode { 0 => r.freshness = Freshness::Stale, 1 => r.freshness = Freshness::IdentityUnavailable,
                2 => r.stamp = None, 3 => { r.session = DiagnosticSession::CleanupPending; r.cleanup_pending = true; }, _ => {} }
        }
        if mode == 4 { read = fallback(); }
        vm.apply_diagnostic(ticket, read);
        vm.apply_ticketed_outcome(ticket, checked(1), 0);
        assert_eq!(vm.exit_card().unwrap().country, None);
        assert_eq!(vm.exit_card().unwrap().result, Key::CardUnchecked);
    }
}

#[test]
fn instance_and_generation_changes_clear_old_country_but_fresh_proof_allows_new_check() {
    for seed in [1, 2] {
        let mut vm = confirmed_vm(); let ticket = vm.ticket();
        vm.apply_diagnostic(ticket, diagnostic(seed, 2));
        vm.apply_ticketed_outcome(ticket, checked(1), 0);
        assert_eq!(vm.exit_card().unwrap().country, None);
        // Last mismatched outcome cleared evidence: a fresh after-proof is required.
        vm.apply_diagnostic(ticket, diagnostic(seed, 2));
        vm.apply_ticketed_outcome(ticket, Outcome::Checked(report(EgressCheck::MatchesLanding, CountryCode::parse("NL")), stamp(seed, 2)), 0);
        assert!(vm.exit_card().unwrap().country.is_some());
    }
}

#[test]
fn old_control_ticket_cannot_clear_new_pending_or_restore_old_country() {
    let mut vm = confirmed_vm();
    let old = vm.start_ticketed(Command::Check).unwrap();
    let current = vm.start_ticketed(Command::Retry).unwrap();
    vm.apply_ticketed_outcome(old, checked(1), 0);
    vm.apply_ticketed_outcome(old, Outcome::Failed(Command::Check, Failure::Timeout), 0);
    vm.apply_diagnostic(old, diagnostic(1, 1));
    assert!(!vm.accepts_ticket(old) && vm.accepts_ticket(current));
    assert_eq!(vm.pending(), Some(Command::Retry));
    assert!(vm.diagnostic().is_none());
    assert!(vm.exit_card().unwrap().country.is_none());
}

#[test]
fn failed_check_clears_country_immediately_without_waiting_for_poll() {
    for failure in [Failure::StateUnconfirmed, Failure::Timeout, Failure::Unreachable, Failure::Protocol] {
        let mut vm = confirmed_vm();
        vm.apply_ticketed_outcome(vm.ticket(), Outcome::Failed(Command::Check, failure), 0);
        assert!(vm.exit_card().unwrap().country.is_none());
        assert_eq!(vm.exit_card().unwrap().result, Key::CardUnchecked);
        vm.apply_ticketed_outcome(vm.ticket(), checked(1), 0);
        assert!(vm.exit_card().unwrap().country.is_none());
    }
}

#[test]
fn ticket_exhaustion_refuses_new_command_and_cannot_wrap_or_restore_evidence() {
    let mut vm = confirmed_vm(); vm.ticket = u64::MAX;
    assert_eq!(vm.start_ticketed(Command::Connect), None);
    assert_eq!(vm.ticket(), u64::MAX);
    assert!(!vm.accepts_ticket(u64::MAX) && !vm.accepts_ticket(0));
    vm.apply_ticketed_outcome(u64::MAX, checked(1), 0);
    assert!(vm.exit_card().unwrap().country.is_none());
}

#[test]
fn direct_model_status_cannot_retain_raw_guard_error_in_debug() {
    let mut vm = ViewModel::new();
    let mut s = status(UiState::Blocked { reason: BlockReason::GuardUnreadable }, 1);
    s.guard_error = Some("SENSITIVE_HOST_UUID_URL_PATH".into());
    vm.apply_status(Some(s));
    assert!(!format!("{vm:?}").contains("SENSITIVE"));
}

#[test]
fn new_control_explicitly_ends_old_data_busy_and_old_reply_cannot_end_new_work() {
    for busy in [PanelBusy::Import, PanelBusy::Subscribe, PanelBusy::List] {
        let mut vm = vm_in(UiState::Protected);
        vm.panel_busy = Some(busy); vm.pending_file = Some("fixture.yaml".into());
        let old = vm.ticket();
        let current = vm.start_ticketed(Command::Unlock).unwrap();
        assert_eq!(vm.panel_busy(), None);
        assert_eq!(vm.panel_problem(), Some(PanelProblem::Service(Failure::Unconfirmed)));
        assert!(!vm.accepts_ticket(old));
        vm.apply_ticketed_outcome(current, Outcome::Done(Command::Unlock), 0);
        vm.panel_busy = Some(PanelBusy::Import); vm.pending_file = Some("new.yaml".into());
        // App dispatch uses this same ticket guard before handling DataReply.
        if vm.accepts_ticket(old) { vm.panel_imported(Ok(LandingSummary { check_url_present: None, check_url_plaintext_http: false, protocol: "vless-reality".into(), connect_ready: true }), 0); }
        assert_eq!(vm.panel_busy(), Some(PanelBusy::Import));
        assert_eq!(vm.pending_file.as_deref(), Some("new.yaml"));
        if vm.accepts_ticket(current) { vm.panel_imported(Err(Failure::Unconfirmed), 0); }
        assert_eq!(vm.panel_busy(), None);
    }
}

#[test]
fn old_picker_cannot_match_new_pick_busy_after_control_changes_ticket() {
    let mut vm = vm_in(UiState::Protected);
    vm.show(View::ExitPanel);
    assert!(vm.panel_pick()); let picker_a = vm.ticket();
    let control = vm.start_ticketed(Command::Unlock).unwrap();
    vm.apply_ticketed_outcome(control, Outcome::Done(Command::Unlock), 0);
    assert!(vm.panel_pick()); let picker_b = vm.ticket();
    let path_a = std::env::temp_dir().join("nextfo-fixture-a.yaml");
    let path_b = std::env::temp_dir().join("nextfo-fixture-b.yaml");
    let mut imported = None;
    if vm.accepts_ticket(picker_a) { imported = vm.panel_picked(Some(path_a)); }
    assert!(imported.is_none()); assert_eq!(vm.panel_busy(), Some(PanelBusy::Pick));
    if vm.accepts_ticket(picker_b) { imported = vm.panel_picked(Some(path_b.clone())); }
    assert_eq!(imported, Some(path_b));
    assert_eq!(vm.panel_busy(), Some(PanelBusy::Import));
}
