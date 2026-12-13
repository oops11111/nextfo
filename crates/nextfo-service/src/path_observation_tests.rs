use super::*;

fn fixture() -> (Observation, Current, Policy) {
    let identity = Identity {
        key: 7,
        index: 2,
        generation: 1,
    };
    let epoch = Epoch {
        service: Some(1),
        network: Some(2),
        wake: Some(3),
    };
    let current = Current {
        now: Instant {
            domain: 1,
            ticks_ms: 100_000,
        },
        instance: 1,
        epoch,
        identity,
        family: Family::Both,
    };
    let observation = Observation {
        schema: 1,
        source_revision: 2,
        collector_revision: 3,
        collection: 10,
        instance: 1,
        started: Instant {
            domain: 1,
            ticks_ms: 99_980,
        },
        finished: Instant {
            domain: 1,
            ticks_ms: 99_990,
        },
        before: epoch,
        after: epoch,
        adapter: Source::Observed(Adapter {
            identity,
            physical: Some(true),
            up: true,
        }),
        route: Source::Observed(Route {
            identity,
            family: Family::Both,
            complete: true,
            unique_selection: true,
        }),
        path: Source::Observed(PathEvidence {
            collection: 10,
            identity,
            family: Family::Both,
            revision: 2,
            path: Path::Direct,
        }),
        corroboration: Corroboration::default(),
    };
    // Synthetic policy inputs for boundaries, NOT production age defaults.
    let policy = Policy {
        schema: 1,
        source_revision: 2,
        collector_revision: 3,
        max_age_ms: 10,
        max_span_ms: 10,
    };
    (observation, current, policy)
}

fn clean(guard: &GuardSummary) -> Admission<'_> {
    Admission {
        guard: Some(guard),
        guard_error: false,
        session: SessionPhase::Idle,
        instance: 1,
        epoch: fixture().1.epoch,
        observed: fixture().1.now,
    }
}

fn ticket(o: &Observation, c: &Current) -> RetryTicket {
    RetryTicket {
        sequence: 1,
        explicit_user_intent: true,
        collection: o.collection,
        instance: c.instance,
        identity: c.identity,
        epoch: c.epoch,
        issued: c.now,
    }
}

#[test]
fn full_evidence_is_required_even_for_a_physical_default() {
    let (mut o, c, p) = fixture();
    assert_eq!(classify(&o, &c, Some(p)), Status::Observed(Path::Direct));
    o.path = Source::Unknown(Unknown::PathUnconfirmed);
    assert_eq!(
        classify(&o, &c, Some(p)),
        Status::Unknown(Unknown::PathUnconfirmed)
    );
    assert_eq!(
        classify(&o, &c, None),
        Status::Unknown(Unknown::PolicyMissing)
    );
}

#[test]
fn every_required_source_preserves_unknown_and_conflict() {
    for reason in [
        Unknown::Missing,
        Unknown::Partial,
        Unknown::AccessDenied,
        Unknown::ReadFailed,
        Unknown::TimedOut,
        Unknown::Malformed,
        Unknown::SuppressedError,
    ] {
        for slot in 0..3 {
            let (mut o, c, p) = fixture();
            match slot {
                0 => o.adapter = Source::Unknown(reason),
                1 => o.route = Source::Unknown(reason),
                _ => o.path = Source::Unknown(reason),
            }
            assert_eq!(classify(&o, &c, Some(p)), Status::Unknown(reason));
        }
    }
    for slot in 0..3 {
        let (mut o, c, p) = fixture();
        match slot {
            0 => o.adapter = Source::Conflict(Conflict::Observation),
            1 => o.route = Source::Conflict(Conflict::Observation),
            _ => o.path = Source::Conflict(Conflict::Observation),
        }
        assert_eq!(
            classify(&o, &c, Some(p)),
            Status::Conflict(Conflict::Observation)
        );
    }
}

