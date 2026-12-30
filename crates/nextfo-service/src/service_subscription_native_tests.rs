// Windows-only test code. Default tests inject HTTP bytes, never invoke WinHTTP.
use super::*;
use crate::config_store::{plain_dir, ConfigStore};
use crate::core::{fakes::FakeGuard, ServiceCore};
use crate::protocol::{
    decode_response, encode_request, ErrorCode, FrontEntry, Request, RequestLine, Response,
    ResponseLine, PROTOCOL_VERSION,
};
use crate::windows::winhttp::tests::{
    subscription_get_no_redirect, SubscriptionCorpus as Corpus, SUBSCRIPTION_ACK,
};
use nextfo_core::operation::OperationContext;
use sha2::{Digest, Sha256};
use std::{cell::Cell, io::Cursor, path::PathBuf, sync::Arc, sync::Mutex};

const ANYTLS: &[u8] = include_bytes!("../../../fixtures/sub/clash-anytls-fronts.yaml");
const BROKEN: &[u8] = include_bytes!("../../../fixtures/sub/broken.yaml");
// Local-only synthetic input. Never fetched, resolved or connected.
const LANDING: &[u8] = b"version: 1\nlanding:\n  name: synthetic\n  protocol: ss-aead\n  server: fixture.invalid\n  port: 8388\n  method: aes-256-gcm\n  password: example-password-not-real\n";
type Check<T> = Result<T, &'static str>;

fn require_ack(answer: Option<&str>) -> Check<()> {
    if answer == Some(SUBSCRIPTION_ACK) {
        Ok(())
    } else {
        Err("ack_required")
    }
}
fn corpus_matches(corpus: Corpus, bytes: &[u8]) -> bool {
    let (length, hash) = match corpus {
        Corpus::Anytls => (
            1533,
            "fa77e590989de0125060b5266b51f55808ea55c50efd053744675337dd64e4f5",
        ),
        Corpus::Broken => (
            51,
            "6fc565f16cccc4085e45da1a769f5e7e3c56bc0b3ea0bb87646c3aee0df6b6c2",
        ),
    };
    bytes.len() == length && format!("{:x}", Sha256::digest(bytes)) == hash
}
fn ensure(value: bool, failure: &'static str) -> Check<()> {
    if value {
        Ok(())
    } else {
        Err(failure)
    }
}

struct TempStore {
    base: PathBuf,
    path: Option<PathBuf>,
}
impl TempStore {
    fn new() -> Check<Self> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let base = std::env::temp_dir()
            .canonicalize()
            .map_err(|_| "temp_base")?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| "temp_clock")?
            .as_nanos();
        let path = base.join(format!(
            "nextfo-native-subscription-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).map_err(|_| "temp_create")?;
        Ok(Self {
            base,
            path: Some(path),
        })
    }
    fn path(&self) -> Check<&PathBuf> {
        self.path.as_ref().ok_or("temp_disarmed")
    }
    fn remove(&mut self) -> Check<()> {
        // Consume the deletion authority even on failure; Drop never repeats it.
        let path = self.path.take().ok_or("temp_disarmed")?;
        ensure(
            path.is_absolute() && path.parent() == Some(self.base.as_path()),
            "temp_boundary",
        )?;
        ensure(
            path.file_name().is_some_and(|n| {
                n.to_string_lossy()
                    .starts_with("nextfo-native-subscription-")
            }),
            "temp_name",
        )?;
        ensure(
            !crate::audit::is_link(&path).map_err(|_| "temp_inspection")?,
            "temp_reparse",
        )?;
        ensure(
            std::fs::symlink_metadata(&path)
                .map_err(|_| "temp_inspection")?
                .is_dir()
                && path.canonicalize().map_err(|_| "temp_inspection")? == path,
            "temp_identity",
        )?;
        std::fs::remove_dir_all(&path).map_err(|_| "temp_cleanup")?;
        ensure(
            matches!(std::fs::symlink_metadata(&path), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
            "temp_absence",
        )
    }
}
impl Drop for TempStore {
    fn drop(&mut self) {
        if self.path.is_some() {
            let _ = self.remove();
        }
    }
}
struct GroupFailure {
    stage: &'static str,
    cleanup_failed: bool,
}
impl From<&'static str> for GroupFailure {
    fn from(stage: &'static str) -> Self {
        Self {
            stage,
            cleanup_failed: false,
        }
    }
}

