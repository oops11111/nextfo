// Included in core::tests. No service, network, or wall-clock waits.
mod watch_cases {
    use super::*;
    include!("front_observation_tests.rs");
    include!("front_check_tests.rs");
    use std::time::{Duration, Instant};
    const A: &str = "0a1b2c3d4e5f-0";
    const B: &str = "0a1b2c3d4e5f-1";
    fn observe(c: &mut Core, process: d::ProcessObservation, invalidated: bool) {
        c.session.observation = Some(d::BackendObservation {
            context: Some(c.observation_context.clone()),
            stamp: c.diagnostic_stamp(),
            process,
            invalidated,
            ..Default::default()
        });
    }
    fn start() -> (Core, Connection) {
        let mut c = diagnostic_core(3);
        let mut tx = hello_as(&mut c, Some(standard_user()));
        let params = ConnectParams {
            exit_file: String::new(),
            imported_landing: true,
            stored_subscription: true,
            front_ref: Some(A.into()),
            ..params(false)
        };
        assert_eq!(
            send(&mut c, &mut tx, Request::Connect { params })
                .line
                .result,
            Some(Response::Connected)
        );
        observe(&mut c, d::ProcessObservation::Running, false);
        c.session.probe_result = Some(EgressCheck::Failed);
        (c, tx)
    }
    fn tick(c: &mut Core, now: Instant, id: &str) -> Result<FrontHealth, ProtocolError> {
        let r = c.watch_front(
            Some(&standard_user()),
            id.into(),
            c.diagnostic_stamp().unwrap(),
            now,
        )?;
        let Response::FrontWatch { state, front_ref } = r else {
            panic!()
        };
        assert_eq!(
            c.last_params.as_ref().unwrap().front_ref.as_ref(),
            Some(&front_ref)
        );
        Ok(state)
    }
    fn misses(c: &mut Core, t: Instant, id: &str) -> Result<FrontHealth, ProtocolError> {
        for i in [0, 30] {
            assert_eq!(
                tick(c, t + Duration::from_secs(i), id).unwrap(),
                FrontHealth::Suspect
            );
        }
        tick(c, t + Duration::from_secs(60), id)
    }
    #[test]
    fn restricted_watch_never_falls_back_to_unselected_peer() {
        let (mut c, _) = start();
        let t = Instant::now();
        assert!(c
            .watch_limited(
                Some(&standard_user()),
                A.into(),
                c.diagnostic_stamp().unwrap(),
                t,
                Some(&[B.into()])
            )
            .is_err());
        for delay in [0, 30, 60] {
            let reply = c
                .watch_limited(
                    Some(&standard_user()),
                    A.into(),
                    c.diagnostic_stamp().unwrap(),
                    t + Duration::from_secs(delay),
                    Some(&[A.into()]),
                )
                .unwrap();
            if delay == 60 {
                assert!(matches!(
                    reply,
                    Response::FrontWatch {
                        state: FrontHealth::Exhausted,
                        ..
                    }
                ));
            }
        }
        assert_eq!(c.session.connects.len(), 1);
        assert_eq!(c.guard.unlock_calls, 0);
        assert!(c.guard.installed);
    }
    #[test]
    fn switch_once_after_three_spaced_misses_no_direct_no_loop() {
        let (mut c, _) = start();
        let t = Instant::now();
        assert_eq!(misses(&mut c, t, A).unwrap(), FrontHealth::Switched);
        assert_eq!(c.session.probes, 3);
        assert_eq!(c.session.disconnects, 1);
        assert_eq!(c.session.connects[1].front_ref.as_deref(), Some(B));
        observe(&mut c, d::ProcessObservation::Running, false);
        assert_eq!(
            misses(&mut c, t + Duration::from_secs(90), B).unwrap(),
            FrontHealth::Exhausted
        );
        assert_eq!(c.guard.unlock_calls, 0);
        assert!(c.guard.installed);
        assert_eq!(c.state, SessionState::Idle);
        assert_eq!(c.session.connects.len(), 2);
        assert!(tick(&mut c, t + Duration::from_secs(210), B).is_err());
    }
    #[test]
    fn success_or_ambiguous_result_breaks_the_streak() {
        for (probe, want) in [
            (EgressCheck::MatchesLanding, FrontHealth::Healthy),
            (EgressCheck::NoCheckUrl, FrontHealth::Unknown),
            (EgressCheck::DiffersFromLanding, FrontHealth::Unknown),
            (EgressCheck::Unverified, FrontHealth::Unknown),
        ] {
            let (mut c, _) = start();
            let t = Instant::now();
            let at = |s| t + Duration::from_secs(s);
            tick(&mut c, t, A).unwrap();
            assert_eq!(tick(&mut c, at(29), A).unwrap(), FrontHealth::Waiting);
            assert_eq!(c.session.probes, 1);
            tick(&mut c, at(30), A).unwrap();
            c.session.probe_result = Some(probe);
            assert_eq!(tick(&mut c, at(60), A).unwrap(), want);
            c.session.probe_result = Some(EgressCheck::Failed);
            assert_eq!(tick(&mut c, at(90), A).unwrap(), FrontHealth::Suspect);
            assert_eq!(c.session.disconnects, 0);
        }
    }
    #[test]
    fn refusal_never_probes_or_stops_on_stale_wrong_owner_direct_or_dirty_inputs() {
        for scenario in 0..9 {
            let (mut c, _) = start();
            let mut stamp = c.diagnostic_stamp().unwrap();
            let mut caller = standard_user();
            match scenario {
                0 => stamp.generation += 1,
                1 => caller = elevated_admin(),
                2 => c.guard.installed = false,
                3 => c.guard.fail_status = true,
                4 => c.session.sources_changed = true,
                5 => c.last_params.as_mut().unwrap().front_ref = None,
                6 => c.unlock_on_exit = true,
                7 => observe(&mut c, d::ProcessObservation::Unknown, false),
                _ => stamp.instance = d::InstanceId::from_bytes([7; 16]),
            }
            assert!(
                c.watch_front(Some(&caller), A.into(), stamp, Instant::now())
                    .is_err(),
                "{scenario}"
            );
            assert_eq!(
                (
                    c.session.probes,
                    c.session.disconnects,
                    c.guard.unlock_calls
                ),
                (0, 0, 0)
            );
        }
    }
    #[test]
    fn supervisor_requires_current_exit_even_after_an_unreadable_observation() {
        let (mut c, _) = start();
        observe(&mut c, d::ProcessObservation::Exited, true);
        let stale = c.session.observation.clone();
        observe(&mut c, d::ProcessObservation::Unknown, true);
        c.reap_exited_child();
        assert!(c.session.cleanup_pending);
        assert_eq!(c.session.disconnects, 0);
        c.session.observation = stale;
        c.reap_exited_child();
        assert_eq!(c.session.disconnects, 0, "reject prior generation");
        observe(&mut c, d::ProcessObservation::Exited, false);
        c.reap_exited_child();
        c.reap_exited_child();
        assert_eq!(c.state(), SessionState::Idle);
        assert_eq!(c.session.disconnects, 1);
        assert_eq!(c.guard.unlock_calls, 0);
        assert_eq!(c.session.connects.len(), 1);
    }

