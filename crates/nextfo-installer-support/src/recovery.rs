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

    if let Some(action) = pending_action {
        let pending_matches = history
            .entries
            .iter()
            .rev()
            .find(|entry| {
                matches!(
                    entry,
                    JournalEntry::RecoveryIntent { .. } | JournalEntry::RecoveryResult { .. }
                )
            })
            .is_some_and(|entry| {
                matches!(entry, JournalEntry::RecoveryIntent { action: current, .. } if *current == action)
            });
        if !pending_matches {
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
            RecoveryAction::RestoreOldImagePreservingData if known_mode => {
                match (observed.image, observed.service_state) {
                    (
                        RecoveryImage::Old,
                        RecoveryServiceState::Running | RecoveryServiceState::StartPending,
                    ) => RecoveryPlan::VerifyOldThenComplete,
                    (RecoveryImage::Old | RecoveryImage::New, RecoveryServiceState::Stopped) => {
                        RecoveryPlan::RestoreOld
                    }
                    _ => RecoveryPlan::Hold,
                }
            }
            RecoveryAction::FinalizeRestoredOldImageStart
                if observed.image == RecoveryImage::Old
                    && observed.start_mode == RecoveryStartMode::Auto
                    && active =>
            {
                RecoveryPlan::VerifyOldThenComplete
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

    if history.entries.iter().rev().find_map(|entry| match *entry {
        JournalEntry::RecoveryIntent { action, .. } => Some(action),
        _ => None,
    }) == Some(RecoveryAction::RestoreOldImagePreservingData)
        && history.entries.iter().rev().find_map(|entry| match *entry {
            JournalEntry::RecoveryResult { action, result, .. } => Some((action, result)),
            _ => None,
        }) == Some((
            RecoveryAction::RestoreOldImagePreservingData,
            OperationResult::Confirmed,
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

    if history.allows_recovery_action(RecoveryAction::ConfirmNewImage) {
        return if observed.image == RecoveryImage::New
            && observed.start_mode == RecoveryStartMode::Auto
            && active
        {
            RecoveryPlan::VerifyNewThenConfirm
        } else {
            RecoveryPlan::Hold
        };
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

    if history.allows_recovery_action(RecoveryAction::RestoreOldImagePreservingData) && known_mode {
        return match (observed.image, observed.service_state) {
            (
                RecoveryImage::Old,
                RecoveryServiceState::Running | RecoveryServiceState::StartPending,
            ) => RecoveryPlan::VerifyOldThenComplete,
            (RecoveryImage::Old | RecoveryImage::New, RecoveryServiceState::Stopped) => {
                RecoveryPlan::RestoreOld
            }
            _ => RecoveryPlan::Hold,
        };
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
            RecoveryPlan::Hold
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
}