struct AllowlistedHost<F> {
    store: ConfigStore,
    sid: String,
    fetch: F,
    context: OperationContext,
    fetched: Vec<Corpus>,
    denied: Cell<usize>,
    offline_dns: bool,
}
impl<F> AllowlistedHost<F> {
    fn deny(&self) {
        self.denied.set(self.denied.get() + 1);
    }
    fn caller(&self, sid: &str) -> Result<(), String> {
        if sid == self.sid {
            Ok(())
        } else {
            self.deny();
            Err("caller_denied".into())
        }
    }
}
impl<F> SessionHost for AllowlistedHost<F>
where
    F: FnMut(Corpus, usize, &OperationContext) -> Result<Vec<u8>, FetchError>,
{
    type Pin = ();
    type Running = ();
    fn read_client_file(&mut self, _: &str, _: Option<&str>) -> Result<Vec<u8>, FileRefusal> {
        self.deny();
        Err(FileRefusal::Unreadable)
    }
    fn default_binary(&self, _: BinKind) -> Option<String> {
        self.deny();
        None
    }
    fn pin_binary(&mut self, _: &str, _: BinKind) -> Result<(), String> {
        self.deny();
        Err("denied".into())
    }
    fn start(&mut self, _: SessionPlan<()>) -> Result<(), StartFailure<()>> {
        self.deny();
        Err(StartFailure::without_owner("denied"))
    }
    fn refresh(&mut self, _: &mut ()) -> Result<LanRefresh, String> {
        self.deny();
        Err("denied".into())
    }
    fn stop(&mut self, _: &mut ()) -> Result<(), String> {
        self.deny();
        Err("denied".into())
    }
    fn store_write(&mut self, sid: &str, item: StoreItem, bytes: &[u8]) -> Result<(), String> {
        self.caller(sid)?;
        self.store
            .write(sid, item, bytes)
            .map_err(|_| "store_write".into())
    }
    fn store_read(&mut self, sid: &str, item: StoreItem) -> Result<Option<Vec<u8>>, String> {
        self.caller(sid)?;
        self.store.read(sid, item).map_err(|_| "store_read".into())
    }
    fn store_subscription(
        &mut self,
        sid: &str,
        copy: &[u8],
        url: Option<&[u8]>,
    ) -> Result<(), String> {
        self.caller(sid)?;
        self.store
            .write_subscription(sid, copy, url)
            .map_err(|_| "store_pair".into())
    }
    // Offline tests use only the fixed corpus origin, without resolving DNS.
    fn ensure_subscription_host_global(&mut self, host: &str, port: u16) -> Result<(), FetchError> {
        if self.offline_dns {
            return if host == "raw.githubusercontent.com" && port == 443 {
                Ok(())
            } else {
                Err(FetchError::InvalidUrl)
            };
        }
        crate::http::ensure_resolved_host_global(host, port).inspect_err(|err| {
            let reason = match err {
                FetchError::InvalidUrl => "empty_or_non_global",
                _ => "resolution_failed",
            };
            eprintln!("subscription stage=dns reason={reason}");
        })
    }
    fn http_get(&mut self, url: &str, max: usize) -> Result<Vec<u8>, FetchError> {
        let corpus = Corpus::from_url(url)?;
        if max != crate::fs_trust::MAX_CLIENT_FILE_BYTES as usize
            || [Corpus::Anytls, Corpus::Broken, Corpus::Anytls].get(self.fetched.len())
                != Some(&corpus)
        {
            return Err(FetchError::TooLarge);
        }
        self.context.remaining().map_err(|_| FetchError::Network)?;
        self.fetched.push(corpus);
        let bytes = (self.fetch)(corpus, max, &self.context)?;
        if !corpus_matches(corpus, &bytes) {
            return Err(FetchError::Network);
        }
        Ok(bytes)
    }
    fn active_probe_context(&mut self, _: &()) -> Option<OperationContext> {
        self.deny();
        None
    }
    fn landing_for_probe(&mut self, _: &(), _: &str) -> Vec<IpAddr> {
        self.deny();
        Vec::new()
    }
    fn first_hop_cache_present(&mut self) -> Option<bool> {
        self.deny();
        None
    }
    fn passive_running(
        &mut self,
        _: &mut (),
        _: &crate::diagnostics::OwnerKey,
        _: &crate::diagnostics::ObservationContext,
    ) -> Option<crate::diagnostics::RunningObservation> {
        self.deny();
        None
    }
}

