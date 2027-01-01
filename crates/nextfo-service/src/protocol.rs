//! Versioned JSON-lines protocol on `\\.\pipe\NextfoGuard`.
//!
//! One JSON object per line, UTF-8, `\n`-terminated (a trailing `\r` is
//! tolerated). Every line carries `v` (protocol version) and `id` (echoed in
//! the reply). Requests:
//!
//! ```text
//! {"v":2,"id":1,"request":{"type":"hello","version":2,"client":"nextfo-cli 0.1.0"}}
//! {"v":2,"id":2,"request":{"type":"status"}}
//! {"v":2,"id":3,"request":{"type":"connect","params":{"exit_file":"C:\\path\\exit.yaml"}}}
//! {"v":2,"id":4,"request":{"type":"disconnect"}}
//! {"v":2,"id":5,"request":{"type":"unlock","confirm":"<UNLOCK_CONFIRM>"}}
//! {"v":2,"id":6,"request":{"type":"retry"}}
//! {"v":2,"id":7,"request":{"type":"import_landing","path":"C:\\path\\exit.yaml"}}
//! {"v":2,"id":8,"request":{"type":"check","egress":true}}
//! {"v":2,"id":9,"request":{"type":"open_log_dir"}}
//! {"v":2,"id":10,"request":{"type":"update_subscription","url":"https://sub.example.com/<TOKEN>"}}
//! {"v":2,"id":11,"request":{"type":"list_fronts"}}
//! ```
//!
//! **Version 2 (M5 PR-e1)** is a deliberate bump: `status` always carries
//! the resident UI state (`ui`) and a change counter (`revision`), and there
//! are four new requests. A v1 client gets `version_mismatch` from `hello`
//! and must be upgraded together with the service (they ship as one
//! binary). Clients follow state changes by **polling** `status` and
//! comparing `revision` (no push channel).
//!
//! Replies carry either `result` or `error`:
//!
//! ```text
//! {"v":2,"id":2,"result":{"type":"status","status":{...}}}
//! {"v":2,"id":5,"error":{"code":"confirm_required","message":"..."}}
//! ```
//!
//! `unlock` without a `confirm` field, or with any value other than
//! [`UNLOCK_CONFIRM`], is rejected with `confirm_required` before it reaches
//! the core. Unknown fields are rejected. A line longer than
//! [`MAX_LINE_BYTES`] or a different `v` closes the connection.

use nextfo_guard::GuardStatus;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::exit_list::ExitKind;

/// L2 wire types only. Deliberately absent from the active Request/Response
/// enums and decoder until the separately reviewed service-integration stage.
#[path = "front_quality_protocol.rs"]
pub mod front_quality;

/// The service pipe.
pub const PIPE_NAME: &str = nextfo_core::SUGGESTED_PIPE_NAME;
/// Current protocol version.
pub const PROTOCOL_VERSION: u32 = 2;
/// Oldest protocol version accepted on the pipe (I-11). Cross-version
/// upgrade means a client may meet the previous service build and vice
/// versa: the current and immediately previous versions may speak, but a
/// downgraded peer is read-only — mutating requests from an older envelope
/// are refused, never executed in current-version semantics. Versions
/// outside this range refuse the handshake. This does not relax
/// pipe-server identity verification, which happens before Hello.
pub const MIN_PROTOCOL_VERSION: u32 = PROTOCOL_VERSION - 1;

/// Whether a protocol version (envelope, Hello, or reply) is inside the
/// accepted range.
pub fn version_accepted(version: u32) -> bool {
    (MIN_PROTOCOL_VERSION..=PROTOCOL_VERSION).contains(&version)
}

/// Whether a request changes service, guard, or session state. A
/// downgraded peer may only send requests for which this is false.
pub fn request_mutates(request: &Request) -> bool {
    crate::policy::policy(request).mutates
}
/// Longest accepted line, excluding the newline.
pub const MAX_LINE_BYTES: usize = 64 * 1024;
/// The exact text `unlock.confirm` must carry (the guard's unlock
/// acknowledgement).
pub const UNLOCK_CONFIRM: &str = nextfo_guard::ACK_LINE;

/// Parameters of a service-managed connect session. Paths are absolute paths
/// on the service host; they are opened by the service, never echoed back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectParams {
    /// Landing file. Empty when `imported_landing` is set.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub exit_file: String,
    /// Use the landing the caller stored with `import_landing` instead of
    /// `exit_file` (exactly one of the two). The landing still only comes
    /// from an exit file; fronts only from a subscription.
    #[serde(default, skip_serializing_if = "is_false")]
    pub imported_landing: bool,
    /// Take the front from the subscription the caller stored with
    /// `update_subscription` instead of `sub_file` (at most one of the two;
    /// a front id / name is still required).
    #[serde(default, skip_serializing_if = "is_false")]
    pub stored_subscription: bool,
    /// Local subscription copy (two-hop only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_file: Option<String>,
    /// NodeId of the front hop (two-hop only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front_id: Option<String>,
    /// Name of the front hop (two-hop only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front_name: Option<String>,
    /// Opaque front id from `list_fronts` (M6 PR-c, additive). Only with
    /// `stored_subscription`, and not together with `front_id` /
    /// `front_name`. See [`FrontEntry::id`] for the scheme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front_ref: Option<String>,
    /// Remove the WFP block after an explicit `disconnect`. Never applies to
    /// a service stop or crash.
    #[serde(default)]
    pub unlock_on_exit: bool,
    /// clash-rs binary for the service to run (M5 PR-d2). Accepted only from
    /// admin-controlled locations (`fs_trust::check_clash_bin`); default
    /// `%ProgramFiles%\Nextfo\clash-rs.exe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clash_bin: Option<String>,
    /// Legacy v2 field. Any override is refused with embedded Wintun.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wintun_dll: Option<String>,
}

/// Coarse result of one opted-in front health tick. No network identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontHealth {
    Healthy,
    Suspect,
    Switched,
    Trying,
    Exhausted,
    Unknown,
    Waiting,
}

