#[test]
fn subscription_failed_list_preserves_previous_choice_and_does_not_select_direct() {
    let mut vm = vm_in(UiState::Unprotected);
    vm.apply_fronts(Ok(fronts(3)));
    let chosen = "0a1b2c3d4e5f-1".to_string();
    assert!(vm.select_front(Some(chosen.clone())));
    let before = vm.fronts().cloned();
    let request = vm.apply_fronts(Err(Failure::Rejected(ErrorCode::Failed)));
    assert_eq!(request, None, "a read failure must not emit SetFront(None)");
    assert_eq!(vm.meta.front_ref, Some(chosen));
    assert_eq!(vm.fronts(), before.as_ref());
}

#[test]
fn subscription_failed_list_preserves_choice_and_reports_panel_error() {
    let mut vm = vm_in(UiState::Unprotected);
    vm.apply_fronts(Ok(fronts(2)));
    assert!(vm.select_front(Some("0a1b2c3d4e5f-1".into())));
    vm.view = View::AccelPanel;
    assert_eq!(
        vm.apply_fronts(Err(Failure::Rejected(ErrorCode::Failed))),
        None
    );
    assert_eq!(vm.chosen_front_name(), Some("front-1"));
    assert_eq!(
        vm.panel_problem,
        Some(PanelProblem::Service(Failure::Rejected(ErrorCode::Failed)))
    );
}
