mod saved_landing_tests {
    use super::*;
    use crate::config_store::{plain_dir, ConfigStore};
    use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
    use crate::protocol::{
        decode_request, encode_request, Decoded, ErrorCode, Request, RequestLine, PROTOCOL_VERSION,
    };

    const SS: &[u8] = include_bytes!("../../../fixtures/exit/ss-aead-no-checkurl.yaml");

    #[test]
    fn reopen_after_repeat_and_replacement_never_needs_the_original() {
        let root = SubscriptionTestRoot::new();
        let user = standard_user();
        let mut host = host_for(&user.sid);
        host.landing_store = Some(ConfigStore::new(root.0.clone(), plain_dir));
        let mut session = ServiceSession::new(host);
        assert_eq!(session.saved_landing(&user), Ok(None));
        assert!(!root.0.join(&user.sid).exists());
        let initial = session.import_landing(EXIT_PATH, Some(&user)).unwrap();
        assert_eq!(
            session.import_landing(EXIT_PATH, Some(&user)).unwrap(),
            initial
        );
        session.host.files.get_mut(EXIT_PATH).unwrap().1 = SS.to_vec();
        let replacement = session.import_landing(EXIT_PATH, Some(&user)).unwrap();
        assert_ne!(initial, replacement);
        assert_eq!(session.saved_landing(&user).unwrap(), Some(replacement));
        session.host.files.insert(
            "replacement.yaml".into(),
            (user.sid.clone(), EXIT.as_bytes().to_vec()),
        );
        assert_eq!(
            session
                .import_landing("replacement.yaml", Some(&user))
                .unwrap(),
            initial
        );
        drop(session);
        let mut reopened = ServiceSession::new(FakeHost {
            landing_store: Some(ConfigStore::new(root.0.clone(), plain_dir)),
            ..Default::default()
        });
        assert_eq!(reopened.saved_landing(&user), Ok(Some(initial)));
        assert_eq!(reopened.saved_landing(&elevated_admin()), Ok(None));
        assert_eq!(reopened.host.log, ["store_read landing.yaml"; 2]);
    }

    #[test]
    fn reject_unusable_replacements_and_preserve_legacy_first_import() {
        let user = standard_user();
        let mut session = ServiceSession::new(host_for(&user.sid));
        session.host.files.insert(
            "parsed.yaml".into(),
            (user.sid.clone(), HY2.as_bytes().to_vec()),
        );
        let parsed = session.import_landing("parsed.yaml", Some(&user)).unwrap();
        assert!(!parsed.connect_ready);
        assert_eq!(session.saved_landing(&user), Ok(Some(parsed)));
        let initial = session.import_landing(EXIT_PATH, Some(&user)).unwrap();
        assert!(session.import_landing(SUB_PATH, Some(&user)).is_err());
        session.host.store_write_error_once = Some(StoreItem::Landing);
        session.host.files.get_mut(EXIT_PATH).unwrap().1 = SS.to_vec();
        assert!(session.import_landing(EXIT_PATH, Some(&user)).is_err());
        for unreadable in [false, true] {
            session.host.landing_read_error = unreadable;
            assert_eq!(
                session.import_landing("parsed.yaml", Some(&user)),
                Err(failed(
                    "landing is not connect-ready; saved landing unchanged"
                ))
            );
        }
        session.host.landing_read_error = false;
        assert_eq!(session.saved_landing(&user), Ok(Some(initial)));
        let key = (user.sid.clone(), StoreItem::Landing.file_name());
        assert!(session.host.store[&key] == EXIT.as_bytes());
        session.host.store.insert(key, b"broken".to_vec());
        assert!(session.saved_landing(&user).is_err());
        let valid = session.import_landing(EXIT_PATH, Some(&user)).unwrap();
        assert_eq!(session.saved_landing(&user), Ok(Some(valid)));
    }