type TestCore<F> = Mutex<ServiceCore<FakeGuard, ServiceSession<AllowlistedHost<F>>>>;
fn wire<F>(core: &TestCore<F>, request: Request) -> Check<ResponseLine>
where
    F: FnMut(Corpus, usize, &OperationContext) -> Result<Vec<u8>, FetchError>,
{
    let input = [
        Request::Hello {
            version: PROTOCOL_VERSION,
            client: "subscription-isolation".into(),
        },
        request,
    ]
    .into_iter()
    .enumerate()
    .map(|(i, r)| encode_request(&RequestLine::new(i as u64 + 1, r)))
    .collect::<String>();
    let mut output = Vec::new();
    crate::server::serve_connection(core, Cursor::new(input), &mut output, || {
        Ok(Some(standard_user()))
    })
    .map_err(|_| "framing")?;
    let replies = output
        .split(|b| *b == b'\n')
        .filter(|b| !b.is_empty())
        .map(decode_response)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "response_codec")?;
    ensure(
        replies.len() == 2
            && matches!(
                replies[0].result,
                Some(Response::Hello {
                    version: PROTOCOL_VERSION,
                    ..
                })
            ),
        "hello",
    )?;
    replies.into_iter().nth(1).ok_or("reply_missing")
}
fn fronts(reply: ResponseLine) -> Check<Vec<FrontEntry>> {
    match reply.result {
        Some(Response::Fronts {
            fronts,
            skipped,
            unlisted,
        }) => {
            ensure(fronts.len() == 4, "fronts_count")?;
            ensure(skipped == 5, "fronts_skipped")?;
            ensure(unlisted == 0, "fronts_unlisted")?;
            Ok(fronts)
        }
        _ => Err("fronts_response"),
    }
}

fn updated(reply: ResponseLine) -> Check<()> {
    ensure(
        matches!(
            reply.result,
            Some(Response::SubscriptionUpdated {
                usable_fronts: 4,
                skipped: 5
            })
        ),
        "update_success",
    )
}

fn run_group<F>(ack: Option<&str>, offline_dns: bool, fetch: &mut F) -> Result<(), GroupFailure>
where
    F: FnMut(Corpus, usize, &OperationContext) -> Result<Vec<u8>, FetchError>,
{
    require_ack(ack)?; // Before any temporary file or native transport operation.
    ensure(
        corpus_matches(Corpus::Anytls, ANYTLS) && corpus_matches(Corpus::Broken, BROKEN),
        "embedded_corpus",
    )?;
    let mut root = TempStore::new()?;
    let result: Check<()> = (|| {
        let sid = standard_user().sid;
        let store = ConfigStore::new(root.path()?.clone(), plain_dir);
        let mut seed = ANYTLS.to_vec();
        seed.extend_from_slice(b"\n# fixed local seed, not network fetched\n");
        store
            .write_subscription(&sid, &seed, Some(Corpus::Anytls.url().as_bytes()))
            .map_err(|_| "seed_pair")?;
        store
            .write(&sid, StoreItem::Landing, LANDING)
            .map_err(|_| "seed_landing")?;
        let host = AllowlistedHost {
            store,
            sid: sid.clone(),
            fetch,
            context: OperationContext::setup(Arc::new(|| false)),
            fetched: Vec::new(),
            denied: Cell::new(0),
            offline_dns,
        };
        let core = Mutex::new(ServiceCore::new(
            FakeGuard::default(),
            ServiceSession::new(host),
        ));
        let seed_list = fronts(wire(&core, Request::ListFronts)?)?;
        let oldref = seed_list[0].id.clone();
        updated(wire(
            &core,
            Request::UpdateSubscription {
                url: Some(SecretUrl(Corpus::Anytls.url().into())),
            },
        )?)?;
        let current = fronts(wire(&core, Request::ListFronts)?)?;
        ensure(
            current
                .iter()
                .all(|f| f.id != oldref && f.protocol == "anytls"),
            "new_revision",
        )?;
        let rejected = wire(
            &core,
            Request::UpdateSubscription {
                url: Some(SecretUrl(Corpus::Broken.url().into())),
            },
        )?;
        ensure(
            rejected.error.is_some_and(|e| {
                e.code == ErrorCode::Failed
                    && e.message == "subscription file could not be parsed (details withheld)"
            }),
            "invalid200_rejected",
        )?;
        ensure(
            fronts(wire(&core, Request::ListFronts)?)? == current,
            "retained_fronts",
        )?;
        {
            let locked = core.lock().map_err(|_| "core_lock")?;
            let store = &locked.session().host().store;
            ensure(
                store
                    .read(&sid, StoreItem::SubscriptionCopy)
                    .map_err(|_| "read_copy")?
                    .as_deref()
                    == Some(ANYTLS),
                "retained_copy",
            )?;
            ensure(
                store
                    .read(&sid, StoreItem::SubscriptionUrl)
                    .map_err(|_| "read_url")?
                    .as_deref()
                    == Some(Corpus::Anytls.url().as_bytes()),
                "retained_url",
            )?;
        }
        updated(wire(&core, Request::UpdateSubscription { url: None })?)?;
        ensure(
            fronts(wire(&core, Request::ListFronts)?)? == current,
            "refresh_stable",
        )?;
        let stale = wire(
            &core,
            Request::Connect {
                params: ConnectParams {
                    imported_landing: true,
                    stored_subscription: true,
                    front_ref: Some(oldref),
                    exit_file: String::new(),
                    ..params()
                },
            },
        )?;
        ensure(
            stale
                .error
                .is_some_and(|e| e.code == ErrorCode::Failed && e.message == STALE_FRONT_REF),
            "stale_rejected",
        )?;
        let locked = core.lock().map_err(|_| "core_lock")?;
        let host = locked.session().host();
        ensure(
            host.denied.get() == 0 && locked.guard().unlock_calls == 0,
            "forbidden_calls",
        )?;
        ensure(
            host.fetched == [Corpus::Anytls, Corpus::Broken, Corpus::Anytls],
            "get_sequence",
        )?;
        Ok(())
    })();
    let cleanup = root.remove();
    match (result, cleanup) {
        (Ok(()), Ok(())) => Ok(()),
        (primary, cleanup) => Err(GroupFailure {
            stage: primary.err().unwrap_or("cleanup"),
            cleanup_failed: cleanup.is_err(),
        }),
    }
}

