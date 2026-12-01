#[test]
fn unlock_confirmation_pending_cancel_and_late_result_do_not_authorize_again() {
    let mut vm = vm_in(blocked(BlockReason::KeptAfterDisconnect));
    assert_eq!(vm.confirm_unlock(), None);
    vm.open_unlock();
    assert_eq!(vm.confirm_unlock(), None);
    vm.cancel_unlock();
    assert_eq!(vm.confirm_unlock(), None);
    vm.open_unlock();
    *vm.overlay_mut().unwrap().acknowledged_mut() = true;
    assert_eq!(vm.confirm_unlock(), Some(Command::Unlock));
    let ticket = vm.start_ticketed(Command::Unlock).unwrap();
    assert_eq!(vm.confirm_unlock(), None, "pending cannot submit twice");
    vm.apply_ticketed_outcome(
        ticket,
        Outcome::Failed(Command::Unlock, Failure::ElevationCancelled),
        0,
    );
    assert!(vm.overlay().is_some());
    assert!(matches!(vm.resident(), Some(Resident::Blocked(_))));
    assert_eq!(vm.last_failure(), Some(Failure::ElevationCancelled));
    let next = vm.start_ticketed(Command::Unlock).unwrap();
    assert!(!vm.apply_ticketed_outcome(ticket, Outcome::Done(Command::Unlock), 0));
    assert_eq!(vm.pending(), Some(Command::Unlock));
    assert!(vm.overlay().is_some());
    vm.apply_ticketed_outcome(next, Outcome::Done(Command::Unlock), 0);
    assert!(vm.overlay().is_none());
    assert!(
        matches!(vm.resident(), Some(Resident::Blocked(_))),
        "CLI completion is not a Clean status capture"
    );
}

#[test]
fn pending_unlock_cannot_be_dismissed_as_keep_block() {
    let mut vm = vm_in(blocked(BlockReason::KeptAfterDisconnect));
    vm.open_unlock();
    *vm.overlay_mut().unwrap().acknowledged_mut() = true;
    vm.start_ticketed(Command::Unlock).unwrap();
    vm.cancel_unlock();
    assert!(
        vm.overlay().is_some(),
        "Cancel cannot undo a pending elevated unlock"
    );
}

#[test]
fn unknown_unlock_close_only_dismisses_and_never_promises_keep_block() {
    for failure in [Failure::Unknown, Failure::Unconfirmed] {
        let mut vm = vm_in(blocked(BlockReason::KeptAfterDisconnect));
        vm.open_unlock();
        assert_eq!(vm.unlock_cancel_key(), Key::UnlockCancel);
        *vm.overlay_mut().unwrap().acknowledged_mut() = true;
        let ticket = vm.start_ticketed(Command::Unlock).unwrap();
        assert!(vm.unlock_waiting());
        assert_eq!(vm.confirm_unlock(), None);
        vm.cancel_unlock();
        assert!(vm.overlay().is_some());
        vm.apply_ticketed_outcome(ticket, Outcome::Failed(Command::Unlock, failure), 0);
        assert!(!vm.unlock_waiting());
        assert_eq!(vm.unlock_cancel_key(), Key::UnlockClose);

        vm.cancel_unlock();
        assert!(vm.overlay().is_none());
        assert_eq!(vm.last_failure(), Some(failure));
        assert!(matches!(vm.resident(), Some(Resident::Blocked(_))));
    }
}
