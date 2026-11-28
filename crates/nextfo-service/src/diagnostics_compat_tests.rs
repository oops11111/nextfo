//! Frozen pre-diagnostics v2 rejection/strict field contracts from main dba7050.
use crate::client::{Client, ClientError};
use crate::protocol::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// Preserve the complete ordered pre-B request-kind list. The unknown-variant
// branch does not inspect fields of any known variant; freeze that branch,
// rather than pretending this is a full second production server.
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum LegacyRequestKind {
    Hello,
    Status,
    Connect,
    Disconnect,
    Unlock,
    Retry,
    ImportLanding,
    Check,
    OpenLogDir,
    UpdateSubscription,
    ListFronts,
}

// Minimal frozen strict old-client DTOs for existing status/check replies.
// Do not reuse the current report types: adding fields must fail this decoder.
macro_rules! legacy_enum {
    ($name:ident { $($variant:ident),+ }) => {
        #[derive(Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum $name { $($variant),+ }
    };
}
legacy_enum!(LegacySession { Idle, Connected });
legacy_enum!(LegacyReason {
    KeptAfterDisconnect,
    ConnectFailed,
    FoundAtStartup,
    GuardUnreadable
});
legacy_enum!(LegacyService { Ok, AuditDegraded });
legacy_enum!(LegacyGuardCheck {
    Clean,
    Blocking,
    Partial,
    Unreadable
});
legacy_enum!(LegacyHop {
    Pinned,
    CacheAvailable,
    NoCache,
    Unknown
});
legacy_enum!(LegacyEgress {
    NoSession,
    NotRequested,
    NotProtected,
    NoCheckUrl,
    MatchesLanding,
    DiffersFromLanding,
    Unverified,
    Unrecognized,
    Failed,
    NotAvailable
});
#[derive(Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
enum LegacyUi {
    Unprotected,
    Connecting,
    Protected,
    Blocked { reason: LegacyReason },
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyGuard {
    provider_present: bool,
    sublayer_present: bool,
    permit_filters: usize,
    block_filters: usize,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyStatus {
    session: LegacySession,
    guard: Option<LegacyGuard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    guard_error: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    audit_degraded: bool,
    ui: LegacyUi,
    revision: u64,
}
fn is_false(value: &bool) -> bool {
    !value
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyCheck {
    service: LegacyService,
    guard: LegacyGuardCheck,
    session: LegacySession,
    first_hop: LegacyHop,
    egress: LegacyEgress,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    egress_country: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum LegacyResponse {
    Status { status: LegacyStatus },
    Check { report: LegacyCheck },
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyReply {
    v: u32,
    id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    result: Option<LegacyResponse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<Value>,
}

fn legacy_diagnose_rejection(id: u64) -> (ResponseLine, bool) {
    let error = serde_json::from_value::<LegacyRequestKind>(json!({"type":"diagnose"}))
        .err()
        .unwrap();
    // Exact pre-B protocol decoder Err(e) branch: readable id, BadRequest,
    // formatted serde message, close=false. No Unsupported inference.
    (
        ResponseLine::err(
            id,
            ProtocolError::new(ErrorCode::BadRequest, format!("bad request: {error}")),
        ),
        false,
    )
}

#[test]
fn new_client_observes_legacy_bad_request_not_explicit_unsupported() {
    let hello = ResponseLine::ok(
        1,
        Response::Hello {
            version: 2,
            server: "legacy-fixture".into(),
        },
    );
    let (legacy, close) = legacy_diagnose_rejection(2);
    assert!(!close);
    let expected = "bad request: unknown variant `diagnose`, expected one of `hello`, `status`, `connect`, `disconnect`, `unlock`, `retry`, `import_landing`, `check`, `open_log_dir`, `update_subscription`, `list_fronts`";
    assert_eq!(legacy.error.as_ref().unwrap().message, expected);
    let bytes = format!("{}{}", encode_response(&hello), encode_response(&legacy));
    let mut client = Client::new(std::io::Cursor::new(bytes), Vec::new());
    client.hello("fixture").unwrap();
    assert!(matches!(
        client.call(Request::Diagnose),
        Err(ClientError::Rejected(ProtocolError {
            code: ErrorCode::BadRequest,
            ..
        }))
    ));
    assert!(!crate::client::mutates(&Request::Diagnose));
    assert_eq!(
        crate::client::request_budget(&Request::Diagnose),
        crate::client::LOCAL_BUDGET
    );
}

#[test]
fn eof_or_timeout_while_diagnosing_is_transport_failure_not_unsupported() {
    struct AfterHello {
        hello: std::io::Cursor<Vec<u8>>,
        timed_out: bool,
    }
    impl std::io::Read for AfterHello {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.hello.position() < self.hello.get_ref().len() as u64 {
                self.hello.read(buf)
            } else if self.timed_out {
                Err(std::io::ErrorKind::TimedOut.into())
            } else {
                Ok(0)
            }
        }
    }
    for timed_out in [false, true] {
        let hello = encode_response(&ResponseLine::ok(
            1,
            Response::Hello {
                version: 2,
                server: "legacy-fixture".into(),
            },
        ));
        let mut client = Client::new(
            std::io::BufReader::new(AfterHello {
                hello: std::io::Cursor::new(hello.into_bytes()),
                timed_out,
            }),
            Vec::new(),
        );
        client.hello("fixture").unwrap();
        assert!(matches!(
            client.call(Request::Diagnose),
            Err(ClientError::Failed(_))
        ));
    }
}

#[test]
fn diagnose_rejects_extra_fields_without_echoing_sensitive_field_names() {
    for line in [
        json!({"v":2,"id":1,"request":{"type":"diagnose","SENSITIVE_NODE_UUID":"SENSITIVE_SUBSCRIPTION"}}),
        json!({"v":2,"id":1,"request":{"type":"diagnose","request":{"server":"SENSITIVE_HOST"}}}),
    ] {
        let Decoded::Reject { error, .. } = decode_request(line.to_string().as_bytes()) else {
            panic!()
        };
        assert_eq!(error.code, ErrorCode::BadRequest);
        assert!(!format!("{error:?}").contains("SENSITIVE"));
    }
}

#[test]
fn old_status_and_check_strict_keys_still_accept_new_service_replies() {
    use crate::core::{
        fakes::{FakeGuard, FakeSession},
        Connection, ServiceCore,
    };
    for pending in [false, true] {
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: pending,
                ..Default::default()
            },
            FakeSession {
                cleanup_pending: pending,
                ..Default::default()
            },
        );
        let mut conn = Connection::new();
        core.handle(
            &mut conn,
            RequestLine::new(
                1,
                Request::Hello {
                    version: 2,
                    client: "old-client".into(),
                },
            ),
        );
        for (request, result_key, expected) in [
            (
                Request::Status,
                "status",
                vec!["session", "guard", "ui", "revision"],
            ),
            (
                Request::Check { egress: false },
                "report",
                vec!["service", "guard", "session", "first_hop", "egress"],
            ),
        ] {
            let reply = core.handle(&mut conn, RequestLine::new(2, request));
            let encoded: Value = serde_json::from_str(&encode_response(&reply.line)).unwrap();
            let legacy: LegacyReply = serde_json::from_value(encoded.clone()).unwrap();
            assert_eq!(serde_json::to_value(legacy).unwrap(), encoded);
            let object = encoded["result"][result_key].as_object().unwrap();
            assert_eq!(object.len(), expected.len());
            assert!(object.keys().all(|key| expected.contains(&key.as_str())));
            assert!(!encoded.to_string().contains("generation"));
            assert!(!encoded.to_string().contains("freshness"));
            if result_key == "status" {
                let mut forbidden = encoded.clone();
                forbidden["result"]["status"]["generation"] = json!(1);
                assert!(serde_json::from_value::<LegacyReply>(forbidden).is_err());
                if pending {
                    assert_eq!(encoded["result"]["status"]["ui"]["state"], "blocked");
                    let mut forbidden = encoded.clone();
                    forbidden["result"]["status"]["ui"]["freshness"] = json!("current");
                    assert!(serde_json::from_value::<LegacyReply>(forbidden).is_err());
                }
            }
        }
    }
}

#[test]
fn malformed_diagnostics_reply_uses_fixed_client_error_and_no_payload_echo() {
    use crate::diagnostics::*;
    let report = DiagnosticReport {
        service: ServiceCheck::Ok,
        stamp: None,
        freshness: Freshness::IdentityUnavailable,
        guard: GuardObservation::Clean,
        session: DiagnosticSession::Idle,
        cleanup_pending: false,
        process: ProcessObservation::Unknown,
        tun: TunEvidence::Unknown,
        dns: DnsEvidence::Unknown,
        last_failure: None,
    };
    let mut reply =
        serde_json::to_value(ResponseLine::ok(2, Response::Diagnosed { report })).unwrap();
    reply["result"]["report"]["SENSITIVE_UUID_FIELD"] = json!("SENSITIVE_SUBSCRIPTION_KEY");
    let hello = encode_response(&ResponseLine::ok(
        1,
        Response::Hello {
            version: 2,
            server: "fixture".into(),
        },
    ));
    let mut client = Client::new(
        std::io::Cursor::new(format!("{hello}{reply}\n")),
        Vec::new(),
    );
    client.hello("fixture").unwrap();
    let error = client.call(Request::Diagnose).unwrap_err();
    assert!(matches!(error, ClientError::Failed(_)));
    assert!(!format!("{error:?}").contains("SENSITIVE"));
    assert!(!error.to_string().contains("SENSITIVE"));
}
