//! Nextfo Guard service (M5).
//!
//! Layout:
//!
//! - [`protocol`]: versioned JSON-lines protocol spoken on
//!   `\\.\pipe\NextfoGuard` (Hello / Status / Connect / Disconnect / Unlock).
//! - [`core`]: the service-side state machine. Guard and session work sit
//!   behind traits, so it is unit-tested with fakes on every platform.
//! - [`server`] / [`client`]: line framing over any `Read` / `Write`, shared
//!   by the Windows pipe glue and the in-memory tests.
//! - [`authz`]: per-request authorization tiers (unlock needs an elevated
//!   Administrator) on a platform-independent caller identity.
//! - [`audit`]: audit records for connect / disconnect / unlock and a
//!   size-rotated file sink that refuses links; failures surface as
//!   `audit_degraded` in `status`.
//! - [`fs_trust`]: which client-supplied config files the service may read,
//!   and which clash-rs binaries it may execute (M5 PR-d1).
//! - [`service_session`]: the service's real session backend over a
//!   `SessionHost` (runs the shared `nextfo-session` flow; M5 PR-d2).
//! - [`logdir_policy`]: startup checks of the log directory (create / reset
//!   ACL / disable on reparse point).
//! - [`pipe_security`]: the pipe DACL (SYSTEM, Administrators, interactive
//!   user) and the client access mask.
//! - `windows` (cfg(windows) only): the windows-service entry point and stop
//!   handler, the named-pipe server, the real guard backend, and SCM
//!   install / uninstall / status.
//!
//! Fail-closed: stopping the service (or the service crashing) never removes
//! the WFP block. Only an explicit, confirmed `Unlock` request does. See
//! `docs/policy/m5-service.md`.

pub mod audit;
pub mod authz;
pub mod client;
pub mod config_store;
pub mod core;
pub mod diagnostic_client;
pub mod diagnostics;
#[cfg(test)]
mod diagnostics_compat_tests;
pub mod exit_list;
pub mod exit_nodes;
mod front_label;
// L3 is intentionally not wired into the live request path yet.
#[expect(
    dead_code,
    reason = "pure L3 policy awaits separately reviewed integration"
)]
pub(crate) mod front_quality;
pub mod fs_trust;
pub mod geo_table;
pub mod http;
pub mod logdir_policy;
pub mod policy;
// P0-2 C has no collector or live consumer; all observations are explicit inputs.
#[expect(
    dead_code,
    reason = "pure observation policy awaits reviewed collector integration"
)]
pub(crate) mod path_observation;
// Synthetic lifecycle reports are not native completion or release evidence.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "unconnected source lifecycle model awaits native ownership proof"
    )
)]
pub(crate) mod path_source_lifecycle;
pub mod pipe_security;
pub mod protocol;
pub mod server;
pub mod service_session;
mod service_timing;
#[doc(hidden)]
pub mod startup_trace;

#[cfg(windows)]
pub mod windows;

pub use crate::core::{
    Connection, DeferredSession, GuardBackend, LanRefresh, NetChangeReport, Reply, ServiceCore,
    SessionBackend, SessionError, StopReport, SubscriptionSummary, UnlockSummary,
};
pub use audit::{
    AuditOp, AuditOutcome, AuditRecord, AuditSink, DisabledSink, MemorySink, NullSink,
    RotatingFileSink,
};
pub use authz::{authorize, CallerIdentity, Op};
pub use client::{Client, ClientError};
pub use protocol::{
    BlockReason, CheckReport, ConnectParams, CountryCode, EgressCheck, ErrorCode, FirstHopCheck,
    GuardCheck, GuardSummary, LandingSummary, ProtocolError, Request, RequestLine, Response,
    ResponseLine, SecretUrl, ServiceCheck, SessionState, StatusReport, UiState, PIPE_NAME,
    PROTOCOL_VERSION, UNLOCK_CONFIRM,
};
pub use service_session::{
    BinKind, ServiceSession, SessionHost, SessionPlan, StartFailure, StoreItem,
};

/// Windows service short name.
pub const SERVICE_NAME: &str = "NextfoGuard";
/// Windows service display name.
pub const SERVICE_DISPLAY_NAME: &str = "Nextfo Guard";
