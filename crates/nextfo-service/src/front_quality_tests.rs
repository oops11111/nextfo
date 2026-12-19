use super::*;

fn revision() -> QualityRevision {
    QualityRevision::try_from("0a1b2c3d4e5f".to_owned()).unwrap()
}
fn round(time: u64, samples: [Option<u32>; 3]) -> Round {
    Round {
        revision: revision(),
        network_generation: 7,
        completed_ms: time,
        samples,
    }
}
fn measured(samples: [Option<u32>; 3]) -> Evaluation {
    evaluate(&revision(), 7, 20, &[round(10, samples)])
}
fn quality(tier: QualityTier, score: f64, rounds: usize) -> Evaluation {
    Evaluation {
        tier,
        previous_tier: None,
        rounds,
        score: Some(score),
    }
}

#[test]
fn score_and_tier_boundaries() {
    for (samples, tier, score) in [
        ([Some(250); 3], QualityTier::Good, Some(250.0)),
        ([Some(251); 3], QualityTier::Fair, Some(251.0)),
        ([Some(600); 3], QualityTier::Fair, Some(600.0)),
        ([Some(601); 3], QualityTier::Poor, Some(601.0)),
        ([Some(300), Some(300), None], QualityTier::Fair, Some(500.0)),
        ([Some(360), Some(360), None], QualityTier::Fair, Some(600.0)),
        (
            [Some(100), None, None],
            QualityTier::Poor,
            Some(700.0 / 3.0),
        ),
        ([None; 3], QualityTier::Failed, None),
    ] {
        let result = measured(samples);
        assert_eq!(result.tier, tier);
        match (result.score(), score) {
            (Some(a), Some(b)) => assert!((a - b).abs() < 1e-9),
            (None, None) => (),
            _ => panic!("score presence"),
        }
    }
    assert_eq!(
        evaluate(&revision(), 7, 0, &[]).tier,
        QualityTier::Unmeasured
    );
}

#[test]
fn jitter_uses_range_then_nearest_rank_p90_and_median() {
    assert_eq!(
        measured([Some(100), Some(200), Some(300)]).score(),
        Some(300.0)
    );
    let result = evaluate(
        &revision(),
        7,
        20,
        &[
            round(10, [Some(100), Some(200), Some(300)]),
            round(11, [Some(400), Some(500), Some(600)]),
        ],
    );
    // Six successes: p50=350, p90=600, jitter=250.
    assert_eq!(result.score(), Some(475.0));
    let max = measured([Some(u32::MAX); 3]);
    assert_eq!(max.score(), Some(f64::from(u32::MAX)));
}

#[test]
fn only_recent_three_same_revision_nonexpired_rounds_count() {
    let mut history = vec![
        round(1, [Some(5_000); 3]),
        round(2, [Some(100); 3]),
        round(3, [Some(100); 3]),
        round(4, [Some(100); 3]),
    ];
    let mut other = round(5, [None; 3]);
    other.revision = QualityRevision::try_from("ffffffffffff".to_owned()).unwrap();
    history.push(other);
    history.push(round(100, [None; 3])); // Future.
    history.reverse();
    let result = evaluate(&revision(), 7, 5, &history);
    assert_eq!(result.rounds, 3);
    assert_eq!(result.score(), Some(100.0));
    assert_eq!(result.tier, QualityTier::Good);
}

#[test]
fn expiration_and_network_change_keep_previous_tier_without_ranking_score() {
    let history = [round(10, [Some(100); 3])];
    assert_eq!(
        evaluate(&revision(), 7, 10 + VALID_FOR_MS - 1, &history).tier,
        QualityTier::Good
    );
    for result in [
        evaluate(&revision(), 7, 10 + VALID_FOR_MS, &history),
        evaluate(&revision(), 8, 11, &history),
    ] {
        assert_eq!(result.tier, QualityTier::Stale);
        assert_eq!(result.previous_tier, Some(QualityTier::Good));
        assert_eq!(result.rounds, 1);
        assert_eq!(result.score(), None);
    }
    assert_eq!(
        evaluate(&revision(), 7, 9, &history).tier,
        QualityTier::Unmeasured
    );
    let mut mixed = history.to_vec();
    mixed.push(round(11 + VALID_FOR_MS, [Some(200); 3]));
    assert_eq!(
        evaluate(&revision(), 7, 11 + VALID_FOR_MS, &mixed).rounds,
        1
    );
}