/// Client requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// Wait for a publication, bounded by the local request budget.
    WaitChange {
        after: u64,
    },
    SubscribeSnapshot,
    ImportRoutes {
        content: ExitContent,
    },
    SelectRoute {
        front_ref: String,
    },
    TestRoute {
        front_ref: String,
    },
    WatchGroup {
        front_ref: String,
        stamp: crate::diagnostics::SnapshotStamp,
        members: Vec<String>,
    },
    /// Read the interactive caller's last saved landing without using the source path.
    SavedLanding,
    /// Explicit, single selection only. Never accepts a target address.
    CheckFront {
        front_ref: String,
        path: FrontCheckPath,
    },
    /// Explicitly mutating. Only valid for the current owner's protected two-hop selection.
    WatchFront {
        front_ref: String,
        stamp: crate::diagnostics::SnapshotStamp,
    },
    /// Must be the first request on a connection.
    Hello {
        /// Client protocol version.
        version: u32,
        /// Free-form client name, e.g. `nextfo-cli 0.1.0`. No secrets.
        client: String,
    },
    /// Guard and session state.
    Status,
    /// Optional additive v2 passive diagnostics; no network or system changes.
    Diagnose,
    /// Same passive diagnostic and status views from one fresh guard capture.
    ReadSnapshot,
    /// Start a guarded session.
    Connect {
        /// Session parameters.
        params: ConnectParams,
    },
    /// Stop the session. The WFP block stays unless the session was started
    /// with `unlock_on_exit`.
    Disconnect,
    /// Restore an active session, then remove and verify protection in one admin request.
    ReleaseProtection {
        /// The same explicit acknowledgement as Unlock.
        confirm: String,
    },
    /// Quiesce before explicit full MSI removal. No implicit guard unlock.
    PrepareUninstall {
        /// The same acknowledgement required for an administrator unlock.
        confirm: String,
    },
    /// Remove every Nextfo WFP object. Requires `confirm` == [`UNLOCK_CONFIRM`].
    Unlock {
        /// Explicit confirmation text.
        confirm: String,
    },
    /// Reconnect with the parameters of the last `connect` (v2). Files are
    /// read again, as the retrying caller.
    Retry,
    /// Validate an exit file (read as the caller) and store a copy in the
    /// protected per-caller config (v2). Secrets are never echoed.
    ImportLanding {
        /// Absolute path of the caller's exit file.
        path: String,
    },
    /// Read-only health check (v2): enums only, no addresses.
    Check {
        /// Also run the egress probe through the session tunnel (PR-e2).
        #[serde(default, skip_serializing_if = "is_false")]
        egress: bool,
    },
    /// The audit log directory path (v2); the client opens it.
    OpenLogDir,
    /// Import the caller's local subscription without a network fetch (v2).
    ImportSubscription {
        /// Absolute local path; the service verifies the caller and file.
        path: String,
    },
    /// Fetch the caller's front subscription (PR-e2). With `url`, the URL
    /// is validated (https only) and, after a successful fetch, stored in
    /// the caller's protected config; without it the stored URL is used.
    /// The URL is never echoed, logged or put in an error message.
    UpdateSubscription {
        /// New subscription URL (secret; masked in `Debug`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<SecretUrl>,
    },
    /// Read-only list of the usable fronts in the caller's stored
    /// subscription copy (M6 PR-c, additive to v2). Each entry has only a
    /// display name, an opaque id and the protocol; never an address, port,
    /// key or the subscription URL. Open to the interactive user.
    ListFronts,
    /// Read recent protected checks against the caller's local copy. No probes.
    FrontObservations,
    /// The caller's imported exits (metadata only) and the active one.
    ListExits,
    /// Add the usable nodes of a subscription to the exit list. Exactly one
    /// of `path` and `url`; the link is not stored. Idle only.
    ImportExits {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<SecretUrl>,
    },
    /// Subscription fetched under the interactive user's token. Data only: no URL fetch.
    ImportExitContent {
        content: ExitContent,
    },
    /// Delete a listed exit that is not in use, with its stored file.
    RemoveExit {
        /// Id from [`Response::Exits`].
        exit: String,
    },
    /// Make a listed exit the one the next `connect` uses. Idle only.
    SelectExit {
        /// Id from [`Response::Exits`].
        exit: String,
    },
}

/// One imported exit as shown to the client: never an address or a key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExitInfo {
    pub id: String,
    pub kind: ExitKind,
    pub name: String,
    pub protocol: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub country: Option<CountryCode>,
}

/// A port check and a protected egress check have different safety gates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum FrontCheckPath {
    Port,
    Protected {
        stamp: crate::diagnostics::SnapshotStamp,
    },
}

/// No addresses, raw errors or timing. A TCP handshake does not verify a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum FrontCheckResult {
    Reachable,
    Unreachable,
    Unsupported,
    Unavailable,
    /// A previous explicit port check is still within its cooldown.
    Busy,
    NotActive,
    Protected {
        egress: EgressCheck,
    },
}

/// Whole egress check duration class. A failure describes only the last check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontBand {
    Fast,
    Normal,
    Slow,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrontObservation {
    pub id: String,
    pub band: FrontBand,
    /// Whole seconds remaining, rounded down. Expired entries are omitted.
    pub expires_in_secs: u16,
}

/// At most this many fronts are listed, so the reply stays well below
/// [`MAX_LINE_BYTES`].
pub const MAX_FRONTS_LISTED: usize = 150;
/// Upper bound on the remaining lifetime of a protected observation.
pub const MAX_FRONT_OBSERVATION_SECS: u16 = 30 * 60;
/// Front names longer than this many characters are cut (with `…`).
pub const MAX_FRONT_NAME_CHARS: usize = 48;

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// One usable front from `list_fronts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrontEntry {
    /// Opaque id: `<revision>-<index>`, where `<revision>` is the first 12
    /// hex digits of SHA-256 over the stored subscription copy and `<index>`
    /// is the position in the usable-front list. Stable for a given stored
    /// copy; it changes when the copy changes. It is not computed from the
    /// node's address, port or secret, so it reveals none of them.
    pub id: String,
    /// Display name from the subscription.
    pub name: String,
    /// Protocol (`ss`, `vmess`, `vless`, `trojan`, `hysteria2`, `anytls`).
    pub protocol: String,
}

/// Secret UTF-8 subscription; leave space for the request envelope and a u64 id.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExitContent(String);

impl ExitContent {
    pub fn new(text: String) -> Option<Self> {
        let content = Self(text);
        let encoded = nextfo_core::secret::SecretBytes::from(serde_json::to_vec(&content).ok()?);
        (!content.0.is_empty() && encoded.len() <= MAX_LINE_BYTES - 128).then_some(content)
    }
    pub(crate) fn bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl Drop for ExitContent {
    fn drop(&mut self) {
        nextfo_core::secret::zero_string(&mut self.0);
    }
}

impl std::fmt::Debug for ExitContent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[subscription redacted]")
    }
}

#[cfg(test)]
#[test]
fn exit_content_limit_counts_json_escaping() {
    assert!(ExitContent::new("\n".repeat(MAX_LINE_BYTES / 2)).is_none());
    let content = ExitContent::new("x".repeat(MAX_LINE_BYTES - 130)).unwrap();
    assert!(
        encode_request(&RequestLine::new(
            u64::MAX,
            Request::ImportExitContent { content }
        ))
        .len()
            <= MAX_LINE_BYTES
    );
}

/// A URL that carries a secret (subscription token). `Debug` and
/// [`SecretUrl::masked`] show only the scheme.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretUrl(pub String);

impl SecretUrl {
    /// The URL itself (only for the fetcher and the protected store).
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// `https://***` (scheme only), for any human-facing text.
    pub fn masked(&self) -> String {
        mask_url(&self.0)
    }
}

impl Drop for SecretUrl {
    fn drop(&mut self) {
        nextfo_core::secret::zero_string(&mut self.0);
    }
}

impl std::fmt::Debug for SecretUrl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.masked())
    }
}

/// Scheme plus `***`; nothing of the host, path or query.
pub fn mask_url(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, _))
            if !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphabetic()) =>
        {
            format!("{}://***", scheme.to_ascii_lowercase())
        }
        _ => "***".into(),
    }
}

/// One request line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestLine {
    /// Protocol version.
    pub v: u32,
    /// Request id, echoed in the reply.
    pub id: u64,
    /// The request.
    pub request: Request,
}

