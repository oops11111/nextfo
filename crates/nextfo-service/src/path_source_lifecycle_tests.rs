use super::*;

const SOURCES: [Source; 4] = [
    Source::Interface,
    Source::Address,
    Source::Route,
    Source::Wake,
];

fn registered() -> Model {
    let mut model = Model::default();
    for source in SOURCES {
        assert_eq!(
            model.apply(source, Event::BeginRegistration),
            Effect::NoChange
        );
        assert_eq!(
            model.apply(source, Event::RegistrationSucceeded),
            Effect::NoChange
        );
        // S-37: AllReported requires initial notifications too.
        assert_eq!(
            model.apply(source, Event::InitialNotification),
            Effect::NoChange
        );
    }
    model
}

fn close_reports(model: &mut Model) {
    assert_eq!(model.begin_close(), Effect::NoChange);
    for source in SOURCES {
        assert_eq!(
            model.apply(source, Event::CancellationReturnedSuccess),
            Effect::NoChange
        );
    }
}

#[test]
fn default_and_each_missing_or_failed_source_are_not_all_reported() {
    let model = Model::default();
    assert_eq!(
        model.registration_reports(),
        RegistrationReports::Incomplete
    );
    assert_eq!(model.close_state(), CloseState::Unconfirmed);
    let mut unobserved = Model::default();
    unobserved.begin_close();
    assert_eq!(unobserved.close_state(), CloseState::Unconfirmed);
    for omitted in 0..SOURCES.len() {
        for failure in [false, true] {
            let mut model = Model::default();
            for (index, source) in SOURCES.into_iter().enumerate() {
                if index != omitted || failure {
                    model.apply(source, Event::BeginRegistration);
                    model.apply(
                        source,
                        if index == omitted {
                            Event::RegistrationFailed
                        } else {
                            Event::RegistrationSucceeded
                        },
                    );
                }
            }
            assert_eq!(
                model.registration_reports(),
                RegistrationReports::Incomplete
            );
        }
    }
    assert_eq!(
        registered().registration_reports(),
        RegistrationReports::AllReported
    );
}

#[test]
fn initial_notifications_do_not_invalidate_but_each_change_does_immediately() {
    let mut model = Model::default();
    for source in SOURCES {
        model.apply(source, Event::BeginRegistration);
        assert_eq!(
            model.apply(source, Event::InitialNotification),
            Effect::NoChange
        );
        model.apply(source, Event::RegistrationSucceeded);
        // No clock or debounce event is needed before invalidation.
        assert_eq!(
            model.apply(source, Event::ChangeObserved),
            Effect::Invalidate
        );
    }
    assert_eq!(model.close_state(), CloseState::Unconfirmed);
}

#[test]
fn cancellation_not_returned_or_failed_never_becomes_model_quiescent() {
    for pending in 0..SOURCES.len() {
        for failure in [false, true] {
            let mut model = registered();
            model.begin_close();
            for (index, source) in SOURCES.into_iter().enumerate() {
                if index != pending {
                    model.apply(source, Event::CancellationReturnedSuccess);
                } else if failure {
                    assert_eq!(
                        model.apply(source, Event::CancellationFailed),
                        Effect::Rejected
                    );
                }
            }
            assert_eq!(model.close_state(), CloseState::Unconfirmed);
            assert_eq!(
                model.registration_reports(),
                RegistrationReports::Incomplete
            );
        }
    }
}

#[test]
fn active_callbacks_delay_model_quiescence_even_after_cancel_reports() {
    for source in SOURCES {
        let mut model = registered();
        model.apply(source, Event::CallbackEntered);
        assert_eq!(
            model.registration_reports(),
            RegistrationReports::Incomplete
        );
        close_reports(&mut model);
        assert_eq!(model.close_state(), CloseState::Unconfirmed);
        assert_eq!(model.apply(source, Event::CallbackLeft), Effect::NoChange);
        assert_eq!(model.close_state(), CloseState::ModelQuiescent);
        assert_eq!(
            model.registration_reports(),
            RegistrationReports::Incomplete
        );
    }
}

#[test]
fn late_callback_after_model_quiet_irreversibly_rejects_the_model() {
    for source in SOURCES {
        let mut model = registered();
        close_reports(&mut model);
        assert_eq!(model.close_state(), CloseState::ModelQuiescent);
        assert_eq!(
            model.apply(source, Event::CallbackEntered),
            Effect::Rejected
        );
        assert_eq!(model.close_state(), CloseState::Unconfirmed);
        assert_eq!(
            model.registration_reports(),
            RegistrationReports::Incomplete
        );
        model.apply(source, Event::CallbackLeft);
        assert_eq!(model.close_state(), CloseState::Unconfirmed);
    }
}