#[test]
fn proxy_flags_are_only_corroboration_and_absence_is_not_false() {
    let (mut o, c, p) = fixture();
    for value in [None, Some(false)] {
        o.corroboration = Corroboration {
            proxy_enabled: value,
            autodetect: Some(true),
            proxy_value_present: Some(true),
        };
        assert_eq!(classify(&o, &c, Some(p)), Status::Observed(Path::Direct));
        o.path = Source::Unknown(Unknown::PathUnconfirmed);
        assert_eq!(
            classify(&o, &c, Some(p)),
            Status::Unknown(Unknown::PathUnconfirmed)
        );
        o.path = fixture().0.path;
    }
    // S-36: an affirmatively enabled proxy contradicts Direct and
    // vetoes it; corroboration still cannot create a path.
    o.corroboration = Corroboration {
        proxy_enabled: Some(true),
        autodetect: None,
        proxy_value_present: None,
    };
    assert_eq!(
        classify(&o, &c, Some(p)),
        Status::Conflict(Conflict::Observation)
    );
    o.path = Source::Unknown(Unknown::PathUnconfirmed);
    assert_eq!(
        classify(&o, &c, Some(p)),
        Status::Unknown(Unknown::PathUnconfirmed)
    );
}

#[test]
fn s36_policy_age_and_span_have_model_upper_bounds() {
    let (o, c, p) = fixture();
    for policy in [
        Policy {
            max_age_ms: MAX_POLICY_AGE_MS + 1,
            ..p
        },
        Policy {
            max_span_ms: MAX_POLICY_SPAN_MS + 1,
            ..p
        },
    ] {
        assert_eq!(
            classify(&o, &c, Some(policy)),
            Status::Unknown(Unknown::PolicyMissing)
        );
    }
}

#[test]
fn physical_identity_route_coverage_and_independent_scope_cannot_be_guessed() {
    let (o, c, p) = fixture();
    let Source::Observed(adapter) = o.adapter else {
        unreachable!()
    };
    let Source::Observed(route) = o.route else {
        unreachable!()
    };
    let Source::Observed(evidence) = o.path else {
        unreachable!()
    };
    for physical in [None, Some(false)] {
        let (mut o, _, _) = fixture();
        o.adapter = Source::Observed(Adapter {
            physical,
            ..adapter
        });
        assert!(matches!(
            classify(&o, &c, Some(p)),
            Status::Unknown(_) | Status::Conflict(_)
        ));
    }
    for identity in [
        Identity {
            key: 0,
            ..c.identity
        },
        Identity {
            generation: 2,
            ..c.identity
        },
        Identity {
            key: 8,
            ..c.identity
        },
    ] {
        let (mut o, _, _) = fixture();
        o.route = Source::Observed(Route { identity, ..route });
        assert!(matches!(
            classify(&o, &c, Some(p)),
            Status::Unknown(_) | Status::Conflict(_)
        ));
    }
    for family in [Family::V4, Family::V6] {
        let (mut o, _, _) = fixture();
        o.route = Source::Observed(Route { family, ..route });
        assert_eq!(
            classify(&o, &c, Some(p)),
            Status::Unknown(Unknown::CoverageIncomplete)
        );
    }
    let (mut o, _, _) = fixture();
    o.route = Source::Observed(Route {
        complete: false,
        ..route
    });
    assert_eq!(
        classify(&o, &c, Some(p)),
        Status::Unknown(Unknown::CoverageIncomplete)
    );
    o.route = Source::Observed(Route {
        unique_selection: false,
        ..route
    });
    assert_eq!(
        classify(&o, &c, Some(p)),
        Status::Conflict(Conflict::RouteAmbiguous)
    );
    o.route = Source::Observed(route);
    o.path = Source::Observed(PathEvidence {
        collection: 11,
        ..evidence
    });
    assert_eq!(
        classify(&o, &c, Some(p)),
        Status::Unknown(Unknown::PathUnconfirmed)
    );
}

