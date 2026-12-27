//! Nextfo Guard: user-mode Windows Filtering Platform (WFP) integration.
//!
//! The guard installs **persistent** WFP objects through a **non-dynamic**
//! session so that a crash of the CLI, the dataplane, or (later) the service
//! keeps public traffic blocked instead of failing open. Because persistent
//! filters can also outlive a bug, emergency unlock and cleanup were built
//! first and delete only Nextfo objects (fixed provider / sublayer / filter
//! keys in [`ids`]).
//!
//! Platform-independent modules (compiled and tested on Linux CI):
//!
//! - [`ids`]: fixed GUIDs and names (the recovery contract).
//! - [`unlock`]: acknowledgement and the cleanup planner.
//! - [`policy`]: first hop / TUN / LAN input and validation (no DNS).
//! - [`rules`]: fail-closed rule generation, audit text, pure evaluator.
//! - [`status`]: read-back view and formatting.
//! - [`engine`]: apply / cleanup / unlock / status facade. On non-Windows
//!   it returns [`engine::GuardError::WindowsOnly`].
//!
//! The Windows implementation lives in a `cfg(windows)` module and uses the
//! official `windows` crate. This crate does not depend on the dataplane.

pub mod engine;
pub mod ids;
pub mod policy;
pub mod rules;
pub mod status;
// Used by the Windows engine; unit-tested with a fake on every platform.
#[cfg(any(windows, test))]
mod txn_flow;
pub mod unlock;

#[cfg(windows)]
mod wfp_windows;

// Fixed diagnostic capture; ordinary builds contain no native timing hooks.
#[cfg(any(test, feature = "private-native-status-timing"))]
mod native_status_timing;

pub use engine::{
    apply, apply_acknowledged, apply_rules, cleanup, cleanup_acknowledged, emergency_unlock,
    status, ApplyReport, GuardError,
};
pub use policy::{
    build_policy, FirstHopInput, GuardInput, GuardPolicy, HopRole, PolicyError, Prefix, Transport,
    TunPermit,
};
pub use rules::{audit_lines, generate_rules, Direction, Redaction, Rule};
pub use status::GuardStatus;
pub use unlock::{
    require_acknowledgement, require_apply_acknowledgement, AckRequired, ApplyAckRequired,
    CleanupReport, ACK_LINE, APPLY_ACK_LINE,
};

/// Internal, opt-in diagnostic contract. Not a stable user-facing API.
#[cfg(feature = "private-native-status-timing")]
pub mod private_native_status_timing {
    pub use crate::native_status_timing::{StageTiming, StatusTiming, TimingFailure};

    /// Exactly the original status call; the summary is taken after its RAII cleanup.
    /// The supplied clock must be the same-thread service QPC clock, without a held
    /// service capture lock. No tokens, formatting, or I/O are performed here.
    pub fn status_once(
        frequency: u64,
        clock: fn() -> Option<u64>,
    ) -> (Result<crate::GuardStatus, crate::GuardError>, StatusTiming) {
        crate::native_status_timing::capture_call(frequency, clock, crate::status)
    }
}