    #[cfg(windows)]
    #[test]
    fn deny_delete_share_preserves_the_saved_copy_and_cleans_the_temporary() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = SubscriptionTestRoot::new();
        let user = standard_user();
        let mut host = host_for(&user.sid);
        host.landing_store = Some(ConfigStore::new(root.0.clone(), plain_dir));
        let mut session = ServiceSession::new(host);
        let initial = session.import_landing(EXIT_PATH, Some(&user)).unwrap();
        let dir = root.0.join(&user.sid);
        let locked = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(dir.join(StoreItem::Landing.file_name()))
            .unwrap();
        session.host.files.get_mut(EXIT_PATH).unwrap().1 = SS.to_vec();
        assert_eq!(
            session.import_landing(EXIT_PATH, Some(&user)),
            Err(failed(
                "could not store the landing: could not replace the config item"
            ))
        );
        drop(locked);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(session.saved_landing(&user), Ok(Some(initial)));
        assert!(session.import_landing(EXIT_PATH, Some(&user)).is_ok());
    }

    #[test]
    fn protocol_rejects_selector_and_legacy_requests() {
        let mut line = RequestLine::new(1, Request::SavedLanding);
        let bytes = encode_request(&line);
        assert!(matches!(
            decode_request(bytes.as_bytes()),
            Decoded::Request(_)
        ));
        line.v = 1;
        assert!(!matches!(
            decode_request(encode_request(&line).as_bytes()),
            Decoded::Request(_)
        ));
        for selector in ["null", "false", r#""other""#] {
            let wire = bytes.replace(
                r#""saved_landing""#,
                &format!(r#""saved_landing","sid":{selector}"#),
            );
            assert!(!matches!(
                decode_request(wire.as_bytes()),
                Decoded::Request(_)
            ));
        }
    }

    #[test]
    fn caller_only_no_network_no_guard_and_fixed_failures() {
        let user = standard_user();
        for unreadable in [false, true] {
            let mut host = FakeHost {
                landing_read_error: unreadable,
                ..Default::default()
            };
            host.store.insert(
                (user.sid.clone(), StoreItem::Landing.file_name()),
                EXIT.as_bytes().to_vec(),
            );
            host.store.insert(
                (elevated_admin().sid, StoreItem::Landing.file_name()),
                b"broken".to_vec(),
            );
            let mut core = ServiceCore::new(
                FakeGuard {
                    installed: true,
                    ..Default::default()
                },
                ServiceSession::new(host),
            );
            let mut conn = Connection::new();
            let hello = Request::Hello {
                version: PROTOCOL_VERSION,
                client: "test".into(),
            };
            assert!(core
                .handle(&mut conn, RequestLine::new(1, hello))
                .line
                .result
                .is_some());
            let baseline = core.guard().status_calls;
            let state = core.state();
            let read = || RequestLine::new(2, Request::SavedLanding);
            for invalid in [
                None,
                Some(crate::authz::fakes::local_system()),
                Some(CallerIdentity {
                    sid: "unknown".into(),
                    ..standard_user()
                }),
            ] {
                conn.set_caller(invalid);
                assert_eq!(
                    core.handle(&mut conn, read()).line.error.unwrap().code,
                    ErrorCode::BadRequest
                );
            }
            assert!(core.session().host.log.is_empty());
            for caller in [user.clone(), elevated_admin()] {
                conn.set_caller(Some(caller.clone()));
                let reply = core.handle(&mut conn, read()).line;
                if caller == user && !unreadable {
                    assert_eq!(
                        serde_json::to_value(reply.result.unwrap()).unwrap(),
                        serde_json::json!({
                            "type":"saved_landing", "landing":{"protocol":"vless-reality","connect_ready":true,"check_url_present":true}
                        })
                    );
                } else {
                    let error = reply.error.unwrap();
                    assert_eq!(error.code, ErrorCode::Failed);
                    assert_eq!(error.message, "saved landing unavailable");
                }
            }
            assert_eq!(core.guard().status_calls, baseline);
            assert_eq!(core.state(), state);
            assert_eq!(core.session().host.log, ["store_read landing.yaml"; 2]);
            assert!(core.session().host.fetched.is_empty());
            assert!(core.session().host.started.is_empty());
            assert_eq!(core.session().host.resolved, 0);
        }
    }
}