#[test]
fn s34_stale_previous_tier_uses_only_the_latest_generation() {
    // Older generation measured Good; newest generation measured Poor.
    // Blending them would report a misleading previous tier.
    let mut history = vec![round(10, [Some(100); 3]), round(11, [Some(100); 3])];
    let mut newest = round(12, [Some(900); 3]);
    newest.network_generation = 8;
    history.push(newest);
    let result = evaluate(&revision(), 9, 13, &history);
    assert_eq!(result.tier, QualityTier::Stale);
    assert_eq!(result.previous_tier, Some(QualityTier::Poor));
    assert_eq!(result.rounds, 1);
    assert_eq!(result.score(), None);
}

#[test]
fn stable_ranking_threshold_and_under_sampled_pairs() {
    let good = QualityTier::Good;
    for (fast, rounds, expected) in [
        (80.01, 2, vec![0, 1]),
        (80.0, 2, vec![1, 0]),
        (79.0, 1, vec![0, 1]),
    ] {
        assert_eq!(
            rank_fronts(&[quality(good, 100.0, 2), quality(good, fast, rounds)]),
            expected
        );
    }
    assert_eq!(
        rank_fronts(&[quality(good, 0.0, 3), quality(good, 0.0, 3)]),
        vec![0, 1]
    );
    // A tolerance relation is non-transitive: stable adjacent insertion never
    // lets a non-significant pair cross just because a distant score differs.
    assert_eq!(
        rank_fronts(&[
            quality(good, 100.0, 3),
            quality(good, 85.0, 3),
            quality(good, 72.0, 3)
        ]),
        vec![0, 1, 2]
    );
}

#[test]
fn tiers_failures_last_direct_pinned_and_direct_comparison_strict() {
    let fronts = [
        quality(QualityTier::Failed, 0.0, 3),
        quality(QualityTier::Poor, 1_000.0, 3),
        quality(QualityTier::Good, 100.0, 3),
        quality(QualityTier::Stale, 0.0, 0),
        quality(QualityTier::Unmeasured, 0.0, 0),
    ];
    assert_eq!(
        ranked_paths(&fronts),
        vec![
            ProbeTarget::Direct,
            ProbeTarget::Front(2),
            ProbeTarget::Front(1),
            ProbeTarget::Front(4),
            ProbeTarget::Front(3),
            ProbeTarget::Front(0)
        ]
    );
    let direct = quality(QualityTier::Good, 100.0, 3);
    assert!(!faster_than_direct(
        &quality(QualityTier::Good, 80.0, 3),
        &direct
    ));
    assert!(faster_than_direct(
        &quality(QualityTier::Good, 79.99, 3),
        &direct
    ));
    assert!(!faster_than_direct(&measured([None; 3]), &direct));
}

#[test]
fn guard_gate_is_fail_closed_for_every_session_phase() {
    let clean = GuardSummary::default();
    let blocking = GuardSummary {
        provider_present: true,
        sublayer_present: true,
        permit_filters: 1,
        block_filters: 2,
    };
    for phase in [
        SessionPhase::Idle,
        SessionPhase::Connected,
        SessionPhase::Transitioning,
    ] {
        assert_eq!(
            admit(Some(&clean), false, phase),
            if phase == SessionPhase::Idle {
                Ok(MeasureScope::All)
            } else {
                Err(QualityErrorCode::BlockedNoSession)
            }
        );
        assert_eq!(
            admit(Some(&blocking), false, phase),
            if phase == SessionPhase::Connected {
                Ok(MeasureScope::Current)
            } else {
                Err(QualityErrorCode::BlockedNoSession)
            }
        );
        assert!(admit(None, false, phase).is_err());
        assert!(admit(Some(&blocking), true, phase).is_err());
    }
    for partial in [
        GuardSummary {
            provider_present: true,
            ..clean.clone()
        },
        GuardSummary {
            permit_filters: 1,
            ..clean.clone()
        },
        GuardSummary {
            block_filters: 1,
            ..clean
        },
    ] {
        assert!(admit(Some(&partial), false, SessionPhase::Idle).is_err());
        assert!(admit(Some(&partial), false, SessionPhase::Connected).is_err());
    }
}