#[test]
fn subscription_isolation_offline_sequence_and_cleanup() {
    let mut calls = 0;
    let result = run_group(Some(SUBSCRIPTION_ACK), true, &mut |corpus, _, context| {
        calls += 1;
        context.remaining().map_err(|_| FetchError::Network)?;
        Ok(match corpus {
            Corpus::Anytls => ANYTLS.to_vec(),
            Corpus::Broken => BROKEN.to_vec(),
        })
    });
    assert!(
        result.is_ok(),
        "offline_sequence_failed: {}",
        result.as_ref().err().map_or("none", |f| f.stage)
    );
    assert_eq!(calls, 3);
}

#[test]
fn subscription_isolation_offline_gate_allowlist_and_hash_refuse() {
    for ack in [None, Some(""), Some("not-approved")] {
        let mut calls = 0;
        let result = run_group(ack, true, &mut |_, _, _| {
            calls += 1;
            Err(FetchError::Network)
        });
        assert!(matches!(
            result,
            Err(GroupFailure {
                stage: "ack_required",
                cleanup_failed: false
            })
        ));
        assert_eq!(calls, 0);
    }
    for url in [
        "https://example.invalid/",
        "http://raw.githubusercontent.com/",
        "https://raw.githubusercontent.com/other",
    ] {
        assert!(Corpus::from_url(url).is_err());
    }
    assert!(!corpus_matches(Corpus::Anytls, BROKEN));
    let mut calls = 0;
    let result = run_group(Some(SUBSCRIPTION_ACK), true, &mut |_, _, _| {
        calls += 1;
        Ok(BROKEN.to_vec())
    });
    assert!(
        matches!(
            result,
            Err(GroupFailure {
                stage: "update_success",
                cleanup_failed: false
            })
        ),
        "fixed_stage: {}",
        result.as_ref().err().map_or("none", |f| f.stage)
    );
    assert_eq!(calls, 1);
    // Bridge refuses before Native::open; this check does not issue an HTTP request.
    let context = OperationContext::setup(Arc::new(|| false));
    assert!(subscription_get_no_redirect(
        Corpus::Anytls,
        "",
        crate::fs_trust::MAX_CLIENT_FILE_BYTES as usize,
        &context
    )
    .is_err());
    assert!(subscription_get_no_redirect(Corpus::Anytls, SUBSCRIPTION_ACK, 1, &context).is_err());
}

