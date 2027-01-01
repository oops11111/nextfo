//! Service-side connect sessions (M5 PR-d2), platform-independent.
//!
//! [`ServiceSession`] is the real [`SessionBackend`] of the NextfoGuard
//! service. It turns a `connect` request (references only: absolute paths
//! plus a front id / name) into a session plan and hands it to a
//! [`SessionHost`]; the Windows host runs the shared `nextfo-session` flow
//! (the same code as `nextfo-cli connect --tun --guard`).
//!
//! Order on `connect`:
//!
//! 1. selector sanity (`sub_file` ⇔ front id / name), before any file is
//!    opened;
//! 2. the exit file and the subscription file are read through
//!    [`SessionHost::read_client_file`] for the **caller's SID** (owner must be
//!    the caller or Administrators, no reparse point; see
//!    [`crate::fs_trust`]);
//! 3. the landing must be connect-ready; the front is picked with the shared
//!    `nextfo_session::front` rules;
//! 4. clash-rs with embedded Wintun is pinned and verified
//!    ([`SessionHost::pin_binary`]: admin-only location and ACL, pinned with
//!    read-only sharing until the session ends);
//! 5. [`SessionHost::start`] runs phase 1 → TUN / routes → phase 2 → DNS.
//!
//! Errors returned to the client never carry node information: parse and
//! selection errors are replaced by fixed texts, and host errors are passed
//! through [`redact`] (node names / servers / ids and anything IP-like are
//! withheld).
//!
//! **Landing and fronts never cross** (PLAN): the landing comes only from
//! an exit file (`exit_file`, or the copy stored by `import_landing`), the
//! front only from a subscription (`sub_file`; a stored subscription URL in
//! M5 PR-e2). Content that is a subscription is refused as a landing
//! ([`landing_from_bytes`]) and an exit file is refused as a front source
//! ([`fronts_from_bytes`]); the two are kept as separate [`StoreItem`]s.
//!
//! `import_landing` (v2) reads the caller's file with the same owner /
//! reparse checks, validates it as an exit file and stores a copy in the
//! caller's own protected directory (`%ProgramData%\Nextfo\config\<SID>\`,
//! [`SessionHost::store_write`]). Parse-only imports cannot replace a saved
//! landing. `saved_landing` reparses the interactive caller's copy only.
//! Replies include protocol, readiness and check URL presence, never the URL,
//! source path, node name, server or secrets.
//!
//! `update_subscription` (PR-e2) fetches the caller's front subscription
//! through [`SessionHost::http_get`] (https only, see [`crate::http`]),
//! refuses an exit file as a front source, needs at least one usable front,
//! and only then stores the copy (`subscription.yaml`) and, if a new URL was
//! given, the URL (`subscription.url`), both in the caller's protected
//! config. A failed update keeps the previous copy and URL. Every error is a
//! fixed text: never the URL, the host, or the answer. `connect` with
//! `stored_subscription` picks the front from that copy.
//!
//! `list_fronts` (M6 PR-c) reads the caller's stored copy and returns, per
//! usable front, only the display name, the protocol and an opaque id
//! `<revision>-<index>` ([`front_ref`]): `<revision>` is the first 12 hex
//! digits of SHA-256 over the stored copy, `<index>` the position in the
//! usable list. The id is stable while the copy is unchanged and is not
//! computed from any address, port or secret. `connect` with
//! `stored_subscription` + `front_ref` re-reads the copy and refuses a
//! reference whose revision no longer matches (fixed text).
//!
//! The egress probe (PR-e2) GETs the landing's `check_url` while the session
//! runs (the core only asks while the session runs behind the block, so the
//! request can only leave through the tunnel) and compares the answer with
//! the landing's addresses ([`crate::http::classify_egress`]). Only an enum
//! and a country code are returned.
//!
//! `disconnect` restores TUN / routes / DNS through the host and never
//! unlocks: removing the block for `unlock_on_exit` is done by
//! [`crate::core::ServiceCore`] after an authorized disconnect, and never on
//! service stop or crash.

#[path = "front_port.rs"]
mod front_port;
use nextfo_core::secret::SecretBytes;
use nextfo_core::{LandingConfig, ProxyNode, Secret};
use std::sync::Arc;

use crate::authz::CallerIdentity;
use std::net::IpAddr;

use crate::core::{FrontList, LanRefresh, SessionBackend, SessionError, SubscriptionSummary};
use crate::exit_list::{clean_name, ExitId, ExitKind, ExitList, MAX_EXITS};
use crate::exit_nodes::exit_file_from_node;
use crate::fs_trust::{FileRefusal, MAX_CLIENT_FILE_BYTES};
use crate::http::{
    classify_egress, ensure_resolved_host_global, parse_url, validate_subscription_url, FetchError,
};
use crate::protocol::{
    ConnectParams, CountryCode, EgressCheck, FirstHopCheck, FrontEntry, LandingSummary, SecretUrl,
    MAX_FRONTS_LISTED, MAX_FRONT_NAME_CHARS,
};

/// Items of the per-caller protected config. Landing and subscription are
/// separate files and never read in place of each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreItem {
    /// The imported exit file (landing).
    Landing,
    /// The subscription URL (secret; fronts only).
    SubscriptionUrl,
    /// The last fetched subscription (fronts only).
    SubscriptionCopy,
    /// Metadata of the caller's exits and the selected one (no secrets).
    ExitList,
}

impl StoreItem {
    /// File name inside the caller's config directory.
    pub fn file_name(self) -> &'static str {
        match self {
            StoreItem::Landing => "landing.yaml",
            StoreItem::SubscriptionUrl => "subscription.url",
            StoreItem::SubscriptionCopy => "subscription.yaml",
            StoreItem::ExitList => "exits.json",
        }
    }

    /// The two items that change together through the subscription journal.
    pub(crate) fn is_subscription(self) -> bool {
        matches!(self, Self::SubscriptionUrl | Self::SubscriptionCopy)
    }
}

/// Directory name for a caller's config: the SID itself, only if it is a
/// well-formed SID (`S-1-` digits and dashes); otherwise `None` (refused).
pub fn store_dir_name(sid: &str) -> Option<&str> {
    (sid != "unknown" && crate::authz::sanitize_sid(sid) == sid).then_some(sid)
}

/// Protocol family of a landing, for replies.
pub fn landing_protocol(landing: &LandingConfig) -> &'static str {
    match landing.params {
        nextfo_core::LandingParams::VlessReality { .. } => "vless-reality",
        nextfo_core::LandingParams::SsAead { .. } => "ss-aead",
        nextfo_core::LandingParams::Hysteria2 { .. } => "hysteria2",
    }
}

/// Parses landing bytes. Refuses subscription content: the landing comes
/// only from an exit file. Errors carry no file content.
pub fn landing_from_bytes(bytes: &[u8]) -> Result<nextfo_exitfile::ExitFile, SessionError> {
    let is_subscription = std::str::from_utf8(bytes)
        .ok()
        .and_then(|t| nextfo_sub::parse_subscription(t).ok())
        .is_some_and(|p| !p.nodes.is_empty() || !p.skipped.is_empty());
    if is_subscription {
        return Err(failed(
            "this is a subscription; the landing comes only from an exit file",
        ));
    }
    nextfo_exitfile::parse_bytes(bytes)
        .map_err(|_| failed("exit file could not be parsed (details withheld)"))
}

/// Parses front-source bytes. Refuses an exit file: fronts come only from
/// a subscription. Errors carry no file content.
pub fn fronts_from_bytes(bytes: &[u8]) -> Result<nextfo_sub::ParseResult, SessionError> {
    if nextfo_exitfile::parse_bytes(bytes).is_ok() {
        return Err(failed(
            "this is an exit file; fronts come only from a subscription",
        ));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| failed("subscription file is not UTF-8"))?;
    let mut parsed = nextfo_sub::parse_subscription(text)
        .map_err(|_| failed("subscription file could not be parsed (details withheld)"))?;
    // Some providers return account notices disguised as localhost proxies.
    let mut ignored = 0;
    parsed.nodes.retain(|node| {
        let host = node
            .server
            .trim()
            .trim_end_matches('.')
            .trim_matches(['[', ']']);
        let local = host.eq_ignore_ascii_case("localhost")
            || host.parse::<IpAddr>().is_ok_and(|ip| {
                let ip = match ip {
                    IpAddr::V6(v) => v.to_ipv4_mapped().map_or(ip, IpAddr::V4),
                    _ => ip,
                };
                ip.is_loopback() || ip.is_unspecified()
            });
        if local {
            ignored += 1;
        }
        !local
    });
    parsed
        .skipped
        .extend((0..ignored).map(|_| nextfo_sub::SkippedNode {
            name: None,
            type_name: "local".into(),
            reason: "loopback or unspecified endpoint".into(),
        }));
    Ok(parsed)
}

fn subscription_summary(bytes: &[u8]) -> Result<SubscriptionSummary, SessionError> {
    let parsed = fronts_from_bytes(bytes)?;
    let (usable, skipped) = nextfo_session::front::classify_fronts(&parsed);
    if usable.is_empty() {
        return Err(failed(
            "the subscription has no usable fronts; the stored copy was kept",
        ));
    }
    Ok(SubscriptionSummary {
        usable_fronts: usable.len(),
        skipped: skipped.len(),
    })
}

/// Which binary a path is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinKind {
    /// The clash-rs executable.
    ClashRs,
}

/// What the host gets to start a session.
pub struct SessionPlan<P> {
    pub ticket: nextfo_session::plan::PlanTicket,
    pub revision: nextfo_session::plan::SourceRevision,
    pub sources: Vec<SourceSnapshot>,
    /// Landing (connect-ready).
    pub landing: LandingConfig,
    /// Optional front hop.
    pub front: Option<ProxyNode>,
    /// Verified clash-rs path.
    pub clash_bin: String,
    /// Executable pin held by the host until the session ends.
    pub pins: Vec<P>,
    /// The exit file's `check_url` (egress probe), if any.
    /// Hosts receive a protected value and must not log the address.
    pub check_url: Option<Secret>,
}

/// Read-only source binding. Never included in diagnostics or Debug.
pub enum ConfigSource {
    Client {
        path: String,
        caller_sid: Option<String>,
    },
    Stored {
        sid: String,
        item: StoreItem,
    },
}
pub struct SourceSnapshot {
    pub source: ConfigSource,
    pub revision: [u8; 32],
}
pub fn source_revision(bytes: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).into()
}
pub fn verify_plan_sources(
    sources: &[SourceSnapshot],
    expected: &nextfo_session::plan::SourceRevision,
    read: &mut dyn FnMut(&ConfigSource) -> Result<Vec<u8>, String>,
) -> Result<nextfo_session::plan::SourceRevision, String> {
    if sources.len() != 1 + usize::from(expected.subscription.is_some())
        || sources
            .first()
            .is_none_or(|s| s.revision != expected.landing)
        || expected
            .subscription
            .is_some_and(|revision| sources.get(1).is_none_or(|s| s.revision != revision))
    {
        return Err("connection plan source binding unavailable".into());
    }
    for snapshot in sources {
        let bytes = SecretBytes::from(read(&snapshot.source)?);
        if source_revision(&bytes) != snapshot.revision {
            return Err("connection plan source changed".into());
        }
    }
    Ok(expected.clone())
}

/// Fixed, non-secret startup phases safe to return to the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartPhase {
    Preparation,
    OtherTunnel,
    GuardPhase1,
    TunStart,
    PlanValidation,
    GuardPhase2,
    DataplaneLiveness,
    DnsSetup,
}

impl StartPhase {
    fn label(self) -> &'static str {
        match self {
            Self::Preparation => "preparation",
            Self::OtherTunnel => "foreign tunnel",
            Self::GuardPhase1 => "guard phase 1",
            Self::TunStart => "TUN start",
            Self::PlanValidation => "plan validation",
            Self::GuardPhase2 => "guard phase 2",
            Self::DataplaneLiveness => "dataplane liveness",
            Self::DnsSetup => "DNS setup",
        }
    }
}

/// A startup failure may still own partial runtime resources. The message
/// is redacted by ServiceSession; Debug never expands it or the owner.
pub struct StartFailure<R> {
    /// Failure detail, not safe for direct logging.
    pub message: String,
    /// A fixed phase, independent of the untrusted message.
    pub phase: Option<StartPhase>,
    /// Resources whose cleanup has not been confirmed.
    pub cleanup: Option<R>,
}

impl<R> StartFailure<R> {
    /// Failure before resources were created, or after confirmed cleanup.
    pub fn without_owner(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            cleanup: None,
            phase: None,
        }
    }

    /// Failure retaining the original owner, never reconstructed from text.
    pub fn with_owner(message: impl Into<String>, owner: R) -> Self {
        Self {
            message: message.into(),
            cleanup: Some(owner),
            phase: None,
        }
    }
    pub fn at_phase(mut self, phase: Option<StartPhase>) -> Self {
        self.phase = phase;
        self
    }
}

impl<R> std::fmt::Debug for StartFailure<R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StartFailure")
            .field("cleanup_owner", &self.cleanup.is_some())
            .finish_non_exhaustive()
    }
}

/// Host operations (real: `windows::session_host::WindowsHost`).
pub trait SessionHost {
    /// All stages of one manual check share this cancellable budget.
    fn listed_exit_bytes(&mut self, _sid: &str, _id: ExitId) -> Option<SecretBytes> {
        None
    }
    fn front_port_context(&self) -> Option<nextfo_core::operation::OperationContext> {
        None
    }
    fn front_port_lookup(
        &mut self,
        _host: &str,
        _context: &nextfo_core::operation::OperationContext,
    ) -> Option<Vec<IpAddr>> {
        None
    }
    fn front_port_dial(
        &mut self,
        _target: std::net::SocketAddr,
        _timeout: std::time::Duration,
    ) -> Option<bool> {
        None
    }
    /// Called once before admitting any connection.
    fn interrupted_session(&self) -> bool {
        false
    }
    /// Only confirmed recovery may discard the pending state.
    fn recover_interrupted(&mut self) -> bool {
        false
    }
    fn fatal_tun_evidence(&self, _running: &Self::Running) -> Option<crate::audit::TunEvidence> {
        None
    }
    /// Report a fatal observation before teardown. Only the owner may stop.
    fn health_failure(
        &mut self,
        _running: &mut Self::Running,
    ) -> Option<crate::diagnostics::DiagnosticFailure> {
        None
    }
    /// Passive read of this explicitly borrowed owner. Default is unavailable.
    fn passive_running(
        &mut self,
        _running: &mut Self::Running,
        _owner: &crate::diagnostics::OwnerKey,
        _context: &crate::diagnostics::ObservationContext,
    ) -> Option<crate::diagnostics::RunningObservation> {
        None
    }
    /// A pinned, verified binary.
    type Pin;
    /// A running session.
    type Running;
    /// Reads a client file for `caller_sid` ([`crate::fs_trust`] rules).
    fn read_client_file(
        &mut self,
        path: &str,
        caller_sid: Option<&str>,
    ) -> Result<Vec<u8>, FileRefusal>;
    /// Default path of a binary when the request names none.
    fn default_binary(&self, kind: BinKind) -> Option<String>;
    /// Pins and verifies a binary. Error texts carry no path.
    fn pin_binary(&mut self, path: &str, kind: BinKind) -> Result<Self::Pin, String>;
    /// Starts the guarded session (phase 1 → TUN → phase 2 → DNS). On error
    /// TUN / routes / DNS recovery is attempted and any block stays. Error
    /// return carries the original owner whenever recovery remains pending.
    fn start(
        &mut self,
        plan: SessionPlan<Self::Pin>,
    ) -> Result<Self::Running, StartFailure<Self::Running>>;
    /// Re-detects the LAN and re-applies in one transaction.
    fn refresh(&mut self, running: &mut Self::Running) -> Result<LanRefresh, String>;
    fn plan_invalidated(&self, _running: &Self::Running) -> bool {
        false
    }
    /// Restores TUN / routes / DNS. Never unlocks. On failure the caller
    /// retains this owner so the same steps can be retried.
    fn stop(&mut self, running: &mut Self::Running) -> Result<(), String>;
    /// Writes `item` for the caller `sid` (already checked with
    /// [`store_dir_name`]) into the protected config, replacing any old copy.
    fn store_write(&mut self, sid: &str, item: StoreItem, bytes: &[u8]) -> Result<(), String>;
    /// Reads `item` for `sid`; `Ok(None)` when it was never stored.
    fn store_read(&mut self, sid: &str, item: StoreItem) -> Result<Option<Vec<u8>>, String>;
    /// Remembers an imported exit file in the caller's exit list.
    /// `Ok(true)` only when a new entry was added (S-45).
    fn record_exit(
        &mut self,
        _sid: &str,
        _kind: ExitKind,
        _name: &str,
        _protocol: &str,
        _bytes: &[u8],
    ) -> Result<bool, String> {
        Ok(true)
    }
    /// The caller's exit list and the active entry.
    fn list_exits(&mut self, _sid: &str) -> Result<(ExitList, Option<ExitId>), String> {
        Err("exit listing is not available".into())
    }
    /// Removes a listed exit that is not in use, with its file.
    fn use_node(
        &mut self,
        _dir: &str,
        _name: &str,
        _protocol: &str,
        _bytes: &[u8],
    ) -> Result<(), String> {
        Err("route selection unsupported".into())
    }
    fn remove_exit(&mut self, _sid: &str, _id: ExitId) -> Result<(), String> {
        Err("exit removal is not available".into())
    }
    /// Makes a listed exit the one `connect` reads.
    fn activate_exit(&mut self, _sid: &str, _id: ExitId) -> Result<(), String> {
        Err("exit selection is not available".into())
    }
    /// Saves the subscription pair with a protected last-committed read view.
    /// Errors are fixed text; unconfirmed storage must never expose a partial pair.
    fn store_subscription(
        &mut self,
        sid: &str,
        copy: &[u8],
        new_url: Option<&[u8]>,
    ) -> Result<(), String>;
    /// HTTP GET of `url` (no proxy, routing table decides; at most
    /// `max_bytes`; status 200 only). Never opens a WFP permit.
    fn http_get(&mut self, url: &str, max_bytes: usize) -> Result<Vec<u8>, FetchError>;