#[test]
fn freshness_has_explicit_policy_and_exact_age_span_edges() {
    let (mut o, mut c, p) = fixture();
    assert_eq!(classify(&o, &c, Some(p)), Status::Observed(Path::Direct));
    c.now.ticks_ms += 1;
    assert_eq!(classify(&o, &c, Some(p)), Status::Unknown(Unknown::Stale));
    c.now.ticks_ms -= 1;
    o.started.ticks_ms -= 1;
    assert_eq!(classify(&o, &c, Some(p)), Status::Unknown(Unknown::Stale));
    for field in 0..3 {
        let (mut o, c, p) = fixture();
        match field {
            0 => o.schema += 1,
            1 => o.source_revision += 1,
            _ => o.collector_revision += 1,
        }
        assert_eq!(
            classify(&o, &c, Some(p)),
            Status::Unknown(Unknown::UnsupportedVersion)
        );
    }
    assert_eq!(
        classify(&o, &c, Some(Policy { schema: 0, ..p })),
        Status::Unknown(Unknown::PolicyMissing)
    );
}

#[test]
fn different_domains_future_and_backwards_times_never_pass() {
    for case in 0..4 {
        let (mut o, c, p) = fixture();
        let reason = match case {
            0 => {
                o.started.domain = 2;
                Unknown::ClockDomain
            }
            1 => {
                o.finished.domain = 0;
                Unknown::ClockDomain
            }
            2 => {
                o.finished.ticks_ms = c.now.ticks_ms + 1;
                Unknown::InvalidTime
            }
            _ => {
                o.started.ticks_ms = o.finished.ticks_ms + 1;
                Unknown::InvalidTime
            }
        };
        assert_eq!(classify(&o, &c, Some(p)), Status::Unknown(reason));
    }
}

#[test]
fn service_network_and_wake_changes_before_after_or_since_collection_invalidate() {
    for field in 0..3 {
        for during in [false, true] {
            let (mut o, mut c, p) = fixture();
            let e = if during { &mut o.after } else { &mut c.epoch };
            match field {
                0 => e.service = e.service.map(|v| v + 1),
                1 => e.network = e.network.map(|v| v + 1),
                _ => e.wake = e.wake.map(|v| v + 1),
            }
            assert_eq!(
                classify(&o, &c, Some(p)),
                Status::Unknown(Unknown::GenerationChanged)
            );
        }
    }
    let (o, mut c, p) = fixture();
    c.instance += 1;
    assert_eq!(
        classify(&o, &c, Some(p)),
        Status::Unknown(Unknown::GenerationChanged)
    );
}

#[test]
fn real_existing_guard_gate_has_priority_and_current_path_is_separate() {
    let guard = GuardSummary::default();
    let blocking = GuardSummary {
        provider_present: true,
        sublayer_present: true,
        block_filters: 1,
        permit_filters: 1,
    };
    let (mut o, c, p) = fixture();
    assert_eq!(
        measurement_scope(&o, &c, Some(p), clean(&guard)),
        Ok(MeasureScope::All)
    );
    o.path = Source::Unknown(Unknown::Missing);
    for phase in [
        SessionPhase::Idle,
        SessionPhase::Connected,
        SessionPhase::Transitioning,
    ] {
        assert_eq!(
            measurement_scope(
                &o,
                &c,
                None,
                Admission {
                    guard: None,
                    guard_error: true,
                    session: phase,
                    instance: c.instance,
                    epoch: c.epoch,
                    observed: c.now
                }
            ),
            Err(Status::BlockedNoSession)
        );
    }
    let Source::Observed(mut evidence) = fixture().0.path else {
        unreachable!()
    };
    evidence.path = Path::CurrentSession;
    o.path = Source::Observed(evidence);
    assert_eq!(
        measurement_scope(
            &o,
            &c,
            Some(p),
            Admission {
                guard: Some(&blocking),
                guard_error: false,
                session: SessionPhase::Connected,
                instance: c.instance,
                epoch: c.epoch,
                observed: c.now
            }
        ),
        Ok(MeasureScope::Current)
    );
    assert!(measurement_scope(&o, &c, Some(p), clean(&guard)).is_err());
    evidence.path = Path::NonDirect;
    o.path = Source::Observed(evidence);
    assert!(measurement_scope(&o, &c, Some(p), clean(&guard)).is_err());
}

