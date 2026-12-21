use super::*;
use nextfo_service::protocol::UiState;
use TrayImage::{Badged, Brand};

#[test]
fn initial_failure_does_not_spin_and_recovers_at_next_poll() {
    let mut state = TrayImageState::default();
    let mut calls = Vec::new();
    let wanted = Shape::HollowCircle;
    state.sync(wanted, false, Some, |image| {
        calls.push(image);
        false
    });
    assert_eq!(calls, [Badged(wanted), Brand]);
    assert_eq!(state.applied, None);
    state.sync(wanted, false, Some, |_| panic!("repaint is not a retry"));
    state.sync(wanted, true, Some, |image| image == Badged(wanted));
    assert_eq!(state.applied, Some(Badged(wanted)));
    state.sync(wanted, true, Some, |_| panic!("already applied"));
}

#[test]
fn failed_construction_never_sends_a_blank_or_marks_a_badge_as_applied() {
    let mut state = TrayImageState::default();
    let wanted = Shape::OctagonBar;
    let make = |image| (image == Brand).then_some(image);
    state.sync(wanted, false, make, |image| {
        assert_eq!(image, Brand);
        true
    });
    assert_eq!(state.applied, Some(Brand));
    state.sync(wanted, true, make, |_| panic!("brand already visible"));
    state.sync(wanted, true, Some, |_| true);
    assert_eq!(state.applied, Some(Badged(wanted)));
    state.sync(
        Shape::NotchedRing,
        false,
        |_| None::<()>,
        |_| panic!("no icon"),
    );
    assert_eq!(state.applied, Some(Badged(wanted)));
    state.sync(Shape::WarningTriangle, false, Some, |_| true);
    assert_eq!(state.applied, Some(Badged(Shape::WarningTriangle)));
}

#[test]
fn failed_update_keeps_last_success_and_retries_the_current_status() {
    let mut state = TrayImageState::default();
    state.sync(Shape::NotchedRing, false, Some, |_| true);
    state.sync(Shape::SolidShield, false, Some, |_| false);
    assert_eq!(state.applied, Some(Badged(Shape::NotchedRing)));
    state.sync(Shape::SolidShield, false, Some, |_| {
        panic!("per-frame retry")
    });
    state.sync(Shape::SolidShield, true, Some, |_| true);
    assert_eq!(state.applied, Some(Badged(Shape::SolidShield)));

    let mut vm = ViewModel::new();
    vm.apply_status(Some(crate::model::tests::status(UiState::Protected, 1)));
    assert_eq!(vm.tray_shape(), Shape::SolidShield);
    vm.apply_status(None);
    assert_eq!(vm.tray_shape(), Shape::HollowCircle);
    assert_eq!(vm.state_word(), Key::ServiceUnreachable);
    assert!(tooltip(&vm).contains(Key::ServiceUnreachable.text(vm.lang)));
    state.sync(vm.tray_shape(), true, Some, |image| image == Brand);
    assert_eq!(state.applied, Some(Brand));
    state.sync(vm.tray_shape(), true, Some, |_| true);
    assert_eq!(state.applied, Some(Badged(Shape::HollowCircle)));
}