#[test]
fn callback_during_close_requires_exit_and_is_not_a_complete_source_set() {
    let mut model = registered();
    model.begin_close();
    model.apply(Source::Route, Event::CallbackEntered);
    for source in SOURCES {
        model.apply(source, Event::CancellationReturnedSuccess);
    }
    assert_eq!(model.close_state(), CloseState::Unconfirmed);
    model.apply(Source::Route, Event::CallbackLeft);
    assert_eq!(model.close_state(), CloseState::ModelQuiescent);
    assert_eq!(
        model.registration_reports(),
        RegistrationReports::Incomplete
    );
}

#[test]
fn duplicate_and_out_of_order_events_latch_rejection() {
    // S-37: ChangeObserved always invalidates, even out of order.
    let mut model = Model::default();
    assert_eq!(
        model.apply(Source::Route, Event::ChangeObserved),
        Effect::Invalidate
    );
    assert_eq!(
        model.registration_reports(),
        RegistrationReports::Incomplete
    );
    for event in [
        Event::RegistrationSucceeded,
        Event::RegistrationFailed,
        Event::InitialNotification,
        Event::CallbackEntered,
        Event::CallbackLeft,
        Event::CancellationReturnedSuccess,
        Event::CancellationFailed,
    ] {
        let mut model = Model::default();
        assert_eq!(model.apply(Source::Route, event), Effect::Rejected);
        model.begin_close();
        assert_eq!(model.close_state(), CloseState::Unconfirmed);
    }
    for event in [Event::BeginRegistration, Event::RegistrationSucceeded] {
        let mut model = registered();
        assert_eq!(model.apply(Source::Route, event), Effect::Rejected);
        assert_eq!(
            model.registration_reports(),
            RegistrationReports::Incomplete
        );
    }
    let mut model = registered();
    // registered() already delivered initial notifications (S-37).
    assert_eq!(
        model.apply(Source::Route, Event::InitialNotification),
        Effect::Rejected
    );
    let mut model = registered();
    close_reports(&mut model);
    assert_eq!(model.begin_close(), Effect::Rejected);
    assert_eq!(model.close_state(), CloseState::Unconfirmed);
}

#[test]
fn closing_during_registration_and_counter_overflow_remain_unconfirmed() {
    let mut model = Model::default();
    model.apply(Source::Wake, Event::BeginRegistration);
    model.begin_close();
    assert_eq!(
        model.apply(Source::Wake, Event::RegistrationSucceeded),
        Effect::Rejected
    );
    model.apply(Source::Wake, Event::CancellationReturnedSuccess);
    assert_eq!(model.close_state(), CloseState::Unconfirmed);

    let mut model = registered();
    // Private synthetic counter injection, no OS callback or native owner.
    model.slots[Source::Route.index()].callbacks = usize::MAX;
    assert_eq!(
        model.apply(Source::Route, Event::CallbackEntered),
        Effect::Rejected
    );
    assert_eq!(
        model.registration_reports(),
        RegistrationReports::Incomplete
    );
    model.begin_close();
    assert_eq!(model.close_state(), CloseState::Unconfirmed);
}

#[test]
fn registration_failure_cannot_be_closed_by_cancelling_the_other_sources() {
    for failed in 0..SOURCES.len() {
        let mut model = Model::default();
        for (index, source) in SOURCES.into_iter().enumerate() {
            model.apply(source, Event::BeginRegistration);
            model.apply(
                source,
                if index == failed {
                    Event::RegistrationFailed
                } else {
                    Event::RegistrationSucceeded
                },
            );
        }
        model.begin_close();
        for source in SOURCES {
            model.apply(source, Event::CancellationReturnedSuccess);
        }
        assert_eq!(model.close_state(), CloseState::Unconfirmed);
        assert_eq!(
            model.registration_reports(),
            RegistrationReports::Incomplete
        );
    }
}

#[test]
fn change_during_registration_invalidates_and_latches_unknown_continuity() {
    for (pending, pending_source) in SOURCES.into_iter().enumerate() {
        let mut model = Model::default();
        for (index, source) in SOURCES.into_iter().enumerate() {
            model.apply(source, Event::BeginRegistration);
            if index != pending {
                model.apply(source, Event::RegistrationSucceeded);
            }
        }
        let source = pending_source;
        model.apply(source, Event::CallbackEntered);
        assert_eq!(
            model.apply(source, Event::ChangeObserved),
            Effect::Invalidate
        );
        assert_eq!(
            model.registration_reports(),
            RegistrationReports::Incomplete
        );
        model.apply(source, Event::CallbackLeft);
        model.apply(source, Event::RegistrationSucceeded);
        model.begin_close();
        for source in SOURCES {
            model.apply(source, Event::CancellationReturnedSuccess);
        }
        assert_eq!(model.close_state(), CloseState::Unconfirmed);
    }
    let mut failed = Model::default();
    failed.apply(Source::Route, Event::BeginRegistration);
    failed.apply(Source::Route, Event::RegistrationFailed);
    // S-37: change on a failed source still invalidates.
    assert_eq!(
        failed.apply(Source::Route, Event::ChangeObserved),
        Effect::Invalidate
    );
    assert_eq!(
        failed.registration_reports(),
        RegistrationReports::Incomplete
    );
}