#[test]
fn history_is_only_stale_measured_summary_without_current_samples_or_score() {
    for tier in [
        QualityTier::Good,
        QualityTier::Fair,
        QualityTier::Poor,
        QualityTier::Failed,
    ] {
        let history = stale_history(tier, 2).unwrap();
        assert_eq!(history.tier, QualityTier::Stale);
        assert_eq!(history.previous_tier, tier);
        assert_eq!(history.rounds, 2);
    }
    for tier in [QualityTier::Stale, QualityTier::Unmeasured] {
        assert!(stale_history(tier, 2).is_none());
    }
    assert!(stale_history(QualityTier::Good, 0).is_none());
}

#[test]
fn admission_snapshot_and_cooldown_clock_must_match_current_scope() {
    let (o, c, p) = fixture();
    let guard = GuardSummary::default();
    for case in 0..4 {
        let mut context = clean(&guard);
        let reason = match case {
            0 => {
                context.instance += 1;
                Unknown::GenerationChanged
            }
            1 => {
                context.epoch.service = context.epoch.service.map(|v| v + 1);
                Unknown::GenerationChanged
            }
            2 => {
                context.observed.domain += 1;
                Unknown::ClockDomain
            }
            _ => {
                context.observed.ticks_ms -= p.max_age_ms + 1;
                Unknown::Stale
            }
        };
        assert_eq!(
            measurement_scope(&o, &c, Some(p), context),
            Err(Status::Unknown(reason))
        );
    }
    let t = ticket(&o, &c);
    assert_eq!(
        RetryState::default().consume(
            Some(&t),
            &o,
            &c,
            Some(p),
            clean(&guard),
            Some(Instant {
                domain: 2,
                ticks_ms: 0
            })
        ),
        Err(RetryDenied::Cooldown)
    );
}

#[test]
fn explicit_retry_binds_ticket_and_consumes_once_with_existing_cooldown() {
    let (o, c, p) = fixture();
    let t = ticket(&o, &c);
    let guard = GuardSummary::default();
    let mut state = RetryState::default();
    assert_eq!(
        state.consume(None, &o, &c, Some(p), clean(&guard), None),
        Err(RetryDenied::MissingIntent)
    );
    assert_eq!(
        state.consume(
            Some(&t),
            &o,
            &c,
            Some(p),
            clean(&guard),
            Some(Instant {
                domain: 1,
                ticks_ms: 40_000
            })
        ),
        Ok(MeasureScope::All)
    );
    assert_eq!(
        state.consume(Some(&t), &o, &c, Some(p), clean(&guard), None),
        Err(RetryDenied::Replayed)
    );
    let mut state = RetryState::default();
    assert_eq!(
        state.consume(
            Some(&t),
            &o,
            &c,
            Some(p),
            clean(&guard),
            Some(Instant {
                domain: 1,
                ticks_ms: 40_001
            })
        ),
        Err(RetryDenied::Cooldown)
    );
    assert_eq!(
        state.consume(Some(&t), &o, &c, Some(p), clean(&guard), None),
        Err(RetryDenied::Replayed)
    );
}

#[test]
fn retry_rejects_nonexplicit_stale_mismatched_or_changed_observations() {
    let guard = GuardSummary::default();
    for case in 0..9 {
        let (mut o, c, p) = fixture();
        let mut t = ticket(&o, &c);
        match case {
            0 => t.explicit_user_intent = false,
            1 => t.identity.generation += 1,
            2 => t.instance += 1,
            3 => t.epoch.wake = t.epoch.wake.map(|v| v + 1),
            4 => t.collection += 1,
            5 => t.issued.domain += 1,
            6 => t.issued.ticks_ms = c.now.ticks_ms + 1,
            7 => t.issued.ticks_ms = c.now.ticks_ms - p.max_age_ms - 1,
            _ => o.after.network = o.after.network.map(|v| v + 1),
        }
        assert!(RetryState::default()
            .consume(Some(&t), &o, &c, Some(p), clean(&guard), None)
            .is_err());
    }
    let (o, c, _) = fixture();
    assert_eq!(
        RetryState::default().consume(Some(&ticket(&o, &c)), &o, &c, None, clean(&guard), None),
        Err(RetryDenied::Observation(Status::Unknown(
            Unknown::PolicyMissing
        )))
    );
}