impl RequestLine {
    /// Wraps `request` with the current protocol version.
    pub fn new(id: u64, request: Request) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id,
            request,
        }
    }
}

/// Session state as seen by the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    /// No session.
    Idle,
    /// A guarded session is running.
    Connected,
}

/// Non-sensitive guard view (counts only, no addresses).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct GuardSummary {
    /// Nextfo WFP provider present.
    pub provider_present: bool,
    /// Nextfo WFP sublayer present.
    pub sublayer_present: bool,
    /// Nextfo permit filters.
    pub permit_filters: usize,
    /// Nextfo block filters.
    pub block_filters: usize,
}

impl GuardSummary {
    /// Sanity check on the v2 service response. The native backend verifies
    /// both default rules before reducing them to the wire counts below.
    pub fn blocking_shape(&self) -> bool {
        self.provider_present && self.sublayer_present && self.block_filters >= 2
    }

    /// True when no Nextfo WFP object is present.
    pub fn is_clean(&self) -> bool {
        !self.provider_present
            && !self.sublayer_present
            && self.permit_filters == 0
            && self.block_filters == 0
    }
}

impl TryFrom<&GuardStatus> for GuardSummary {
    type Error = &'static str;

    fn try_from(s: &GuardStatus) -> Result<Self, Self::Error> {
        // v2 peers may interpret *any* nonzero count as protection. Never
        // publish an ambiguous count, and never report remnants as clean.
        if !s.is_clean() && !s.has_default_blocks() {
            return Err("incomplete Nextfo default blocks");
        }
        Ok(Self {
            provider_present: s.provider_present,
            sublayer_present: s.sublayer_present,
            permit_filters: s.filters.iter().filter(|f| f.action == "permit").count(),
            block_filters: s.filters.iter().filter(|f| f.action == "block").count(),
        })
    }
}

/// Reply to `status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusReport {
    /// Whether the running session's landing carries a `check_url`
    /// (P0-3): `Some(true)` / `Some(false)` when a session runs,
    /// `None` when no session runs or the service predates this field
    /// (missing on the wire decodes as `None`, never as absent, so an
    /// old service cannot grey out the check by omission). The URL
    /// itself is never reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_url_present: Option<bool>,
    /// Session state.
    pub session: SessionState,
    /// Guard state, when it could be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<GuardSummary>,
    /// Why the guard state could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard_error: Option<String>,
    /// The audit log could not be written (write error, a link in the log
    /// path, or file logging disabled at startup). Requests are still
    /// served. Omitted when false, so a healthy reply is byte-identical to
    /// protocol version 1 before M5 PR-c.
    #[serde(default, skip_serializing_if = "is_false")]
    pub audit_degraded: bool,
    /// Resident UI state (v2).
    pub ui: UiState,
    /// Increases whenever the session / block state changes (v2). A polling
    /// client redraws when it differs from the last value it saw.
    pub revision: u64,
}

/// The four resident UI states (v2).
///
/// - `protected`: a session runs and the Nextfo block is installed;
/// - `connecting`: a `connect` / `retry` is in progress;
/// - `blocked`: no session, but the Nextfo block is installed (public
///   traffic is blocked), with a [`BlockReason`]; also used when the guard
///   cannot be read while a session runs;
/// - `unprotected`: no Nextfo block (also when a session runs but the block
///   was removed behind the service's back).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum UiState {
    /// No Nextfo block.
    Unprotected,
    /// `connect` / `retry` in progress.
    Connecting,
    /// Session running behind the block.
    Protected,
    /// Block installed, no session.
    Blocked {
        /// Why.
        reason: BlockReason,
    },
}

/// Why the block is installed without a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockReason {
    /// The last session was disconnected without `unlock_on_exit`.
    KeptAfterDisconnect,
    /// The last `connect` / `retry` failed; the block stayed.
    ConnectFailed,
    /// Found at startup with no record of how (reboot, crash, service
    /// restart, or a CLI session).
    FoundAtStartup,
    /// The guard state could not be read (fail-closed assumption).
    GuardUnreadable,
}

/// Result of `check` (v2): enums only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckReport {
    /// The service itself.
    pub service: ServiceCheck,
    /// The WFP guard.
    pub guard: GuardCheck,
    /// The session.
    pub session: SessionState,
    /// First-hop resolution.
    pub first_hop: FirstHopCheck,
    /// Egress probe.
    pub egress: EgressCheck,
    /// Country of the egress address, when the check URL reports one
    /// (ISO 3166-1 alpha-2). Never the address itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub egress_country: Option<CountryCode>,
}

/// Two upper-case ASCII letters.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CountryCode([u8; 2]);

impl CountryCode {
    /// Accepts exactly two ASCII letters (any case).
    pub fn parse(s: &str) -> Option<Self> {
        let b = s.as_bytes();
        (b.len() == 2 && b.iter().all(u8::is_ascii_alphabetic))
            .then(|| Self([b[0].to_ascii_uppercase(), b[1].to_ascii_uppercase()]))
    }

    /// The code, e.g. `JP`.
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or("??")
    }
}

impl std::fmt::Debug for CountryCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for CountryCode {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for CountryCode {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::parse(&s).ok_or_else(|| serde::de::Error::custom("not a country code"))
    }
}

/// Service health.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceCheck {
    /// Running, audit log written.
    Ok,
    /// Running, audit log degraded.
    AuditDegraded,
}

/// Guard health.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuardCheck {
    /// No Nextfo WFP objects.
    Clean,
    /// Block filters installed.
    Blocking,
    /// Nextfo objects without block filters (incomplete install).
    Partial,
    /// Could not be read.
    Unreadable,
}

/// First-hop state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FirstHopCheck {
    /// A session runs with pinned first-hop addresses.
    Pinned,
    /// No session; a first-hop cache exists (a domain landing can start
    /// while a block is installed).
    CacheAvailable,
    /// No session and no cache.
    NoCache,
    /// Not known by this backend.
    Unknown,
}

/// Egress probe result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EgressCheck {
    /// No session to probe.
    NoSession,
    /// `check` without `egress: true`.
    NotRequested,
    /// A session runs but the Nextfo block is not installed, so the probe
    /// could leave outside the tunnel; not run.
    NotProtected,
    /// The landing's exit file has no `check_url`.
    NoCheckUrl,
    /// The egress address is one of the landing's addresses.
    MatchesLanding,
    /// The egress address is not one of the landing's addresses.
    DiffersFromLanding,
    /// The check URL answered with an address, but the landing's addresses
    /// are unknown (could not be resolved).
    Unverified,
    /// The check URL answered without a recognizable address.
    Unrecognized,
    /// The probe request failed (timeout, TLS, HTTP status).
    Failed,
    /// The probe is not available in this backend.
    NotAvailable,
}

