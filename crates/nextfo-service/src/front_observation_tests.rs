mod front_observations_cases {
    use super::*;
    use crate::protocol::{decode_request, Decoded, FrontBand, FrontObservation};

    fn history(c: &mut Core, tx: &mut Connection) -> Vec<FrontObservation> {
        let Some(Response::FrontObservations { entries }) =
            send(c, tx, Request::FrontObservations).line.result
        else {
            panic!()
        };
        entries
    }

    fn check(c: &mut Core, tx: &mut Connection, result: EgressCheck) {
        c.session.probe_result = Some(result);
        let response = send(c, tx, Request::Check { egress: true });
        assert!(matches!(response.line.result, Some(Response::Check { .. })));
    }

    #[test]
    fn read_only_v2_is_count_audited_and_contains_no_name_or_raw_timing() {
        let (mut c, mut tx) = start();
        let request = Request::FrontObservations;
        assert!(!request_mutates(&request));
        assert!(!crate::client::mutates(&request));
        let mut line = RequestLine::new(1, request);
        assert!(matches!(
            decode_request(&serde_json::to_vec(&line).unwrap()),
            Decoded::Request(_)
        ));
        line.v = 1;
        assert!(matches!(
            decode_request(&serde_json::to_vec(&line).unwrap()),
            Decoded::Reject { close: true, .. }
        ));
        assert!(history(&mut c, &mut tx).is_empty());
        tick(&mut c, Instant::now(), A).unwrap();
        let sink = MemorySink::default();
        c = c.with_audit(sink.clone());
        let entries = history(&mut c, &mut tx);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, A);
        assert_eq!(entries[0].band, FrontBand::Failed);
        assert!((1..=1800).contains(&entries[0].expires_in_secs));
        assert_eq!(
            serde_json::to_value(&entries[0]).unwrap(),
            serde_json::json!({
                "id": A, "band": "failed", "expires_in_secs": entries[0].expires_in_secs
            })
        );
        assert_eq!(
            sink.records()[0].outcome,
            AuditOutcome::FrontsListed { count: 1 }
        );
        check(&mut c, &mut tx, EgressCheck::Unverified);
        assert!(history(&mut c, &mut tx).is_empty());
        assert_eq!(c.session.probes, 2);
    }

    #[test]
    fn observations_require_the_owner_current_generation_process_guard_and_sources() {
        for scenario in 0..9 {
            let (mut c, mut tx) = start();
            match scenario {
                0 => {
                    c.session
                        .observation
                        .as_mut()
                        .unwrap()
                        .stamp
                        .as_mut()
                        .unwrap()
                        .generation += 1
                }
                1 => c.session.observation.as_mut().unwrap().context = None,
                2 => observe(&mut c, d::ProcessObservation::Unknown, false),
                3 => c.guard.fail_status_at = Some(c.guard.status_calls + 2),
                4 => c.session.sources_changed = true,
                5 => c.session.change_sources_on_probe = true,
                6 => c.last_params.as_mut().unwrap().front_ref = None,
                7 => c.guard.installed = false,
                _ => c.session.cleanup_pending = true,
            }
            check(&mut c, &mut tx, EgressCheck::MatchesLanding);
            c.session.sources_changed = false;
            assert!(history(&mut c, &mut tx).is_empty(), "{scenario}");
        }
    }

    #[test]
    fn another_sid_cannot_read_or_replace_a_sample_and_unlisted_ids_stay_hidden() {
        let (mut c, mut tx) = start();
        check(&mut c, &mut tx, EgressCheck::Failed);
        for caller in [None, Some(elevated_admin())] {
            let mut other = hello_as(&mut c, caller);
            check(&mut c, &mut other, EgressCheck::MatchesLanding);
            assert!(history(&mut c, &mut other).is_empty());
        }
        assert_eq!(history(&mut c, &mut tx)[0].band, FrontBand::Failed);
        c.session.watch_list = Some(vec![]);
        assert!(history(&mut c, &mut tx).is_empty());
    }

    #[test]
    fn network_even_idle_import_update_and_changed_files_clear_results() {
        for scenario in 0..6 {
            let (mut c, mut tx) = start();
            check(&mut c, &mut tx, EgressCheck::MatchesLanding);
            assert_eq!(history(&mut c, &mut tx).len(), 1);
            match scenario {
                0 => {
                    c.on_network_change();
                }
                1 => {
                    send(&mut c, &mut tx, Request::Disconnect);
                    assert_eq!(history(&mut c, &mut tx).len(), 1);
                    assert_eq!(c.on_network_change(), NetChangeReport::NoSession);
                }
                2 => {
                    // S-42: imports need an idle session.
                    send(&mut c, &mut tx, Request::Disconnect);
                    assert!(send(
                        &mut c,
                        &mut tx,
                        Request::ImportLanding {
                            path: "local.yaml".into()
                        }
                    )
                    .line
                    .error
                    .is_none());
                }
                3 => {
                    // S-42: imports need an idle session.
                    send(&mut c, &mut tx, Request::Disconnect);
                    assert!(send(
                        &mut c,
                        &mut tx,
                        Request::ImportSubscription {
                            path: "local.yaml".into()
                        }
                    )
                    .line
                    .error
                    .is_none());
                }
                4 => {
                    assert!(send(&mut c, &mut tx, update(None)).line.error.is_none());
                }
                _ => {
                    c.session.sources_changed = true;
                    assert!(history(&mut c, &mut tx).is_empty());
                    c.session.sources_changed = false;
                }
            }
            assert!(history(&mut c, &mut tx).is_empty(), "{scenario}");
            assert_eq!(c.session.probes, 1);
        }
    }

    #[test]
    fn watch_rechecks_sources_and_discards_a_late_result() {
        let (mut c, mut tx) = start();
        check(&mut c, &mut tx, EgressCheck::MatchesLanding);
        c.session.change_sources_on_probe = true;
        assert!(tick(&mut c, Instant::now(), A).is_err());
        c.session.sources_changed = false;
        assert!(history(&mut c, &mut tx).is_empty());
        assert_eq!(c.session.disconnects, 0);
    }

    #[test]
    fn replacement_prefers_a_measured_front_and_never_retries_a_failed_one() {
        const C: &str = "0a1b2c3d4e5f-2";
        for (result, expected) in [
            (EgressCheck::MatchesLanding, Some(A)),
            (EgressCheck::Failed, Some(C)),
            (EgressCheck::Failed, None),
        ] {
            let (mut c, mut tx) = start();
            check(&mut c, &mut tx, result);
            let mut params = c.last_params.clone().unwrap();
            params.front_ref = Some(B.into());
            send(&mut c, &mut tx, Request::Disconnect);
            assert!(send(&mut c, &mut tx, Request::Connect { params })
                .line
                .error
                .is_none());
            observe(&mut c, d::ProcessObservation::Running, false);
            if expected.is_some() {
                c.session.watch_list = Some(
                    [A, B, C]
                        .into_iter()
                        .map(|id| FrontEntry {
                            id: id.into(),
                            name: "fixture".into(),
                            protocol: "ss".into(),
                        })
                        .collect(),
                );
            }
            c.session.probe_result = Some(EgressCheck::Failed);
            let health = misses(&mut c, Instant::now(), B).unwrap();
            assert_eq!(
                health,
                if expected.is_some() {
                    FrontHealth::Switched
                } else {
                    FrontHealth::Exhausted
                }
            );
            assert_eq!(
                c.session
                    .connects
                    .get(2)
                    .and_then(|p| p.front_ref.as_deref()),
                expected
            );
            assert_eq!(c.session.probes, 4);
            assert_eq!(c.guard.unlock_calls, 0);
        }
    }
}