#[test]
fn complete_single_family_evidence_still_cannot_authorize_measurement() {
    let guard = GuardSummary::default();
    for family in [Family::V4, Family::V6] {
        let (mut o, mut c, p) = fixture();
        c.family = family;
        let Source::Observed(mut route) = o.route else {
            unreachable!()
        };
        route.family = family;
        assert!(route.complete);
        o.route = Source::Observed(route);
        let Source::Observed(mut evidence) = o.path else {
            unreachable!()
        };
        evidence.family = family;
        o.path = Source::Observed(evidence);
        assert_eq!(
            classify(&o, &c, Some(p)),
            Status::Unknown(Unknown::CoverageIncomplete)
        );
        assert_eq!(
            measurement_scope(&o, &c, Some(p), clean(&guard)),
            Err(Status::Unknown(Unknown::CoverageIncomplete))
        );
        evidence.path = Path::CurrentSession;
        o.path = Source::Observed(evidence);
        assert_eq!(
            classify(&o, &c, Some(p)),
            Status::Unknown(Unknown::CoverageIncomplete)
        );
    }
}

fn omit(epoch: &mut Epoch, field: usize) {
    match field {
        0 => epoch.service = None,
        1 => epoch.network = None,
        _ => epoch.wake = None,
    }
}

#[test]
fn every_required_generation_must_be_observed_even_if_missing_values_match() {
    for field in 0..3 {
        for position in 0..4 {
            let (mut o, mut c, p) = fixture();
            match position {
                0 => omit(&mut o.before, field),
                1 => omit(&mut o.after, field),
                2 => omit(&mut c.epoch, field),
                _ => {
                    omit(&mut o.before, field);
                    omit(&mut o.after, field);
                    omit(&mut c.epoch, field);
                }
            }
            assert_eq!(
                classify(&o, &c, Some(p)),
                Status::Unknown(Unknown::GenerationMissing)
            );
        }
        let (o, c, p) = fixture();
        let guard = GuardSummary::default();
        let mut context = clean(&guard);
        omit(&mut context.epoch, field);
        assert_eq!(
            measurement_scope(&o, &c, Some(p), context),
            Err(Status::Unknown(Unknown::GenerationMissing))
        );
        let mut t = ticket(&o, &c);
        omit(&mut t.epoch, field);
        assert_eq!(
            RetryState::default().consume(Some(&t), &o, &c, Some(p), clean(&guard), None),
            Err(RetryDenied::Observation(Status::Unknown(
                Unknown::GenerationMissing
            )))
        );
    }
    let (mut o, mut c, p) = fixture();
    let absent = Epoch {
        service: None,
        network: None,
        wake: None,
    };
    o.before = absent;
    o.after = absent;
    c.epoch = absent;
    assert_eq!(
        classify(&o, &c, Some(p)),
        Status::Unknown(Unknown::GenerationMissing)
    );
}

#[test]
fn observed_zero_generations_are_distinct_from_missing() {
    let (mut o, mut c, p) = fixture();
    let zero = Epoch {
        service: Some(0),
        network: Some(0),
        wake: Some(0),
    };
    o.before = zero;
    o.after = zero;
    c.epoch = zero;
    assert_eq!(classify(&o, &c, Some(p)), Status::Observed(Path::Direct));
    let guard = GuardSummary::default();
    let mut context = clean(&guard);
    context.epoch = zero;
    assert_eq!(
        measurement_scope(&o, &c, Some(p), context),
        Ok(MeasureScope::All)
    );
}