#[test]
fn subscription_isolation_offline_denied_leaves_and_wrong_order_never_fetch() {
    let mut root = TempStore::new().unwrap_or_else(|_| panic!("temp_setup"));
    let sid = standard_user().sid;
    let fetched = Cell::new(0);
    let mut host = AllowlistedHost {
        store: ConfigStore::new(
            root.path().unwrap_or_else(|_| panic!("temp_path")).clone(),
            plain_dir,
        ),
        sid,
        fetch: |_: Corpus, _: usize, _: &OperationContext| {
            fetched.set(fetched.get() + 1);
            Err(FetchError::Network)
        },
        context: OperationContext::setup(Arc::new(|| false)),
        fetched: Vec::new(),
        denied: Cell::new(0),
        offline_dns: true,
    };
    let max = crate::fs_trust::MAX_CLIENT_FILE_BYTES as usize;
    assert!(host.http_get(Corpus::Broken.url(), max).is_err());
    assert!(host.http_get("https://example.invalid/", max).is_err());
    assert_eq!(fetched.get(), 0);
    assert!(host.fetched.is_empty());
    assert!(host.read_client_file("denied", None).is_err());
    assert!(host.default_binary(BinKind::ClashRs).is_none());
    assert!(host.pin_binary("denied", BinKind::ClashRs).is_err());
    let landing = landing_from_bytes(LANDING).unwrap_or_else(|_| panic!("synthetic_landing"));
    assert!(host
        .start(SessionPlan {
            ticket: nextfo_session::plan::PlanAuthority::default().ticket().unwrap(),
            revision: nextfo_session::plan::SourceRevision { landing: source_revision(LANDING), subscription: None },
            sources: Vec::new(),
            landing: landing.landing,
            front: None,
            clash_bin: String::new(),
            pins: Vec::new(),
            check_url: None,
        })
        .is_err());
    assert!(host.refresh(&mut ()).is_err());
    assert!(host.stop(&mut ()).is_err());
    assert!(host.active_probe_context(&()).is_none());
    assert!(host.landing_for_probe(&(), "fixture.invalid").is_empty());
    assert!(host.first_hop_cache_present().is_none());
    assert!(host
        .passive_running(
            &mut (),
            &crate::diagnostics::OwnerKey::default(),
            &crate::diagnostics::ObservationContext::new(None)
        )
        .is_none());
    assert_eq!(host.denied.get(), 10);
    drop(host);
    assert!(root.remove().is_ok());
    assert!(root.path.is_none());
}

#[test]
#[ignore = "requires separate Root native authorization and exact explicit ACK; three fixed public HTTPS GETs, ordinary TEMP only"]
fn subscription_isolation_native_fixed_https() {
    let ack = std::env::var("NEXTFO_SUBSCRIPTION_NATIVE_ACK").ok();
    let mut index = 0;
    let result = run_group(ack.as_deref(), false, &mut |corpus, max, context| {
        index += 1;
        let started = std::time::Instant::now();
        let result =
            subscription_get_no_redirect(corpus, ack.as_deref().unwrap_or_default(), max, context);
        let label = match corpus {
            Corpus::Anytls => "anytls",
            Corpus::Broken => "broken",
        };
        match &result {
            Ok(body) => println!("GET index={} corpus={} class=http200 bytes={} sha256={:x} elapsed_us={} hash_match={}", index, label, body.len(), Sha256::digest(body), started.elapsed().as_micros(), corpus_matches(corpus, body)),
            Err(error) => {
                let (class, status) = match error {
                    FetchError::InvalidUrl => ("invalid_url", 0),
                    FetchError::NotHttps => ("not_https", 0),
                    FetchError::Network => ("network", 0),
                    FetchError::HttpStatus(status) => ("http_status", *status),
                    FetchError::TooLarge => ("too_large", 0),
                };
                println!("GET index={} corpus={} class={} status={} elapsed_us={}", index, label, class, status, started.elapsed().as_micros());
            }
        }
        result
    });
    if let Err(failure) = result {
        panic!(
            "subscription_native_group_failed stage={} cleanup_failed={}",
            failure.stage, failure.cleanup_failed
        );
    }
    println!(
        "SUBSCRIPTION_NATIVE accepted=true gets=3 usable=4 skipped=5 denied=0 temp_cleanup=true"
    );
}
