// Actual framing + Core + ServiceSession + temp ConfigStore; HTTP/guard/runtime stay fake.
#[test]
fn service_subscription_contract_keeps_copy_and_url_on_url_write_failure() {
    use crate::core::{fakes::FakeGuard, ServiceCore};
    use crate::protocol::{
        decode_response, encode_request, ErrorCode, Request, RequestLine, Response,
        PROTOCOL_VERSION,
    };
    use std::io::Cursor;
    use std::sync::Mutex;

    let caller = standard_user();
    let copy_key = (caller.sid.clone(), StoreItem::SubscriptionCopy.file_name());
    let url_key = (caller.sid.clone(), StoreItem::SubscriptionUrl.file_name());
    let old_copy = SUB.as_bytes().to_vec();
    let old_url = SUB_URL.as_bytes().to_vec();
    let new_url = "https://subscription.invalid/revision-two";
    let new_copy = format!("{SUB}\n# revision two\n").into_bytes();
    let mut host = host_for(&caller.sid);
    host.store.insert(copy_key.clone(), old_copy.clone());
    host.store.insert(url_key.clone(), old_url.clone());
    host.http.insert(new_url.into(), Ok(new_copy));
    host.store_write_error_once = Some(StoreItem::SubscriptionUrl);
    let core = Mutex::new(ServiceCore::new(
        FakeGuard::default(),
        ServiceSession::new(host),
    ));
    let input = [
        Request::Hello {
            version: PROTOCOL_VERSION,
            client: "subscription-contract".into(),
        },
        Request::ListFronts,
        Request::UpdateSubscription {
            url: Some(SecretUrl(new_url.into())),
        },
        Request::ListFronts,
    ]
    .into_iter()
    .enumerate()
    .map(|(i, request)| encode_request(&RequestLine::new(i as u64 + 1, request)))
    .collect::<String>();
    let mut output = Vec::new();
    crate::server::serve_connection(&core, Cursor::new(input), &mut output, || Ok(Some(caller)))
        .unwrap();
    let replies: Vec<_> = output
        .split(|b| *b == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| decode_response(line).unwrap())
        .collect();
    assert_eq!(replies.len(), 4);
    let Response::Fronts { fronts: before, .. } = replies[1].result.as_ref().unwrap() else {
        panic!("expected old valid fronts");
    };
    assert!(!before.is_empty());
    assert_eq!(replies[2].error.as_ref().unwrap().code, ErrorCode::Failed);
    let Response::Fronts { fronts: after, .. } = replies[3].result.as_ref().unwrap() else {
        panic!("expected retained valid fronts");
    };
    let locked = core.lock().unwrap();
    let host = locked.session().host();
    assert!(
        host.store_write_error_once.is_none(),
        "URL fault must be consumed"
    );
    assert!(
        host.started.is_empty(),
        "subscription update must not start a session"
    );
    assert_eq!(host.live_pins.get(), 0);
    assert_eq!(locked.guard().unlock_calls, 0);
    assert_eq!(host.fetched.len(), 1);
    assert!(
        host.store.get(&url_key) == Some(&old_url),
        "failure must preserve previous URL"
    );
    assert!(
        host.store.get(&copy_key) == Some(&old_copy),
        "URL write failure must preserve previous subscription copy"
    );
    assert!(
        after == before,
        "failed update must preserve the listed fronts and opaque refs"
    );
    for old in before {
        assert!(
            resolve_front_ref(host.store.get(&copy_key).unwrap(), &old.id).is_ok(),
            "failed update must preserve old reference validity"
        );
    }
}