/// Non-sensitive summary of an imported landing (v2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandingSummary {
    /// Whether the imported exit file carries a `check_url` (P0-3),
    /// so the UI can grey out the check immediately after import
    /// instead of learning it from a first check. `None` only from a
    /// service predating this field; the URL itself is never reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_url_present: Option<bool>,
    /// C-35: the `check_url` is plaintext http, so the exit check can
    /// be forged on the landing-side path. Omitted when false (https or
    /// no check_url), so non-http replies stay byte-identical; an old
    /// UI with deny_unknown_fields rejects only the http case, which
    /// is the case that must not pass silently.
    #[serde(default, skip_serializing_if = "is_false")]
    pub check_url_plaintext_http: bool,
    /// Protocol family, e.g. `vless-reality`, `ss-aead`, `hysteria2`.
    pub protocol: String,
    /// Whether the landing can be used for `connect`.
    pub connect_ready: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Successful replies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Response {
    /// Ordered receipt on the submitting connection, never a completion.
    TaskAccepted {
        task_id: u64,
    },
    /// Random name of a read-only status channel, never a command credential.
    SnapshotChannel {
        id: crate::diagnostics::InstanceId,
    },
    /// Wakeup only. Obtain a new status before changing the displayed state.
    Change {
        sequence: u64,
    },
    SavedLanding {
        #[serde(deserialize_with = "Option::<LandingSummary>::deserialize")]
        landing: Option<LandingSummary>,
    },
    RouteTested {
        result: FrontCheckResult,
        millis: Option<u32>,
    },
    FrontChecked {
        result: FrontCheckResult,
    },
    FrontWatch {
        state: FrontHealth,
        front_ref: String,
    },
    /// Additive v2 pair; the existing DTOs and reply shapes remain unchanged.
    Snapshot {
        diagnostic: crate::diagnostics::DiagnosticReport,
        status: StatusReport,
    },
    /// Dedicated payload; legacy status/check shapes are unchanged.
    Diagnosed {
        report: crate::diagnostics::DiagnosticReport,
    },
    /// Reply to `hello`.
    Hello {
        /// Server protocol version.
        version: u32,
        /// Server name and version.
        server: String,
    },
    /// Reply to `status`.
    Status {
        /// The report.
        status: StatusReport,
    },
    /// The session started.
    Connected,
    /// The session stopped.
    Disconnected {
        /// Whether the WFP block was left in place (fail-closed default).
        block_kept: bool,
    },
    /// The WFP objects were removed.
    Unlocked {
        /// Filters deleted.
        filters_deleted: usize,
        /// Nothing was installed.
        was_noop: bool,
    },
    /// Reply to `import_landing` (v2).
    Imported {
        /// What was stored (no name, server or secrets).
        landing: LandingSummary,
    },
    /// Reply to `check` (v2).
    Check {
        /// The report.
        report: CheckReport,
    },
    /// Reply to `open_log_dir` (v2).
    LogDir {
        /// The audit log directory; the client opens it.
        path: String,
    },
    /// Reply to `update_subscription` (PR-e2): counts only.
    SubscriptionUpdated {
        /// Fronts usable for connect.
        usable_fronts: usize,
        /// Entries skipped (unsupported or incomplete).
        skipped: usize,
    },
    /// Recent observations for the current local copy, in subscription order.
    FrontObservations {
        entries: Vec<FrontObservation>,
    },
    /// Reply to `list_exits`, `select_exit` and `remove_exit`.
    Exits {
        exits: Vec<ExitInfo>,
        /// The exit the next `connect` uses, if it is in the list.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selected: Option<String>,
    },
    /// Reply to `list_fronts` (M6 PR-c).
    Fronts {
        /// Usable fronts, in subscription order (at most [`MAX_FRONTS_LISTED`]).
        fronts: Vec<FrontEntry>,
        /// Entries skipped (unsupported or incomplete).
        skipped: usize,
        /// Usable fronts beyond [`MAX_FRONTS_LISTED`] that were not listed.
        #[serde(default, skip_serializing_if = "is_zero")]
        unlisted: usize,
    },
}

/// Error codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Malformed line or request.
    BadRequest,
    /// Line longer than [`MAX_LINE_BYTES`]; the connection is closed.
    LineTooLong,
    /// Unsupported protocol version; the connection is closed.
    VersionMismatch,
    /// `hello` must come first.
    HelloRequired,
    /// `unlock` without the exact confirmation text.
    ConfirmRequired,
    /// `connect` while a session is running.
    AlreadyConnected,
    /// `disconnect` without a session.
    NotConnected,
    /// `retry` before any `connect` (v2).
    NothingToRetry,
    /// `update_subscription` while the Nextfo block is installed and no
    /// session runs: there is no path out, and no permit is opened for it.
    BlockedNoSession,
    /// `unlock` while a session is running.
    DisconnectFirst,
    /// Not available in this build.
    Unsupported,
    /// `unlock` (or a `disconnect` that would unlock) from a caller that is
    /// not an elevated member of BUILTIN\Administrators.
    ForbiddenNotElevatedAdmin,
    /// The operation failed.
    Failed,
}

/// Error body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolError {
    /// Code.
    pub code: ErrorCode,
    /// Human-readable message. Never contains secrets.
    pub message: String,
}

impl ProtocolError {
    /// Builds an error.
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let code = serde_json::to_value(self.code)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        write!(f, "{code}: {}", self.message)
    }
}

/// One reply line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResponseLine {
    /// Protocol version.
    pub v: u32,
    /// Id of the request this answers (0 if it could not be read).
    pub id: u64,
    /// Success.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Response>,
    /// Failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ProtocolError>,
}

impl ResponseLine {
    /// A success line.
    pub fn ok(id: u64, result: Response) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id,
            result: Some(result),
            error: None,
        }
    }

    /// An error line.
    pub fn err(id: u64, error: ProtocolError) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id,
            result: None,
            error: Some(error),
        }
    }
}

/// Result of decoding one request line on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decoded {
    /// A valid request.
    Request(RequestLine),
    /// Rejected before the core; reply with `error` and close if `close`.
    Reject {
        /// Request id, if readable.
        id: u64,
        /// Error to send.
        error: ProtocolError,
        /// Close the connection after replying.
        close: bool,
    },
}

fn reject(id: u64, code: ErrorCode, msg: impl Into<String>, close: bool) -> Decoded {
    Decoded::Reject {
        id,
        error: ProtocolError::new(code, msg),
        close,
    }
}

/// Checks `unlock.confirm`; shared by the decoder and the core.
pub fn confirm_ok(confirm: &str) -> bool {
    confirm == UNLOCK_CONFIRM
}

/// Message for a missing or wrong confirmation.
pub const CONFIRM_REQUIRED_MSG: &str =
    "unlock requires an explicit \"confirm\" field with the unlock acknowledgement text";

