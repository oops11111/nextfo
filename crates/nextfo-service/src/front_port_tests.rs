mod front_port_tests {
    use super::*;
    use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
    use crate::protocol::{
        FrontCheckPath, FrontCheckResult as Outcome, Request, RequestLine, Response,
        PROTOCOL_VERSION,
    };
    use std::{
        net::{Ipv4Addr, SocketAddr},
        sync::atomic::AtomicBool,
        time::Duration,
    };

    #[derive(Default)]
    pub(super) struct PortFixture {
        pub(super) lookups: usize,
        pub(super) calls: Vec<(SocketAddr, Duration)>,
        pub(super) success: bool,
        pub(super) change_during_lookup: bool,
        pub(super) change_during_dial: bool,
        pub(super) stop_during_lookup: bool,
        pub(super) cancel: Arc<AtomicBool>,
        pub(super) budget: Option<Duration>,
    }

    fn fixture(host: &str, port: u16) -> (FakeHost, String) {
        let mut fake = FakeHost::default();
        let copy = format!(
            "proxies:\n  - name: fixture\n    type: ss\n    server: '{host}'\n    port: {port}\n    cipher: aes-128-gcm\n    password: synthetic\n"
        ).into_bytes();
        let id = front_ref(&subscription_revision(&copy), 0);
        fake.store.insert(
            (standard_user().sid, StoreItem::SubscriptionCopy.file_name()),
            copy,
        );
        (fake, id)
    }

    #[test]
    fn saved_exit_test_requires_matching_owner_and_public_target() {
        let user = standard_user();
        for (sid, host, expected) in [
            (user.sid.as_str(), "1.1.1.1", true),
            ("other", "1.1.1.1", false),
            (user.sid.as_str(), "127.0.0.1", false),
        ] {
            let mut fake = host_for(sid);
            fake.files.get_mut(EXIT_PATH).unwrap().1 = EXIT.replace("203.0.113.10", host).into_bytes();
            fake.port.success = true;
            let mut session = ServiceSession::new(fake);
            let mut ms = None;
            let result = session.probe_front_port(
                &user,
                &crate::core::PortTarget::Exit(ExitId::parse("e1").unwrap()),
                &mut || true,
                &mut ms,
            );
            assert_eq!(result == Some(Outcome::Reachable), expected);
            assert_eq!(ms.is_some(), expected);
            assert_eq!(session.host().port.calls.len(), usize::from(expected));
        }
    }
    #[test]
    fn udp_only_subscription_has_no_tcp_target() {
        let mut fake = FakeHost::default();
        let copy = b"proxies:\n  - {name: fixture, type: hysteria2, server: edge.unit.net, port: 443, password: synthetic}\n";
        let id = front_ref(&subscription_revision(copy), 0);
        fake.store.insert(
            (standard_user().sid, StoreItem::SubscriptionCopy.file_name()),
            copy.to_vec(),
        );
        let (result, c) = run(fake, id, standard_user(), None);
        // The current front admission policy already excludes Hysteria2.
        assert_eq!(result, Outcome::Unavailable);
        assert!(c.session().host().port.calls.is_empty());
        assert_eq!(c.session().host().port.lookups, 0);
    }

    fn run(
        fake: FakeHost,
        id: String,
        caller: CallerIdentity,
        fail_at: Option<usize>,
    ) -> (Outcome, ServiceCore<FakeGuard, ServiceSession<FakeHost>>) {
        let mut c = ServiceCore::new(
            FakeGuard {
                fail_status_at: fail_at,
                ..Default::default()
            },
            ServiceSession::new(fake),
        );
        let mut conn = Connection::with_caller(Some(caller));
        let req = |request| RequestLine::new(1, request);
        assert!(c
            .handle(
                &mut conn,
                req(Request::Hello {
                    version: PROTOCOL_VERSION,
                    client: "test".into()
                })
            )
            .line
            .error
            .is_none());
        let Some(Response::FrontChecked { result }) = c
            .handle(
                &mut conn,
                req(Request::CheckFront {
                    front_ref: id,
                    path: FrontCheckPath::Port,
                }),
            )
            .line
            .result
        else {
            panic!()
        };
        let host = c.session().host();
        assert!(host.started.is_empty() && host.fetched.is_empty());
        assert_eq!(c.guard().unlock_calls, 0);
        assert!(
            matches!(c.handle(&mut conn,req(Request::FrontObservations)).line.result,Some(Response::FrontObservations{entries}) if entries.is_empty())
        );
        (result, c)
    }

    fn first() -> IpAddr {
        Ipv4Addr::new(223, 5, 5, 5).into()
    }
    fn second() -> IpAddr {
        Ipv4Addr::new(8, 8, 8, 8).into()
    }

    #[test]
    fn checks_only_one_pinned_address_with_no_fallback_and_no_http() {
        for success in [true, false] {
            let (mut fake, id) = fixture("edge.unit.net", 443);
            fake.dns
                .insert("edge.unit.net.".into(), vec![first(), second()]);
            fake.port.success = success;
            let (outcome, c) = run(fake, id, standard_user(), None);
            assert_eq!(
                outcome,
                if success {
                    Outcome::Reachable
                } else {
                    Outcome::Unreachable
                }
            );
            let h = c.session().host();
            assert_eq!(h.port.lookups, 1);
            assert_eq!(h.port.calls.len(), 1);
            assert_eq!(h.port.calls[0].0, SocketAddr::new(first(), 443));
            assert!(h.port.calls[0].1 <= Duration::from_millis(1500));
        }
    }

    #[test]
    fn refuses_guard_change_before_lookup_before_dial_and_after_dial() {
        for at in 1..=5 {
            let (mut fake, id) = fixture("edge.unit.net", 443);
            fake.dns.insert("edge.unit.net.".into(), vec![first()]);
            fake.port.success = true;
            let (outcome, c) = run(fake, id, standard_user(), Some(at));
            assert_eq!(outcome, Outcome::Unavailable, "{at}");
            let port = &c.session().host().port;
            assert_eq!(port.lookups, usize::from(at > 2));
            assert_eq!(port.calls.len(), usize::from(at > 3));
        }
    }

    #[test]
    fn refuses_wrong_copy_mixed_answers_cancellation_timeout_and_stale_results() {
        for scenario in 0..9 {
            let (mut fake, mut id) = fixture("edge.unit.net", 443);
            fake.dns.insert("edge.unit.net.".into(), vec![first()]);
            fake.port.success = true;
            let mut user = standard_user();
            match scenario {
                0 => id = "000000000000-0".into(),
                1 => user = elevated_admin(),
                2 => fake.port.budget = Some(Duration::ZERO),
                3 => fake.port.change_during_lookup = true,
                4 => fake.port.stop_during_lookup = true,
                5 => fake.dns.clear(),
                6 => fake
                    .dns
                    .get_mut("edge.unit.net.")
                    .unwrap()
                    .push(Ipv4Addr::LOCALHOST.into()),
                7 => fake.port.change_during_dial = true,
                _ => id.replace_range(13.., "1"),
            }
            let (outcome, c) = run(fake, id, user, None);
            assert_eq!(outcome, Outcome::Unavailable, "{scenario}");
            let port = &c.session().host().port;
            assert_eq!(port.calls.len(), usize::from(scenario == 7));
            if scenario < 3 || scenario == 8 {
                assert_eq!(port.lookups, 0);
            }
        }
    }

    #[test]
    fn literal_address_skips_dns_and_special_targets_do_not_dial() {
        for (host, port) in [
            ("127.0.0.1", 443),
            ("::1", 443),
            ("10.1.1.1", 443),
            ("edge.unit.net", 7897),
            ("host.local", 443),
            ("localhost", 443),
            ("intranet", 443),
        ] {
            let (fake, id) = fixture(host, port);
            let (outcome, c) = run(fake, id, standard_user(), None);
            assert_eq!(outcome, Outcome::Unavailable);
            let port = &c.session().host().port;
            assert_eq!(port.lookups, 0);
            assert!(port.calls.is_empty());
        }
        let (fake, id) = fixture(&first().to_string(), 443);
        let (outcome, c) = run(fake, id, standard_user(), None);
        assert_eq!(outcome, Outcome::Unreachable);
        let port = &c.session().host().port;
        assert_eq!(port.lookups, 0);
        assert_eq!(port.calls.len(), 1);
    }
}