    #[test]
    fn killed_child_retry_then_disconnect_retires_each_generation_once() {
        let (mut c, mut tx) = start();
        for round in 1..=3 {
            observe(&mut c, d::ProcessObservation::Exited, true);
            c.reap_exited_child();
            assert_eq!(c.state(), SessionState::Idle);
            assert_eq!(
                send(&mut c, &mut tx, Request::Retry).line.result,
                Some(Response::Connected)
            );
            observe(&mut c, d::ProcessObservation::Running, false);
            assert_eq!(
                send(&mut c, &mut tx, Request::Disconnect).line.result,
                Some(Response::Disconnected { block_kept: true })
            );
            assert_eq!(c.session.disconnects, round * 2);
            assert!(!c.session.cleanup_pending);
            assert_eq!(c.guard.unlock_calls, 0);
            if round < 3 {
                let params = c.session.connects[0].clone();
                assert_eq!(
                    send(&mut c, &mut tx, Request::Connect { params })
                        .line
                        .result,
                    Some(Response::Connected)
                );
            }
        }
    }

    #[test]
    fn idle_reaper_restores_once_and_preserves_authorized_watch() {
        let (mut c, _) = start();
        c.reap_exited_child();
        assert_eq!(c.session.disconnects, 0);
        observe(&mut c, d::ProcessObservation::Exited, true);
        c.reap_exited_child();
        c.reap_exited_child();
        assert_eq!(c.state(), SessionState::Idle);
        assert_eq!(c.session.disconnects, 1);
        assert_eq!(c.session.connects.len(), 1);
        assert_eq!(c.guard.unlock_calls, 0);
        observe(&mut c, d::ProcessObservation::NotStarted, false);
        assert_eq!(tick(&mut c, Instant::now(), A).unwrap(), FrontHealth::Switched);
        assert_eq!(c.session.disconnects, 1);
    }

    #[test]
    fn idle_reaper_stops_after_restore_error_and_keeps_owner() {
        let (mut c, _) = start();
        c.session.fail_disconnect = true;
        c.session.retain_failed_cleanup = true;
        observe(&mut c, d::ProcessObservation::Exited, true);
        c.reap_exited_child();
        observe(&mut c, d::ProcessObservation::Exited, false);
        c.reap_exited_child();
        assert_eq!(c.session.disconnects, 1);
        assert!(c.session.cleanup_pending);
        assert!(c.check_session_owner(Some(&filtered_admin())).is_err());
        assert_eq!(c.guard.unlock_calls, 0);
    }