/// Decodes one request line (without or with its trailing newline).
pub fn decode_request(line: &[u8]) -> Decoded {
    let line = strip_eol(line);
    if line.len() > MAX_LINE_BYTES {
        return reject(0, ErrorCode::LineTooLong, "request line too long", true);
    }
    let Ok(text) = std::str::from_utf8(line) else {
        return reject(0, ErrorCode::BadRequest, "request is not UTF-8", false);
    };
    let value: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => return reject(0, ErrorCode::BadRequest, "request is not JSON", false),
    };
    let id = value.get("id").and_then(Value::as_u64).unwrap_or(0);
    let envelope_v = match value.get("v").and_then(Value::as_u64) {
        None => return reject(id, ErrorCode::BadRequest, "missing protocol version", false),
        Some(v) if !u32::try_from(v).is_ok_and(version_accepted) => {
            return reject(
                id,
                ErrorCode::VersionMismatch,
                format!("unsupported protocol version {v}; server speaks {PROTOCOL_VERSION}"),
                true,
            )
        }
        Some(v) => v,
    };
    // I-11: a downgraded (previous-version) peer is read-only. Refuse
    // mutating request types from an older envelope before decoding them
    // in current-version semantics.
    if envelope_v < u64::from(PROTOCOL_VERSION) {
        let ty = value
            .get("request")
            .and_then(|r| r.get("type"))
            .and_then(Value::as_str);
        if !matches!(
            ty,
            Some(
                "hello"
                    | "status"
                    | "diagnose"
                    | "read_snapshot"
                    | "check"
                    | "open_log_dir"
                    | "list_fronts"
            )
        ) {
            return reject(
                id,
                ErrorCode::VersionMismatch,
                format!(
                    "protocol version {envelope_v} is read-only; server speaks {PROTOCOL_VERSION}"
                ),
                true,
            );
        }
    }
    let request = value.get("request");
    if matches!(
        request.and_then(|r| r.get("type")).and_then(Value::as_str),
        Some("unlock" | "release_protection")
    ) {
        let confirm = request
            .and_then(|r| r.get("confirm"))
            .and_then(Value::as_str);
        if !confirm.is_some_and(confirm_ok) {
            return reject(id, ErrorCode::ConfirmRequired, CONFIRM_REQUIRED_MSG, false);
        }
    }
    let original = value.clone();
    let request_type = original
        .get("request")
        .and_then(|r| r.get("type"))
        .and_then(Value::as_str);
    // No selectors, including null/false fields tolerated on legacy operations.
    if request_type == Some("saved_landing")
        && original["request"].as_object().is_none_or(|r| r.len() != 1)
    {
        return reject(
            id,
            ErrorCode::BadRequest,
            "bad request: saved_landing takes no fields",
            false,
        );
    }
    match serde_json::from_value::<RequestLine>(value) {
        // serde's deny_unknown_fields does not cover unit variants of an
        // internally tagged enum, so check that every field we were sent
        // survives a round trip.
        Ok(req)
            if !no_unknown_fields(&original, &serde_json::to_value(&req).unwrap_or_default()) =>
        {
            reject(
                id,
                ErrorCode::BadRequest,
                "bad request: unknown field",
                false,
            )
        }
        Ok(req) => Decoded::Request(req),
        // A serde message may quote a value; for the request that carries a
        // secret URL, never echo it.
        Err(_) if request_type == Some("diagnose") => reject(
            id,
            ErrorCode::BadRequest,
            "bad request: diagnose takes no fields",
            false,
        ),
        Err(_) if request_type == Some("update_subscription") => reject(
            id,
            ErrorCode::BadRequest,
            "bad request: update_subscription takes an optional string `url`",
            false,
        ),
        Err(e) => reject(
            id,
            ErrorCode::BadRequest,
            format!("bad request: {e}"),
            false,
        ),
    }
}

/// True when every object key in `sent` also exists in `known` (recursively).
fn no_unknown_fields(sent: &Value, known: &Value) -> bool {
    match (sent, known) {
        (Value::Object(s), Value::Object(k)) => s.iter().all(|(key, sv)| match k.get(key) {
            Some(kv) => no_unknown_fields(sv, kv),
            // Optional fields sent as null, and flags sent as false, are
            // omitted on re-serialization.
            None => sv.is_null() || sv == &Value::Bool(false),
        }),
        _ => true,
    }
}

/// For a line the decoder rejected: which audited operation it asked for,
/// read only from `request.type` (nothing else from the payload). A full
/// JSON parse is tried first; when the line is over-long or truncated and
/// the parse fails, a best-effort scan of the readable head still recovers
/// the type (S-4), so a rejected privilege attempt is never silently
/// unaudited just because its line was too long. The scan reads only the
/// first `"type"` string value after the `"request"` key: a line that
/// smuggles a second type string inside an earlier field can mislabel the
/// op, but the rejection itself is always recorded with the caller SID.
pub fn audit_op_of(line: &[u8]) -> Option<crate::audit::AuditOp> {
    let line = strip_eol(line);
    if let Ok(value) = serde_json::from_slice::<Value>(line) {
        return audit_op_name(value.get("request")?.get("type")?.as_str()?);
    }
    audit_op_from_prefix(line)
}

/// Best-effort recovery of the request type from the head of a line that
/// could not be parsed as JSON (over-long or truncated). Only the first
/// 512 bytes are read; nothing past the type string is inspected.
fn audit_op_from_prefix(line: &[u8]) -> Option<crate::audit::AuditOp> {
    let head = &line[..line.len().min(512)];
    let request_at = find_subslice(head, b"\"request\"")?;
    let after = &head[request_at + b"\"request\"".len()..];
    let type_at = find_subslice(after, b"\"type\"")?;
    let mut rest = &after[type_at + b"\"type\"".len()..];
    rest = &rest[rest.iter().take_while(|b| b.is_ascii_whitespace()).count()..];
    if rest.first() != Some(&b':') {
        return None;
    }
    rest = &rest[1..];
    rest = &rest[rest.iter().take_while(|b| b.is_ascii_whitespace()).count()..];
    if rest.first() != Some(&b'"') {
        return None;
    }
    let end = rest[1..].iter().position(|b| *b == b'"')?;
    audit_op_name(std::str::from_utf8(&rest[1..1 + end]).ok()?)
}