#[test]
fn admission_equivalence_classes_allow_only_the_two_contract_pairings() {
    let phases = [
        SessionPhase::Idle,
        SessionPhase::Connected,
        SessionPhase::Transitioning,
    ];
    // Zero, ordinary nonzero and maximum counts represent the branches, not
    // an exhaustive enumeration of usize. Cross every object-presence state
    // with them so partial guards with blocks cannot gain an exit.
    for provider in [false, true] {
        for sublayer in [false, true] {
            for permits in [0, 1, usize::MAX] {
                for blocks in [0, 1, 2, usize::MAX] {
                    let guard = GuardSummary {
                        provider_present: provider,
                        sublayer_present: sublayer,
                        permit_filters: permits,
                        block_filters: blocks,
                    };
                    let clean = !provider && !sublayer && permits == 0 && blocks == 0;
                    assert_eq!(guard.is_clean(), clean);
                    for phase in phases {
                        let expected = match phase {
                            SessionPhase::Idle if clean => Ok(MeasureScope::All),
                            SessionPhase::Connected if provider && sublayer && blocks >= 2 => {
                                Ok(MeasureScope::Current)
                            }
                            _ => Err(QualityErrorCode::BlockedNoSession),
                        };
                        assert_eq!(
                            admit(Some(&guard), false, phase),
                            expected,
                            "provider={provider} sublayer={sublayer} permits={permits} blocks={blocks} phase={phase:?}"
                        );
                        // A read error overrides even an otherwise eligible
                        // clean or connected/blocking snapshot.
                        assert_eq!(
                            admit(Some(&guard), true, phase),
                            Err(QualityErrorCode::BlockedNoSession)
                        );
                    }
                }
            }
        }
    }
    for phase in phases {
        for error in [false, true] {
            assert_eq!(
                admit(None, error, phase),
                Err(QualityErrorCode::BlockedNoSession)
            );
        }
    }
}

fn candidates(n: usize) -> Vec<Candidate> {
    (0..n)
        .map(|i| Candidate {
            id: QualityFrontRef::try_from(format!("0a1b2c3d4e5f-{i}")).unwrap(),
            last_measured_ms: Some(i as u64),
            consecutive_failed_rounds: 0,
        })
        .collect()
}

#[test]
fn rotation_never_measured_oldest_and_two_failures_last() {
    let mut fronts = candidates(30);
    fronts[29].last_measured_ms = None;
    fronts[0].consecutive_failed_rounds = 2;
    let selected = rotate(&fronts, Some(28)).unwrap();
    assert_eq!(selected.len(), 26);
    assert_eq!(
        &selected[..4],
        &[
            ProbeTarget::Direct,
            ProbeTarget::Front(29),
            ProbeTarget::Front(1),
            ProbeTarget::Front(2)
        ]
    );
    assert_eq!(selected.last(), Some(&ProbeTarget::Front(28)));
    assert!(!selected.contains(&ProbeTarget::Front(0)));
    assert_eq!(rotate(&fronts, Some(1)).unwrap().len(), 25);
    assert_eq!(rotate(&[], None).unwrap(), vec![ProbeTarget::Direct]);
    assert!(rotate(&fronts, Some(30)).is_err());
    fronts[1].id = fronts[0].id.clone();
    assert!(rotate(&fronts, None).is_err());
}

#[test]
fn rotation_covers_old_items_across_rounds_without_mutating_input() {
    let mut fronts = candidates(30);
    for c in &mut fronts {
        c.last_measured_ms = None;
    }
    let first = rotate(&fronts, None).unwrap();
    for target in &first {
        if let ProbeTarget::Front(i) = *target {
            fronts[i].last_measured_ms = Some(100);
        }
    }
    let second = rotate(&fronts, None).unwrap();
    assert_eq!(
        &second[1..7],
        &(24..30).map(ProbeTarget::Front).collect::<Vec<_>>()
    );
    assert_eq!(rotate(&fronts, None).unwrap(), second);
}

#[test]
fn cooldown_uses_explicit_time_and_rejects_regression() {
    assert!(cooldown_ready(0, None));
    assert!(!cooldown_ready(100, Some(101)));
    assert!(!cooldown_ready(100 + COOLDOWN_MS - 1, Some(100)));
    assert!(cooldown_ready(100 + COOLDOWN_MS, Some(100)));
}
