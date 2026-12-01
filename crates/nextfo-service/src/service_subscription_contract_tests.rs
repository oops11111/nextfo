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
    crate::server::serve_connection(&core, Cursor::new(input), &mut output, || Some(caller))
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
            Some(caller.clone())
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