    #[test]
    fn passive_exit_recovery_only_with_current_exited_evidence() {
        let (mut c, mut tx) = start();
        observe(&mut c, d::ProcessObservation::Exited, true);
        send(&mut c, &mut tx, Request::Status);
        assert_eq!(c.session.connects.len(), 1);
        assert!(c.session.cleanup_pending);
        observe(&mut c, d::ProcessObservation::Exited, false);
        assert_eq!(
            tick(&mut c, Instant::now(), A).unwrap(),
            FrontHealth::Switched
        );
        assert_eq!(c.session.probes, 0);
        assert_eq!(c.session.disconnects, 1);
        assert_eq!(c.guard.unlock_calls, 0);
    }
    #[test]
    fn restore_error_or_changed_list_prevents_reconnect() {
        for restore in [true, false] {
            let (mut c, _) = start();
            c.session.fail_disconnect = restore;
            c.session.retain_failed_cleanup = restore;
            c.session.fail_list = !restore;
            assert!(misses(&mut c, Instant::now(), A).is_err());
            assert_eq!(c.session.disconnects, usize::from(restore));
            assert_eq!(c.session.connects.len(), 1);
            assert_eq!(c.guard.unlock_calls, 0);
        }
    }
    #[test]
    fn start_failure_does_not_probe_or_retry_direct_while_blocked() {
        let (mut c, _) = start();
        let t = Instant::now();
        c.session.fail_connect = true;
        assert_eq!(misses(&mut c, t, A).unwrap(), FrontHealth::Trying);
        observe(&mut c, d::ProcessObservation::NotStarted, false);
        assert_eq!(
            tick(&mut c, t + Duration::from_secs(90), B).unwrap(),
            FrontHealth::Exhausted
        );
        assert_eq!(c.session.connects.len(), 2);
        assert_eq!(c.session.probes, 3);
        assert!(c.guard.installed);
        assert_eq!(c.guard.unlock_calls, 0);
    }
    #[test]
    fn failed_backup_then_success_uses_a_third_node_and_never_repeats_the_first() {
        let (mut c, _) = start();
        let t = Instant::now();
        let third = "0a1b2c3d4e5f-2";
        c.session.watch_list = Some(
            [A, B, third]
                .into_iter()
                .map(|id| FrontEntry {
                    id: id.into(),
                    name: "fixture".into(),
                    protocol: "ss".into(),
                })
                .collect(),
        );
        c.session.fail_connect = true;
        assert_eq!(misses(&mut c, t, A).unwrap(), FrontHealth::Trying);
        c.session.fail_connect = false;
        observe(&mut c, d::ProcessObservation::NotStarted, false);
        assert_eq!(
            tick(&mut c, t + Duration::from_secs(90), B).unwrap(),
            FrontHealth::Switched
        );
        assert_eq!(
            c.session
                .connects
                .iter()
                .map(|p| p.front_ref.as_deref())
                .collect::<Vec<_>>(),
            [Some(A), Some(B), Some(third)]
        );
        assert_eq!((c.session.disconnects, c.session.probes), (1, 3));
        observe(&mut c, d::ProcessObservation::Running, false);
        c.session.probe_result = Some(EgressCheck::MatchesLanding);
        assert_eq!(
            tick(&mut c, t + Duration::from_secs(120), third).unwrap(),
            FrontHealth::Healthy
        );
        assert!(c.guard.installed);
        assert_eq!(c.guard.unlock_calls, 0);
    }
    #[test]
    fn manual_disconnect_invalidates_a_queued_tick_and_wire_is_mutating() {
        let (mut c, mut tx) = start();
        let request = Request::WatchFront {
            front_ref: A.into(),
            stamp: c.diagnostic_stamp().unwrap(),
        };
        assert!(request_mutates(&request));
        assert!(crate::client::mutates(&request));
        let wire = serde_json::to_string(&request).unwrap();
        assert_eq!(serde_json::from_str::<Request>(&wire).unwrap(), request);
        assert!(matches!(
            send(&mut c, &mut tx, request.clone()).line.result,
            Some(Response::FrontWatch {
                state: FrontHealth::Suspect,
                ..
            })
        ));
        send(&mut c, &mut tx, Request::Disconnect);
        assert!(send(&mut c, &mut tx, request).line.error.is_some());
        assert_eq!(
            (
                c.session.probes,
                c.session.disconnects,
                c.session.connects.len()
            ),
            (1, 1, 1)
        );
    }
}
