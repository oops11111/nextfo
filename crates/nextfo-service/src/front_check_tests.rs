mod front_check_tests {
    use super::*;
    use crate::protocol::{FrontCheckPath as Path, FrontCheckResult as Outcome};
    fn check(c: &mut Core, tx: &mut Connection, id: &str, path: Path) -> Outcome {
        let Some(Response::FrontChecked { result }) = send(
            c,
            tx,
            Request::CheckFront {
                front_ref: id.into(),
                path,
            },
        )
        .line
        .result
        else {
            panic!()
        };
        result
    }
    #[test]
    fn no_cross_owner_replay_invalid_source_or_unprotected_check() {
        for scenario in 0..13 {
            let (mut c, mut tx) = start();
            let mut stamp = c.diagnostic_stamp().unwrap();
            match scenario {
                0 => stamp.generation += 1,
                1 => tx = hello_as(&mut c, Some(elevated_admin())),
                2 => c.guard.installed = false,
                3 => c.session.sources_changed = true,
                4 => c.session.cleanup_pending = true,
                5 => c.last_params.as_mut().unwrap().front_ref = None,
                6 => observe(&mut c, d::ProcessObservation::Unknown, false),
                7 => c.session.observation.as_mut().unwrap().context = None,
                8 => c.guard.fail_status_at = Some(c.guard.status_calls + 2),
                9 => c.session.change_sources_on_probe = true,
                10 => c.session.unpinned = true,
                11 => c.session.unpin_on_probe = true,
                _ => tx = hello_as(&mut c, Some(crate::authz::fakes::local_system())),
            }
            let result = check(&mut c, &mut tx, A, Path::Protected { stamp });
            assert!(
                matches!(result, Outcome::Unavailable | Outcome::NotActive),
                "{scenario}"
            );
            assert_eq!(
                c.session.probes,
                usize::from(matches!(scenario, 8 | 9 | 11))
            );
            assert_eq!(c.session.disconnects, 0);
            assert_eq!(c.guard.unlock_calls, 0);
            c.session.sources_changed = false;
            assert!(c.front_observations(Some(&standard_user())).is_empty());
        }
    }

    #[test]
    fn protected_success_updates_only_selected_history_and_no_port_check() {
        let (mut c, mut tx) = start();
        c.session.probe_result = Some(EgressCheck::MatchesLanding);
        assert_eq!(check(&mut c, &mut tx, A, Path::Port), Outcome::Unavailable);
        let path = Path::Protected {
            stamp: c.diagnostic_stamp().unwrap(),
        };
        assert_eq!(
            check(&mut c, &mut tx, A, path),
            Outcome::Protected {
                egress: EgressCheck::MatchesLanding
            }
        );
        let entries = c.front_observations(tx.caller());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].id, A);
        assert_ne!(entries[0].band, crate::protocol::FrontBand::Failed);
        assert_eq!(c.session.probes, 1);
        assert_eq!(c.session.connects.len(), 1);
    }

    #[test]
    fn port_check_requires_clean_idle_interactive_and_cools_down_globally() {
        for scenario in 0..7 {
            let mut c = diagnostic_core(2);
            c.guard.installed = false;
            let mut caller = Some(standard_user());
            match scenario {
                0 => c.guard.installed = true,
                1 => c.guard.fail_status = true,
                2 => c.session.cleanup_pending = true,
                3 => c.connecting = true,
                4 => caller = None,
                5 => caller = Some(crate::authz::fakes::local_system()),
                _ => caller.as_mut().unwrap().is_interactive = false,
            }
            assert_eq!(
                c.check_front(caller.as_ref(), A.into(), Path::Port, Instant::now()),
                Outcome::Unavailable
            );
            assert!(c.last_port_check.is_none());
        }
        let mut c = diagnostic_core(2);
        c.guard.installed = false;
        let now = Instant::now();
        for bad in [
            "0a1b2c3d4e5f-00",
            "0A1b2c3d4e5f-0",
            "0a1b2c3d4e5f-150",
            " 0a1b2c3d4e5f-1",
        ] {
            c.check_front(Some(&standard_user()), bad.into(), Path::Port, now);
            assert!(c.last_port_check.is_none());
        }
        c.check_front(Some(&standard_user()), A.into(), Path::Port, now);
        assert_eq!(c.last_port_check, Some(now));
        assert_eq!(
            c.check_front(
                Some(&elevated_admin()),
                B.into(),
                Path::Port,
                now + Duration::from_secs(2),
            ),
            Outcome::Busy
        );
        assert_eq!(c.last_port_check, Some(now));
        let later = now + Duration::from_secs(3);
        c.check_front(Some(&standard_user()), B.into(), Path::Port, later);
        assert_eq!(c.last_port_check, Some(later));
        assert_eq!(c.session.probes, 0);
        assert!(c.front_observations(Some(&standard_user())).is_empty());
    }

    #[test]
    fn check_front_is_v2_only_no_arbitrary_target_or_audit_payload() {
        use crate::protocol::{decode_request, Decoded};
        let request = Request::CheckFront {
            front_ref: A.into(),
            path: Path::Port,
        };
        assert!(request_mutates(&request) && crate::client::mutates(&request));
        let mut line = RequestLine::new(1, request);
        let mut value = serde_json::to_value(&line).unwrap();
        assert!(matches!(
            decode_request(&serde_json::to_vec(&value).unwrap()),
            Decoded::Request(_)
        ));
        value["request"]["path"]["port"] = serde_json::json!(443);
        assert!(matches!(
            decode_request(&serde_json::to_vec(&value).unwrap()),
            Decoded::Reject { .. }
        ));
        let mut core = diagnostic_core(4);
        let mut caller = hello_as(&mut core, Some(standard_user()));
        let sink = MemorySink::default();
        core = core.with_audit(sink.clone());
        let _ = core.handle(&mut caller, line.clone());
        assert_eq!(sink.records()[0].op, AuditOp::Check);
        assert_eq!(sink.records()[0].outcome, AuditOutcome::Checked);
        line.v = 1;
        assert!(matches!(
            decode_request(&serde_json::to_vec(&line).unwrap()),
            Decoded::Reject { close: true, .. }
        ));
        assert_eq!(
            code(&core.handle(&mut caller, line)),
            ErrorCode::VersionMismatch
        );
    }

    #[test]
    fn a_new_envelope_does_not_upgrade_an_old_handshake() {
        let mut c = diagnostic_core(3);
        let mut conn = Connection::with_caller(Some(standard_user()));
        let _ = send(
            &mut c,
            &mut conn,
            Request::Hello {
                version: 1,
                client: "test".into(),
            },
        );
        let reply = send(
            &mut c,
            &mut conn,
            Request::CheckFront {
                front_ref: A.into(),
                path: Path::Port,
            },
        );
        assert_eq!(code(&reply), ErrorCode::VersionMismatch);
        assert!(reply.close && c.last_port_check.is_none());
    }

    #[test]
    fn exact_protected_selection_is_checked_once_without_switching() {
        let (mut c, mut tx) = start();
        let path = Path::Protected {
            stamp: c.diagnostic_stamp().unwrap(),
        };
        assert_eq!(check(&mut c, &mut tx, B, path.clone()), Outcome::NotActive);
        assert_eq!(c.session.probes, 0);
        assert_eq!(
            check(&mut c, &mut tx, A, path),
            Outcome::Protected {
                egress: EgressCheck::Failed
            }
        );
        assert_eq!(c.session.probes, 1);
        assert_eq!(c.session.disconnects, 0);
        assert_eq!(c.session.connects.len(), 1);
        assert_eq!(
            c.front_observations(tx.caller())[0].band,
            crate::protocol::FrontBand::Failed
        );
    }
}
