pub(crate) fn pending_diagnostic(identity: bool) -> nextfo_service::diagnostic_client::DiagnosticRead {
    use nextfo_service::diagnostics as d;
    let mut read = diagnostic(1, 1);
    if let nextfo_service::diagnostic_client::DiagnosticRead::Detailed(r) = &mut read {
        r.session = d::DiagnosticSession::CleanupPending; r.cleanup_pending = true; r.guard = d::GuardObservation::Clean;
        r.process = d::ProcessObservation::Unknown;
        if !identity { r.stamp = None; r.freshness = d::Freshness::IdentityUnavailable; }
    }
    read
}

#[test]
fn cleanup_latch_keeps_unprotected_truthful_disables_connect_but_not_blocked_retry() {
    let mut vm = vm_in(UiState::Unprotected);
    vm.apply_diagnostic(vm.ticket(), pending_diagnostic(true));
    assert!(vm.cleanup_may_be_pending() && vm.cleanup_ready());
    assert_eq!(vm.resident(), Some(Resident::Unprotected));
    assert!(!vm.main_enabled() && !vm.first_run_connect_enabled());
    assert_eq!(vm.on_tray(TrayId::Primary), TrayEffect::None);
    assert!(vm.secondary().iter().any(|s| s.action == SecondaryAction::Diagnostics && s.enabled));
    vm.apply_status(Some(status(UiState::Blocked { reason: BlockReason::ConnectFailed }, 2)));
    assert_eq!(vm.main_button().action, MainAction::Send(Command::Retry));
    assert!(vm.main_enabled());
}

#[test]
fn stale_fallback_or_lost_service_never_clear_known_cleanup_latch() {
    use nextfo_service::diagnostic_client::{Compatibility, DiagnosticRead, ReadFailure};
    for mode in 0..4 {
        let mut vm = vm_in(UiState::Unprotected);
        vm.apply_diagnostic(vm.ticket(), pending_diagnostic(true));
        let mut no_pending = diagnostic(1, 2);
        if let DiagnosticRead::Detailed(r) = &mut no_pending {
            if mode == 0 { r.freshness = nextfo_service::diagnostics::Freshness::Stale; }
            if mode == 1 { r.stamp = None; }
        }
        if mode == 2 { no_pending = DiagnosticRead::Fallback { compatibility: Compatibility::Unconfirmed, diagnostic_failure: ReadFailure::Rejected(ErrorCode::BadRequest), status: Err(ReadFailure::Rejected(ErrorCode::BadRequest)) }; }
        if mode == 3 { vm.apply_status(None); } else { vm.apply_diagnostic(vm.ticket(), no_pending); }
        assert!(vm.cleanup_may_be_pending()); assert!(!vm.cleanup_ready());
        vm.apply_diagnostic(vm.ticket(), diagnostic(1, 3));
        assert!(!vm.cleanup_may_be_pending());
    }
    let mut vm = vm_in(UiState::Unprotected);
    let mut first = pending_diagnostic(true);
    if let DiagnosticRead::Detailed(r) = &mut first { r.freshness = nextfo_service::diagnostics::Freshness::Stale; }
    vm.apply_diagnostic(vm.ticket(), first);
    assert!(vm.cleanup_may_be_pending(), "even stale pending evidence conservatively blocks Connect");
    assert!(!vm.cleanup_ready(), "stale evidence never authorizes cleanup");
}

#[test]
fn cleanup_confirmation_cancel_unchecked_and_repeat_do_not_start_disconnect() {
    let mut vm = vm_in(UiState::Unprotected);
    vm.apply_diagnostic(vm.ticket(), pending_diagnostic(true)); let original = vm.ticket();
    vm.open_cleanup_confirmation();
    assert_eq!(vm.tray_shape(), Shape::WarningTriangle);
    let consent = vm.cleanup_confirmation_mut().unwrap();
    assert_eq!(consent.default_focus(), OverlayButton::Cancel);
    assert!(consent.take_initial_focus()); assert!(!consent.take_initial_focus());
    assert!(!consent.confirm_enabled());
    assert_eq!(vm.confirm_cleanup(None), None);
    assert_eq!(vm.ticket(), original); assert_eq!(vm.pending(), None);
    vm.cancel_cleanup(); assert_eq!(vm.ticket(), original); assert_eq!(vm.tray_shape(), Shape::HollowCircle);
    vm.open_cleanup_confirmation(); *vm.cleanup_confirmation_mut().unwrap().acknowledged_mut() = true;
    let ticket = vm.confirm_cleanup(None).unwrap();
    assert_eq!(ticket, original + 1); assert_eq!(vm.pending(), Some(Command::Disconnect));
    assert!(vm.cleanup_confirmation().is_none()); assert_eq!(vm.confirm_cleanup(None), None);
    assert!(!vm.cleanup_ready());
    vm.apply_ticketed_outcome(ticket, Outcome::Failed(Command::Disconnect, Failure::Rejected(ErrorCode::ForbiddenNotElevatedAdmin)), 0);
    assert!(vm.cleanup_may_be_pending()); assert!(!vm.cleanup_ready());
    vm.apply_diagnostic(ticket, pending_diagnostic(false));
    assert!(vm.cleanup_ready(), "missing public identity permits only fresh cleanup metadata, not health");
    vm.apply_ticketed_outcome(ticket, Outcome::Done(Command::Disconnect), 0);
    assert!(!vm.cleanup_may_be_pending()); assert_eq!(vm.pending(), None);
}

#[test]
fn invalidating_receipt_cancels_cleanup_consent_and_cannot_reuse_checkbox() {
    let mut vm = vm_in(UiState::Unprotected); vm.apply_diagnostic(vm.ticket(), pending_diagnostic(true));
    vm.open_cleanup_confirmation(); *vm.cleanup_confirmation_mut().unwrap().acknowledged_mut() = true;
    vm.apply_poll(Err(Failure::Timeout));
    assert!(vm.cleanup_confirmation().is_none()); assert!(!vm.cleanup_ready());
    vm.apply_diagnostic(vm.ticket(), pending_diagnostic(true)); vm.open_cleanup_confirmation();
    assert!(!vm.cleanup_confirmation().unwrap().confirm_enabled());
}
