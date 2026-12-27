//! LAN detection and network-change handling for the M4/M5 guard.
//!
//! - [`lan`]: which adapters count as the physical NIC and which of their
//!   subnets may become the guard's LAN exception (platform-independent,
//!   fed by `GetAdaptersAddresses` on Windows).
//! - [`debounce`]: coalesces bursts of interface / address / resume events
//!   (fake-clock tested).
//! - [`reapply`]: on a debounced change, re-detects the LAN and re-applies the
//!   whole policy in one transaction; on failure the previous policy stays.
//!   First hop and TUN permit never change and nothing is ever unlocked.
//! - `windows` (cfg(windows)): `GetAdaptersAddresses` enumeration and
//!   `NotifyIpInterfaceChange` / `NotifyUnicastIpAddressChange`
//!   registration. Default tests never register notifications.

pub mod debounce;
// Callback gate for the Windows notifier; platform-independent so the
// registration-window replay (S-20) is testable off Windows.
#[cfg(any(windows, test))]
mod change_context;
#[cfg(any(test, all(windows, feature = "pktmon-native-diagnostic")))]
mod pktmon_capability;
// Pure P0-2 contract fakes only; never compiled into production consumers.
// No witness verdict lives here (S-21): see provider_witness_contract.
#[cfg(test)]
mod pktmon_contract;
// Provider-independent P0-2 witness model; synthetic tests only. This is
// the sole witness contract; do not add a second verdict elsewhere.
// G-35: production wiring remains blocked, deliberately. P0-2 is NOT
// ACCEPTED (docs/plans/front-quality-p0-2-isolated-experiment.md):
// wiring a witness verdict into production before the E0 ABI/lifecycle
// review, E1/E2 native stages, and the E3 controlled matrix with
// independent ground truth would manufacture path evidence the
// experiment has not earned, and each native stage needs its own
// authorization. The contract is complete; the blocker is evidence and
// authorization, not code. Do not treat a synthetic verdict as path
// evidence, and do not wire this in to close G-35 on paper.
#[cfg(test)]
mod provider_witness_contract;
// D2 is deliberately unreachable from production consumers until later review.
#[expect(
    dead_code,
    reason = "unconnected fact collector awaits lifecycle and source gates"
)]
pub(crate) mod fact_collector;
pub mod lan;
pub mod reapply;

// Explicit opt-in source adapter. It is not connected to production detection.
#[cfg(all(windows, feature = "pktmon-native-diagnostic"))]
pub mod pktmon_native_capability;

#[cfg(windows)]
pub mod windows;

pub use debounce::Debouncer;
pub use lan::{physical_subnets, select_lan_prefixes, AdapterInfo, Exclusion, LanSelection};
pub use reapply::{LanDetector, LanReapplier, PolicyApplier, ReapplyOutcome};
