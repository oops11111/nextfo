//! Shared configuration model and protection state machine for Nextfo.
//!
//! This crate is platform-independent. It does not perform networking.

pub mod capability;
pub mod model;
pub mod operation;
pub mod secret;
pub mod state;

pub use model::{
    LandingConfig, LandingParams, LandingSupport, NodeId, ProxyKind, ProxyNode, RealityParams,
    SsMethod, VlessRealityFront, VlessWsOpts, DEFAULT_VLESS_FLOW,
};
pub use secret::Secret;
pub use state::{transition, AppState, BlockReason, Command, Context, Reject};

/// Command-line binary name.
pub const CLI_NAME: &str = "nextfo-cli";
/// Windows service display name.
pub const SERVICE_DISPLAY_NAME: &str = "Nextfo Guard";
/// Windows service short name.
pub const SERVICE_SHORT_NAME: &str = "NextfoGuard";
/// Dataplane process name.
pub const DATAPLANE_PROCESS_NAME: &str = "nextfo-dataplane";
/// Suggested named-pipe path (used by a later milestone).
pub const SUGGESTED_PIPE_NAME: &str = r"\\.\pipe\NextfoGuard";

#[cfg(test)]
mod identity_tests {
    use super::*;

    #[test]
    fn product_identifiers_are_stable() {
        assert_eq!(CLI_NAME, "nextfo-cli");
        assert_eq!(SERVICE_DISPLAY_NAME, "Nextfo Guard");
        assert_eq!(SERVICE_SHORT_NAME, "NextfoGuard");
        assert_eq!(DATAPLANE_PROCESS_NAME, "nextfo-dataplane");
        assert_eq!(SUGGESTED_PIPE_NAME, r"\\.\pipe\NextfoGuard");
    }
}
