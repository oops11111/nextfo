//! Guarded TUN session core (M5 PR-d1).
//!
//! One implementation of the M4 two-phase guarded session, used by
//! `nextfo-cli connect --tun --guard` today and by the NextfoGuard service's
//! session backend in M5 PR-d2. Moved out of `nextfo-cli`'s `connect_guard`
//! without copying:
//!
//! - [`flow`]: [`flow::start`] (phase 1 → TUN / routes → phase 2 → DNS),
//!   [`flow::ActiveSession`] (holds the installed policy input and re-applies
//!   the LAN on network change), [`flow::stop`] (restore, then unlock only if
//!   asked and restore succeeded), and the blocking [`flow::run_guarded`].
//! - [`hop`]: first-hop input and host pinning.
//! - [`lan`]: LAN sources, selection, and the live [`lan::AdapterDetector`].
//! - [`front`]: front-hop classification and selection (PR-d2).
//! - [`first_hop_cache`]: per-host cache of resolved first-hop addresses.
//! - `windows` (cfg(windows)): the real guard, TUN steps, and preparation.
//!
//! Everything outside `windows` is platform-independent and tested with
//! fakes.

pub mod first_hop_cache;
pub mod flow;
pub mod front;
pub mod hop;
pub mod lan;
pub mod plan;

#[cfg(windows)]
pub mod windows;

pub use flow::{
    describe_reapply, run_guarded, run_guarded_with_post_restore, start, stop, ActiveSession,
    GuardOps, LiveLan, Outcome, TunSteps,
};
pub use hop::{first_hop_input, front_transport, landing_transport, pin_front, pin_landing};
pub use lan::{select_lan, AdapterDetector, AdapterLan, LanSelection, LanSource, StaticLan};

/// Recovery command printed whenever the block is kept.
pub const UNLOCK_COMMAND: &str = "nextfo-cli guard unlock --i-understand";