    /// S-44: refuse a subscription host resolving to a non-global
    /// address before fetching it as LocalSystem. The default resolves
    /// for real; fakes override. See `ensure_resolved_host_global` for
    /// the rebinding TOCTOU residual.
    fn ensure_subscription_host_global(&mut self, host: &str, port: u16) -> Result<(), FetchError> {
        ensure_resolved_host_global(host, port)
    }

    /// An active subscription fetch must stay bound to the same child.
    fn subscription_context(
        &self,
        _running: &Self::Running,
    ) -> Option<nextfo_core::operation::OperationContext> {
        None
    }
    /// A probe must remain bound to the live session after the core gates.
    /// None refuses I/O when the process cannot be observed.
    fn active_probe_context(
        &mut self,
        running: &Self::Running,
    ) -> Option<nextfo_core::operation::OperationContext>;
    /// The comparison target must belong to the same running plan. Never
    /// resolve through the TUN's synthetic DNS after startup.
    fn landing_for_probe(&mut self, _running: &Self::Running, _host: &str) -> Vec<IpAddr> {
        Vec::new()
    }
    /// Whether a first-hop cache exists (for `check`); `None` if unknown.
    fn first_hop_cache_present(&mut self) -> Option<bool> {
        None
    }
}

/// Replaces `msg` with a fixed text if it mentions any of `secrets` or
/// anything IP-like. Each secret is also matched in its percent-encoded
/// forms (P1-20), because an error that echoes a URL can carry the secret
/// encoded: the RFC 3986 form (only unreserved characters left bare) and
/// the fully-encoded form (every byte `%XX`). Matching is
/// case-insensitive, so upper- and lower-case hex digits both match.
///
/// The `Secret` values themselves (passwords, UUIDs, REALITY keys)
/// are covered through the opaque
/// [`nextfo_core::model::RedactionSecrets`] sets in [`RedactContext`]
/// (P1-20); this plain-string form covers names, servers, ids and
/// URLs. Neither form ever returns or logs a secret value.
pub fn redact(msg: &str, secrets: &[String]) -> String {
    redact_borrowed(msg, secrets.iter().map(String::as_str))
}

fn redact_borrowed<'a>(msg: &str, secrets: impl IntoIterator<Item = &'a str>) -> String {
    let lower = msg.to_ascii_lowercase();
    let leaks = secrets.into_iter().filter(|s| s.len() >= 3).any(|s| {
        lower.contains(&s.to_ascii_lowercase())
            || encoded_forms(s)
                .iter()
                .any(|f| lower.contains(&f.to_ascii_lowercase()))
    }) || crate::audit::contains_ip_like(msg);
    if leaks {
        "details withheld (they mention node information)".into()
    } else {
        msg.to_string()
    }
}

