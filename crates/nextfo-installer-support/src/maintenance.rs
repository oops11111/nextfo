//! Shared, fail-closed ordering for the journaled start barrier.
//!
//! The Windows entrypoint supplies a real protected journal and a single
//! retained SCM service handle. This private seam lets tests exercise the same
//! ordering without opening SCM or the protected system journal.

use nextfo_payload_manifest_contract::journal::{Operation, OperationResult};

use crate::config_profile::{
    matches_fixed_profile_with_start, ProfileFields, SERVICE_AUTO_START, SERVICE_DISABLED,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JournalFailureKind {
    ActorUnavailable,
    ActorRejected,
    Busy,
    Cancelled,
    ExistingStateRequiresReview,
    CreationMayRemain,
    PendingUnknown,
    InvalidManifestOrScope,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BarrierCause {
    CancelledBeforeEffect,
    ProfileChangedBeforeEffect,
    ChangeFailureAndReadbackUnavailable,
    ChangeFailureWithDisabledReadback,
    ChangeFailureWithOtherReadback,
    ReadbackUnavailable,
    ReadbackMismatch,
    ConfirmedEffectCouldNotBeRecorded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartBarrierFailure {
    UnsupportedPlatform,
    ServiceUnavailable,
    MalformedConfiguration,
    ConfigurationMismatch,
    Cancelled,
    StorageRefused(JournalFailureKind),
    Rejected {
        cause: BarrierCause,
        result_error: Option<JournalFailureKind>,
    },
    Unknown {
        cause: BarrierCause,
        result_error: Option<JournalFailureKind>,
    },
    CancelledAfterConfirmation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ServiceReadFailure {
    Unavailable,
    Malformed,
}

pub(crate) trait JournalPort {
    type Receipt;

    fn record_intent(&mut self, operation: Operation) -> Result<Self::Receipt, JournalFailureKind>;
    fn record_result(
        &mut self,
        receipt: Self::Receipt,
        result: OperationResult,
    ) -> Result<(), JournalFailureKind>;
}

pub(crate) trait ServiceConfigPort {
    fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure>;
    fn disable_start_mode(&mut self) -> Result<(), ()>;
}

fn match_start_type(
    fields: ProfileFields,
    expected_start_type: u32,
) -> Result<(), StartBarrierFailure> {
    matches_fixed_profile_with_start(fields, expected_start_type).map_err(|error| match error {
        crate::PreflightRefusal::MalformedConfiguration => {
            StartBarrierFailure::MalformedConfiguration
        }
        crate::PreflightRefusal::ConfigurationMismatch => {
            StartBarrierFailure::ConfigurationMismatch
        }
        crate::PreflightRefusal::Unavailable => StartBarrierFailure::ServiceUnavailable,
        crate::PreflightRefusal::UnsupportedPlatform => StartBarrierFailure::UnsupportedPlatform,
    })
}

fn map_read_failure(error: ServiceReadFailure) -> StartBarrierFailure {
    match error {
        ServiceReadFailure::Unavailable => StartBarrierFailure::ServiceUnavailable,
        ServiceReadFailure::Malformed => StartBarrierFailure::MalformedConfiguration,
    }
}

fn record_nonconfirmed<J: JournalPort>(
    journal: &mut J,
    receipt: J::Receipt,
    result: OperationResult,
    cause: BarrierCause,
) -> StartBarrierFailure {
    let result_error = journal.record_result(receipt, result).err();
    match result {
        OperationResult::Failed => StartBarrierFailure::Rejected {
            cause,
            result_error,
        },
        OperationResult::Unknown => StartBarrierFailure::Unknown {
            cause,
            result_error,
        },
        OperationResult::Confirmed => unreachable!("confirmed uses the success path"),
    }
}

/// Run the production ordering over a single service adapter and one writer.
/// The factory is deliberately invoked only after an initial read-only profile
/// check, so a plainly ineligible service does not consume a fresh journal leaf.
pub(crate) fn execute_start_barrier<J, S, F, C>(
    service: &mut S,
    create_journal: F,
    mut is_cancelled: C,
) -> Result<J, StartBarrierFailure>
where
    J: JournalPort,
    S: ServiceConfigPort,
    F: FnOnce() -> Result<J, JournalFailureKind>,
    C: FnMut() -> bool,
{
    if is_cancelled() {
        return Err(StartBarrierFailure::Cancelled);
    }
    let initial = service.read_profile().map_err(map_read_failure)?;
    match_start_type(initial, SERVICE_AUTO_START)?;

    let mut journal = create_journal().map_err(StartBarrierFailure::StorageRefused)?;
    if is_cancelled() {
        return Err(StartBarrierFailure::Cancelled);
    }

    // Recheck the same retained handle after protected-writer creation and
    // before recording the intent. No service configuration has changed.
    let before_intent = service.read_profile().map_err(map_read_failure)?;
    match_start_type(before_intent, SERVICE_AUTO_START)?;

    if is_cancelled() {
        return Err(StartBarrierFailure::Cancelled);
    }
    let receipt = journal
        .record_intent(Operation::AcquireStartBarrier)
        .map_err(StartBarrierFailure::StorageRefused)?;

    if is_cancelled() {
        return Err(record_nonconfirmed(
            &mut journal,
            receipt,
            OperationResult::Failed,
            BarrierCause::CancelledBeforeEffect,
        ));
    }

    // Final same-handle check immediately before the synchronous SCM effect.
    let before_effect = match service.read_profile() {
        Ok(fields) if match_start_type(fields, SERVICE_AUTO_START).is_ok() => fields,
        Ok(_) => {
            return Err(record_nonconfirmed(
                &mut journal,
                receipt,
                OperationResult::Failed,
                BarrierCause::ProfileChangedBeforeEffect,
            ));
        }
        Err(_) => {
            return Err(record_nonconfirmed(
                &mut journal,
                receipt,
                OperationResult::Failed,
                BarrierCause::ReadbackUnavailable,
            ));
        }
    };
    debug_assert_eq!(before_effect.start_type, SERVICE_AUTO_START);

    if is_cancelled() {
        return Err(record_nonconfirmed(
            &mut journal,
            receipt,
            OperationResult::Failed,
            BarrierCause::CancelledBeforeEffect,
        ));
    }

    // The native adapter is synchronous. If cancellation arrives once this
    // starts, it cannot interrupt the call; we always perform the readback.
    let change_succeeded = service.disable_start_mode().is_ok();
    let after_effect = match service.read_profile() {
        Ok(fields) => fields,
        Err(_) => {
            return Err(record_nonconfirmed(
                &mut journal,
                receipt,
                OperationResult::Unknown,
                if change_succeeded {
                    BarrierCause::ReadbackUnavailable
                } else {
                    BarrierCause::ChangeFailureAndReadbackUnavailable
                },
            ));
        }
    };

    if !change_succeeded {
        let cause = if after_effect.start_type == SERVICE_DISABLED
            && match_start_type(after_effect, SERVICE_DISABLED).is_ok()
        {
            BarrierCause::ChangeFailureWithDisabledReadback
        } else {
            BarrierCause::ChangeFailureWithOtherReadback
        };
        // A failed synchronous mutation call plus a later config snapshot does
        // not prove that no effect occurred in between; always retain Unknown.
        return Err(record_nonconfirmed(
            &mut journal,
            receipt,
            OperationResult::Unknown,
            cause,
        ));
    }

    if match_start_type(after_effect, SERVICE_DISABLED).is_err() {
        return Err(record_nonconfirmed(
            &mut journal,
            receipt,
            OperationResult::Unknown,
            BarrierCause::ReadbackMismatch,
        ));
    }

    if let Err(error) = journal.record_result(receipt, OperationResult::Confirmed) {
        return Err(StartBarrierFailure::Unknown {
            cause: BarrierCause::ConfirmedEffectCouldNotBeRecorded,
            result_error: Some(error),
        });
    }
    if is_cancelled() {
        return Err(StartBarrierFailure::CancelledAfterConfirmation);
    }
    Ok(journal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Event {
        Read(u8),
        FactoryEntered,
        Intent(Operation),
        Change(u8),
        Result(OperationResult),
    }

    #[derive(Debug, PartialEq, Eq)]
    struct FakeJournal {
        events: Rc<std::cell::RefCell<Vec<Event>>>,
        cancellation: Rc<Cell<bool>>,
        fail_intent: bool,
        fail_result: bool,
    }

    impl JournalPort for FakeJournal {
        type Receipt = ();

        fn record_intent(&mut self, operation: Operation) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Intent(operation));
            if self.fail_intent {
                Err(JournalFailureKind::Busy)
            } else {
                Ok(())
            }
        }

        fn record_result(
            &mut self,
            _receipt: Self::Receipt,
            result: OperationResult,
        ) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Result(result));
            if self.cancellation.get() {
                return Err(JournalFailureKind::Cancelled);
            }
            if self.fail_result {
                return Err(JournalFailureKind::PendingUnknown);
            }
            if result != OperationResult::Confirmed {
                return Err(JournalFailureKind::PendingUnknown);
            }
            Ok(())
        }
    }

    struct FakeService {
        id: u8,
        events: Rc<std::cell::RefCell<Vec<Event>>>,
        profiles: std::collections::VecDeque<Result<ProfileFields, ServiceReadFailure>>,
        change_result: Result<(), ()>,
        cancel_on_change: Option<Rc<Cell<bool>>>,
    }

    impl ServiceConfigPort for FakeService {
        fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
            self.events.borrow_mut().push(Event::Read(self.id));
            self.profiles
                .pop_front()
                .unwrap_or(Err(ServiceReadFailure::Unavailable))
        }

        fn disable_start_mode(&mut self) -> Result<(), ()> {
            self.events.borrow_mut().push(Event::Change(self.id));
            if let Some(cancel) = self.cancel_on_change.take() {
                cancel.set(true);
            }
            self.change_result
        }
    }

    fn profile(start_type: u32) -> ProfileFields {
        ProfileFields {
            service_type: 0x10,
            start_type,
            error_control: 1,
            account_matches: true,
            dependencies_match: true,
        }
    }

    fn fake_service(
        events: Rc<std::cell::RefCell<Vec<Event>>>,
        profiles: impl IntoIterator<Item = Result<ProfileFields, ServiceReadFailure>>,
    ) -> FakeService {
        FakeService {
            id: 7,
            events,
            profiles: profiles.into_iter().collect(),
            change_result: Ok(()),
            cancel_on_change: None,
        }
    }

    fn profiles(start_types: [u32; 4]) -> [Result<ProfileFields, ServiceReadFailure>; 4] {
        start_types.map(|start| Ok(profile(start)))
    }

    fn factory(
        events: Rc<std::cell::RefCell<Vec<Event>>>,
        cancellation: Rc<Cell<bool>>,
        fail_result: bool,
    ) -> impl FnOnce() -> Result<FakeJournal, JournalFailureKind> {
        move || {
            events.borrow_mut().push(Event::FactoryEntered);
            Ok(FakeJournal {
                events,
                cancellation,
                fail_intent: false,
                fail_result,
            })
        }
    }

    #[test]
    fn b3_intent_precedes_disable_and_all_config_calls_use_one_handle() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 4]));
        let journal = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        )
        .unwrap();
        drop(journal);

        assert_eq!(
            *events.borrow(),
            [
                Event::Read(7),
                Event::FactoryEntered,
                Event::Read(7),
                Event::Intent(Operation::AcquireStartBarrier),
                Event::Read(7),
                Event::Change(7),
                Event::Read(7),
                Event::Result(OperationResult::Confirmed),
            ]
        );
    }

    #[test]
    fn b2_initial_profile_mismatch_does_not_create_writer_or_change_service() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), [Ok(profile(3))]);
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        );
        assert_eq!(result, Err(StartBarrierFailure::ConfigurationMismatch));
        assert_eq!(*events.borrow(), [Event::Read(7)]);
    }

    #[test]
    fn b2_malformed_initial_profile_does_not_create_writer_or_change_service() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut service = fake_service(events.clone(), [Err(ServiceReadFailure::Malformed)]);
        let result = execute_start_barrier::<FakeJournal, _, _, _>(
            &mut service,
            || panic!("malformed initial profile must not create a writer"),
            || false,
        );

        assert_eq!(result, Err(StartBarrierFailure::MalformedConfiguration));
        assert_eq!(*events.borrow(), [Event::Read(7)]);
    }

    #[test]
    fn b2_every_writer_factory_refusal_preserves_raw_error_without_mutation() {
        let refusals = [
            JournalFailureKind::ActorUnavailable,
            JournalFailureKind::ActorRejected,
            JournalFailureKind::Busy,
            JournalFailureKind::Cancelled,
            JournalFailureKind::ExistingStateRequiresReview,
            JournalFailureKind::CreationMayRemain,
            JournalFailureKind::PendingUnknown,
            JournalFailureKind::InvalidManifestOrScope,
            JournalFailureKind::Other,
        ];

        for refusal in refusals {
            let events = Rc::new(std::cell::RefCell::new(Vec::new()));
            let mut service = fake_service(events.clone(), [Ok(profile(SERVICE_AUTO_START))]);
            let result = execute_start_barrier::<FakeJournal, _, _, _>(
                &mut service,
                {
                    let events = events.clone();
                    move || {
                        events.borrow_mut().push(Event::FactoryEntered);
                        Err(refusal)
                    }
                },
                || false,
            );

            assert_eq!(result, Err(StartBarrierFailure::StorageRefused(refusal)));
            assert_eq!(
                *events.borrow(),
                [Event::Read(7), Event::FactoryEntered],
                "factory refusal {refusal:?} must stop before intent or service mutation"
            );
        }
    }

    #[test]
    fn b2_profile_drift_after_writer_creation_refuses_before_intent() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), [Ok(profile(2)), Ok(profile(4))]);
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        );
        assert_eq!(result, Err(StartBarrierFailure::ConfigurationMismatch));
        assert_eq!(
            *events.borrow(),
            [Event::Read(7), Event::FactoryEntered, Event::Read(7)]
        );
    }

    #[test]
    fn b4_cancellation_after_intent_does_not_issue_config_change() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 4]));
        let check_count = Cell::new(0usize);
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || {
                let next = check_count.get() + 1;
                check_count.set(next);
                if next == 4 {
                    cancellation.set(true);
                }
                cancellation.get()
            },
        );
        assert!(matches!(
            result,
            Err(StartBarrierFailure::Rejected {
                cause: BarrierCause::CancelledBeforeEffect,
                ..
            })
        ));
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Change(_))));
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Failed))
        );
    }

    #[test]
    fn b5_failed_change_with_unchanged_readback_still_records_unknown() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 2]));
        service.change_result = Err(());
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        );
        assert!(matches!(
            result,
            Err(StartBarrierFailure::Unknown {
                cause: BarrierCause::ChangeFailureWithOtherReadback,
                ..
            })
        ));
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Unknown))
        );
    }

    #[test]
    fn b5_change_failure_with_disabled_readback_keeps_primary_failure_unknown() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 4]));
        service.change_result = Err(());
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        );
        assert!(matches!(
            result,
            Err(StartBarrierFailure::Unknown {
                cause: BarrierCause::ChangeFailureWithDisabledReadback,
                ..
            })
        ));
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Unknown))
        );
    }

    #[test]
    fn b3_intent_write_failure_stops_before_config_change_and_readback() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 2]));
        let result = execute_start_barrier(
            &mut service,
            {
                let events = events.clone();
                let cancellation = cancellation.clone();
                move || {
                    events.borrow_mut().push(Event::FactoryEntered);
                    Ok(FakeJournal {
                        events,
                        cancellation,
                        fail_intent: true,
                        fail_result: false,
                    })
                }
            },
            || cancellation.get(),
        );
        assert_eq!(
            result,
            Err(StartBarrierFailure::StorageRefused(
                JournalFailureKind::Busy
            ))
        );
        assert_eq!(
            *events.borrow(),
            [
                Event::Read(7),
                Event::FactoryEntered,
                Event::Read(7),
                Event::Intent(Operation::AcquireStartBarrier),
            ]
        );
    }

    #[test]
    fn b5_mismatched_readback_is_unknown_and_never_returns_writer() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 2]));
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        );
        assert!(matches!(
            result,
            Err(StartBarrierFailure::Unknown {
                cause: BarrierCause::ReadbackMismatch,
                ..
            })
        ));
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Unknown))
        );
    }

    #[test]
    fn b5_result_write_failure_after_disable_is_unknown() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 4]));
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), true),
            || cancellation.get(),
        );
        assert_eq!(
            result,
            Err(StartBarrierFailure::Unknown {
                cause: BarrierCause::ConfirmedEffectCouldNotBeRecorded,
                result_error: Some(JournalFailureKind::PendingUnknown),
            })
        );
    }

    #[test]
    fn b4_cancel_arriving_during_synchronous_change_finishes_readback_but_refuses_session() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 4]));
        service.cancel_on_change = Some(cancellation.clone());
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        );
        assert_eq!(
            result,
            Err(StartBarrierFailure::Unknown {
                cause: BarrierCause::ConfirmedEffectCouldNotBeRecorded,
                result_error: Some(JournalFailureKind::Cancelled),
            })
        );
        assert!(events.borrow().contains(&Event::Read(7)));
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Confirmed))
        );
    }

    #[test]
    fn b6_existing_writer_refusal_never_changes_service() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut service = fake_service(events.clone(), [Ok(profile(2))]);
        let result = execute_start_barrier::<FakeJournal, _, _, _>(
            &mut service,
            || Err(JournalFailureKind::ExistingStateRequiresReview),
            || false,
        );
        assert_eq!(
            result,
            Err(StartBarrierFailure::StorageRefused(
                JournalFailureKind::ExistingStateRequiresReview
            ))
        );
        assert_eq!(*events.borrow(), [Event::Read(7)]);
    }
}
