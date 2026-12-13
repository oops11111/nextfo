use nextfo_payload_manifest_contract::journal::{
    JournalEntry, JournalHistory, Operation, OperationResult, RecoveryAction,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RecoveryImage {
    Old,
    New,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RecoveryStartMode {
    Auto,
    Disabled,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RecoveryServiceState {
    Stopped,
    Running,
    StartPending,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RecoveryObservation {
    pub image: RecoveryImage,
    pub start_mode: RecoveryStartMode,
    pub service_state: RecoveryServiceState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RecoveryPlan {
    VerifyNewCommitted,
    VerifyNewThenConfirm,
    RestoreOld,
    VerifyOldThenComplete,
    StartOldThenVerify,
    /// Pre-switch abort (I-2): restore automatic start on the old image,
    /// start it if stopped, and verify health. Never switches the image.
    RestorePreSwitch,
    /// Health check durably failed while the new image is still running
    /// (I-3): stop the new service under the RestoreOld recovery intent,
    /// wait for it to stop, then restore the old image. Never planned for
    /// a health-confirmed or health-unknown running new image.
    StopNewThenRestoreOld,
    Hold,
}

/// Shared production/fake decision seam. The history method validates the
/// complete operation prefix; observations are only snapshots and never
/// receipts. Native callers must still verify the selected image and service.
#[cfg(test)]
pub(crate) fn plan_recovery(
    history: &JournalHistory,
    observed: RecoveryObservation,
) -> RecoveryPlan {
    plan_recovery_with_pending(history, observed, None)
}

pub(crate) fn plan_recovery_with_pending(
    history: &JournalHistory,
    observed: RecoveryObservation,
    pending_action: Option<RecoveryAction>,
) -> RecoveryPlan {
    let Some(checkpoint) = history.validated_recovery_checkpoint() else {
        return RecoveryPlan::Hold;
    };
    let active = matches!(
        observed.service_state,
        RecoveryServiceState::Running | RecoveryServiceState::StartPending
    );
    let known_mode = matches!(
        observed.start_mode,
        RecoveryStartMode::Auto | RecoveryStartMode::Disabled
    );
    let health_failed = checkpoint.operation() == Operation::CheckServiceHealth
        && checkpoint.result() == Some(OperationResult::Failed);

    // Last recovery step, if any: (action, result). `None` result means the
    // intent is still pending; Failed/Unknown results are retryable after
    // live re-verification (I-3).
    let mut last_step: Option<(RecoveryAction, Option<OperationResult>)> = None;
    for entry in &history.entries {
        match *entry {
            JournalEntry::RecoveryIntent { action, .. } => last_step = Some((action, None)),
            JournalEntry::RecoveryResult { action, result, .. } => {
                if last_step.is_some_and(|(pending, _)| pending == action) {
                    last_step = Some((action, Some(result)));
                }
            }
            _ => {}
        }
    }

    let restore_old_plan = |observed: RecoveryObservation| -> RecoveryPlan {
        if !known_mode {
            return RecoveryPlan::Hold;
        }
        match (observed.image, observed.service_state) {
            (
                RecoveryImage::Old,
                RecoveryServiceState::Running | RecoveryServiceState::StartPending,
            ) => RecoveryPlan::VerifyOldThenComplete,
            (RecoveryImage::Old | RecoveryImage::New, RecoveryServiceState::Stopped) => {
                RecoveryPlan::RestoreOld
            }
            (
                RecoveryImage::New,
                RecoveryServiceState::Running | RecoveryServiceState::StartPending,
            ) if health_failed => RecoveryPlan::StopNewThenRestoreOld,
            _ => RecoveryPlan::Hold,
        }
    };

    if let Some(action) = pending_action {
        if last_step != Some((action, None)) {
            return RecoveryPlan::Hold;
        }
        return match action {
            RecoveryAction::ConfirmNewImage
                if observed.image == RecoveryImage::New
                    && observed.start_mode == RecoveryStartMode::Auto
                    && active =>
            {
                RecoveryPlan::VerifyNewThenConfirm
            }
            // Confirmation can no longer succeed: the new service stopped
            // after health was confirmed. Supersede with old-image restore
            // (executor records the confirmation as Failed first).
            RecoveryAction::ConfirmNewImage
                if observed.image == RecoveryImage::New
                    && observed.service_state == RecoveryServiceState::Stopped
                    && known_mode =>
            {
                RecoveryPlan::RestoreOld
            }
            RecoveryAction::RestoreOldImagePreservingData => restore_old_plan(observed),
            RecoveryAction::FinalizeRestoredOldImageStart
                if observed.image == RecoveryImage::Old
                    && observed.start_mode == RecoveryStartMode::Auto
                    && active =>
            {
                RecoveryPlan::VerifyOldThenComplete
            }
            // The earlier start did not take effect; re-issue it under the
            // same finalize intent.
            RecoveryAction::FinalizeRestoredOldImageStart
                if observed.image == RecoveryImage::Old
                    && observed.start_mode == RecoveryStartMode::Auto
                    && observed.service_state == RecoveryServiceState::Stopped =>
            {
                RecoveryPlan::StartOldThenVerify
            }
            RecoveryAction::RestorePreSwitchStartMode
                if observed.image == RecoveryImage::Old
                    && known_mode
                    && observed.service_state != RecoveryServiceState::Other =>
            {
                RecoveryPlan::RestorePreSwitch
            }
            _ => RecoveryPlan::Hold,
        };
    }

    // A pending intent the caller did not declare is never planned around.
    if matches!(last_step, Some((_, None))) {
        return RecoveryPlan::Hold;
    }

    if last_step
        == Some((
            RecoveryAction::RestoreOldImagePreservingData,
            Some(OperationResult::Confirmed),
        ))
    {
        return match (observed.image, observed.start_mode, observed.service_state) {
            (
                RecoveryImage::Old,
                RecoveryStartMode::Auto,
                RecoveryServiceState::Running | RecoveryServiceState::StartPending,
            ) => RecoveryPlan::VerifyOldThenComplete,
            (RecoveryImage::Old, RecoveryStartMode::Auto, RecoveryServiceState::Stopped) => {
                RecoveryPlan::StartOldThenVerify
            }
            _ => RecoveryPlan::Hold,
        };
    }

    if checkpoint.operation() == Operation::CommitImage
        && checkpoint.result() == Some(OperationResult::Confirmed)
    {
        return if observed.image == RecoveryImage::New
            && observed.start_mode == RecoveryStartMode::Auto
            && active
        {
            RecoveryPlan::VerifyNewCommitted
        } else {
            RecoveryPlan::Hold
        };
    }

    if history.allows_recovery_action(RecoveryAction::ConfirmNewImage)
        && observed.image == RecoveryImage::New
        && observed.start_mode == RecoveryStartMode::Auto
        && active
    {
        return RecoveryPlan::VerifyNewThenConfirm;
    }

    if history.allows_recovery_action(RecoveryAction::RestorePreSwitchStartMode) {
        return if observed.image == RecoveryImage::Old
            && known_mode
            && observed.service_state != RecoveryServiceState::Other
        {
            RecoveryPlan::RestorePreSwitch
        } else {
            RecoveryPlan::Hold
        };
    }

    if history.allows_recovery_action(RecoveryAction::FinalizeRestoredOldImageStart) {
        return match (observed.image, observed.start_mode, observed.service_state) {
            (
                RecoveryImage::Old,
                RecoveryStartMode::Auto,
                RecoveryServiceState::Running | RecoveryServiceState::StartPending,
            ) => RecoveryPlan::VerifyOldThenComplete,
            (RecoveryImage::Old, RecoveryStartMode::Auto, RecoveryServiceState::Stopped) => {
                RecoveryPlan::StartOldThenVerify
            }
            _ => RecoveryPlan::Hold,
        };
    }

    if history.allows_recovery_action(RecoveryAction::RestoreOldImagePreservingData) {
        // Health was confirmed but the new service has since stopped:
        // confirmation is no longer possible, restore the old image.
        // A health-confirmed running new image is never rolled back here,
        // and an old image already running in that state is a contradiction
        // for a human to adjudicate, not an automatic completion.
        if history.allows_recovery_action(RecoveryAction::ConfirmNewImage)
            && !(observed.image == RecoveryImage::New
                && observed.service_state == RecoveryServiceState::Stopped)
        {
            return RecoveryPlan::Hold;
        }
        return restore_old_plan(observed);
    }

    RecoveryPlan::Hold
}

#[cfg(test)]
mod tests {
    use super::*;
    use nextfo_payload_manifest_contract::journal::{
        JournalEntry, JournalSnapshot, RecoveryStatus,
    };

    fn make_history(operations: &[(Operation, OperationResult)]) -> JournalHistory {
        let mut entries = Vec::new();
        for (index, (operation, result)) in operations.iter().copied().enumerate() {
            let sequence = (index as u64) * 2 + 1;
            entries.push(JournalEntry::Intent {
                sequence,
                operation,
            });
            entries.push(JournalEntry::Result {
                sequence: sequence + 1,
                operation,
                result,
            });
        }
        JournalHistory {
            snapshot: JournalSnapshot {
                record_count: entries.len() as u64,
                manifest_binding: [7; 32],
                recovery: RecoveryStatus::RecordedConfirmations,
            },
            entries,
        }
    }

    fn prefix() -> Vec<(Operation, OperationResult)> {
        vec![
            (Operation::StageImage, OperationResult::Confirmed),
            (Operation::AcquireStartBarrier, OperationResult::Confirmed),
            (Operation::StopOldOwner, OperationResult::Confirmed),
            (Operation::SwitchImage, OperationResult::Confirmed),
            (Operation::RestoreStartMode, OperationResult::Confirmed),
        ]
    }

    fn observed(
        image: RecoveryImage,
        mode: RecoveryStartMode,
        state: RecoveryServiceState,
    ) -> RecoveryObservation {
        RecoveryObservation {
            image,
            start_mode: mode,
            service_state: state,
        }
    }

    #[test]
    fn r1_health_before_commit_requires_new_running_auto_image() {
        let mut operations = prefix();
        operations.push((Operation::RequestServiceStart, OperationResult::Confirmed));
        operations.push((Operation::CheckServiceHealth, OperationResult::Confirmed));
        let history = make_history(&operations);
        assert_eq!(
            plan_recovery(
                &history,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::VerifyNewThenConfirm
        );
        assert_eq!(
            plan_recovery(
                &history,
                observed(
                    RecoveryImage::Old,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::Hold
        );

        operations.push((Operation::CommitImage, OperationResult::Unknown));
        assert_eq!(
            plan_recovery(
                &make_history(&operations),
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::VerifyNewThenConfirm
        );
    }

    #[test]
    fn r2_only_valid_terminal_commit_is_already_committed() {
        let mut operations = prefix();
        operations.push((Operation::RequestServiceStart, OperationResult::Confirmed));
        operations.push((Operation::CheckServiceHealth, OperationResult::Confirmed));
        operations.push((Operation::CommitImage, OperationResult::Confirmed));
        assert_eq!(
            plan_recovery(
                &make_history(&operations),
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::VerifyNewCommitted
        );
        assert_eq!(
            plan_recovery(
                &make_history(&[(Operation::CommitImage, OperationResult::Confirmed)]),
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::Hold
        );
    }

    #[test]
    fn r3_failed_start_can_restore_only_from_determinate_stopped_state() {
        let mut operations = prefix();
        operations.push((Operation::RequestServiceStart, OperationResult::Failed));
        let history = make_history(&operations);
        assert_eq!(
            plan_recovery(
                &history,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Disabled,
                    RecoveryServiceState::Stopped
                )
            ),
            RecoveryPlan::RestoreOld
        );
        assert_eq!(
            plan_recovery(
                &history,
                observed(
                    RecoveryImage::Old,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::VerifyOldThenComplete
        );
        assert_eq!(
            plan_recovery(
                &history,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::Hold
        );

        let mut restored = history.clone();
        restored.entries.push(JournalEntry::RecoveryIntent {
            sequence: 99,
            action: RecoveryAction::RestoreOldImagePreservingData,
        });
        restored.entries.push(JournalEntry::RecoveryResult {
            sequence: 100,
            action: RecoveryAction::RestoreOldImagePreservingData,
            result: OperationResult::Confirmed,
        });
        assert_eq!(
            plan_recovery(
                &restored,
                observed(
                    RecoveryImage::Old,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Stopped
                )
            ),
            RecoveryPlan::StartOldThenVerify
        );
        for state in [
            RecoveryServiceState::Running,
            RecoveryServiceState::StartPending,
        ] {
            assert_eq!(
                plan_recovery(
                    &restored,
                    observed(RecoveryImage::Old, RecoveryStartMode::Auto, state)
                ),
                RecoveryPlan::VerifyOldThenComplete
            );
        }

        let mut start_pending = restored.clone();
        start_pending.entries.push(JournalEntry::RecoveryIntent {
            sequence: 101,
            action: RecoveryAction::FinalizeRestoredOldImageStart,
        });
        // I-3: a pending finalize with the service stopped re-issues the
        // start under the same intent instead of holding forever.
        assert_eq!(
            plan_recovery_with_pending(
                &start_pending,
                observed(
                    RecoveryImage::Old,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Stopped
                ),
                Some(RecoveryAction::FinalizeRestoredOldImageStart)
            ),
            RecoveryPlan::StartOldThenVerify
        );
        assert_eq!(
            plan_recovery_with_pending(
                &start_pending,
                observed(
                    RecoveryImage::Old,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                ),
                Some(RecoveryAction::FinalizeRestoredOldImageStart)
            ),
            RecoveryPlan::VerifyOldThenComplete
        );
    }

    #[test]
    fn r4_invalid_or_stale_operation_history_never_authorizes_recovery() {
        let stale = make_history(&[
            (Operation::StageImage, OperationResult::Confirmed),
            (Operation::AcquireStartBarrier, OperationResult::Confirmed),
            (Operation::StopOldOwner, OperationResult::Confirmed),
            (Operation::SwitchImage, OperationResult::Confirmed),
            (Operation::RestoreStartMode, OperationResult::Confirmed),
            (Operation::CheckServiceHealth, OperationResult::Confirmed),
            (Operation::SwitchImage, OperationResult::Confirmed),
        ]);
        assert_eq!(
            plan_recovery(
                &stale,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::Hold
        );
    }

    #[test]
    fn r5_unknown_image_mode_or_service_state_holds() {
        let mut operations = prefix();
        operations.push((Operation::RequestServiceStart, OperationResult::Confirmed));
        operations.push((Operation::CheckServiceHealth, OperationResult::Confirmed));
        let history = make_history(&operations);

        assert_eq!(
            plan_recovery(
                &history,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::VerifyNewThenConfirm
        );
        assert_eq!(
            plan_recovery(
                &history,
                observed(
                    RecoveryImage::Other,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::Hold
        );
        assert_eq!(
            plan_recovery(
                &history,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Other,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::Hold
        );
        assert_eq!(
            plan_recovery(
                &history,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Other
                )
            ),
            RecoveryPlan::Hold
        );
    }

    #[test]
    fn i2_pre_switch_history_plans_restore_only_on_old_image_known_mode() {
        let history = make_history(&[
            (Operation::StageImage, OperationResult::Confirmed),
            (Operation::AcquireStartBarrier, OperationResult::Confirmed),
            (Operation::StopOldOwner, OperationResult::Unknown),
        ]);
        for (mode, state) in [
            (RecoveryStartMode::Disabled, RecoveryServiceState::Stopped),
            (RecoveryStartMode::Disabled, RecoveryServiceState::Running),
            (RecoveryStartMode::Auto, RecoveryServiceState::Stopped),
        ] {
            assert_eq!(
                plan_recovery(&history, observed(RecoveryImage::Old, mode, state)),
                RecoveryPlan::RestorePreSwitch
            );
        }
        // A new image or unknown mode/state before any journaled switch is a
        // contradiction: hold rather than guess.
        assert_eq!(
            plan_recovery(
                &history,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Disabled,
                    RecoveryServiceState::Stopped
                )
            ),
            RecoveryPlan::Hold
        );
        assert_eq!(
            plan_recovery(
                &history,
                observed(
                    RecoveryImage::Old,
                    RecoveryStartMode::Other,
                    RecoveryServiceState::Stopped
                )
            ),
            RecoveryPlan::Hold
        );
        assert_eq!(
            plan_recovery(
                &history,
                observed(
                    RecoveryImage::Old,
                    RecoveryStartMode::Disabled,
                    RecoveryServiceState::Other
                )
            ),
            RecoveryPlan::Hold
        );
    }

    fn with_recovery(
        mut history: JournalHistory,
        steps: &[(RecoveryAction, Option<OperationResult>)],
    ) -> JournalHistory {
        let mut sequence = 100;
        for (action, result) in steps {
            history.entries.push(JournalEntry::RecoveryIntent {
                sequence,
                action: *action,
            });
            sequence += 1;
            if let Some(result) = result {
                history.entries.push(JournalEntry::RecoveryResult {
                    sequence,
                    action: *action,
                    result: *result,
                });
                sequence += 1;
            }
        }
        history
    }

    #[test]
    fn i3_post_switch_dead_ends_have_reachable_plans() {
        let mut operations = prefix();
        operations.push((Operation::RequestServiceStart, OperationResult::Confirmed));
        operations.push((Operation::CheckServiceHealth, OperationResult::Confirmed));
        let health_ok = make_history(&operations);
        // Health confirmed but the new service stopped: restore old.
        assert_eq!(
            plan_recovery(
                &health_ok,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Stopped
                )
            ),
            RecoveryPlan::RestoreOld
        );
        // Pending confirmation superseded the same way.
        let confirm_pending = with_recovery(
            health_ok.clone(),
            &[(RecoveryAction::ConfirmNewImage, None)],
        );
        assert_eq!(
            plan_recovery_with_pending(
                &confirm_pending,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Stopped
                ),
                Some(RecoveryAction::ConfirmNewImage)
            ),
            RecoveryPlan::RestoreOld
        );
        // Failed confirmation retries while healthy, restores once stopped.
        let confirm_failed = with_recovery(
            health_ok,
            &[(
                RecoveryAction::ConfirmNewImage,
                Some(OperationResult::Failed),
            )],
        );
        assert_eq!(
            plan_recovery(
                &confirm_failed,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::VerifyNewThenConfirm
        );
        assert_eq!(
            plan_recovery(
                &confirm_failed,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Stopped
                )
            ),
            RecoveryPlan::RestoreOld
        );

        // Health failed with the new image still running: stop then restore.
        let mut operations = prefix();
        operations.push((Operation::RequestServiceStart, OperationResult::Confirmed));
        operations.push((Operation::CheckServiceHealth, OperationResult::Failed));
        let health_failed = make_history(&operations);
        assert_eq!(
            plan_recovery(
                &health_failed,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::StopNewThenRestoreOld
        );
        // Unknown restore outcome retries from live observation.
        let restore_unknown = with_recovery(
            health_failed,
            &[(
                RecoveryAction::RestoreOldImagePreservingData,
                Some(OperationResult::Unknown),
            )],
        );
        assert_eq!(
            plan_recovery(
                &restore_unknown,
                observed(
                    RecoveryImage::New,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Running
                )
            ),
            RecoveryPlan::StopNewThenRestoreOld
        );
        assert_eq!(
            plan_recovery(
                &restore_unknown,
                observed(
                    RecoveryImage::Old,
                    RecoveryStartMode::Auto,
                    RecoveryServiceState::Stopped
                )
            ),
            RecoveryPlan::RestoreOld
        );
    }

    #[test]
    fn i3_planner_invariants_hold_across_observations() {
        let mut health_ok_ops = prefix();
        health_ok_ops.push((Operation::RequestServiceStart, OperationResult::Confirmed));
        health_ok_ops.push((Operation::CheckServiceHealth, OperationResult::Confirmed));
        let mut health_failed_ops = prefix();
        health_failed_ops.push((Operation::RequestServiceStart, OperationResult::Confirmed));
        health_failed_ops.push((Operation::CheckServiceHealth, OperationResult::Failed));
        let mut health_unknown_ops = prefix();
        health_unknown_ops.push((Operation::RequestServiceStart, OperationResult::Confirmed));
        health_unknown_ops.push((Operation::CheckServiceHealth, OperationResult::Unknown));
        let histories = [
            make_history(&health_ok_ops),
            make_history(&health_failed_ops),
            make_history(&health_unknown_ops),
            make_history(&prefix()),
        ];
        for (index, history) in histories.iter().enumerate() {
            for image in [RecoveryImage::Old, RecoveryImage::New, RecoveryImage::Other] {
                for mode in [
                    RecoveryStartMode::Auto,
                    RecoveryStartMode::Disabled,
                    RecoveryStartMode::Other,
                ] {
                    for state in [
                        RecoveryServiceState::Stopped,
                        RecoveryServiceState::Running,
                        RecoveryServiceState::StartPending,
                        RecoveryServiceState::Other,
                    ] {
                        let plan = plan_recovery(history, observed(image, mode, state));
                        let active = matches!(
                            state,
                            RecoveryServiceState::Running | RecoveryServiceState::StartPending
                        );
                        if plan == RecoveryPlan::StopNewThenRestoreOld {
                            // Only a durably failed health check may stop a
                            // running new image.
                            assert_eq!(index, 1);
                            assert_eq!(image, RecoveryImage::New);
                            assert!(active);
                        }
                        if plan == RecoveryPlan::VerifyNewThenConfirm {
                            assert_eq!(index, 0);
                            assert_eq!(image, RecoveryImage::New);
                            assert_eq!(mode, RecoveryStartMode::Auto);
                            assert!(active);
                        }
                        if image == RecoveryImage::Other || mode == RecoveryStartMode::Other {
                            assert_eq!(plan, RecoveryPlan::Hold);
                        }
                    }
                }
            }
        }
    }
}