// Ordinary unique temp directory only; all files/handles are closed before removal.
struct SubscriptionTestRoot(std::path::PathBuf);
impl SubscriptionTestRoot {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let path = std::env::temp_dir().join(format!(
            "nextfo-subscription-contract-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for SubscriptionTestRoot {
    fn drop(&mut self) {
        let removed = std::fs::remove_dir_all(&self.0);
        if !std::thread::panicking() {
            assert!(removed.is_ok(), "temporary store cleanup failed");
        }
    }
}

#[test]
fn service_subscription_contract_success_changes_revision_and_rejects_stale_without_start() {
    use crate::core::{fakes::FakeGuard, ServiceCore};
    use crate::protocol::{
        decode_response, encode_request, ErrorCode, Request, RequestLine, Response, ResponseLine,
        PROTOCOL_VERSION,
    };
    use std::{io::Cursor, sync::Mutex};
    type Core = ServiceCore<FakeGuard, ServiceSession<FakeHost>>;
    fn wire(
        core: &Mutex<Core>,
        caller: &crate::authz::CallerIdentity,
        requests: Vec<Request>,
    ) -> Vec<ResponseLine> {
        let input = std::iter::once(Request::Hello {
            version: PROTOCOL_VERSION,
            client: "subscription-contract".into(),
        })
        .chain(requests)
        .enumerate()
        .map(|(i, r)| encode_request(&RequestLine::new(i as u64 + 1, r)))
        .collect::<String>();
        let mut output = Vec::new();
        crate::server::serve_connection(core, Cursor::new(input), &mut output, || {
            Ok(Some(caller.clone()))
        })
        .unwrap();
        output
            .split(|b| *b == b'\n')
            .filter(|r| !r.is_empty())
            .map(|r| decode_response(r).unwrap())
            .collect()
    }
    let caller = standard_user();
    let mut h = host_for(&caller.sid);
    h.store.insert(
        (caller.sid.clone(), StoreItem::SubscriptionCopy.file_name()),
        SUB.as_bytes().to_vec(),
    );
    h.http.insert(
        SUB_URL.into(),
        Ok(format!("{SUB}\n# new revision\n").into_bytes()),
    );
    let core = Mutex::new(ServiceCore::new(
        FakeGuard::default(),
        ServiceSession::new(h),
    ));
    let old = wire(&core, &caller, vec![Request::ListFronts]);
    let Some(Response::Fronts { fronts, .. }) = &old[1].result else {
        panic!("expected old list")
    };
    let oldref = fronts[0].id.clone();
    let stale = ConnectParams {
        stored_subscription: true,
        front_ref: Some(oldref.clone()),
        ..params()
    };
    let replies = wire(
        &core,
        &caller,
        vec![
            Request::UpdateSubscription {
                url: Some(sub_url()),
            },
            Request::ListFronts,
            Request::Connect { params: stale },
        ],
    );
    assert!(
        matches!(replies[1].result,Some(Response::SubscriptionUpdated{usable_fronts,..}) if usable_fronts>0)
    );
    let Some(Response::Fronts { fronts, .. }) = &replies[2].result else {
        panic!("expected updated list")
    };
    assert!(fronts.iter().all(|f| f.id != oldref));
    let error = replies[3].error.as_ref().unwrap();
    assert_eq!(error.code, ErrorCode::Failed);
    assert_eq!(error.message, STALE_FRONT_REF);
    let core = core.lock().unwrap();
    assert!(core.session().host().started.is_empty());
    assert_eq!(core.session().host().live_pins.get(), 0);
    assert_eq!(core.guard().unlock_calls, 0);
}

// E compatibility goldens: characterize the current policy before extracting
// capabilities. These tests never start a runtime, resolve, fetch or use a pipe.
fn e_compat_copy(order: &[&str]) -> Vec<u8> {
    let mut text = String::from("proxies:\n");
    for name in order {
        if *name == "skip" {
            text.push_str("  - name: skipped\n    type: wireguard\n    server: skipped.invalid\n    port: 51820\n");
        } else {
            assert!(matches!(*name, "a" | "b" | "c"));
            text.push_str(&format!("  - name: {name}\n    type: ss\n    server: {name}.invalid\n    port: 443\n    cipher: aes-128-gcm\n    password: fixture-only\n"));
        }
    }
    text.into_bytes()
}

#[test]
fn e_compat_golden_same_copy_has_stable_refs_and_exact_mapping() {
    let bytes = e_compat_copy(&["a", "skip", "b"]);
    assert_eq!(subscription_revision(&bytes), "cf6ec7f452ff");
    let caller = standard_user();
    let mut host = host_for(&caller.sid);
    host.store.insert(
        (caller.sid.clone(), StoreItem::SubscriptionCopy.file_name()),
        bytes.clone(),
    );
    let mut session = ServiceSession::new(host);
    let first = session.list_fronts(Some(&caller)).unwrap();
    assert_eq!(first, session.list_fronts(Some(&caller)).unwrap());
    assert_eq!(first.skipped, 1);
    assert_eq!(first.unlisted, 0);
    assert_eq!(
        first.fronts.iter().map(|f| (f.id.as_str(), f.name.as_str(), f.protocol.as_str())).collect::<Vec<_>>(),
        [("cf6ec7f452ff-0", "a", "ss"), ("cf6ec7f452ff-1", "b", "ss")]
    );
    for (entry, expected) in first.fronts.iter().zip(["a", "b"]) {
        let selected = resolve_front_ref(&bytes, &entry.id).unwrap();
        assert_eq!(selected.name, expected);
        assert_eq!(selected.server, format!("{expected}.invalid"));
        assert_eq!(selected.port, 443);
    }
    assert!(session.host.started.is_empty());
    assert!(session.host.fetched.is_empty());
    assert_eq!(session.host.resolved, 0);
    assert_eq!(session.host.live_pins.get(), 0);
}

#[test]
fn e_compat_golden_reorder_add_remove_reject_old_refs_and_map_new_refs() {
    let old = e_compat_copy(&["a", "skip", "b"]);
    let old_refs = ["cf6ec7f452ff-0", "cf6ec7f452ff-1"];
    for (order, revision, expected) in [
        (vec!["b", "skip", "a"], "2c608138560d", vec!["b", "a"]),
        (vec!["a", "skip", "b", "c"], "11c58451c5e6", vec!["a", "b", "c"]),
        (vec!["skip", "b"], "db8b4ca5af2e", vec!["b"]),
    ] {
        let bytes = e_compat_copy(&order);
        assert_ne!(bytes, old);
        assert_eq!(subscription_revision(&bytes), revision);
        for old_ref in old_refs {
            let SessionError::Failed(message) = resolve_front_ref(&bytes, old_ref).unwrap_err() else { panic!("fixed stale error required") };
            assert_eq!(message, STALE_FRONT_REF);
        }
        let caller = standard_user();
        let mut host = host_for(&caller.sid);
        host.store.insert((caller.sid.clone(), StoreItem::SubscriptionCopy.file_name()), bytes.clone());
        let mut session = ServiceSession::new(host);
        let list = session.list_fronts(Some(&caller)).unwrap();
        assert_eq!(list.skipped, 1);
        assert_eq!(list.fronts.len(), expected.len());
        for (index, (entry, name)) in list.fronts.iter().zip(expected).enumerate() {
            assert_eq!(entry.id, format!("{revision}-{index}"));
            assert_eq!(entry.name, name);
            assert_eq!(entry.protocol, "ss");
            let selected = resolve_front_ref(&bytes, &entry.id).unwrap();
            assert_eq!(selected.name, name);
            assert_eq!(selected.server, format!("{name}.invalid"));
            // A changed reference must not silently select another old index.
            assert!(resolve_front_ref(&old, &entry.id).is_err());
        }
        assert!(session.host.started.is_empty());
        assert!(session.host.fetched.is_empty());
        assert_eq!(session.host.resolved, 0);
        assert_eq!(session.host.live_pins.get(), 0);
    }
}

#[test]
fn e_compat_golden_ss_cipher_case_is_normalized_in_both_contexts() {
    use nextfo_core::ProxyKind;
    use nextfo_dataplane::{render_clash_rs_config, ChainConfig, ConfigGenError, Inbound};
    const CIPHERS: [&str; 5] = ["aes-128-gcm", "aes-256-gcm", "chacha20-ietf-poly1305", "2022-blake3-aes-128-gcm", "2022-blake3-aes-256-gcm"];
    assert_eq!(nextfo_dataplane::clashrs_config::FRONT_SS_CIPHERS, &CIPHERS);
    let node = |method: &str| {
        let text = format!("proxies:\n  - name: casing-fixture\n    type: ss\n    server: front.invalid\n    port: 443\n    cipher: '{method}'\n    password: fixture-only\n");
        let parsed = nextfo_sub::parse_subscription(&text).unwrap();
        assert!(parsed.skipped.is_empty());
        assert_eq!(parsed.nodes.len(), 1);
        parsed.nodes[0].clone()
    };
    let render = |front| render_clash_rs_config(&ChainConfig {
        landing: nextfo_exitfile::parse_str(EXIT).unwrap().landing,
        front: Some(front),
        inbound: Inbound::Socks { listen: "127.0.0.1:17890".into() },
    });
    const SS_LANDING: &str = include_str!("../../../fixtures/exit/ss-aead-no-checkurl.yaml");
    for (index, method) in CIPHERS.iter().enumerate() {
        let lower = node(method);
        assert!(nextfo_session::front::front_skip_reason(&lower.kind).is_none());
        let expected = render(lower.clone()).unwrap();
        assert!(expected.contains(*method));
        let upper_method = method.to_ascii_uppercase();
        let mut upper = node(&upper_method);
        // P1-22: admission and render normalize the same way (trim +
        // lowercase), so an uppercase cipher is usable in both contexts
        // and renders to the lowercase form.
        assert!(nextfo_session::front::front_skip_reason(&upper.kind).is_none());
        assert_eq!(render(upper.clone()).unwrap(), expected);
        assert!(!expected.contains(&upper_method));
        let ProxyKind::Shadowsocks { method: raw, .. } = &mut upper.kind else { unreachable!() };
        *raw = format!(" {upper_method} ");
        assert!(nextfo_session::front::front_skip_reason(&upper.kind).is_none());
        assert_eq!(render(upper).unwrap(), expected);
        // Landing is a distinct role: exactly the 3 classic AEADs, with
        // the same trim+lowercase normalization as the front (P1-22).
        assert_eq!(nextfo_exitfile::parse_str(&SS_LANDING.replace("aes-256-gcm", method)).is_ok(), index < 3);
        assert_eq!(nextfo_exitfile::parse_str(&SS_LANDING.replace("aes-256-gcm", &upper_method)).is_ok(), index < 3);
    }
    let unsupported = node("rc4-md5");
    assert!(nextfo_session::front::front_skip_reason(&unsupported.kind).is_some());
    assert_eq!(render(unsupported), Err(ConfigGenError::UnsupportedFrontCipher));
}

#[test]
fn e_compat_golden_fixture_output_snapshot() {
    // Both snapshots include the TUN fake-IP settings. The legacy digest
    // normalizes the version comment and Hysteria2 refusal as before.
    assert_eq!(fixture_digest(true, |_| {}), "020e0b528fadb55779bfb1a39d89daef92325bc64e4de3a94c67cf4c698150f8");
    assert_eq!(fixture_digest(false, |_| {}), "36525a5d2f8bacb6b9468560f075e6ca56c7aaf72c51b82553fa99b74f44854a");
}

fn fixture_digest(legacy: bool, mut check: impl FnMut(&str)) -> String {
    use sha2::{Digest, Sha256};
    use nextfo_dataplane::{render_clash_rs_config, ChainConfig, Inbound};
    let fixtures = [
        ("ss-wireguard", include_str!("../../../fixtures/sub/clash-ss-and-wireguard.yaml")),
        ("ss-plugin", include_str!("../../../fixtures/sub/clash-ss-plugin.yaml")),
        ("vless-hy2", include_str!("../../../fixtures/sub/clash-vless-hy2-fronts.yaml")),
        ("anytls", include_str!("../../../fixtures/sub/clash-anytls-fronts.yaml")),
        ("share-links", include_str!("../../../fixtures/sub/share-links.txt")),
        ("share-plugin", include_str!("../../../fixtures/sub/share-ss-plugin.txt")),
        ("share-vless-hy2", include_str!("../../../fixtures/sub/share-vless-hy2.txt")),
    ];
    let landings = [nextfo_exitfile::parse_str(EXIT).unwrap().landing,
        nextfo_exitfile::parse_str(include_str!("../../../fixtures/exit/ss-aead-no-checkurl.yaml")).unwrap().landing];
    let mut hash = Sha256::new();
    let mut profiles = 0;
    for (fixture, text) in fixtures {
        // Define identical test input bytes on Windows/Ubuntu; production stored
        // copies are never normalized. Their exact bytes still define revision.
        let bytes = text.replace("\r\n", "\n").into_bytes();
        let parsed = fronts_from_bytes(&bytes).unwrap();
        let (usable, skipped) = nextfo_session::front::classify_fronts(&parsed);
        hash.update(fixture.as_bytes());
        hash.update(subscription_revision(&bytes));
        for item in skipped {
            let reason = if legacy && item.reason == nextfo_core::capability::HYSTERIA2_FRONT_REJECTED {
                item.reason.replace("clash-rs build", "clash-rs v0.10.12 build")
            } else {
                item.reason
            };
            hash.update(serde_json::to_vec(&(item.name, item.type_name, reason)).unwrap());
        }
        for (index, node) in usable.iter().enumerate() {
            let reference = front_ref(&subscription_revision(&bytes), index);
            assert_eq!(resolve_front_ref(&bytes, &reference).unwrap(), *node);
            hash.update(serde_json::to_vec(&(&reference, &node.name, nextfo_session::front::kind_type_name(&node.kind), node.kind.front_protocol_or_skip().unwrap())).unwrap());
            for landing in &landings {
                for inbound in [Inbound::Socks { listen: "127.0.0.1:17890".into() }, Inbound::tun_default()] {
                    // P1-26: TUN chains render only with explicit runtime
                    // values; the snapshot binds a fixed interface/port.
                    let chain = ChainConfig { landing: landing.clone(), front: Some(node.clone()), inbound };
                    let output = match &chain.inbound {
                        Inbound::Tun { .. } => nextfo_dataplane::clashrs_config::render_with_tun_runtime(&chain, Some(("Ethernet", 17891))).unwrap(),
                        Inbound::Socks { .. } => render_clash_rs_config(&chain).unwrap(),
                    };
                    check(&output);
                    assert!(output.starts_with("# Generated by Nextfo for clash-rs v0.11.0."));
                    let output = if legacy {
                        output.replacen("# Generated by Nextfo for clash-rs v0.11.0.", "# Generated by Nextfo for clash-rs v0.10.12.", 1)
                    } else {
                        output
                    };
                    hash.update((output.len() as u64).to_be_bytes());
                    hash.update(output.as_bytes());
                    profiles += 1;
                }
            }
        }
    }
    assert_eq!(profiles, 72);
    format!("{:x}", hash.finalize())
}

#[test]
#[ignore = "explicit local offline -t against the pinned sidecar only"]
fn embedded_sidecar_parses_all_72_synthetic_profiles() {
    use sha2::{Digest, Sha256};
    let bin = std::path::PathBuf::from(std::env::var_os("NEXTFO_CLASH_BIN").unwrap());
    let Some(pin) = option_env!("NEXTFO_BUILD_CLASH_RS_SHA256") else { panic!("offline profile test requires a pinned build") };
    assert_eq!(format!("{:x}", Sha256::digest(std::fs::read(&bin).unwrap())), pin);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    std::fs::create_dir_all(&root).unwrap();
    let dir = root.join(format!("synthetic-offline-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("fixture.yaml");
    let mut n = 0;
    fixture_digest(false, |yaml| {
        use std::io::Write;
        n += 1;
        std::fs::File::create_new(&path).unwrap().write_all(yaml.as_bytes()).unwrap();
        let status = std::process::Command::new(&bin)
            .arg("-d").arg(&dir).arg("-t").arg("-c").arg(&path)
            .output().unwrap().status;
        std::fs::remove_file(&path).unwrap();
        assert!(status.success(), "offline profile {n} failed, code {:?}", status.code());
    });
    std::fs::remove_dir(dir).unwrap();
    assert_eq!(n, 72);
}