/// Percent-encoded forms of `secret`: RFC 3986 (unreserved characters
/// `A-Z a-z 0-9 - _ . ~` left bare, the rest `%XX`) and fully encoded
/// (every byte `%XX`, upper-case hex).
fn encoded_forms(secret: &str) -> [String; 2] {
    fn encode(secret: &str, all: bool) -> String {
        let mut out = String::new();
        for b in secret.bytes() {
            let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
            if !all && unreserved {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }
    [encode(secret, false), encode(secret, true)]
}

/// Redaction context retained for a running (or cleanup-pending)
/// session: plain identifiers (names, servers, ids), a protected URL and
/// the opaque secret sets of the landing and front (P1-20). The sets
/// expose no values; they only withhold a message that mentions one.
struct RedactContext {
    plain: Vec<String>,
    check_url: Option<Arc<Secret>>,
    secret_sets: Vec<nextfo_core::model::RedactionSecrets>,
}

impl Drop for RedactContext {
    fn drop(&mut self) {
        for identifier in &mut self.plain {
            nextfo_core::secret::zero_string(identifier);
        }
    }
}

impl RedactContext {
    fn redact_msg(&self, msg: &str) -> String {
        if self.secret_sets.iter().any(|set| set.mentioned_in(msg)) {
            "details withheld (they mention node information)".into()
        } else {
            let identifiers = self.plain.iter().map(String::as_str);
            let url = self.check_url.as_deref().map(Secret::expose);
            redact_borrowed(msg, identifiers.chain(url))
        }
    }
}

fn redact_context(landing: &LandingConfig, front: Option<&ProxyNode>) -> RedactContext {
    let mut plain = vec![landing.name.clone(), landing.server.clone()];
    let mut secret_sets = vec![landing.redaction_secrets()];
    if let Some(f) = front {
        plain.push(f.name.clone());
        plain.push(f.server.clone());
        plain.push(f.id.as_str().to_string());
        secret_sets.push(f.redaction_secrets());
    }
    RedactContext {
        plain,
        secret_sets,
        check_url: None,
    }
}

/// First 12 hex digits of SHA-256 over a stored subscription copy.
pub fn subscription_revision(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest[..6].iter().map(|b| format!("{b:02x}")).collect()
}

/// Opaque front id for `list_fronts`: `<revision>-<index>`.
pub fn front_ref(revision: &str, index: usize) -> String {
    format!("{revision}-{index}")
}

/// Cuts a display name to [`MAX_FRONT_NAME_CHARS`] characters.
fn short_name(name: &str) -> String {
    if name.chars().count() <= MAX_FRONT_NAME_CHARS {
        return name.to_string();
    }
    let mut s: String = name.chars().take(MAX_FRONT_NAME_CHARS - 1).collect();
    s.push('…');
    s
}

/// Fixed text for a reference from an older copy or a malformed one.
const STALE_FRONT_REF: &str =
    "the front list changed or the front reference is unknown; list the fronts and choose again";

/// Resolves a `front_ref` against the stored copy `bytes`.
fn resolve_front_ref(bytes: &[u8], wanted: &str) -> Result<ProxyNode, SessionError> {
    let parsed = fronts_from_bytes(bytes)?;
    let (usable, _) = nextfo_session::front::classify_fronts(&parsed);
    let revision = subscription_revision(bytes);
    let index = wanted
        .trim()
        .strip_prefix(revision.as_str())
        .and_then(|rest| rest.strip_prefix('-'))
        .filter(|i| !i.is_empty() && i.len() <= 6 && i.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|i| i.parse::<usize>().ok())
        .ok_or_else(|| failed(STALE_FRONT_REF))?;
    usable
        .into_iter()
        .nth(index)
        .ok_or_else(|| failed(STALE_FRONT_REF))
}

/// A list name from the imported file's name, without its extension.
fn exit_name(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    clean_name(stem)
}

fn failed(msg: impl Into<String>) -> SessionError {
    SessionError::Failed(msg.into())
}

fn caller_store(caller: Option<&CallerIdentity>) -> Result<&str, SessionError> {
    caller
        .and_then(|c| store_dir_name(&c.sid))
        .ok_or_else(|| failed("caller identity unknown; no per-user config"))
}

/// The service's session backend.
pub struct ServiceSession<H: SessionHost> {
    plan_authority: nextfo_session::plan::PlanAuthority,
    observation_context: Option<crate::diagnostics::ObservationContext>,
    owner: Option<crate::diagnostics::OwnerKey>,
    watch_sources: Option<nextfo_session::plan::SourceRevision>,
    setup_context: Option<crate::diagnostics::ObservationContext>,
    host: H,
    running: Option<(H::Running, RedactContext)>,
    cleanup_pending: bool,
    /// `(check_url, landing server)` of the running session.
    probe_target: Option<(Option<Arc<Secret>>, String)>,
}

impl<H: SessionHost> ServiceSession<H> {
    fn start_bound(
        &mut self,
        params: &ConnectParams,
        caller: Option<&CallerIdentity>,
        replacement: bool,
    ) -> Result<(), SessionError> {
        if self.cleanup_pending {
            return Err(failed(
                "session cleanup is pending; retry cleanup before connecting",
            ));
        }
        if self.running.is_some() {
            return Err(failed("a session is already running"));
        }
        if params.wintun_dll.is_some() {
            return Err(failed("external Wintun overrides are not supported"));
        }
        self.plan_authority.session_changed();
        let plan = self.plan(params, caller)?;
        if replacement && self.watch_sources.as_ref() != Some(&plan.revision) {
            return Err(failed("front or landing changed; choose again"));
        }
        let revision = plan.revision.clone();
        let mut secrets = redact_context(&plan.landing, plan.front.as_ref());
        // Share one protected copy between redaction and probing. Cleanup
        // may still require redaction after the probe target is cleared.
        secrets.check_url = plan.check_url.clone().map(Arc::new);
        let target = (secrets.check_url.clone(), plan.landing.server.clone());
        self.owner = Some(crate::diagnostics::OwnerKey::default());
        self.setup_context = self.observation_context.clone();
        match self.host.start(plan) {
            Ok(r) => {
                self.watch_sources = Some(revision);
                self.running = Some((r, secrets));
                self.probe_target = Some(target);
                Ok(())
            }
            Err(StartFailure {
                message,
                cleanup,
                phase,
            }) => {
                let detail = secrets.redact_msg(&message);
                let detail = match phase {
                    Some(phase) => format!("{}: {detail}", phase.label()),
                    None => detail,
                };
                if let Some(owner) = cleanup {
                    self.running = Some((owner, secrets));
                    self.cleanup_pending = true;
                } else {
                    self.owner = None;
                    self.setup_context = None;
                }
                self.probe_target = None;
                Err(failed(format!(
                    "session start failed: {detail}; any Nextfo block stays"
                )))
            }
        }
    }

    /// A backend over `host`, no session.
    pub fn new(host: H) -> Self {
        let cleanup_pending = host.interrupted_session();
        Self {
            plan_authority: Default::default(),
            observation_context: None,
            owner: None,
            watch_sources: None,
            setup_context: None,
            host,
            running: None,
            cleanup_pending,
            probe_target: None,
        }
    }

    /// Whether a session runs.
    pub fn is_running(&self) -> bool {
        self.running.is_some() && !self.cleanup_pending
    }

    /// The host (tests inspect fakes).
    pub fn host(&self) -> &H {
        &self.host
    }

    fn plan(
        &mut self,
        params: &ConnectParams,
        caller: Option<&CallerIdentity>,
    ) -> Result<SessionPlan<H::Pin>, SessionError> {
        let ticket = self
            .plan_authority
            .ticket()
            .map_err(|e| failed(e.to_string()))?;
        let has_selector =
            params.front_id.is_some() || params.front_name.is_some() || params.front_ref.is_some();
        let has_source = params.sub_file.is_some() || params.stored_subscription;
        if params.sub_file.is_some() && params.stored_subscription {
            return Err(failed(
                "give at most one of a subscription file or the stored subscription",
            ));
        }
        if params.front_ref.is_some()
            && (!params.stored_subscription
                || params.front_id.is_some()
                || params.front_name.is_some())
        {
            return Err(failed(
                "a front reference needs the stored subscription and no other selector",
            ));
        }
        match (has_source, has_selector) {
            (false, true) => return Err(failed("front id / name require a subscription")),
            (true, false) => {
                return Err(failed(
                    "a subscription needs a front id or name; refusing a single-hop session",
                ))
            }
            _ => {}
        }
        let sid = caller.map(|c| c.sid.as_str());
        let exit = SecretBytes::from(if params.imported_landing {
            let dir = caller_store(caller)?;
            self.host
                .store_read(dir, StoreItem::Landing)
                .map_err(|e| failed(format!("imported landing unreadable: {e}")))?
                .ok_or_else(|| failed("no imported landing for this user; import one first"))?
        } else {
            self.host
                .read_client_file(&params.exit_file, sid)
                .map_err(|e| failed(format!("exit file refused: {e}")))?
        });
        let file = landing_from_bytes(&exit)?;
        let landing_revision = source_revision(&exit);
        drop(exit);
        let mut sources = vec![SourceSnapshot {
            revision: landing_revision,
            source: if params.imported_landing {
                ConfigSource::Stored {
                    sid: caller_store(caller)?.into(),
                    item: StoreItem::Landing,
                }
            } else {
                ConfigSource::Client {
                    path: params.exit_file.clone(),
                    caller_sid: sid.map(str::to_owned),
                }
            },
        }];
        if !file.landing.enabled_for_connect() {
            return Err(failed(
                "the landing is parsed only and not enabled for connect",
            ));
        }
        let front_bytes = match &params.sub_file {
            Some(path) => Some(
                self.host
                    .read_client_file(path, sid)
                    .map_err(|e| failed(format!("subscription file refused: {e}")))?,
            ),
            None if params.stored_subscription => {
                let dir = caller_store(caller)?;
                Some(
                    self.host
                        .store_read(dir, StoreItem::SubscriptionCopy)
                        .map_err(|e| failed(format!("stored subscription unreadable: {e}")))?
                        .ok_or_else(|| {
                            failed("no stored subscription for this user; update it first")
                        })?,
                )
            }
            None => None,
        }
        .map(SecretBytes::from);
        let revision = nextfo_session::plan::SourceRevision {
            landing: landing_revision,
            subscription: front_bytes.as_deref().map(source_revision),
        };
        if let Some(revision) = revision.subscription {
            sources.push(SourceSnapshot {
                revision,
                source: match &params.sub_file {
                    Some(path) => ConfigSource::Client {
                        path: path.clone(),
                        caller_sid: sid.map(str::to_owned),
                    },
                    None => ConfigSource::Stored {
                        sid: caller_store(caller)?.into(),
                        item: StoreItem::SubscriptionCopy,
                    },
                },
            });
        }
        let front = match front_bytes {
            None => None,
            Some(bytes) if params.front_ref.is_some() => Some(resolve_front_ref(
                &bytes,
                params.front_ref.as_deref().unwrap_or_default(),
            )?),
            Some(bytes) => {
                let parsed = fronts_from_bytes(&bytes)?;
                let node = nextfo_session::front::pick_front(
                    &parsed,
                    params.front_id.as_deref(),
                    params.front_name.as_deref(),
                )
                .map_err(|e| failed(e.redacted()))?;
                Some(node)
            }
        };
        let clash_bin = match &params.clash_bin {
            Some(p) => p.clone(),
            None => self
                .host
                .default_binary(BinKind::ClashRs)
                .ok_or_else(|| failed("no clash-rs binary configured for the service"))?,
        };
        let clash_pin = self
            .host
            .pin_binary(&clash_bin, BinKind::ClashRs)
            .map_err(failed)?;
        Ok(SessionPlan {
            ticket,
            revision,
            sources,
            landing: file.landing,
            front,
            clash_bin,
            pins: vec![clash_pin],
            check_url: file.check_url,
        })
    }
}

fn landing_summary(bytes: &[u8]) -> Result<LandingSummary, SessionError> {
    let file = landing_from_bytes(bytes)?;
    Ok(LandingSummary {
        check_url_present: Some(file.check_url.is_some()),
        check_url_plaintext_http: file.check_url_is_plaintext_http(),
        protocol: landing_protocol(&file.landing).into(),
        connect_ready: file.landing.enabled_for_connect(),
    })
}

impl<H: SessionHost> SessionBackend for ServiceSession<H> {
    fn saved_landing(
        &mut self,
        caller: &CallerIdentity,
    ) -> Result<Option<LandingSummary>, SessionError> {
        let dir = caller_store(Some(caller).filter(|c| c.is_interactive))?;
        let unavailable = || failed("saved landing unavailable");
        self.host
            .store_read(dir, StoreItem::Landing)
            .map_err(|_| unavailable())?
            .map(SecretBytes::from)
            .map(|bytes| landing_summary(&bytes).map_err(|_| unavailable()))
            .transpose()
    }

    fn check_front_port(
        &mut self,
        caller: &CallerIdentity,
        id: &crate::core::PortTarget,
        clean: &mut dyn FnMut() -> bool,
        ms: &mut Option<u32>,
    ) -> crate::protocol::FrontCheckResult {
        self.probe_front_port(caller, id, clean, ms)
            .unwrap_or(crate::protocol::FrontCheckResult::Unavailable)
    }

    fn set_observation_context(&mut self, context: crate::diagnostics::ObservationContext) {
        if !self
            .observation_context
            .as_ref()
            .is_some_and(|c| c.same(&context))
        {
            self.plan_authority.session_changed();
        }
        self.observation_context = Some(context);
    }
    fn fatal_tun_evidence(&self) -> Option<crate::audit::TunEvidence> {
        self.host.fatal_tun_evidence(&self.running.as_ref()?.0)
    }
    fn supervision_failure(
        &mut self,
        refresh_only: bool,
    ) -> Option<crate::diagnostics::DiagnosticFailure> {
        use crate::diagnostics as d;
        if self.cleanup_pending {
            return None;
        }
        let (running, _) = self.running.as_mut()?;
        if self.host.plan_invalidated(running) {
            return Some(d::DiagnosticFailure {
                stage: d::FailureStage::Prepare,
                kind: d::FailureKind::Failed,
            });
        }
        if refresh_only {
            return None;
        }
        self.host.health_failure(running)
    }

    fn passive_observation(&mut self) -> crate::diagnostics::BackendObservation {
        use crate::diagnostics as d;
        let Some(context) = self.observation_context.clone() else {
            return Default::default();
        };
        let Some((running, _)) = self.running.as_mut() else {
            return d::BackendObservation {
                context: Some(context.clone()),
                stamp: context.stamp,
                process: d::ProcessObservation::NotStarted,
                tun: if self.cleanup_pending {
                    d::TunEvidence::Unknown
                } else {
                    d::TunEvidence::NotStarted
                },
                dns: if self.cleanup_pending {
                    d::DnsEvidence::Unknown
                } else {
                    d::DnsEvidence::NotApplied
                },
                invalidated: false,
            };
        };
        let Some(owner) = self.owner.clone() else {
            return Default::default();
        };
        let Some(observed) = self.host.passive_running(running, &owner, &context) else {
            return Default::default();
        };
        // Validate BEFORE changing active/probe/cleanup. A stale producer has no authority.
        if !observed.owner.same(&owner)
            || !observed.context.same(&context)
            || !self.owner.as_ref().is_some_and(|k| k.same(&owner))
            || !self
                .observation_context
                .as_ref()
                .is_some_and(|c| c.same(&context))
        {
            return Default::default();
        }
        let invalidated =
            !self.cleanup_pending && observed.process != d::ProcessObservation::Running;
        if invalidated {
            self.cleanup_pending = true;
            self.probe_target = None;
        }
        let same_setup = self
            .setup_context
            .as_ref()
            .is_some_and(|c| c.same(&context));
        let (tun, dns) = if self.cleanup_pending {
            (
                if observed.tun_cleanup {
                    d::TunEvidence::RestorePending
                } else {
                    d::TunEvidence::Unknown
                },
                if observed.dns_cleanup {
                    d::DnsEvidence::RestorePending
                } else if observed.dns == d::DnsEvidence::NotApplied {
                    d::DnsEvidence::NotApplied
                } else {
                    d::DnsEvidence::Unknown
                },
            )
        } else if same_setup {
            (observed.tun, observed.dns)
        } else {
            (d::TunEvidence::Unknown, d::DnsEvidence::Unknown)
        };
        d::BackendObservation {
            context: Some(context.clone()),
            stamp: context.stamp,
            process: observed.process,
            tun,
            dns,
            invalidated,
        }
    }
    fn connect(
        &mut self,
        params: &ConnectParams,
        caller: Option<&CallerIdentity>,
    ) -> Result<(), SessionError> {
        self.start_bound(params, caller, false)
    }

    fn connect_replacement(
        &mut self,
        params: &ConnectParams,
        caller: Option<&CallerIdentity>,
    ) -> Result<(), SessionError> {
        self.start_bound(params, caller, true)
    }

    fn watch_revision(&self) -> Option<nextfo_session::plan::SourceRevision> {
        self.watch_sources.clone()
    }

    fn sources_match(
        &mut self,
        caller: Option<&CallerIdentity>,
        revision: &nextfo_session::plan::SourceRevision,
    ) -> bool {
        let Ok(sid) = caller_store(caller) else {
            return false;
        };
        let Some(subscription) = revision.subscription else {
            return false;
        };
        [
            (StoreItem::Landing, revision.landing),
            (StoreItem::SubscriptionCopy, subscription),
        ]
        .into_iter()
        .all(|(item, hash)| {
            self.host
                .store_read(sid, item)
                .ok()
                .flatten()
                .is_some_and(|bytes| source_revision(&SecretBytes::from(bytes)) == hash)
        })
    }
    fn disconnect(&mut self) -> Result<(), SessionError> {
        let Some((running, secrets)) = self.running.as_mut() else {
            if self.cleanup_pending {
                if !self.host.recover_interrupted() {
                    return Err(failed("network restoration remains unconfirmed"));
                }
                self.cleanup_pending = false;
            }
            return Ok(());
        };
        self.cleanup_pending = true;
        self.probe_target = None;
        self.host.stop(running).map_err(|e| {
            failed(format!(
                "session stopped with errors: {}; the Nextfo block stays",
                secrets.redact_msg(&e)
            ))
        })?;
        self.running.take();
        self.owner = None;
        self.setup_context = None;
        self.cleanup_pending = false;
        Ok(())
    }

    fn cleanup_pending(&self) -> bool {
        self.cleanup_pending
    }

    fn refresh_lan(&mut self) -> Result<LanRefresh, SessionError> {
        self.plan_authority.network_changed();
        if self.cleanup_pending {
            return Err(failed(
                "session cleanup is pending; active refresh is unavailable",
            ));
        }
        let Some((running, secrets)) = self.running.as_mut() else {
            return Ok(LanRefresh::Unchanged);
        };
        self.host
            .refresh(running)
            .map_err(|e| failed(secrets.redact_msg(&e)))
    }

    fn import_landing(
        &mut self,
        path: &str,
        caller: Option<&CallerIdentity>,
    ) -> Result<LandingSummary, SessionError> {
        let dir = caller_store(caller)?;
        let bytes = self
            .host
            .read_client_file(path, Some(dir))
            .map(SecretBytes::from)
            .map_err(|e| failed(format!("exit file refused: {e}")))?;
        let summary = landing_summary(&bytes)?;
        // Retain first-import compatibility for parse-only protocols. Only a
        // definite absence allows such an import. A valid replacement may
        // repair a damaged copy without parsing it first.
        if !summary.connect_ready
            && !matches!(
                self.host
                    .store_read(dir, StoreItem::Landing)
                    .map(|v| v.map(SecretBytes::from)),
                Ok(None)
            )
        {
            return Err(failed(
                "landing is not connect-ready; saved landing unchanged",
            ));
        }
        // S-43: record both exits before replacing landing.yaml. A list
        // failure (full list, store error) aborts the import with the
        // previous exit still in place, instead of leaving connect
        // using an exit the list does not show. Recording the new exit
        // first only lists it; it becomes selected once landing.yaml
        // holds its bytes and the second record activates it.
        if let Ok(Some(old)) = self.host.store_read(dir, StoreItem::Landing) {
            let old = SecretBytes::from(old);
            if let Ok(previous) = landing_summary(&old) {
                self.host
                    .record_exit(
                        dir,
                        ExitKind::LandingFile,
                        "previous",
                        &previous.protocol,
                        &old,
                    )
                    .map_err(|e| {
                        failed(format!(
                            "could not record the previous exit; import aborted: {e}"
                        ))
                    })?;
            }
        }
        let name = exit_name(path);
        self.host
            .record_exit(dir, ExitKind::LandingFile, &name, &summary.protocol, &bytes)
            .map_err(|e| failed(format!("could not record the exit; import aborted: {e}")))?;
        self.host
            .store_write(dir, StoreItem::Landing, &bytes)
            .map_err(|e| failed(format!("could not store the landing: {e}")))?;
        self.host
            .record_exit(dir, ExitKind::LandingFile, &name, &summary.protocol, &bytes)
            .map_err(|e| {
                failed(format!(
                    "landing imported but its selection was not recorded: {e}"
                ))
            })?;
        Ok(summary)
    }

    fn list_exits(
        &mut self,
        caller: Option<&CallerIdentity>,
    ) -> Result<(ExitList, Option<ExitId>), SessionError> {
        let dir = caller_store(caller)?;
        let (list, active) = self.host.list_exits(dir).map_err(failed)?;
        if active.is_some() {
            return Ok((list, active));
        }
        // S-43 migration: a landing.yaml from before the exit list (or
        // an import whose recording failed) is connectable but unlisted.
        // Record it now so it is visible and removable; a recording
        // failure is reported, never swallowed.
        let Some(bytes) = self
            .host
            .store_read(dir, StoreItem::Landing)
            .map_err(failed)?
            .map(SecretBytes::from)
        else {
            return Ok((list, active));
        };
        let summary = landing_summary(&bytes)?;
        self.host
            .record_exit(
                dir,
                ExitKind::LandingFile,
                "previous",
                &summary.protocol,
                &bytes,
            )
            .map_err(|e| failed(format!("could not record the saved exit: {e}")))?;
        self.host.list_exits(dir).map_err(failed)
    }

    fn import_exits(
        &mut self,
        path: Option<&str>,
        url: Option<&SecretUrl>,
        caller: Option<&CallerIdentity>,
    ) -> Result<(), SessionError> {
        let dir = caller_store(caller)?;
        let bytes = match (path, url) {
            (Some(path), None) => self
                .host
                .read_client_file(path, Some(dir))
                .map(SecretBytes::from)
                .map_err(|e| failed(format!("subscription file refused: {e}")))?,
            (None, Some(url)) => {
                let url = url.expose();
                let parts = validate_subscription_url(url)
                    .map_err(|e| failed(format!("subscription URL refused: {e}")))?;
                self.host
                    .ensure_subscription_host_global(&parts.host, parts.port)
                    .map_err(|e| failed(format!("subscription URL refused: {e}")))?;
                let secrets = [url, parts.host.as_str()];
                self.host
                    .http_get(url, MAX_CLIENT_FILE_BYTES as usize)
                    .map(SecretBytes::from)
                    .map_err(|e| {
                        let text = format!("subscription fetch failed: {e}");
                        failed(redact_borrowed(&text, secrets))
                    })?
            }
            _ => return Err(failed("give one file or one link")),
        };
        self.import_exit_content(&bytes, caller)
    }

    fn import_exit_content(
        &mut self,
        bytes: &[u8],
        caller: Option<&CallerIdentity>,
    ) -> Result<(), SessionError> {
        let dir = caller_store(caller)?;
        let parsed = fronts_from_bytes(bytes)?;
        // S-45: duplicates (within this batch or already listed) neither
        // consume the MAX_EXITS budget nor count as a successful import.
        let mut seen: Vec<SecretBytes> = Vec::new();
        let mut added = 0;
        for node in &parsed.nodes {
            if added == MAX_EXITS {
                break;
            }
            let Some((file, protocol)) = exit_file_from_node(node) else {
                continue;
            };
            if seen.iter().any(|s| **s == *file) {
                continue;
            }
            let name = clean_name(&node.name);
            let kind = ExitKind::LinkNode;
            let recorded = self.host.record_exit(dir, kind, &name, protocol, &file);
            seen.push(file);
            match recorded {
                Ok(true) => added += 1,
                Ok(false) => {}
                Err(_) if added == 0 => return Err(failed("exit storage unavailable or full")),
                Err(_) => {
                    // The list is full or the store failed; keep what was added.
                    break;
                }
            }
        }
        if added == 0 {
            return Err(failed(
                "no new node here could be added as an exit (already listed, or none usable)",
            ));
        }
        Ok(())
    }

    fn remove_exit(
        &mut self,
        caller: Option<&CallerIdentity>,
        id: ExitId,
    ) -> Result<(), SessionError> {
        let dir = caller_store(caller)?;
        self.host.remove_exit(dir, id).map_err(failed)
    }

    fn select_exit(
        &mut self,
        caller: Option<&CallerIdentity>,
        id: ExitId,
    ) -> Result<(), SessionError> {
        let dir = caller_store(caller)?;
        self.host.activate_exit(dir, id).map_err(failed)
    }

    fn select_route(
        &mut self,
        caller: Option<&CallerIdentity>,
        id: &str,
    ) -> Result<(), SessionError> {
        let dir = caller_store(caller)?;
        let bytes = self
            .host
            .store_read(dir, StoreItem::SubscriptionCopy)
            .ok()
            .flatten()
            .map(SecretBytes::from)
            .ok_or_else(|| failed(STALE_FRONT_REF))?;
        let node = resolve_front_ref(&bytes, id)?;
        let (file, protocol) =
            exit_file_from_node(&node).ok_or_else(|| failed("unsupported exit"))?;
        self.host
            .use_node(dir, &clean_name(&node.name), protocol, &file)
            .map_err(|_| failed("route selection failed"))
    }
    fn import_routes(
        &mut self,
        caller: Option<&CallerIdentity>,
        bytes: &[u8],
    ) -> Result<SubscriptionSummary, SessionError> {
        let dir = caller_store(caller)?;
        let summary = subscription_summary(bytes)?;
        self.host
            .store_subscription(dir, bytes, None)
            .map_err(|_| failed("subscription store failed"))?;
        Ok(summary)
    }
    fn import_subscription(
        &mut self,
        path: &str,
        caller: Option<&CallerIdentity>,
    ) -> Result<SubscriptionSummary, SessionError> {
        let dir = caller_store(caller)?;
        let bytes = self
            .host
            .read_client_file(path, Some(dir))
            .map(SecretBytes::from)
            .map_err(|e| failed(format!("subscription file refused: {e}")))?;
        let summary = subscription_summary(&bytes)?;
        self.host
            .store_subscription(dir, &bytes, None)
            .map_err(|_| failed("subscription store failed"))?;
        Ok(summary)
    }

    fn update_subscription(
        &mut self,
        url: Option<&SecretUrl>,
        caller: Option<&CallerIdentity>,
    ) -> Result<SubscriptionSummary, SessionError> {
        let dir = caller_store(caller)?;
        let is_new = url.is_some();
        let stored;
        let url = match url {
            Some(u) => u.expose(),
            None => {
                let raw = self
                    .host
                    .store_read(dir, StoreItem::SubscriptionUrl)
                    .map_err(|_| failed("stored subscription URL unreadable"))?
                    .ok_or_else(|| failed("no subscription URL stored for this user; give one"))?;
                stored = SecretBytes::from(raw);
                std::str::from_utf8(&stored)
                    .map_err(|_| failed("stored subscription URL unreadable"))?
                    .trim()
            }
        };
        let parts = validate_subscription_url(url)
            .map_err(|e| failed(format!("subscription URL refused: {e}")))?;
        self.host
            .ensure_subscription_host_global(&parts.host, parts.port)
            .map_err(|e| failed(format!("subscription URL refused: {e}")))?;
        let secrets = [url, parts.host.as_str()];
        let stopped = || failed("subscription session unavailable; the stored copy was kept");
        let context = match &self.running {
            Some((running, _)) => Some(
                self.host
                    .subscription_context(running)
                    .ok_or_else(stopped)?,
            ),
            None => None,
        };
        let ensure_current = || {
            if context.as_ref().is_some_and(|ctx| ctx.remaining().is_err()) {
                return Err(stopped());
            }
            Ok(())
        };
        ensure_current()?;
        #[cfg(windows)]
        let _scope = context
            .clone()
            .map(nextfo_dataplane::windows_helper::enter_context);
        let bytes = self
            .host
            .http_get(url, MAX_CLIENT_FILE_BYTES as usize)
            .map(SecretBytes::from)
            .map_err(|e| {
                // S-39: same redaction as the store error below; the
                // fetch error must not echo the URL or its host.
                failed(redact_borrowed(
                    &format!("subscription fetch failed: {e}; the stored copy was kept"),
                    secrets,
                ))
            })?;
        let summary = subscription_summary(&bytes)?;
        ensure_current()?;
        self.host
            .store_subscription(dir, &bytes, is_new.then_some(url.as_bytes()))
            .map_err(|e| failed(redact_borrowed(&e, secrets)))?;
        Ok(summary)
    }

    fn list_fronts(&mut self, caller: Option<&CallerIdentity>) -> Result<FrontList, SessionError> {
        let dir = caller_store(caller)?;
        let bytes = self
            .host
            .store_read(dir, StoreItem::SubscriptionCopy)
            .map_err(|e| failed(format!("stored subscription unreadable: {e}")))?
            .map(SecretBytes::from)
            .ok_or_else(|| failed("no stored subscription for this user; update it first"))?;
        let parsed = fronts_from_bytes(&bytes)?;
        let (usable, skipped) = nextfo_session::front::classify_fronts(&parsed);
        let revision = subscription_revision(&bytes);
        drop(bytes);
        Ok(FrontList {
            fronts: usable
                .iter()
                .take(MAX_FRONTS_LISTED)
                .enumerate()
                .map(|(i, n)| FrontEntry {
                    id: front_ref(&revision, i),
                    name: if crate::front_label::needs_alias(n) {
                        format!("{} #{}", n.kind.protocol_key(), i + 1)
                    } else {
                        short_name(&n.name)
                    },
                    protocol: nextfo_session::front::kind_type_name(&n.kind).into(),
                })
                .collect(),
            skipped: skipped.len(),
            unlisted: usable.len().saturating_sub(MAX_FRONTS_LISTED),
        })
    }

    fn check_url_present(&self) -> Option<bool> {
        if self.cleanup_pending {
            return None;
        }
        self.probe_target
            .as_ref()
            .map(|(check_url, _server)| check_url.is_some())
    }

    fn egress_probe(&mut self) -> (EgressCheck, Option<CountryCode>) {
        if self.cleanup_pending {
            return (EgressCheck::NoSession, None);
        }
        let Some((check_url, server)) = self.probe_target.as_ref() else {
            return (EgressCheck::NoSession, None);
        };
        let Some(url) = check_url else {
            return (EgressCheck::NoCheckUrl, None);
        };
        let url = url.expose();
        if parse_url(url).is_err() {
            return (EgressCheck::Failed, None);
        }
        let Some((running, _)) = self.running.as_ref() else {
            return (EgressCheck::NoSession, None);
        };
        let Some(context) = self.host.active_probe_context(running) else {
            return (EgressCheck::Failed, None);
        };
        #[cfg(windows)]
        let _operation = nextfo_dataplane::windows_helper::enter_context(context.clone());
        if context.remaining().is_err() {
            return (EgressCheck::Failed, None);
        }
        let Ok(body) = self
            .host
            .http_get(url, crate::http::MAX_PROBE_BYTES)
            .map(SecretBytes::from)
        else {
            return (EgressCheck::Failed, None);
        };
        // b4c cancels in-flight HTTP. Here an over-budget HTTP response must
        // never get a fresh DNS budget or report current successful evidence.
        if context.remaining().is_err() {
            return (EgressCheck::Failed, None);
        }
        let landing: Vec<IpAddr> = match server.parse::<IpAddr>() {
            Ok(ip) => vec![ip],
            Err(_) => self.host.landing_for_probe(running, server),
        };
        if context.remaining().is_err() {
            return (EgressCheck::Failed, None);
        }
        classify_egress(&body, &landing)
    }

    fn first_hop_check(&mut self, connected: bool) -> FirstHopCheck {
        if self.cleanup_pending {
            return FirstHopCheck::Unknown;
        }
        if connected && self.running.is_some() {
            return FirstHopCheck::Pinned;
        }
        match self.host.first_hop_cache_present() {
            Some(true) => FirstHopCheck::CacheAvailable,
            Some(false) => FirstHopCheck::NoCache,
            None => FirstHopCheck::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    include!("saved_landing_tests.rs");
    include!("service_probe_fault_tests.rs");
    include!("front_port_tests.rs");
    include!("service_fixed_fault_tests.rs");
    include!("service_seed_tests.rs");
    include!("service_session_diagnostics_tests.rs");
    include!("service_subscription_contract_tests.rs");
    #[cfg(windows)]
    mod subscription_native {
        include!("service_subscription_native_tests.rs");
    }
    use crate::authz::fakes::{elevated_admin, standard_user};
    use std::collections::BTreeMap;

    const EXIT: &str = include_str!("../../../fixtures/exit/vless-reality-vision.yaml");
    const HY2: &str = include_str!("../../../fixtures/exit/hysteria2.yaml");
    const SUB: &str = include_str!("../../../fixtures/sub/clash-ss-plugin.yaml");

    #[derive(Default)]
    struct FakeHost {
        port: front_port_tests::PortFixture,
        recovered: std::collections::VecDeque<bool>,
        files: BTreeMap<String, (String, Vec<u8>)>,
        log: Vec<String>,
        refuse_bin: Option<BinKind>,
        start_error: Option<String>,
        start_results: std::collections::VecDeque<Result<(), String>>,
        retain_failed_start: bool,
        start_phase: Option<StartPhase>,
        stop_error: Option<String>,
        stop_results: std::collections::VecDeque<Result<(), String>>,
        refresh_result: Option<Result<LanRefresh, String>>,
        started: Vec<(String, Option<String>, String, usize)>,
        live_pins: std::rc::Rc<std::cell::Cell<usize>>,
        store: BTreeMap<(String, &'static str), Vec<u8>>,
        url_read_error: Option<String>,
        store_write_error_once: Option<StoreItem>,
        landing_store: Option<crate::config_store::ConfigStore>,
        landing_read_error: bool,
        /// Fake HTTP: URL → answer. Unknown URLs fail with `Network`.
        http: BTreeMap<String, Result<Vec<u8>, FetchError>>,
        fetched: Vec<String>,
        dns: BTreeMap<String, Vec<IpAddr>>,
        probe_override: Option<nextfo_core::operation::OperationContext>,
        probe_scopes: usize,
        #[cfg(windows)]
        probe_deadlines: Vec<std::time::Instant>,
        resolved: usize,
        cancel_after_http: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
        process_state: Option<std::sync::Arc<std::sync::atomic::AtomicU8>>,
        state_after_http: Option<u8>,
        seed_faults: Option<std::sync::Arc<SeedHostFaults>>,
        setup_cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
        stop_during_start: bool,
        observation_mailbox: Option<
            std::sync::Arc<std::sync::Mutex<Option<crate::diagnostics::RunningObservation>>>,
        >,
        observed: Option<crate::diagnostics::RunningObservation>,
        fatal_probe: bool,
        invalid_plan: bool,
        child_observation: Option<crate::diagnostics::ProcessObservation>,
        recorded: (bool, bool),
        record_exit_error: bool,
        dirty: (bool, bool),
    }

    struct Pin(std::rc::Rc<std::cell::Cell<usize>>);
    impl Drop for Pin {
        fn drop(&mut self) {
            self.0.set(self.0.get() - 1);
        }
    }

    struct Running {
        _pins: Vec<Pin>,
    }

    impl SessionHost for FakeHost {
        fn listed_exit_bytes(&mut self, sid: &str, id: ExitId) -> Option<SecretBytes> {
            let (owner, bytes) = self.files.get(EXIT_PATH)?;
            (owner == sid && id.to_string() == "e1").then(|| SecretBytes::from(bytes.clone()))
        }
        fn front_port_context(&self) -> Option<nextfo_core::operation::OperationContext> {
            let cancelled = self.port.cancel.clone();
            Some(nextfo_core::operation::OperationContext::with_budget(
                self.port
                    .budget
                    .unwrap_or(std::time::Duration::from_secs(3)),
                Arc::new(move || cancelled.load(std::sync::atomic::Ordering::SeqCst)),
            ))
        }
        fn front_port_lookup(
            &mut self,
            host: &str,
            _: &nextfo_core::operation::OperationContext,
        ) -> Option<Vec<IpAddr>> {
            self.port.lookups += 1;
            if self.port.change_during_lookup {
                self.store.clear();
            }
            if self.port.stop_during_lookup {
                self.port
                    .cancel
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            }
            self.dns.get(host).cloned()
        }
        fn front_port_dial(
            &mut self,
            target: std::net::SocketAddr,
            timeout: std::time::Duration,
        ) -> Option<bool> {
            self.port.calls.push((target, timeout));
            if self.port.change_during_dial {
                self.store.clear();
            }
            Some(self.port.success)
        }
        fn interrupted_session(&self) -> bool {
            !self.recovered.is_empty()
        }
        fn recover_interrupted(&mut self) -> bool {
            self.log.push("recover".into());
            self.recovered.pop_front().unwrap_or(false)
        }
        fn passive_running(
            &mut self,
            _: &mut Running,
            owner: &crate::diagnostics::OwnerKey,
            context: &crate::diagnostics::ObservationContext,
        ) -> Option<crate::diagnostics::RunningObservation> {
            use crate::diagnostics as d;
            self.observation_mailbox
                .as_ref()
                .and_then(|slot| slot.lock().unwrap().clone())
                .or_else(|| self.observed.clone())
                .or_else(|| {
                    self.process_state
                        .as_ref()
                        .map(
                            |state| match state.load(std::sync::atomic::Ordering::SeqCst) {
                                0 => d::ProcessObservation::Running,
                                1 => d::ProcessObservation::Exited,
                                _ => d::ProcessObservation::Unknown,
                            },
                        )
                        .or(self.child_observation)
                        .map(|process| d::RunningObservation {
                            owner: owner.clone(),
                            context: context.clone(),
                            process,
                            tun: if self.recorded.0 {
                                d::TunEvidence::RecordedReady
                            } else {
                                d::TunEvidence::RecordedIncomplete
                            },
                            dns: if self.recorded.1 {
                                d::DnsEvidence::RecordedApplied
                            } else {
                                d::DnsEvidence::NotApplied
                            },
                            tun_cleanup: self.dirty.0,
                            dns_cleanup: self.dirty.1,
                        })
                })
        }
        type Pin = Pin;
        type Running = Running;
        fn read_client_file(
            &mut self,
            path: &str,
            caller_sid: Option<&str>,
        ) -> Result<Vec<u8>, FileRefusal> {
            self.log.push(format!("read {path}"));
            let (owner, body) = self.files.get(path).ok_or(FileRefusal::Unreadable)?;
            let facts = crate::fs_trust::ObjectFacts {
                owner_sid: owner.clone(),
                size: body.len() as u64,
                ..Default::default()
            };
            crate::fs_trust::check_client_file(&facts, caller_sid, 1 << 20)?;
            Ok(body.clone())
        }
        fn default_binary(&self, kind: BinKind) -> Option<String> {
            (kind == BinKind::ClashRs).then(|| r"C:\Program Files\Nextfo\clash-rs.exe".into())
        }
        fn pin_binary(&mut self, path: &str, kind: BinKind) -> Result<Pin, String> {
            self.log.push(format!("pin {path}"));
            if self.refuse_bin == Some(kind) {
                return Err(crate::fs_trust::BinRefusal::NotInTrustedLocation.to_string());
            }
            self.live_pins.set(self.live_pins.get() + 1);
            Ok(Pin(std::rc::Rc::clone(&self.live_pins)))
        }
        fn start(&mut self, plan: SessionPlan<Pin>) -> Result<Running, StartFailure<Running>> {
            self.log.push("start".into());
            self.started.push((
                plan.landing.name.clone(),
                plan.front.as_ref().map(|f| f.name.clone()),
                plan.clash_bin.clone(),
                plan.pins.len(),
            ));
            let mut result = self
                .start_results
                .pop_front()
                .unwrap_or_else(|| self.start_error.clone().map_or(Ok(()), Err));
            if let Some(flag) = &self.setup_cancel {
                let observed = flag.clone();
                let context = nextfo_core::operation::OperationContext::setup(std::sync::Arc::new(
                    move || observed.load(std::sync::atomic::Ordering::SeqCst),
                ));
                if self.stop_during_start {
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                if context.remaining().is_err() {
                    result = Err("fixed setup cancellation".into());
                }
            }
            if let Some(faults) = &self.seed_faults {
                use std::sync::atomic::Ordering;
                if faults.start.swap(false, Ordering::SeqCst) {
                    result = Err("fixed seeded start failure".into());
                }
                if result.is_ok() {
                    if let Some(state) = &self.process_state {
                        state.store(0, Ordering::SeqCst);
                    }
                }
            }
            if let Err(message) = result {
                return Err(if self.retain_failed_start {
                    StartFailure::with_owner(message, Running { _pins: plan.pins })
                        .at_phase(self.start_phase)
                } else {
                    StartFailure::without_owner(message).at_phase(self.start_phase)
                });
            }
            Ok(Running { _pins: plan.pins })
        }
        fn health_failure(
            &mut self,
            _: &mut Running,
        ) -> Option<crate::diagnostics::DiagnosticFailure> {
            use crate::diagnostics as d;
            self.fatal_probe.then_some(d::DiagnosticFailure {
                stage: d::FailureStage::Tun,
                kind: d::FailureKind::Failed,
            })
        }
        fn plan_invalidated(&self, _: &Running) -> bool {
            self.invalid_plan
        }
        fn refresh(&mut self, _r: &mut Running) -> Result<LanRefresh, String> {
            self.log.push("refresh".into());
            self.refresh_result
                .clone()
                .unwrap_or(Ok(LanRefresh::Unchanged))
        }
        fn stop(&mut self, _r: &mut Running) -> Result<(), String> {
            self.log.push("stop".into());
            if self.seed_faults.as_ref().is_some_and(|faults| {
                faults
                    .restore
                    .swap(false, std::sync::atomic::Ordering::SeqCst)
            }) {
                return Err("fixed seeded restore failure".into());
            }
            if let Some(result) = self.stop_results.pop_front() {
                return result;
            }
            match &self.stop_error {
                Some(e) => Err(e.clone()),
                None => Ok(()),
            }
        }
        fn record_exit(
            &mut self,
            _sid: &str,
            _kind: ExitKind,
            _name: &str,
            _protocol: &str,
            _bytes: &[u8],
        ) -> Result<bool, String> {
            if self.record_exit_error {
                return Err("exit list is full".into());
            }
            Ok(true)
        }
        fn store_write(&mut self, sid: &str, item: StoreItem, bytes: &[u8]) -> Result<(), String> {
            self.log.push(format!("store_write {}", item.file_name()));
            if let (StoreItem::Landing, Some(store)) = (item, &self.landing_store) {
                return store.write(sid, item, bytes);
            }
            if self.store_write_error_once == Some(item) {
                self.store_write_error_once = None;
                return Err("fixed one-shot store failure".into());
            }
            self.store
                .insert((sid.to_string(), item.file_name()), bytes.to_vec());
            Ok(())
        }
        fn store_subscription(
            &mut self,
            sid: &str,
            copy: &[u8],
            new_url: Option<&[u8]>,
        ) -> Result<(), String> {
            // All pair-save contract tests execute the production ConfigStore algorithm.
            let root = SubscriptionTestRoot::new();
            let store = crate::config_store::ConfigStore::new(
                root.0.clone(),
                crate::config_store::plain_dir,
            );
            for item in [StoreItem::SubscriptionCopy, StoreItem::SubscriptionUrl] {
                if let Some(value) = self.store.get(&(sid.to_string(), item.file_name())) {
                    store.write(sid, item, value)?;
                }
            }
            if let Some(item) = self.store_write_error_once.take() {
                let fault = match item {
                    StoreItem::SubscriptionCopy => {
                        crate::config_store::SubscriptionFault::WriteCopy
                    }
                    StoreItem::SubscriptionUrl => crate::config_store::SubscriptionFault::WriteUrl,
                    StoreItem::Landing | StoreItem::ExitList => {
                        return Err("fixed invalid subscription test fault".into())
                    }
                };
                store.inject_subscription_faults(&[fault]);
            }
            let result = store.write_subscription(sid, copy, new_url);
            store.assert_subscription_faults_consumed();
            for item in [StoreItem::SubscriptionCopy, StoreItem::SubscriptionUrl] {
                let key = (sid.to_string(), item.file_name());
                match store.read(sid, item)? {
                    Some(bytes) => {
                        self.store.insert(key, bytes);
                    }
                    None => {
                        self.store.remove(&key);
                    }
                }
            }
            result
        }
        fn subscription_context(
            &self,
            _: &Running,
        ) -> Option<nextfo_core::operation::OperationContext> {
            let state = self.process_state.clone();
            Some(nextfo_core::operation::OperationContext::setup(Arc::new(
                move || {
                    state
                        .as_ref()
                        .is_some_and(|v| v.load(std::sync::atomic::Ordering::SeqCst) != 0)
                },
            )))
        }

        fn ensure_subscription_host_global(
            &mut self,
            _host: &str,
            _port: u16,
        ) -> Result<(), FetchError> {
            Ok(())
        }

        fn http_get(&mut self, url: &str, max_bytes: usize) -> Result<Vec<u8>, FetchError> {
            #[cfg(windows)]
            self.probe_deadlines
                .push(nextfo_dataplane::windows_helper::current_context().deadline());
            self.fetched.push(url.to_string());
            let body = self
                .http
                .get(url)
                .cloned()
                .unwrap_or(Err(FetchError::Network))?;
            if body.len() > max_bytes {
                return Err(FetchError::TooLarge);
            }
            if let Some(flag) = &self.cancel_after_http {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            if let Some(next) = self.state_after_http {
                if let Some(state) = &self.process_state {
                    state.store(next, std::sync::atomic::Ordering::SeqCst);
                }
            }
            if let Some(faults) = &self.seed_faults {
                let next = faults
                    .http_exit
                    .swap(0, std::sync::atomic::Ordering::SeqCst);
                if next != 0 {
                    if let Some(state) = &self.process_state {
                        state.store(next, std::sync::atomic::Ordering::SeqCst);
                    }
                }
            }
            Ok(body)
        }
        fn active_probe_context(
            &mut self,
            _: &Running,
        ) -> Option<nextfo_core::operation::OperationContext> {
            self.probe_scopes += 1;
            Some(self.probe_override.clone().unwrap_or_else(|| {
                nextfo_core::operation::OperationContext::with_budget(
                    nextfo_core::operation::PROBE_BUDGET,
                    std::sync::Arc::new(|| false),
                )
            }))
        }
        fn landing_for_probe(&mut self, _: &Running, host: &str) -> Vec<IpAddr> {
            self.resolved += 1;
            #[cfg(windows)]
            self.probe_deadlines
                .push(nextfo_dataplane::windows_helper::current_context().deadline());
            self.dns.get(host).cloned().unwrap_or_default()
        }
        fn store_read(&mut self, sid: &str, item: StoreItem) -> Result<Option<Vec<u8>>, String> {
            self.log.push(format!("store_read {}", item.file_name()));
            if item == StoreItem::Landing {
                if self.landing_read_error {
                    return Err("must not reach the wire".into());
                }
                if let Some(store) = &self.landing_store {
                    return store.read(sid, item);
                }
            }
            if item == StoreItem::SubscriptionUrl {
                if let Some(error) = self.url_read_error.take() {
                    return Err(error);
                }
            }
            Ok(self
                .store
                .get(&(sid.to_string(), item.file_name()))
                .cloned())
        }
    }

    const EXIT_PATH: &str = r"C:\Users\me\nextfo\exit.yaml";
    const SUB_PATH: &str = r"C:\Users\me\nextfo\sub.yaml";

    fn host_for(owner: &str) -> FakeHost {
        let mut h = FakeHost::default();
        h.files
            .insert(EXIT_PATH.into(), (owner.into(), EXIT.as_bytes().to_vec()));
        h.files
            .insert(SUB_PATH.into(), (owner.into(), SUB.as_bytes().to_vec()));
        h
    }

    fn params() -> ConnectParams {
        ConnectParams {
            exit_file: EXIT_PATH.into(),
            sub_file: None,
            front_id: None,
            front_name: None,
            front_ref: None,
            unlock_on_exit: false,
            clash_bin: None,
            wintun_dll: None,
            imported_landing: false,
            stored_subscription: false,
        }
    }

    fn imported() -> ConnectParams {
        ConnectParams {
            exit_file: String::new(),
            imported_landing: true,
            ..params()
        }
    }

    #[test]
    fn connection_plan_binds_raw_sources_and_actual_context_and_network_epochs() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&user.sid));
        let plan = s.plan(&params(), Some(&user)).unwrap();
        assert_eq!(plan.revision.landing, source_revision(EXIT.as_bytes()));
        assert!(plan.revision.subscription.is_none());
        assert_eq!(plan.sources.len(), 1);
        assert!(
            matches!(&plan.sources[0].source, ConfigSource::Client { path, caller_sid } if path == EXIT_PATH && caller_sid.as_deref() == Some(user.sid.as_str()))
        );
        s.set_observation_context(crate::diagnostics::ObservationContext::new(None));
        assert!(plan.ticket.validate().is_err());
        s.host.store.insert(
            (user.sid.clone(), StoreItem::Landing.file_name()),
            EXIT.as_bytes().to_vec(),
        );
        s.host.store.insert(
            (user.sid.clone(), StoreItem::SubscriptionCopy.file_name()),
            SUB.as_bytes().to_vec(),
        );
        let request = ConnectParams {
            stored_subscription: true,
            front_ref: Some(front_ref(&subscription_revision(SUB.as_bytes()), 0)),
            ..imported()
        };
        let plan = s.plan(&request, Some(&user)).unwrap();
        assert_eq!(
            plan.revision.subscription,
            Some(source_revision(SUB.as_bytes()))
        );
        assert_eq!(plan.sources.len(), 2);
        assert!(
            matches!(&plan.sources[1].source, ConfigSource::Stored { sid, item: StoreItem::SubscriptionCopy } if sid == &user.sid)
        );
        assert_eq!(plan.sources[1].revision, source_revision(SUB.as_bytes()));
        let read = |source: &ConfigSource| -> Result<Vec<u8>, String> {
            match source {
                ConfigSource::Stored {
                    item: StoreItem::Landing,
                    ..
                } => Ok(EXIT.as_bytes().to_vec()),
                ConfigSource::Stored {
                    item: StoreItem::SubscriptionCopy,
                    ..
                } => Ok(SUB.as_bytes().to_vec()),
                _ => Err("fake source denied".into()),
            }
        };
        assert_eq!(
            verify_plan_sources(&plan.sources, &plan.revision, &mut |source| read(source)).unwrap(),
            plan.revision
        );
        assert!(
            verify_plan_sources(&plan.sources, &plan.revision, &mut |source| {
                let mut bytes = read(source)?;
                if matches!(
                    source,
                    ConfigSource::Stored {
                        item: StoreItem::SubscriptionCopy,
                        ..
                    }
                ) {
                    bytes.push(b'\n');
                }
                Ok(bytes)
            })
            .is_err()
        );
        assert!(verify_plan_sources(&[], &plan.revision, &mut |_| panic!(
            "unbound must not read"
        ))
        .is_err());
        plan.ticket.validate().unwrap();
        s.refresh_lan().unwrap(); // Real backend entry advances the network epoch even without a live owner.
        assert!(plan.ticket.validate().is_err());
        assert!(s.host.started.is_empty());
    }

    #[test]
    fn import_stores_a_copy_per_caller_and_echoes_no_secrets() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&user.sid));
        let summary = s.import_landing(EXIT_PATH, Some(&user)).unwrap();
        assert_eq!(
            summary,
            LandingSummary {
                // The fixture exit file carries a check_url; only its
                // presence is reported, never the URL.
                check_url_present: Some(true),
                check_url_plaintext_http: false,
                protocol: "vless-reality".into(),
                connect_ready: true,
            }
        );
        let json = serde_json::to_string(&summary).unwrap();
        assert!(
            !json.contains("my-vps") && !json.contains("203.0.113"),
            "{json}"
        );
        assert_eq!(
            s.host().store.get(&(user.sid.clone(), "landing.yaml")),
            Some(&EXIT.as_bytes().to_vec())
        );
        // A parse-only landing is stored but reported as not connect-ready.
        let mut h = host_for(&user.sid);
        h.files.insert(
            EXIT_PATH.into(),
            (user.sid.clone(), HY2.as_bytes().to_vec()),
        );
        let mut s = ServiceSession::new(h);
        let summary = s.import_landing(EXIT_PATH, Some(&user)).unwrap();
        assert_eq!(summary.protocol, "hysteria2");
        assert!(!summary.connect_ready);
    }

    #[test]
    fn import_aborts_when_recording_the_exit_fails() {
        // S-43: a full exit list must not leave connect using an
        // unlisted exit; the previous landing stays in place.
        let user = standard_user();
        let mut h = host_for(&user.sid);
        h.record_exit_error = true;
        let mut s = ServiceSession::new(h);
        let SessionError::Failed(m) = s.import_landing(EXIT_PATH, Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(m.contains("import aborted"), "{m}");
        assert!(
            !s.host()
                .store
                .contains_key(&(user.sid.clone(), "landing.yaml")),
            "landing.yaml must not be written"
        );
    }

    #[test]
    fn import_reads_as_the_caller_and_needs_a_valid_sid() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&elevated_admin().sid));
        let SessionError::Failed(m) = s.import_landing(EXIT_PATH, Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(m.contains("owned by the requesting user"), "{m}");
        assert!(s.host().store.is_empty());
        for c in [
            None,
            Some(CallerIdentity {
                sid: r"..\..\Windows".into(),
                is_admin_member: false,
                is_elevated: false,
                is_interactive: true,
            }),
        ] {
            let mut s = ServiceSession::new(host_for(&user.sid));
            assert!(s.import_landing(EXIT_PATH, c.as_ref()).is_err());
            assert!(s.host().log.is_empty(), "nothing read or stored");
        }
    }

    #[test]
    fn connect_with_imported_landing_uses_only_the_callers_store() {
        let user = standard_user();
        let admin = elevated_admin();
        let mut s = ServiceSession::new(host_for(&user.sid));
        let SessionError::Failed(m) = s.connect(&imported(), Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(m.contains("import one first"), "{m}");
        s.import_landing(EXIT_PATH, Some(&user)).unwrap();
        // Another caller does not get this user's landing.
        assert!(s.connect(&imported(), Some(&admin)).is_err());
        s.connect(&imported(), Some(&user)).unwrap();
        assert_eq!(s.host().started[0].0, "my-vps");
        let reads: Vec<_> = s
            .host()
            .log
            .iter()
            .filter(|l| l.starts_with("read") || l.starts_with("store_read"))
            .cloned()
            .collect();
        assert_eq!(
            reads,
            vec![
                "store_read landing.yaml".to_string(),
                format!("read {EXIT_PATH}"),
                "store_read landing.yaml".to_string(),
                // Import checks whether the prior landing should be retained
                // in the exit list before replacing it.
                "store_read landing.yaml".to_string(),
                "store_read landing.yaml".to_string(),
            ]
        );
    }

    #[test]
    fn landing_and_front_sources_never_cross() {
        let user = standard_user();
        // A subscription is refused as a landing: connect and import.
        let mut s = ServiceSession::new(host_for(&user.sid));
        let p = ConnectParams {
            exit_file: SUB_PATH.into(),
            ..params()
        };
        let SessionError::Failed(m) = s.connect(&p, Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(m.contains("landing comes only from an exit file"), "{m}");
        let SessionError::Failed(m) = s.import_landing(SUB_PATH, Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(m.contains("landing comes only from an exit file"), "{m}");
        assert!(s.host().store.is_empty());
        // An exit file is refused as a front source.
        let p = ConnectParams {
            sub_file: Some(EXIT_PATH.into()),
            front_name: Some("my-vps".into()),
            ..params()
        };
        let SessionError::Failed(m) = s.connect(&p, Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(m.contains("fronts come only from a subscription"), "{m}");
        assert!(!m.contains("my-vps"), "{m}");
        assert!(s.host().started.is_empty());
        // Store items are separate files.
        let names = [
            StoreItem::Landing.file_name(),
            StoreItem::SubscriptionUrl.file_name(),
            StoreItem::SubscriptionCopy.file_name(),
        ];
        assert!(names[0] != names[1] && names[1] != names[2] && names[0] != names[2]);
        // The pure checks agree.
        assert!(landing_from_bytes(SUB.as_bytes()).is_err());
        assert!(landing_from_bytes(EXIT.as_bytes()).is_ok());
        assert!(fronts_from_bytes(EXIT.as_bytes()).is_err());
        assert!(fronts_from_bytes(SUB.as_bytes()).is_ok());
        let links = include_str!("../../../fixtures/sub/share-links.txt");
        assert!(landing_from_bytes(links.as_bytes()).is_err());
    }

    #[test]
    fn store_dir_name_accepts_only_sids() {
        assert_eq!(
            store_dir_name(&standard_user().sid),
            Some(standard_user().sid.as_str())
        );
        for bad in [
            "",
            "unknown",
            r"S-1-5\..",
            "S-1-5-",
            "../S-1-5-18",
            r"S-1-5-18\x",
        ] {
            assert_eq!(store_dir_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn first_hop_check_reports_pinned_only_with_a_session() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&user.sid));
        assert_eq!(s.first_hop_check(false), FirstHopCheck::Unknown);
        s.connect(&params(), Some(&user)).unwrap();
        assert_eq!(s.first_hop_check(true), FirstHopCheck::Pinned);
    }

    #[test]
    fn startup_restores_only_an_interrupted_owner_and_never_unlocks() {
        use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
        use crate::protocol::{ErrorCode, Request, RequestLine, PROTOCOL_VERSION};
        for first in [false, true] {
            let user = standard_user();
            let mut host = host_for(&user.sid);
            host.recovered = [first, true].into();
            let mut core = ServiceCore::new(
                FakeGuard {
                    installed: true,
                    ..Default::default()
                },
                ServiceSession::new(host),
            );
            assert!(core.session().cleanup_pending());
            core.recover_at_startup();
            assert_eq!(core.session().cleanup_pending(), !first);
            if first {
                core.recover_at_startup();
            } else {
                let mut conn = Connection::with_caller(Some(user));
                core.handle(
                    &mut conn,
                    RequestLine::new(
                        1,
                        Request::Hello {
                            version: PROTOCOL_VERSION,
                            client: "fixture".into(),
                        },
                    ),
                );
                let reply = core.handle(&mut conn, RequestLine::new(2, Request::Disconnect));
                assert_eq!(
                    reply.line.error.unwrap().code,
                    ErrorCode::ForbiddenNotElevatedAdmin
                );
                assert!(core.session().cleanup_pending());
            }
            assert_eq!(core.session().host().log, ["recover"]);
            if !first {
                let mut admin = Connection::with_caller(Some(elevated_admin()));
                core.handle(
                    &mut admin,
                    RequestLine::new(
                        1,
                        Request::Hello {
                            version: PROTOCOL_VERSION,
                            client: "fixture".into(),
                        },
                    ),
                );
                let result = core.handle(&mut admin, RequestLine::new(2, Request::Disconnect));
                assert!(result.line.error.is_none());
                assert_eq!(core.session().host().log, ["recover", "recover"]);
                assert!(!core.session().cleanup_pending());
            }
            core.on_stop();
            assert!(!core.session().cleanup_pending());
            assert_eq!(core.guard().unlock_calls, 0);
            assert!(core.session().host().started.is_empty());
        }
    }

    #[test]
    fn pending_without_a_live_owner_cannot_acknowledge_a_missing_receipt() {
        let mut session = ServiceSession::new(FakeHost::default());
        session.cleanup_pending = true;
        assert!(session.disconnect().is_err());
        assert!(session.cleanup_pending());
    }

    #[test]
    fn single_hop_connect_reads_as_caller_pins_only_the_embedded_sidecar_and_starts() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&user.sid));
        s.connect(&params(), Some(&user)).unwrap();
        assert!(s.is_running());
        let h = s.host();
        assert_eq!(
            h.log,
            vec![
                format!("read {EXIT_PATH}"),
                r"pin C:\Program Files\Nextfo\clash-rs.exe".to_string(),
                "start".to_string(),
            ]
        );
        let (landing, front, bin, pins) = &h.started[0];
        assert_eq!(landing, "my-vps");
        assert!(front.is_none());
        assert_eq!(bin, r"C:\Program Files\Nextfo\clash-rs.exe");
        assert_eq!(*pins, 1);
        // Pins are held while the session runs, released after stop.
        assert_eq!(h.live_pins.get(), 1);
        s.disconnect().unwrap();
        assert!(!s.is_running());
        assert_eq!(s.host().live_pins.get(), 0);
        assert_eq!(s.host().log.last().unwrap(), "stop");
    }

    #[test]
    fn two_hop_connect_picks_the_front_from_the_callers_subscription() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&user.sid));
        let p = ConnectParams {
            sub_file: Some(SUB_PATH.into()),
            front_name: Some("ss-plain".into()),
            clash_bin: Some(r"D:\Tools\clash-rs.exe".into()),
            ..params()
        };
        s.connect(&p, Some(&user)).unwrap();
        let (_, front, bin, _) = &s.host().started[0];
        assert_eq!(front.as_deref(), Some("ss-plain"));
        assert_eq!(bin, r"D:\Tools\clash-rs.exe");
    }

    #[test]
    fn files_owned_by_someone_else_are_refused_before_any_binary_or_start() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&elevated_admin().sid));
        let e = s.connect(&params(), Some(&user)).unwrap_err();
        let SessionError::Failed(m) = e else { panic!() };
        assert!(m.contains("owned by the requesting user"), "{m}");
        assert!(!m.contains("exit.yaml") && !m.contains("Users"), "{m}");
        assert!(s.host().started.is_empty());
        assert!(!s.host().log.iter().any(|l| l.starts_with("pin")));
        assert!(!s.is_running());
    }

    #[test]
    fn administrators_owned_files_are_accepted_for_any_caller() {
        let mut s = ServiceSession::new(host_for(crate::fs_trust::SID_ADMINISTRATORS));
        s.connect(&params(), Some(&standard_user())).unwrap();
        assert!(s.is_running());
    }

    #[test]
    fn selector_rules_are_checked_before_files_are_read() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&user.sid));
        for p in [
            ConnectParams {
                front_name: Some("ss-plain".into()),
                ..params()
            },
            ConnectParams {
                sub_file: Some(SUB_PATH.into()),
                ..params()
            },
        ] {
            assert!(s.connect(&p, Some(&user)).is_err());
        }
        assert!(s.host().log.is_empty());
    }

    #[test]
    fn errors_never_carry_node_information() {
        let user = standard_user();
        // Unknown front name: the text does not echo it.
        let mut s = ServiceSession::new(host_for(&user.sid));
        let p = ConnectParams {
            sub_file: Some(SUB_PATH.into()),
            front_name: Some("front-example.com".into()),
            ..params()
        };
        let SessionError::Failed(m) = s.connect(&p, Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(!m.contains("front-example.com"), "{m}");
        // Host error mentioning the landing server / an address is withheld.
        let mut h = host_for(&user.sid);
        h.start_error = Some("route to 203.0.113.10 failed".into());
        let mut s = ServiceSession::new(h);
        let SessionError::Failed(m) = s.connect(&params(), Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(!m.contains("203.0.113"), "{m}");
        assert!(m.contains("withheld") && m.contains("block stays"), "{m}");
        assert!(!s.is_running());
        // Pins are released when start fails.
        assert_eq!(s.host().live_pins.get(), 0);
        // A parse-only landing: fixed text.
        let mut h = host_for(&user.sid);
        h.files.insert(
            EXIT_PATH.into(),
            (user.sid.clone(), HY2.as_bytes().to_vec()),
        );
        let mut s = ServiceSession::new(h);
        let SessionError::Failed(m) = s.connect(&params(), Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(m.contains("not enabled for connect"), "{m}");
        // Garbage exit file: fixed text.
        let mut h = host_for(&user.sid);
        h.files.insert(
            EXIT_PATH.into(),
            (user.sid.clone(), b"server: 203.0.113.99\n".to_vec()),
        );
        let mut s = ServiceSession::new(h);
        let SessionError::Failed(m) = s.connect(&params(), Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(!m.contains("203.0.113"), "{m}");
    }

    #[test]
    fn untrusted_binary_refuses_before_start() {
        let user = standard_user();
        {
            let kind = BinKind::ClashRs;
            let mut h = host_for(&user.sid);
            h.refuse_bin = Some(kind);
            let mut s = ServiceSession::new(h);
            let SessionError::Failed(m) = s.connect(&params(), Some(&user)).unwrap_err() else {
                panic!()
            };
            assert!(m.contains("Program Files"), "{m}");
            assert!(s.host().started.is_empty());
            assert_eq!(s.host().live_pins.get(), 0);
        }
    }

    #[test]
    fn refresh_and_disconnect_semantics() {
        let user = standard_user();
        let mut h = host_for(&user.sid);
        h.refresh_result = Some(Ok(LanRefresh::Applied { prefixes: 2 }));
        let mut s = ServiceSession::new(h);
        // No session: refresh is a no-op, disconnect is Ok.
        assert_eq!(s.refresh_lan(), Ok(LanRefresh::Unchanged));
        assert_eq!(s.disconnect(), Ok(()));
        assert!(s.host().log.is_empty());
        s.connect(&params(), Some(&user)).unwrap();
        assert_eq!(s.refresh_lan(), Ok(LanRefresh::Applied { prefixes: 2 }));
        assert!(
            s.connect(&params(), Some(&user)).is_err(),
            "one session at a time"
        );
        s.disconnect().unwrap();
        // Stop errors are reported (redacted); the active session is gone,
        // while its failed cleanup owner is retained.
        let mut h = host_for(&user.sid);
        h.stop_error = Some("restore of 192.168.50.1 failed".into());
        let mut s = ServiceSession::new(h);
        s.connect(&params(), Some(&user)).unwrap();
        let SessionError::Failed(m) = s.disconnect().unwrap_err() else {
            panic!()
        };
        assert!(!m.contains("192.168"), "{m}");
        assert!(!s.is_running());
    }

    #[test]
    fn start_failure_debug_hides_non_debug_owner_and_raw_message() {
        struct Opaque {
            _secret: &'static str,
        }
        let failure = StartFailure::with_owner(
            "synthetic-private-message",
            Opaque {
                _secret: "synthetic-private-owner",
            },
        );
        let debug = format!("{failure:?}");
        assert!(debug.contains("cleanup_owner: true"));
        assert!(!debug.contains("synthetic-private"));
    }

    #[test]
    fn prepare_failure_without_owner_does_not_block_a_later_connect() {
        use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
        use crate::protocol::{Request, RequestLine, Response, UiState, PROTOCOL_VERSION};
        let user = standard_user();
        let mut host = host_for(&user.sid);
        host.start_results = [
            Err("prepare fixture failed before side effects".into()),
            Ok(()),
        ]
        .into();
        let mut core = ServiceCore::new(FakeGuard::default(), ServiceSession::new(host));
        let mut conn = Connection::with_caller(Some(user));
        core.handle(
            &mut conn,
            RequestLine::new(
                1,
                Request::Hello {
                    version: PROTOCOL_VERSION,
                    client: "fixture".into(),
                },
            ),
        );
        assert!(core
            .handle(
                &mut conn,
                RequestLine::new(2, Request::Connect { params: params() })
            )
            .line
            .error
            .is_some());
        assert!(!core.session().cleanup_pending());
        assert_eq!(core.session().host().live_pins.get(), 0);
        let Some(Response::Status { status }) = core
            .handle(&mut conn, RequestLine::new(3, Request::Status))
            .line
            .result
        else {
            panic!()
        };
        assert_eq!(status.ui, UiState::Unprotected);
        assert_eq!(
            core.handle(
                &mut conn,
                RequestLine::new(4, Request::Connect { params: params() })
            )
            .line
            .result,
            Some(Response::Connected)
        );
        assert_eq!(core.session().host().started.len(), 2);
        assert!(!core.session().host().log.iter().any(|line| line == "stop"));
        core.on_stop();
    }

    #[test]
    fn partial_start_owner_survives_disconnect_then_retry_before_another_start() {
        use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
        use crate::protocol::{
            BlockReason, ErrorCode, Request, RequestLine, Response, UiState, PROTOCOL_VERSION,
        };
        let user = standard_user();
        let mut host = host_for(&user.sid);
        host.retain_failed_start = true;
        host.start_phase = Some(StartPhase::TunStart);
        host.start_results = [Err("failed for 198.51.100.1".into()), Ok(())].into();
        host.stop_results = [Err("cleanup remains pending".into()), Ok(())].into();
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            ServiceSession::new(host),
        );
        let mut conn = Connection::with_caller(Some(user));
        let mut next = 0;
        let mut call = |core: &mut ServiceCore<FakeGuard, ServiceSession<FakeHost>>, request| {
            next += 1;
            core.handle(&mut conn, RequestLine::new(next, request)).line
        };
        call(
            &mut core,
            Request::Hello {
                version: PROTOCOL_VERSION,
                client: "fixture".into(),
            },
        );
        let error = call(&mut core, Request::Connect { params: params() })
            .error
            .unwrap();
        assert_eq!(error.code, ErrorCode::Failed);
        assert!(error.message.contains("TUN start"));
        assert!(!error.message.contains("198.51.100.1"));
        assert!(core.session().cleanup_pending());
        assert_eq!(core.session().host().live_pins.get(), 1);
        let Response::Status { status } = call(&mut core, Request::Status).result.unwrap() else {
            panic!()
        };
        assert_eq!(
            status.ui,
            UiState::Blocked {
                reason: BlockReason::ConnectFailed
            }
        );
        assert_eq!(
            call(&mut core, Request::Connect { params: params() })
                .error
                .unwrap()
                .code,
            ErrorCode::Failed
        );
        assert_eq!(
            call(&mut core, Request::Disconnect).error.unwrap().code,
            ErrorCode::Failed
        );
        assert_eq!(core.session().host().started.len(), 1);
        let Response::Check { report } = call(&mut core, Request::Check { egress: true })
            .result
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(report.egress, EgressCheck::NoSession);
        assert!(core.session().host().fetched.is_empty());
        assert_eq!(
            call(&mut core, Request::Retry).result,
            Some(Response::Connected)
        );
        assert_eq!(core.session().host().started.len(), 2);
        assert_eq!(
            core.session()
                .host()
                .log
                .iter()
                .filter(|line| line.as_str() == "stop")
                .count(),
            2
        );
        assert_eq!(core.guard().unlock_calls, 0);
        core.on_stop();
        assert_eq!(core.session().host().live_pins.get(), 0);
    }

    #[test]
    fn failed_start_retry_authorization_precedes_cleanup_even_when_public_state_is_idle() {
        use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
        use crate::protocol::{ErrorCode, Request, RequestLine, Response, PROTOCOL_VERSION};
        let admin = elevated_admin();
        let mut host = host_for(&admin.sid);
        host.retain_failed_start = true;
        host.start_results = [Err("partial startup failed".into()), Ok(())].into();
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            ServiceSession::new(host),
        );
        let mut elevated = Connection::with_caller(Some(admin));
        core.handle(
            &mut elevated,
            RequestLine::new(
                1,
                Request::Hello {
                    version: PROTOCOL_VERSION,
                    client: "fixture".into(),
                },
            ),
        );
        let mut parameters = params();
        parameters.unlock_on_exit = true;
        assert!(core
            .handle(
                &mut elevated,
                RequestLine::new(2, Request::Connect { params: parameters })
            )
            .line
            .error
            .is_some());
        let mut user = Connection::with_caller(Some(standard_user()));
        core.handle(
            &mut user,
            RequestLine::new(
                1,
                Request::Hello {
                    version: PROTOCOL_VERSION,
                    client: "fixture".into(),
                },
            ),
        );
        assert_eq!(
            core.handle(&mut user, RequestLine::new(2, Request::Retry))
                .line
                .error
                .unwrap()
                .code,
            ErrorCode::ForbiddenNotElevatedAdmin
        );
        assert!(!core.session().host().log.iter().any(|line| line == "stop"));
        assert_eq!(core.session().host().live_pins.get(), 1);
        assert_eq!(
            core.handle(&mut elevated, RequestLine::new(3, Request::Retry))
                .line
                .result,
            Some(Response::Connected)
        );
        assert_eq!(core.guard().unlock_calls, 0);
        core.on_stop();
    }

    #[test]
    fn failed_start_refuses_unlock_until_explicit_disconnect_recovers() {
        use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
        use crate::protocol::{
            Request, RequestLine, Response, UiState, PROTOCOL_VERSION, UNLOCK_CONFIRM,
        };
        let admin = elevated_admin();
        let mut host = host_for(&admin.sid);
        host.retain_failed_start = true;
        host.start_error = Some("partial startup failed".into());
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            ServiceSession::new(host),
        );
        let mut conn = Connection::with_caller(Some(admin));
        core.handle(
            &mut conn,
            RequestLine::new(
                1,
                Request::Hello {
                    version: PROTOCOL_VERSION,
                    client: "fixture".into(),
                },
            ),
        );
        assert!(core
            .handle(
                &mut conn,
                RequestLine::new(2, Request::Connect { params: params() })
            )
            .line
            .error
            .is_some());
        let unlock = || Request::Unlock {
            confirm: UNLOCK_CONFIRM.into(),
        };
        let denied = core.handle(&mut conn, RequestLine::new(3, unlock()));
        assert_eq!(
            denied.line.error.unwrap().code,
            crate::protocol::ErrorCode::DisconnectFirst
        );
        assert_eq!(core.guard().unlock_calls, 0);
        assert!(core.guard().installed);
        let Response::Status { status } = core
            .handle(&mut conn, RequestLine::new(4, Request::Status))
            .line
            .result
            .unwrap()
        else {
            panic!()
        };
        assert!(matches!(status.ui, UiState::Blocked { .. }));
        assert!(core.session().cleanup_pending());
        assert!(core
            .handle(
                &mut conn,
                RequestLine::new(5, Request::Connect { params: params() })
            )
            .line
            .error
            .is_some());
        assert!(core
            .handle(&mut conn, RequestLine::new(6, Request::Disconnect))
            .line
            .error
            .is_none());
        assert!(!core.session().cleanup_pending());
        assert_eq!(core.session().host().started.len(), 1);
        assert_eq!(core.session().host().live_pins.get(), 0);
        assert_eq!(core.guard().unlock_calls, 0);
        assert!(core.guard().installed);
        let reply = core.handle(&mut conn, RequestLine::new(7, unlock()));
        assert!(matches!(reply.line.result, Some(Response::Unlocked { .. })));
        assert_eq!(core.guard().unlock_calls, 1);
        assert!(!core.guard().installed);
    }

    #[test]
    fn failed_start_owner_is_retried_by_stop_while_core_was_already_idle() {
        use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
        use crate::protocol::{Request, RequestLine, PROTOCOL_VERSION};
        let user = standard_user();
        let mut host = host_for(&user.sid);
        host.retain_failed_start = true;
        host.start_error = Some("partial startup failed".into());
        host.stop_results = [Err("cleanup still pending".into()), Ok(())].into();
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            ServiceSession::new(host),
        );
        let mut conn = Connection::with_caller(Some(user));
        core.handle(
            &mut conn,
            RequestLine::new(
                1,
                Request::Hello {
                    version: PROTOCOL_VERSION,
                    client: "fixture".into(),
                },
            ),
        );
        assert!(core
            .handle(
                &mut conn,
                RequestLine::new(2, Request::Connect { params: params() })
            )
            .line
            .error
            .is_some());
        assert!(core.on_stop().disconnect_error.is_some());
        assert_eq!(core.session().host().live_pins.get(), 1);
        assert!(core.on_stop().disconnect_error.is_none());
        assert_eq!(core.session().host().live_pins.get(), 0);
        assert_eq!(
            core.session()
                .host()
                .log
                .iter()
                .filter(|line| line.as_str() == "stop")
                .count(),
            2
        );
        assert_eq!(core.guard().unlock_calls, 0);
    }

    #[test]
    fn failed_cleanup_retains_pins_and_retries_the_same_owner_until_success() {
        let user = standard_user();
        let mut host = host_for(&user.sid);
        host.stop_results = [
            Err("restore incomplete".into()),
            Err("restore incomplete".into()),
            Ok(()),
        ]
        .into();
        let mut session = ServiceSession::new(host);
        session.connect(&params(), Some(&user)).unwrap();
        for _ in 0..2 {
            assert!(session.disconnect().is_err());
            assert!(session.cleanup_pending() && !session.is_running());
            assert_eq!(
                session.host().live_pins.get(),
                1,
                "failed cleanup must retain the same pinned resources"
            );
            assert!(session.connect(&params(), Some(&user)).is_err());
            assert!(session.refresh_lan().is_err());
            assert_eq!(session.egress_probe(), (EgressCheck::NoSession, None));
            assert_eq!(session.first_hop_check(true), FirstHopCheck::Unknown);
        }
        assert!(session.host().fetched.is_empty());
        assert_eq!(session.host().started.len(), 1);
        session.disconnect().unwrap();
        assert!(!session.cleanup_pending());
        assert_eq!(session.host().live_pins.get(), 0);
        assert_eq!(
            session
                .host()
                .log
                .iter()
                .filter(|s| s.as_str() == "stop")
                .count(),
            3
        );
        session.disconnect().unwrap();
        assert_eq!(
            session
                .host()
                .log
                .iter()
                .filter(|s| s.as_str() == "stop")
                .count(),
            3
        );
    }

    #[test]
    fn retained_cleanup_withholds_plain_and_encoded_check_urls_after_probing_stops() {
        let user = standard_user();
        let mut host = host_for(&user.sid);
        let target = "https://private.invalid/target?key=private-token";
        let input = EXIT.replace(CHECK_URL, target);
        assert!(input.contains(target));
        host.files
            .insert(EXIT_PATH.into(), (user.sid.clone(), input.into_bytes()));
        let [partial, full] = encoded_forms(target);
        host.stop_results = [Err(target.to_string()), Err(partial), Err(full), Ok(())].into();
        let mut session = ServiceSession::new(host);
        session.connect(&params(), Some(&user)).unwrap();
        for _ in 0..3 {
            let SessionError::Failed(message) = session.disconnect().unwrap_err() else {
                panic!()
            };
            assert!(message.contains("withheld"));
            assert!(!message.contains("private"));
            assert_eq!(session.egress_probe(), (EgressCheck::NoSession, None));
        }
        session.disconnect().unwrap();
        assert!(session.host().fetched.is_empty());
    }

    #[test]
    fn a_retained_owner_keeps_the_original_redaction_context() {
        let user = standard_user();
        let mut host = host_for(&user.sid);
        let file = landing_from_bytes(EXIT.as_bytes()).unwrap();
        host.stop_results = [
            Err(format!("failed for {}", file.landing.server)),
            Err(format!("failed for {}", file.landing.name)),
            Ok(()),
        ]
        .into();
        let mut session = ServiceSession::new(host);
        session.connect(&params(), Some(&user)).unwrap();
        for _ in 0..2 {
            let SessionError::Failed(message) = session.disconnect().unwrap_err() else {
                panic!()
            };
            assert!(
                !message.contains(&file.landing.server) && !message.contains(&file.landing.name)
            );
        }
        session.disconnect().unwrap();
    }

    #[test]
    fn core_retry_cleans_retained_real_backend_resources_before_reconnecting() {
        use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
        use crate::protocol::{
            BlockReason, ErrorCode, Request, RequestLine, Response, SessionState, UiState,
            PROTOCOL_VERSION,
        };
        let user = standard_user();
        let mut host = host_for(&user.sid);
        host.stop_results = [
            Err("restore pending".into()),
            Err("restore pending".into()),
            Ok(()),
        ]
        .into();
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            ServiceSession::new(host),
        );
        let mut conn = Connection::with_caller(Some(user));
        let mut next = 0;
        let mut call = |core: &mut ServiceCore<FakeGuard, ServiceSession<FakeHost>>, request| {
            next += 1;
            core.handle(&mut conn, RequestLine::new(next, request)).line
        };
        call(
            &mut core,
            Request::Hello {
                version: PROTOCOL_VERSION,
                client: "fixture".into(),
            },
        );
        assert_eq!(
            call(&mut core, Request::Connect { params: params() }).result,
            Some(Response::Connected)
        );
        assert_eq!(
            call(&mut core, Request::Disconnect).error.unwrap().code,
            ErrorCode::Failed
        );
        let Response::Status { status } = call(&mut core, Request::Status).result.unwrap() else {
            panic!()
        };
        assert_eq!(status.session, SessionState::Idle);
        assert_eq!(
            status.ui,
            UiState::Blocked {
                reason: BlockReason::ConnectFailed
            }
        );
        let Response::Check { report } = call(&mut core, Request::Check { egress: true })
            .result
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(report.egress, EgressCheck::NoSession);
        assert_eq!(
            call(&mut core, Request::UpdateSubscription { url: None })
                .error
                .unwrap()
                .code,
            ErrorCode::BlockedNoSession
        );
        assert_eq!(
            call(&mut core, Request::Retry).error.unwrap().code,
            ErrorCode::Failed
        );
        assert_eq!(core.session().host().started.len(), 1);
        assert_eq!(core.session().host().live_pins.get(), 1);
        assert_eq!(
            call(&mut core, Request::Retry).result,
            Some(Response::Connected)
        );
        assert_eq!(core.session().host().started.len(), 2);
        assert_eq!(core.session().host().live_pins.get(), 1);
        assert!(core.session().host().fetched.is_empty());
        assert_eq!(core.guard().unlock_calls, 0);
        call(&mut core, Request::Disconnect);
        assert_eq!(core.session().host().live_pins.get(), 0);
    }

    #[test]
    fn external_wintun_refused_before_source_io_or_start() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&user.sid));
        let p = ConnectParams {
            wintun_dll: Some("override.dll".into()),
            ..params()
        };
        assert!(
            matches!(s.connect(&p, Some(&user)), Err(SessionError::Failed(m)) if m == "external Wintun overrides are not supported")
        );
        assert!(s.host().log.is_empty());
        assert!(s.host().started.is_empty());
    }

    #[test]
    fn redact_rules() {
        let secrets = vec![
            "my-vps".to_string(),
            "example.com".to_string(),
            "p@ss w0rd".to_string(),
            "https://check.example.com/ip?token=s3cret".to_string(),
        ];
        assert_eq!(
            redact("guard phase 1 failed", &secrets),
            "guard phase 1 failed"
        );
        assert!(redact("MY-VPS unreachable", &secrets).contains("withheld"));
        assert!(redact("sni example.com", &secrets).contains("withheld"));
        assert!(redact("addr 2001:db8::1", &secrets).contains("withheld"));
        // Percent-encoded echoes of a secret are withheld in both forms.
        assert!(redact("echo p%40ss%20w0rd", &secrets).contains("withheld"));
        assert!(redact("echo %70%40%73%73%20%77%30%72%64", &secrets).contains("withheld"));
        // The check_url itself, plain or encoded, is withheld.
        assert!(redact(
            "probe https://check.example.com/ip?token=s3cret failed",
            &secrets
        )
        .contains("withheld"));
        assert!(redact(
            "probe https%3A%2F%2Fcheck.example.com%2Fip%3Ftoken%3Ds3cret failed",
            &secrets
        )
        .contains("withheld"));
    }

    #[test]
    fn redact_context_withholds_secret_true_values() {
        // P1-20: a host error echoing the landing password or the
        // front UUID (plain or percent-encoded) is withheld, while an
        // unrelated error passes through unchanged.
        use nextfo_core::{LandingParams, ProxyKind, Secret, SsMethod};
        let landing = LandingConfig {
            name: "landing".into(),
            server: "example.com".into(),
            port: 443,
            params: LandingParams::SsAead {
                method: SsMethod::Aes256Gcm,
                password: Secret::new("landing-p@ss-value"),
            },
            support: nextfo_core::LandingSupport::ConnectReady,
        };
        let front = ProxyNode {
            id: nextfo_core::NodeId::from_hex("0123456789abcdef0123456789abcdef"),
            name: "front".into(),
            server: "front.example.com".into(),
            port: 443,
            kind: ProxyKind::Vmess {
                uuid: Secret::new("00000000-0000-4000-8000-000000000002"),
            },
        };
        let context = redact_context(&landing, Some(&front));
        assert!(context
            .redact_msg("clash-rs refused landing-p@ss-value")
            .contains("withheld"));
        assert!(context
            .redact_msg("clash-rs refused landing-p%40ss-value")
            .contains("withheld"));
        assert!(context
            .redact_msg("uuid 00000000-0000-4000-8000-000000000002 rejected")
            .contains("withheld"));
        assert_eq!(
            context.redact_msg("guard phase 1 failed"),
            "guard phase 1 failed"
        );
    }

    const SUB_URL: &str = "https://sub.example.com/link?token=s3cret-token";
    const CHECK_URL: &str = "https://check.example.com/ip";

    fn assert_no_url(m: &str) {
        assert!(
            !m.contains("s3cret") && !m.contains("sub.example.com") && !m.contains("://"),
            "{m}"
        );
    }

    fn sub_url() -> SecretUrl {
        SecretUrl(SUB_URL.into())
    }

    #[test]
    fn stored_url_read_failure_withholds_host_details_and_skips_fetch() {
        let user = standard_user();
        let mut host = host_for(&user.sid);
        host.url_read_error = Some(SUB_URL.into());
        let mut session = ServiceSession::new(host);
        let SessionError::Failed(message) =
            session.update_subscription(None, Some(&user)).unwrap_err()
        else {
            panic!()
        };
        assert_eq!(message, "stored subscription URL unreadable");
        assert!(session.host().fetched.is_empty());
    }

    #[test]
    fn stored_url_is_trimmed_only_when_borrowed_and_invalid_utf8_never_fetches() {
        let user = standard_user();
        let mut host = host_for(&user.sid);
        let key = (user.sid.clone(), "subscription.url");
        let padded = format!(" \t{SUB_URL}\r\n").into_bytes();
        host.store.insert(key.clone(), padded.clone());
        host.http
            .insert(SUB_URL.into(), Ok(SUB.as_bytes().to_vec()));
        let mut session = ServiceSession::new(host);
        session.update_subscription(None, Some(&user)).unwrap();
        assert_eq!(session.host().store.get(&key), Some(&padded));
        session
            .host
            .store
            .insert(key, b"private-token\xff".to_vec());
        let SessionError::Failed(message) =
            session.update_subscription(None, Some(&user)).unwrap_err()
        else {
            panic!()
        };
        assert_eq!(message, "stored subscription URL unreadable");
        assert_eq!(session.host().fetched, [SUB_URL]);
    }

    #[test]
    fn local_front_wire_import_allowed_while_fetch_blocked() {
        use crate::core::{fakes::FakeGuard, Connection, ServiceCore};
        use crate::protocol::{ErrorCode, Request, RequestLine, Response, PROTOCOL_VERSION};
        let user = standard_user();
        let mut core = ServiceCore::new(
            FakeGuard {
                installed: true,
                ..Default::default()
            },
            ServiceSession::new(host_for(&user.sid)),
        );
        let mut conn = Connection::with_caller(Some(user));
        core.handle(
            &mut conn,
            RequestLine::new(
                1,
                Request::Hello {
                    version: PROTOCOL_VERSION,
                    client: "fixture".into(),
                },
            ),
        );
        let req = RequestLine::new(
            2,
            Request::ImportSubscription {
                path: SUB_PATH.into(),
            },
        );
        let req = serde_json::from_slice(&serde_json::to_vec(&req).unwrap()).unwrap();
        assert!(matches!(
            core.handle(&mut conn, req).line.result,
            Some(Response::SubscriptionUpdated {
                usable_fronts: 1..,
                ..
            })
        ));
        let fetch = core.handle(
            &mut conn,
            RequestLine::new(3, Request::UpdateSubscription { url: None }),
        );
        assert_eq!(fetch.line.error.unwrap().code, ErrorCode::BlockedNoSession);
        assert!(core.session().host().fetched.is_empty());
        assert!(core.session().host().started.is_empty());
        assert_eq!(core.guard().unlock_calls, 0);
    }
    #[test]
    fn local_front_import_is_offline_and_preserves_last_good_copy() {
        let user = standard_user();
        let mut h = host_for(&user.sid);
        h.http.insert(
            SUB_URL.into(),
            Ok(b"c3M6Ly9hZXMtMTI4LWdjbTpmaXh0dXJlQGZyb250LmludmFsaWQ6NDQzI2RlbW8=".to_vec()),
        );
        let mut s = ServiceSession::new(h);
        assert!(s
            .import_subscription(SUB_PATH, Some(&elevated_admin()))
            .is_err());
        assert!(s.import_subscription(SUB_PATH, None).is_err());
        assert!(s.host().fetched.is_empty());
        assert_eq!(
            s.update_subscription(Some(&sub_url()), Some(&user))
                .unwrap()
                .usable_fronts,
            1
        );
        assert_eq!(s.list_fronts(Some(&user)).unwrap().fronts[0].name, "demo");
        let n = s.import_subscription(SUB_PATH, Some(&user)).unwrap();
        assert!(n.usable_fronts > 0);
        let before = s.list_fronts(Some(&user)).unwrap();
        assert!(s.import_subscription(EXIT_PATH, Some(&user)).is_err());
        for body in [
            "not a subscription",
            "ss://aes-128-gcm:fixture@localhost:443#notice",
        ] {
            s.host.files.insert(
                SUB_PATH.into(),
                (user.sid.clone(), body.as_bytes().to_vec()),
            );
            assert!(s.import_subscription(SUB_PATH, Some(&user)).is_err());
        }
        assert_eq!(s.host().fetched.len(), 1);
        assert_eq!(s.list_fronts(Some(&user)).unwrap().fronts, before.fronts);
        assert_eq!(
            s.host().store.get(&(user.sid.clone(), "subscription.url")),
            Some(&SUB_URL.as_bytes().to_vec())
        );
    }
    #[test]
    fn subscription_cannot_commit_after_sidecar_exit() {
        use std::sync::atomic::AtomicU8;
        for after in [0, 1, 2] {
            let user = standard_user();
            let mut h = host_for(&user.sid);
            h.http.insert(SUB_URL.into(), Ok(SUB.as_bytes().to_vec()));
            h.process_state = Some(Arc::new(AtomicU8::new(0)));
            h.state_after_http = Some(after);
            let mut s = ServiceSession::new(h);
            s.connect(&params(), Some(&user)).unwrap();
            let result = s.update_subscription(Some(&sub_url()), Some(&user));
            assert_eq!(s.host().fetched.len(), 1);
            assert_eq!(result.is_ok(), after == 0);
            assert_eq!(s.host().store.is_empty(), after != 0);
        }
    }

    #[test]
    fn exit_content_import_is_local_and_requires_a_caller_and_compatible_nodes() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&user.sid));
        assert!(s.import_exit_content(SUB.as_bytes(), None).is_err());
        assert!(s.import_exit_content(b"proxies: []", Some(&user)).is_err());
        assert!(s.import_exit_content(SUB.as_bytes(), Some(&user)).is_ok());
        assert!(s.host().fetched.is_empty());
        assert!(s.host().store.is_empty());
    }

    #[test]
    fn update_subscription_fetches_validates_and_stores_per_caller() {
        let user = standard_user();
        let mut h = host_for(&user.sid);
        h.http.insert(SUB_URL.into(), Ok(SUB.as_bytes().to_vec()));
        let mut s = ServiceSession::new(h);
        let summary = s
            .update_subscription(Some(&sub_url()), Some(&user))
            .unwrap();
        let parsed = nextfo_sub::parse_subscription(SUB).unwrap();
        let (usable, skipped) = nextfo_session::front::classify_fronts(&parsed);
        assert_eq!(
            summary,
            SubscriptionSummary {
                usable_fronts: usable.len(),
                skipped: skipped.len(),
            }
        );
        let store = &s.host().store;
        assert_eq!(
            store.get(&(user.sid.clone(), "subscription.url")),
            Some(&SUB_URL.as_bytes().to_vec())
        );
        assert_eq!(
            store.get(&(user.sid.clone(), "subscription.yaml")),
            Some(&SUB.as_bytes().to_vec())
        );
        assert!(!store.contains_key(&(user.sid.clone(), "landing.yaml")));
        // Without a URL the stored one is used.
        s.update_subscription(None, Some(&user)).unwrap();
        assert_eq!(
            s.host().fetched,
            vec![SUB_URL.to_string(), SUB_URL.to_string()]
        );
        // Another caller has no stored URL.
        let SessionError::Failed(m) = s
            .update_subscription(None, Some(&elevated_admin()))
            .unwrap_err()
        else {
            panic!()
        };
        assert!(m.contains("give one"), "{m}");
    }

    #[test]
    fn subscription_errors_never_carry_the_url_and_keep_the_old_copy() {
        let user = standard_user();
        let key_copy = (user.sid.clone(), "subscription.yaml");
        let key_url = (user.sid.clone(), "subscription.url");
        let mut h = host_for(&user.sid);
        h.store.insert(key_copy.clone(), b"old".to_vec());
        h.store
            .insert(key_url.clone(), b"https://old.example.com/x".to_vec());
        let mut s = ServiceSession::new(h);
        // http:// refused before any request.
        let http_url = SecretUrl("http://sub.example.com/link?token=s3cret-token".into());
        let SessionError::Failed(m) = s
            .update_subscription(Some(&http_url), Some(&user))
            .unwrap_err()
        else {
            panic!()
        };
        assert!(m.contains("https"), "{m}");
        assert_no_url(&m);
        assert!(s.host().fetched.is_empty());
        // Network error, HTTP status, an exit file, no usable fronts.
        for (answer, needle) in [
            (Err(FetchError::Network), "network"),
            (Err(FetchError::HttpStatus(403)), "403"),
            (
                Ok(EXIT.as_bytes().to_vec()),
                "fronts come only from a subscription",
            ),
            (Ok(b"proxies: []\n".to_vec()), ""),
        ] {
            s.host.http.insert(SUB_URL.into(), answer);
            let SessionError::Failed(m) = s
                .update_subscription(Some(&sub_url()), Some(&user))
                .unwrap_err()
            else {
                panic!()
            };
            assert!(m.contains(needle), "{m}");
            assert_no_url(&m);
            assert!(!m.contains("my-vps") && !m.contains("203.0.113"), "{m}");
            assert_eq!(s.host().store.get(&key_copy), Some(&b"old".to_vec()));
            assert_eq!(
                s.host().store.get(&key_url),
                Some(&b"https://old.example.com/x".to_vec())
            );
        }
        // No caller identity: nothing fetched.
        let before = s.host().fetched.len();
        assert!(s.update_subscription(Some(&sub_url()), None).is_err());
        assert_eq!(s.host().fetched.len(), before);
    }

    #[test]
    fn pasted_routes_are_caller_scoped_and_bad_input_keeps_the_copy() {
        let user = standard_user();
        let mut session = ServiceSession::new(host_for(&user.sid));
        let link = b"ss://YWVzLTEyOC1nY206dGVzdA@1.1.1.1:443#test";
        assert!(session.import_routes(None, link).is_err());
        assert_eq!(
            session
                .import_routes(Some(&user), link)
                .unwrap()
                .usable_fronts,
            1
        );
        assert!(session.import_routes(Some(&user), b"invalid").is_err());
        assert_eq!(session.list_fronts(Some(&user)).unwrap().fronts.len(), 1);
    }
    #[test]
    fn connect_with_stored_subscription_uses_the_callers_copy() {
        let user = standard_user();
        let mut h = host_for(&user.sid);
        h.http.insert(SUB_URL.into(), Ok(SUB.as_bytes().to_vec()));
        let mut s = ServiceSession::new(h);
        let p = ConnectParams {
            stored_subscription: true,
            front_name: Some("ss-plain".into()),
            ..params()
        };
        let SessionError::Failed(m) = s.connect(&p, Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(m.contains("update it first"), "{m}");
        s.update_subscription(Some(&sub_url()), Some(&user))
            .unwrap();
        // Selector rules apply to the stored source too.
        let no_selector = ConnectParams {
            stored_subscription: true,
            ..params()
        };
        assert!(s.connect(&no_selector, Some(&user)).is_err());
        let both = ConnectParams {
            sub_file: Some(SUB_PATH.into()),
            ..p.clone()
        };
        assert!(s.connect(&both, Some(&user)).is_err());
        s.connect(&p, Some(&user)).unwrap();
        assert_eq!(s.host().started[0].1.as_deref(), Some("ss-plain"));
    }

    #[test]
    fn watch_revalidates_both_sources_before_replacing_a_guarded_session() {
        let user = standard_user();
        for item in [StoreItem::Landing, StoreItem::SubscriptionCopy] {
            let mut s = ServiceSession::new(host_for(&user.sid));
            s.host.store.insert(
                (user.sid.clone(), StoreItem::Landing.file_name()),
                EXIT.as_bytes().to_vec(),
            );
            s.host.store.insert(
                (user.sid.clone(), StoreItem::SubscriptionCopy.file_name()),
                SUB.as_bytes().to_vec(),
            );
            let p = ConnectParams {
                stored_subscription: true,
                front_ref: Some(front_ref(&subscription_revision(SUB.as_bytes()), 0)),
                ..imported()
            };
            s.connect(&p, Some(&user)).unwrap();
            assert!(s.watch_sources_current(Some(&user)));
            s.disconnect().unwrap();
            s.host
                .store
                .get_mut(&(user.sid.clone(), item.file_name()))
                .unwrap()
                .push(b'\n');
            assert!(!s.watch_sources_current(Some(&user)));
            assert!(s.connect_replacement(&p, Some(&user)).is_err());
            assert_eq!(s.host().started.len(), 1);
        }
    }

    #[test]
    fn audit_review_front_label_hides_link() {
        let user = standard_user();
        let mut h = host_for(&user.sid);
        let raw_label = "https://example.invalid/mock";
        let data = SUB.replace("ss-plain", raw_label);
        h.http.insert(SUB_URL.into(), Ok(data.as_bytes().to_vec()));
        let mut s = ServiceSession::new(h);
        s.update_subscription(Some(&sub_url()), Some(&user))
            .unwrap();
        let list = s.list_fronts(Some(&user)).unwrap();
        let (index, item) = list
            .fronts
            .iter()
            .enumerate()
            .find(|(_, entry)| {
                resolve_front_ref(data.as_bytes(), &entry.id).unwrap().name == raw_label
            })
            .unwrap();
        assert_eq!(item.name, format!("ss #{}", index + 1));
        assert!(list.fronts.iter().all(|f| !f.name.contains("://")));
    }

    #[test]
    fn long_front_names_are_cut() {
        assert_eq!(short_name("ss-plain"), "ss-plain");
        let long = "节".repeat(MAX_FRONT_NAME_CHARS + 5);
        let cut = short_name(&long);
        assert_eq!(cut.chars().count(), MAX_FRONT_NAME_CHARS);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn list_fronts_returns_names_protocols_and_opaque_ids_only() {
        let user = standard_user();
        let other_url = "https://sub.example.com/other";
        let mut h = host_for(&user.sid);
        h.http.insert(SUB_URL.into(), Ok(SUB.as_bytes().to_vec()));
        h.http.insert(
            other_url.into(),
            Ok(format!("{SUB}\n# rev 2\n").into_bytes()),
        );
        let mut s = ServiceSession::new(h);
        let SessionError::Failed(m) = s.list_fronts(Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(m.contains("update it first"), "{m}");
        assert!(s.list_fronts(None).is_err());
        s.update_subscription(Some(&sub_url()), Some(&user))
            .unwrap();
        let list = s.list_fronts(Some(&user)).unwrap();
        assert!(!list.fronts.is_empty());
        // Stable for the same stored copy.
        assert_eq!(s.list_fronts(Some(&user)).unwrap(), list);
        let rev = subscription_revision(SUB.as_bytes());
        assert_eq!(rev.len(), 12);
        let parsed = fronts_from_bytes(SUB.as_bytes()).unwrap();
        let (usable, _) = nextfo_session::front::classify_fronts(&parsed);
        assert_eq!(usable.len(), list.fronts.len());
        for (i, (e, n)) in list.fronts.iter().zip(usable.iter()).enumerate() {
            assert_eq!(e.id, front_ref(&rev, i));
            assert_eq!(e.name, n.name);
            assert_eq!(e.protocol, nextfo_session::front::kind_type_name(&n.kind));
            // No address, port or node id anywhere in the entry.
            let json = serde_json::to_string(e).unwrap();
            assert!(!json.contains(&n.server), "{json}");
            assert!(!json.contains(n.id.as_str()), "{json}");
        }
        // Connect by opaque id picks that front.
        let pick = list
            .fronts
            .iter()
            .position(|e| e.name == "ss-plain")
            .unwrap();
        let by_ref = ConnectParams {
            stored_subscription: true,
            front_ref: Some(list.fronts[pick].id.clone()),
            ..params()
        };
        // Selector rules: a reference needs the stored source, alone.
        for bad in [
            ConnectParams {
                stored_subscription: false,
                ..by_ref.clone()
            },
            ConnectParams {
                front_name: Some("ss-plain".into()),
                ..by_ref.clone()
            },
        ] {
            assert!(s.connect(&bad, Some(&user)).is_err());
        }
        // Malformed references get the fixed text.
        for junk in [
            "",
            "zz",
            &format!("{rev}-"),
            &format!("{rev}-99999"),
            &format!("{rev}-x"),
        ] {
            let p = ConnectParams {
                front_ref: Some(junk.to_string()),
                ..by_ref.clone()
            };
            let SessionError::Failed(m) = s.connect(&p, Some(&user)).unwrap_err() else {
                panic!()
            };
            assert_eq!(m, STALE_FRONT_REF);
        }
        s.connect(&by_ref, Some(&user)).unwrap();
        assert_eq!(s.host().started[0].1.as_deref(), Some("ss-plain"));
        s.disconnect().unwrap();
        // A new copy changes every id; the old reference is refused.
        s.update_subscription(Some(&SecretUrl(other_url.into())), Some(&user))
            .unwrap();
        let fresh = s.list_fronts(Some(&user)).unwrap();
        assert_ne!(fresh.fronts[pick].id, list.fronts[pick].id);
        let SessionError::Failed(m) = s.connect(&by_ref, Some(&user)).unwrap_err() else {
            panic!()
        };
        assert_eq!(m, STALE_FRONT_REF);
    }

    #[test]
    fn egress_probe_compares_with_the_landing_and_returns_enums_only() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&user.sid));
        assert_eq!(s.egress_probe(), (EgressCheck::NoSession, None));
        s.connect(&params(), Some(&user)).unwrap();
        for (answer, expected) in [
            (
                Ok(br#"{"ip":"203.0.113.10","country_code":"SG"}"#.to_vec()),
                (EgressCheck::MatchesLanding, CountryCode::parse("SG")),
            ),
            (
                Ok(b"203.0.113.99".to_vec()),
                (EgressCheck::DiffersFromLanding, None),
            ),
            (Ok(b"hello".to_vec()), (EgressCheck::Unrecognized, None)),
            (Err(FetchError::Network), (EgressCheck::Failed, None)),
        ] {
            s.host.http.insert(CHECK_URL.into(), answer);
            assert_eq!(s.egress_probe(), expected);
        }
        assert!(s.host().fetched.iter().all(|u| u == CHECK_URL));
        let url = s.probe_target.as_ref().unwrap().0.as_ref().unwrap();
        assert_eq!(url.expose(), CHECK_URL);
        assert_eq!(format!("{url:?}"), "***");
        let context = &s.running.as_ref().unwrap().1;
        assert!(Arc::ptr_eq(url, context.check_url.as_ref().unwrap()));
        s.disconnect().unwrap();
        assert_eq!(s.egress_probe(), (EgressCheck::NoSession, None));
        // A landing without check_url.
        let mut h = host_for(&user.sid);
        h.files.insert(
            EXIT_PATH.into(),
            (
                user.sid.clone(),
                include_bytes!("../../../fixtures/exit/ss-aead-no-checkurl.yaml").to_vec(),
            ),
        );
        let mut s = ServiceSession::new(h);
        s.connect(&params(), Some(&user)).unwrap();
        assert_eq!(s.egress_probe(), (EgressCheck::NoCheckUrl, None));
        assert!(s.host().fetched.is_empty());
    }

    #[test]
    fn egress_probe_resolves_a_domain_landing() {
        let user = standard_user();
        let mut h = host_for(&user.sid);
        let domain_exit = EXIT.replace("\"203.0.113.10\"", "\"landing.example.com\"");
        h.files.insert(
            EXIT_PATH.into(),
            (user.sid.clone(), domain_exit.into_bytes()),
        );
        h.http
            .insert(CHECK_URL.into(), Ok(b"2001:db8::10".to_vec()));
        let mut s = ServiceSession::new(h);
        s.connect(&params(), Some(&user)).unwrap();
        assert_eq!(s.egress_probe(), (EgressCheck::Unverified, None));
        s.host.dns.insert(
            "landing.example.com".into(),
            vec!["2001:db8::10".parse().unwrap()],
        );
        assert_eq!(s.egress_probe(), (EgressCheck::MatchesLanding, None));
    }

    #[test]
    fn probe_has_one_fresh_scope_shared_by_http_and_dns() {
        let user = standard_user();
        let mut h = host_for(&user.sid);
        let domain_exit = EXIT.replace("\"203.0.113.10\"", "\"landing.example.com\"");
        h.files.insert(
            EXIT_PATH.into(),
            (user.sid.clone(), domain_exit.into_bytes()),
        );
        h.http
            .insert(CHECK_URL.into(), Ok(b"2001:db8::10".to_vec()));
        h.dns.insert(
            "landing.example.com".into(),
            vec!["2001:db8::10".parse().unwrap()],
        );
        let context = nextfo_core::operation::OperationContext::with_budget(
            nextfo_core::operation::PROBE_BUDGET,
            std::sync::Arc::new(|| false),
        );
        h.probe_override = Some(context.clone());
        let mut s = ServiceSession::new(h);
        assert_eq!(s.egress_probe(), (EgressCheck::NoSession, None));
        assert_eq!(s.host.probe_scopes, 0);
        s.connect(&params(), Some(&user)).unwrap();
        #[cfg(windows)]
        let _expired_setup = nextfo_dataplane::windows_helper::enter_context(
            nextfo_core::operation::OperationContext::with_budget(
                std::time::Duration::ZERO,
                std::sync::Arc::new(|| false),
            ),
        );
        assert_eq!(s.egress_probe(), (EgressCheck::MatchesLanding, None));
        assert_eq!(s.host.probe_scopes, 1);
        assert_eq!(s.host.resolved, 1);
        #[cfg(windows)]
        {
            assert_eq!(
                s.host.probe_deadlines,
                [context.deadline(), context.deadline()]
            );
            assert!(nextfo_dataplane::windows_helper::current_context()
                .remaining()
                .is_err());
        }
    }

    #[test]
    fn cancelled_or_over_budget_http_never_starts_fresh_dns_or_reports_success() {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };
        for mode in 0..3 {
            let before_http = mode == 1;
            let user = standard_user();
            let mut h = host_for(&user.sid);
            let domain_exit = EXIT.replace("\"203.0.113.10\"", "\"landing.example.com\"");
            h.files.insert(
                EXIT_PATH.into(),
                (user.sid.clone(), domain_exit.into_bytes()),
            );
            h.http
                .insert(CHECK_URL.into(), Ok(b"203.0.113.10".to_vec()));
            let flag = Arc::new(AtomicBool::new(before_http));
            let check = flag.clone();
            h.probe_override = Some(nextfo_core::operation::OperationContext::with_budget(
                if mode == 2 {
                    std::time::Duration::ZERO
                } else {
                    nextfo_core::operation::PROBE_BUDGET
                },
                Arc::new(move || check.load(Ordering::SeqCst)),
            ));
            h.cancel_after_http = Some(flag);
            let mut s = ServiceSession::new(h);
            s.connect(&params(), Some(&user)).unwrap();
            assert_eq!(s.egress_probe(), (EgressCheck::Failed, None));
            assert_eq!(s.host.resolved, 0);
            assert_eq!(s.host.fetched.len(), usize::from(mode == 0));
        }
    }
}