fn audit_op_name(name: &str) -> Option<crate::audit::AuditOp> {
    use crate::audit::AuditOp;
    match name {
        "connect" => Some(AuditOp::Connect),
        "disconnect" => Some(AuditOp::Disconnect),
        "prepare_uninstall" => Some(AuditOp::PrepareUninstall),
        "unlock" | "release_protection" => Some(AuditOp::Unlock),
        "retry" => Some(AuditOp::Retry),
        "import_landing" => Some(AuditOp::ImportLanding),
        "saved_landing" => Some(AuditOp::SavedLanding),
        "import_subscription" | "import_routes" => Some(AuditOp::ImportSubscription),
        "check" | "check_front" | "test_route" => Some(AuditOp::Check),
        "open_log_dir" => Some(AuditOp::OpenLogDir),
        "update_subscription" => Some(AuditOp::UpdateSubscription),
        "list_fronts" | "front_observations" => Some(AuditOp::ListFronts),
        "watch_front" | "watch_group" => Some(AuditOp::WatchFront),
        "list_exits" => Some(AuditOp::ListExits),
        "select_exit" | "select_route" => Some(AuditOp::SelectExit),
        "remove_exit" => Some(AuditOp::RemoveExit),
        "import_exits" | "import_exit_content" => Some(AuditOp::ImportExits),
        _ => None,
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Encodes a request as one line including `\n`.
pub fn encode_request(req: &RequestLine) -> String {
    let mut s = serde_json::to_string(req).expect("request serializes");
    s.push('\n');
    s
}

/// Encodes a reply as one line including `\n`.
pub fn encode_response(resp: &ResponseLine) -> String {
    let mut s = serde_json::to_string(resp).expect("response serializes");
    s.push('\n');
    s
}

/// Decodes one reply line on the client.
pub fn decode_response(line: &[u8]) -> Result<ResponseLine, String> {
    let line = strip_eol(line);
    if line.len() > MAX_LINE_BYTES {
        return Err("reply line too long".into());
    }
    let resp: ResponseLine =
        serde_json::from_slice(line).map_err(|e| format!("bad reply from service: {e}"))?;
    if !version_accepted(resp.v) {
        return Err(format!(
            "service speaks protocol version {}, client speaks {PROTOCOL_VERSION}",
            resp.v
        ));
    }
    if resp.result.is_some() == resp.error.is_some() {
        return Err("reply must carry exactly one of result / error".into());
    }
    Ok(resp)
}

fn strip_eol(mut line: &[u8]) -> &[u8] {
    if let Some(rest) = line.strip_suffix(b"\n") {
        line = rest;
    }
    if let Some(rest) = line.strip_suffix(b"\r") {
        line = rest;
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(id: u64, r: Request) -> RequestLine {
        RequestLine::new(id, r)
    }

    fn expect_reject(d: Decoded) -> (u64, ErrorCode, bool) {
        match d {
            Decoded::Reject { id, error, close } => (id, error.code, close),
            Decoded::Request(r) => panic!("expected reject, got {r:?}"),
        }
    }

    #[test]
    fn status_v2_always_carries_ui_and_revision() {
        let healthy = StatusReport {
            check_url_present: None,
            session: SessionState::Idle,
            guard: None,
            guard_error: None,
            audit_degraded: false,
            ui: UiState::Unprotected,
            revision: 3,
        };
        let text = serde_json::to_string(&healthy).unwrap();
        assert_eq!(
            text,
            r#"{"session":"idle","ui":{"state":"unprotected"},"revision":3}"#
        );
        let blocked = StatusReport {
            check_url_present: None,
            audit_degraded: true,
            ui: UiState::Blocked {
                reason: BlockReason::KeptAfterDisconnect,
            },
            ..healthy
        };
        let text = serde_json::to_string(&blocked).unwrap();
        assert_eq!(
            text,
            r#"{"session":"idle","audit_degraded":true,"ui":{"state":"blocked","reason":"kept_after_disconnect"},"revision":3}"#
        );
        let back: StatusReport = serde_json::from_str(&text).unwrap();
        assert_eq!(back, blocked);
        // A v1 reply (no ui / revision) is not silently accepted as v2.
        assert!(serde_json::from_str::<StatusReport>(r#"{"session":"connected"}"#).is_err());
    }

    #[test]
    fn check_and_import_replies_are_enums_only() {
        let r = Response::Check {
            report: CheckReport {
                service: ServiceCheck::Ok,
                guard: GuardCheck::Blocking,
                session: SessionState::Connected,
                first_hop: FirstHopCheck::Pinned,
                egress: EgressCheck::MatchesLanding,
                egress_country: CountryCode::parse("jp"),
            },
        };
        assert_eq!(
            serde_json::to_string(&r).unwrap(),
            r#"{"type":"check","report":{"service":"ok","guard":"blocking","session":"connected","first_hop":"pinned","egress":"matches_landing","egress_country":"JP"}}"#
        );
        let r = Response::Imported {
            landing: LandingSummary {
                check_url_present: None,
                check_url_plaintext_http: false,
                protocol: "vless-reality".into(),
                connect_ready: true,
            },
        };
        assert_eq!(
            serde_json::to_string(&r).unwrap(),
            r#"{"type":"imported","landing":{"protocol":"vless-reality","connect_ready":true}}"#
        );
    }

    #[test]
    fn check_url_presence_is_additive_and_unknown_when_missing() {
        // P0-3: a reply from a service predating the field decodes as
        // unknown (`None`), never as absent.
        let old: StatusReport = serde_json::from_str(
            r#"{"session":"connected","ui":{"state":"protected"},"revision":3}"#,
        )
        .unwrap();
        assert_eq!(old.check_url_present, None);
        let old: LandingSummary =
            serde_json::from_str(r#"{"protocol":"vless-reality","connect_ready":true}"#).unwrap();
        assert_eq!(old.check_url_present, None);
        // Unknown serializes exactly like the pre-field wire shape.
        let text = serde_json::to_string(&old).unwrap();
        assert_eq!(text, r#"{"protocol":"vless-reality","connect_ready":true}"#);
        // A reported absence is on the wire and round-trips.
        let mut s = old;
        s.check_url_present = Some(false);
        let text = serde_json::to_string(&s).unwrap();
        assert_eq!(
            text,
            r#"{"check_url_present":false,"protocol":"vless-reality","connect_ready":true}"#
        );
        assert_eq!(serde_json::from_str::<LandingSummary>(&text).unwrap(), s);
        // C-35: plaintext http is on the wire; https/absent omits it.
        s.check_url_plaintext_http = true;
        let text = serde_json::to_string(&s).unwrap();
        assert!(
            text.contains(r#""check_url_plaintext_http":true"#),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<LandingSummary>(&text).unwrap(), s);
    }

    #[test]
    fn every_request_round_trips() {
        let all = vec![
            Request::Hello {
                version: PROTOCOL_VERSION,
                client: "test \"client\"\nline2".into(),
            },
            Request::Status,
            Request::Connect {
                params: ConnectParams {
                    exit_file: r"C:\nextfo\exit.yaml".into(),
                    sub_file: Some(r"C:\nextfo\sub.yaml".into()),
                    front_id: Some("0123456789abcdef0123456789abcdef".into()),
                    front_name: None,
                    front_ref: None,
                    unlock_on_exit: true,
                    clash_bin: None,
                    wintun_dll: None,
                    imported_landing: false,
                    stored_subscription: false,
                },
            },
            Request::Connect {
                params: ConnectParams {
                    exit_file: String::new(),
                    imported_landing: true,
                    stored_subscription: false,
                    sub_file: None,
                    front_id: None,
                    front_name: None,
                    front_ref: None,
                    unlock_on_exit: false,
                    clash_bin: None,
                    wintun_dll: None,
                },
            },
            Request::Disconnect,
            Request::ReleaseProtection {
                confirm: UNLOCK_CONFIRM.into(),
            },
            Request::Unlock {
                confirm: UNLOCK_CONFIRM.into(),
            },
            Request::Retry,
            Request::ImportLanding {
                path: r"C:\nextfo\exit.yaml".into(),
            },
            Request::Check { egress: false },
            Request::Check { egress: true },
            Request::OpenLogDir,
            Request::UpdateSubscription { url: None },
            Request::UpdateSubscription {
                url: Some(SecretUrl("https://sub.example.com/s?token=abc".into())),
            },
            Request::ListFronts,
            Request::ListExits,
            Request::SelectExit { exit: "e1".into() },
            Request::RemoveExit { exit: "e1".into() },
            Request::ImportExits {
                path: None,
                url: None,
            },
            Request::ImportExitContent {
                content: ExitContent::new("fixture".into()).unwrap(),
            },
        ];
        for (i, r) in all.into_iter().enumerate() {
            let line = encode_request(&req(i as u64, r.clone()));
            assert!(line.ends_with('\n'));
            assert_eq!(line.matches('\n').count(), 1, "one line: {line}");
            assert_eq!(
                decode_request(line.as_bytes()),
                Decoded::Request(req(i as u64, r))
            );
        }
    }

    #[test]
    fn wire_shape_is_stable() {
        let line = encode_request(&req(7, Request::Status));
        assert_eq!(
            line,
            "{\"v\":2,\"id\":7,\"request\":{\"type\":\"status\"}}\n"
        );
        let line = encode_response(&ResponseLine::ok(
            7,
            Response::Disconnected { block_kept: true },
        ));
        assert_eq!(
            line,
            "{\"v\":2,\"id\":7,\"result\":{\"type\":\"disconnected\",\"block_kept\":true}}\n"
        );
    }

    #[test]
    fn optional_fields_may_be_null_or_omitted() {
        let d = decode_request(
            br#"{"v":2,"id":2,"request":{"type":"connect","params":{"exit_file":"C:\\x.yaml","sub_file":null}}}"#,
        );
        match d {
            Decoded::Request(r) => assert!(matches!(r.request, Request::Connect { .. })),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn audit_review_rejected_import_is_attributed() {
        use crate::audit::AuditOp;
        let valid =
            br#"{"v":2,"id":1,"request":{"type":"import_subscription","path":"fake.yaml"}}"#;
        let missing = br#"{"v":2,"id":1,"request":{"type":"import_subscription"}}"#;
        let truncated =
            br#"{"v":2,"id":1,"request":{"type":"import_subscription","path":"incomplete"#;
        assert!(matches!(decode_request(valid), Decoded::Request(_)));
        assert!(!matches!(decode_request(missing), Decoded::Request(_)));
        let mut oversized = truncated.to_vec();
        oversized.resize(MAX_LINE_BYTES + 1, b'x');
        for input in [valid.as_slice(), missing, truncated, &oversized] {
            assert_eq!(audit_op_of(input), Some(AuditOp::ImportSubscription));
        }
        assert_eq!(
            audit_op_of(br#"{"request":{"type":"import_subscription_typo"}}"#),
            None
        );
        assert_eq!(audit_op_of(br#"{"request":{"type":"import_subscr"#), None);
    }

    #[test]
    fn audit_op_of_reads_only_the_type() {
        use crate::audit::AuditOp;
        assert_eq!(
            audit_op_of(br#"{"v":2,"id":1,"request":{"type":"unlock"}}"#),
            Some(AuditOp::Unlock)
        );
        assert_eq!(
            audit_op_of(br#"{"v":9,"id":1,"request":{"type":"connect","params":{}}}"#),
            Some(AuditOp::Connect)
        );
        assert_eq!(
            audit_op_of(br#"{"v":2,"id":1,"request":{"type":"status"}}"#),
            None
        );
        assert_eq!(audit_op_of(b"garbage"), None);
    }

    #[test]
    fn audit_op_of_recovers_the_type_from_an_overlong_or_truncated_line() {
        use crate::audit::AuditOp;
        // Over-long: the type sits in the readable head, the tail is padding.
        let mut line = br#"{"v":2,"id":1,"request":{"type":"unlock","confirm":"#.to_vec();
        line.extend(std::iter::repeat_n(b'x', MAX_LINE_BYTES));
        assert_eq!(audit_op_of(&line), Some(AuditOp::Unlock));
        // Truncated mid-object: no closing braces, parse fails, head is intact.
        assert_eq!(
            audit_op_of(br#"{"v":2,"id":1,"request":{"type":"connect","params":{"#),
            Some(AuditOp::Connect)
        );
        // No identifiable type in the head: still nothing.
        let mut untyped = br#"{"v":2,"id":1,"request":{"params":{"#.to_vec();
        untyped.extend(std::iter::repeat_n(b'x', MAX_LINE_BYTES));
        assert_eq!(audit_op_of(&untyped), None);
        assert_eq!(audit_op_of(b"{\"v\":2,\"id\":1,\"request\":{"), None);
    }

    #[test]
    fn crlf_is_tolerated() {
        let d = decode_request(b"{\"v\":2,\"id\":3,\"request\":{\"type\":\"status\"}}\r\n");
        assert_eq!(d, Decoded::Request(req(3, Request::Status)));
    }

    #[test]
    fn unlock_without_confirm_is_rejected() {
        let d = decode_request(b"{\"v\":2,\"id\":9,\"request\":{\"type\":\"unlock\"}}");
        assert_eq!(expect_reject(d), (9, ErrorCode::ConfirmRequired, false));
    }

    #[test]
    fn unlock_with_wrong_or_non_string_confirm_is_rejected() {
        for body in [
            r#"{"v":2,"id":4,"request":{"type":"unlock","confirm":""}}"#,
            r#"{"v":2,"id":4,"request":{"type":"unlock","confirm":"yes"}}"#,
            r#"{"v":2,"id":4,"request":{"type":"unlock","confirm":true}}"#,
            r#"{"v":2,"id":4,"request":{"type":"unlock","confirm":null}}"#,
        ] {
            let d = decode_request(body.as_bytes());
            assert_eq!(
                expect_reject(d),
                (4, ErrorCode::ConfirmRequired, false),
                "{body}"
            );
        }
    }

    #[test]
    fn version_mismatch_closes() {
        let d = decode_request(br#"{"v":99,"id":1,"request":{"type":"status"}}"#);
        assert_eq!(expect_reject(d), (1, ErrorCode::VersionMismatch, true));
    }

    #[test]
    fn previous_version_envelope_is_read_only() {
        // I-11: the previous version may hello and read, never mutate.
        for body in [
            r#"{"v":1,"id":1,"request":{"type":"hello","version":1,"client":"x"}}"#,
            r#"{"v":1,"id":1,"request":{"type":"status"}}"#,
        ] {
            assert!(
                matches!(decode_request(body.as_bytes()), Decoded::Request(_)),
                "{body}"
            );
        }
        for body in [
            r#"{"v":1,"id":1,"request":{"type":"disconnect"}}"#,
            r#"{"v":1,"id":1,"request":{"type":"unlock","confirm":"x"}}"#,
            r#"{"v":1,"id":1,"request":{"type":"retry"}}"#,
            r#"{"v":1,"id":1,"request":{"type":"list_exits"}}"#,
            r#"{"v":1,"id":1,"request":{"type":"select_exit","exit":"e1"}}"#,
        ] {
            let d = decode_request(body.as_bytes());
            assert_eq!(
                expect_reject(d),
                (1, ErrorCode::VersionMismatch, true),
                "{body}"
            );
        }
        assert!(!request_mutates(&Request::ListExits));
        assert!(request_mutates(&Request::SelectExit { exit: "e1".into() }));
    }

    #[test]
    fn missing_version_is_bad_request() {
        let d = decode_request(br#"{"id":1,"request":{"type":"status"}}"#);
        assert_eq!(expect_reject(d), (1, ErrorCode::BadRequest, false));
    }

    #[test]
    fn garbage_is_bad_request() {
        for body in [
            &b"not json"[..],
            b"\xff\xfe",
            br#"{"v":2,"id":1,"request":{"type":"reboot"}}"#,
            br#"{"v":2,"id":1}"#,
            br#"{"v":2,"id":1,"request":{"type":"status"},"extra":1}"#,
            br#"{"v":2,"id":1,"request":{"type":"status","extra":1}}"#,
            br#"{"v":2,"id":1,"request":{"type":"connect","params":{"exit_file":"a","x":1}}}"#,
            br#"{"v":2,"id":1,"request":{"type":"retry","x":1}}"#,
            br#"{"v":2,"id":1,"request":{"type":"import_landing"}}"#,
            br#"{"v":2,"id":1,"request":{"type":"open_log_dir","path":"x"}}"#,
            br#"{"v":2,"id":1,"request":{"type":"disconnect","force":true}}"#,
        ] {
            let (_, code, close) = expect_reject(decode_request(body));
            assert_eq!(
                code,
                ErrorCode::BadRequest,
                "{:?}",
                String::from_utf8_lossy(body)
            );
            assert!(!close);
        }
    }

    #[test]
    fn overlong_line_closes() {
        let mut big = br#"{"v":2,"id":1,"request":{"type":"hello","version":2,"client":""#.to_vec();
        big.extend(std::iter::repeat_n(b'a', MAX_LINE_BYTES));
        big.extend_from_slice(b"\"}}");
        let (_, code, close) = expect_reject(decode_request(&big));
        assert_eq!(code, ErrorCode::LineTooLong);
        assert!(close);
    }

    #[test]
    fn response_decoder_checks_shape() {
        let ok = encode_response(&ResponseLine::ok(1, Response::Connected));
        assert_eq!(
            decode_response(ok.as_bytes()).unwrap().result,
            Some(Response::Connected)
        );
        let err = encode_response(&ResponseLine::err(
            1,
            ProtocolError::new(ErrorCode::Failed, "x"),
        ));
        assert!(decode_response(err.as_bytes()).unwrap().error.is_some());
        assert!(decode_response(br#"{"v":2,"id":1}"#).is_err());
        assert!(decode_response(br#"{"v":99,"id":1,"result":{"type":"connected"}}"#).is_err());
        // I-11: a previous-version reply decodes; the client stays
        // read-only against that peer.
        assert!(decode_response(br#"{"v":1,"id":1,"result":{"type":"connected"}}"#).is_ok());
    }

    #[test]
    fn fronts_reply_round_trips_and_refuses_extra_fields() {
        let full = Response::Fronts {
            fronts: (0..MAX_FRONTS_LISTED)
                .map(|i| FrontEntry {
                    id: format!("0a1b2c3d4e5f-{i}"),
                    name: "名".repeat(MAX_FRONT_NAME_CHARS),
                    protocol: "hysteria2".into(),
                })
                .collect(),
            skipped: 3,
            unlisted: 7,
        };
        let line = encode_response(&ResponseLine::ok(4, full.clone()));
        assert!(line.len() < MAX_LINE_BYTES, "{}", line.len());
        assert_eq!(decode_response(line.as_bytes()).unwrap().result, Some(full));
        // `unlisted` is omitted when zero; an address field is refused.
        let small = encode_response(&ResponseLine::ok(
            5,
            Response::Fronts {
                fronts: vec![],
                skipped: 0,
                unlisted: 0,
            },
        ));
        assert!(!small.contains("unlisted"), "{small}");
        assert!(decode_response(
            br#"{"v":2,"id":1,"result":{"type":"fronts","skipped":0,"fronts":[{"id":"a-0","name":"n","protocol":"ss","server":"example.com"}]}}"#
        )
        .is_err());
    }

    #[test]
    fn guard_summary_counts_only() {
        let mut st = GuardStatus {
            provider_present: true,
            sublayer_present: true,
            filters: vec![
                nextfo_guard::status::StatusFilter {
                    name: "Nextfo: permit first-hop 203.0.113.10 (v4)".into(),
                    family: "v4",
                    action: "permit",
                    default_block: false,
                },
                nextfo_guard::status::StatusFilter {
                    name: "Nextfo: block all (v4)".into(),
                    family: "v4",
                    action: "block",
                    default_block: true,
                },
            ],
        };
        assert!(GuardSummary::try_from(&st).is_err());
        st.filters.push(st.filters[1].clone());
        assert!(GuardSummary::try_from(&st).is_err());
        st.filters[2].family = "v6";
        st.filters[2].default_block = false;
        assert!(GuardSummary::try_from(&st).is_err());
        st.filters[2].default_block = true;
        let s = GuardSummary::try_from(&st).unwrap();
        assert_eq!((s.permit_filters, s.block_filters), (1, 2));
        assert!(s.blocking_shape());
        assert!(!s.is_clean());
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("203.0.113"), "{json}");
        assert!(GuardSummary::default().is_clean());
    }

    #[test]
    fn error_display_has_code() {
        let e = ProtocolError::new(ErrorCode::ConfirmRequired, "m");
        assert_eq!(e.to_string(), "confirm_required: m");
    }

    #[test]
    fn subscription_url_remains_a_transparent_v2_string() {
        let wire = br#"{"v":2,"id":7,"request":{"type":"update_subscription","url":"https://private.invalid/path?token=private-value"}}"#;
        let Decoded::Request(request) = decode_request(wire) else {
            panic!("v2 request rejected")
        };
        assert_eq!(encode_request(&request).trim_end().as_bytes(), wire);
        assert!(!format!("{request:?}").contains("private"));
    }

    #[test]
    fn subscription_urls_are_masked_everywhere() {
        let u = SecretUrl("https://sub.example.com/api?token=s3cret".into());
        assert_eq!(u.masked(), "https://***");
        assert_eq!(format!("{u:?}"), "https://***");
        let r = Request::UpdateSubscription { url: Some(u) };
        let dbg = format!("{r:?}");
        assert!(
            !dbg.contains("s3cret") && !dbg.contains("example.com"),
            "{dbg}"
        );
        assert_eq!(mask_url("HTTP://x"), "http://***");
        assert_eq!(mask_url("no scheme s3cret"), "***");
        assert_eq!(mask_url("ht!tp://s3cret"), "***");
        // A malformed update_subscription never echoes what was sent.
        for line in [
            &br#"{"v":2,"id":1,"request":{"type":"update_subscription","url":["https://s3cret.example.com"]}}"#[..],
            br#"{"v":2,"id":1,"request":{"type":"update_subscription","url":{"https://s3cret.example.com":1}}}"#,
        ] {
            match decode_request(line) {
                Decoded::Reject { error, .. } => {
                    assert_eq!(error.code, ErrorCode::BadRequest);
                    assert!(!error.message.contains("s3cret"), "{}", error.message);
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn false_flags_and_check_without_egress_decode() {
        for line in [
            &br#"{"v":2,"id":1,"request":{"type":"check"}}"#[..],
            br#"{"v":2,"id":1,"request":{"type":"check","egress":false}}"#,
            br#"{"v":2,"id":1,"request":{"type":"connect","params":{"exit_file":"C:\\x.yaml","imported_landing":false,"stored_subscription":false}}}"#,
        ] {
            assert!(
                matches!(decode_request(line), Decoded::Request(_)),
                "{}",
                String::from_utf8_lossy(line)
            );
        }
    }

    #[test]
    fn country_codes_are_two_letters_only() {
        assert_eq!(CountryCode::parse("de").unwrap().as_str(), "DE");
        for bad in ["", "D", "DEU", "1A", "203.0.113.9"] {
            assert!(CountryCode::parse(bad).is_none(), "{bad}");
        }
        assert!(serde_json::from_str::<CountryCode>(r#""XYZ""#).is_err());
    }
}
