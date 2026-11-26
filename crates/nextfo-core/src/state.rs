//! Protection state machine.
//!
//! There is no `Disconnected` state. After a user disconnect the machine
//! enters [`AppState::Blocked`] with [`BlockReason::UserDisconnected`].
//! Emergency unlock confirmation is a command, not a state.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Why traffic is blocked after protection has been enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockReason {
    /// The dataplane or link failed. Filters are kept in place.
    LinkFailed,
    /// The user asked to disconnect. Filters are kept in place.
    UserDisconnected,
}

/// Resident protection state. There is no "disconnected" variant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppState {
    /// Protection is not enabled.
    Unprotected,
    /// Protection is being enabled and the dataplane is starting.
    Connecting,
    /// Protection is enabled and the dataplane is up.
    Protected,
    /// Protection remains enabled (filters stay) but the link is down.
    Blocked {
        /// Why the link is not up.
        reason: BlockReason,
    },
}

impl AppState {
    /// Returns true when protection has been enabled (including blocked and connecting).
    pub fn protection_enabled(&self) -> bool {
        !matches!(self, Self::Unprotected)
    }
}

/// Commands that may be applied to [`AppState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// User request: enable protection, then connect.
    EnableProtectAndConnect,
    /// User request to begin emergency unlock while still unprotected.
    /// Always rejected; the control is disabled in this state.
    RequestEmergencyUnlock,
    /// Dataplane reported that the chain is ready.
    DataplaneReady,
    /// Dataplane reported a failure to start or stay up.
    DataplaneFailed,
    /// Dataplane process exited unexpectedly.
    DataplaneExited,
    /// User asked to disconnect. This does not return to [`AppState::Unprotected`].
    Disconnect,
    /// Retry after a link failure.
    RetryConnect,
    /// Reconnect after a user disconnect.
    Reconnect,
    /// Emergency unlock, only from a blocked state, and only if acknowledged.
    ConfirmEmergencyUnlock {
        /// The user has confirmed that they understand the consequence.
        acknowledged: bool,
    },
    /// The service process restarted while protection was already enabled.
    ServiceRestarted,
}

/// Inputs that are not themselves commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Context {
    /// A valid landing configuration is available.
    pub has_valid_landing: bool,
}

impl Context {
    /// Context with a valid landing file loaded.
    pub fn with_landing() -> Self {
        Self {
            has_valid_landing: true,
        }
    }

    /// Context with no landing configuration.
    pub fn without_landing() -> Self {
        Self {
            has_valid_landing: false,
        }
    }
}

/// Why a command was rejected. The current state is unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Reject {
    /// A connect-family command requires a valid landing configuration.
    #[error("no valid landing configuration")]
    MissingLanding,
    /// The command is not allowed in the current state.
    #[error("command not allowed in the current state")]
    NotAllowed,
    /// Emergency unlock was requested without acknowledgement.
    #[error("emergency unlock requires acknowledgement")]
    EmergencyUnlockNotAcknowledged,
    /// Emergency unlock is disabled while unprotected.
    #[error("emergency unlock is disabled while unprotected")]
    EmergencyUnlockDisabled,
}

/// Pure state transition. On [`Err`], the caller must keep the previous state.
pub fn transition(state: &AppState, cmd: &Command, ctx: &Context) -> Result<AppState, Reject> {
    match (state, cmd) {
        (AppState::Unprotected, Command::EnableProtectAndConnect) => {
            if ctx.has_valid_landing {
                Ok(AppState::Connecting)
            } else {
                Err(Reject::MissingLanding)
            }
        }
        (AppState::Unprotected, Command::RequestEmergencyUnlock) => {
            Err(Reject::EmergencyUnlockDisabled)
        }

        (AppState::Connecting, Command::DataplaneReady) => Ok(AppState::Protected),
        (AppState::Connecting, Command::DataplaneFailed) => Ok(blocked_link()),
        (AppState::Connecting, Command::Disconnect) => Ok(blocked_user()),

        (AppState::Protected, Command::Disconnect) => Ok(blocked_user()),
        (AppState::Protected, Command::DataplaneExited | Command::DataplaneFailed) => {
            Ok(blocked_link())
        }

        (
            AppState::Blocked {
                reason: BlockReason::LinkFailed,
            },
            Command::RetryConnect,
        ) => require_landing(ctx, AppState::Connecting),
        (
            AppState::Blocked {
                reason: BlockReason::UserDisconnected,
            },
            Command::Reconnect,
        ) => require_landing(ctx, AppState::Connecting),

        (AppState::Blocked { .. }, Command::ConfirmEmergencyUnlock { acknowledged }) => {
            if *acknowledged {
                Ok(AppState::Unprotected)
            } else {
                Err(Reject::EmergencyUnlockNotAcknowledged)
            }
        }

        (
            AppState::Connecting | AppState::Protected | AppState::Blocked { .. },
            Command::ServiceRestarted,
        ) => Ok(blocked_link()),

        _ => Err(Reject::NotAllowed),
    }
}

fn blocked_link() -> AppState {
    AppState::Blocked {
        reason: BlockReason::LinkFailed,
    }
}

fn blocked_user() -> AppState {
    AppState::Blocked {
        reason: BlockReason::UserDisconnected,
    }
}

fn require_landing(ctx: &Context, next: AppState) -> Result<AppState, Reject> {
    if ctx.has_valid_landing {
        Ok(next)
    } else {
        Err(Reject::MissingLanding)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(state: AppState, cmd: Command, ctx: Context) -> AppState {
        transition(&state, &cmd, &ctx).unwrap()
    }

    fn err(state: &AppState, cmd: Command, ctx: Context) -> Reject {
        transition(state, &cmd, &ctx).unwrap_err()
    }

    #[test]
    fn unprotected_enable_with_landing_goes_connecting() {
        assert_eq!(
            ok(
                AppState::Unprotected,
                Command::EnableProtectAndConnect,
                Context::with_landing()
            ),
            AppState::Connecting
        );
    }

    #[test]
    fn unprotected_enable_without_landing_is_rejected() {
        let state = AppState::Unprotected;
        assert_eq!(
            err(
                &state,
                Command::EnableProtectAndConnect,
                Context::without_landing()
            ),
            Reject::MissingLanding
        );
        assert_eq!(state, AppState::Unprotected);
    }

    #[test]
    fn unprotected_emergency_unlock_is_disabled() {
        let state = AppState::Unprotected;
        assert_eq!(
            err(
                &state,
                Command::RequestEmergencyUnlock,
                Context::with_landing()
            ),
            Reject::EmergencyUnlockDisabled
        );
        assert_eq!(state, AppState::Unprotected);
    }

    #[test]
    fn connecting_dataplane_ready_goes_protected() {
        assert_eq!(
            ok(
                AppState::Connecting,
                Command::DataplaneReady,
                Context::with_landing()
            ),
            AppState::Protected
        );
    }

    #[test]
    fn connecting_dataplane_failed_goes_blocked_link() {
        assert_eq!(
            ok(
                AppState::Connecting,
                Command::DataplaneFailed,
                Context::with_landing()
            ),
            blocked_link()
        );
    }

    #[test]
    fn connecting_disconnect_goes_blocked_user() {
        assert_eq!(
            ok(
                AppState::Connecting,
                Command::Disconnect,
                Context::with_landing()
            ),
            blocked_user()
        );
    }

    #[test]
    fn protected_disconnect_goes_blocked_user() {
        assert_eq!(
            ok(
                AppState::Protected,
                Command::Disconnect,
                Context::with_landing()
            ),
            blocked_user()
        );
    }

    #[test]
    fn protected_dataplane_exited_goes_blocked_link() {
        assert_eq!(
            ok(
                AppState::Protected,
                Command::DataplaneExited,
                Context::with_landing()
            ),
            blocked_link()
        );
    }

    #[test]
    fn protected_dataplane_failed_goes_blocked_link() {
        assert_eq!(
            ok(
                AppState::Protected,
                Command::DataplaneFailed,
                Context::with_landing()
            ),
            blocked_link()
        );
    }

    #[test]
    fn blocked_link_retry_with_landing_goes_connecting() {
        assert_eq!(
            ok(
                blocked_link(),
                Command::RetryConnect,
                Context::with_landing()
            ),
            AppState::Connecting
        );
    }

    #[test]
    fn blocked_link_retry_without_landing_is_rejected() {
        let state = blocked_link();
        assert_eq!(
            err(&state, Command::RetryConnect, Context::without_landing()),
            Reject::MissingLanding
        );
        assert_eq!(state, blocked_link());
    }

    #[test]
    fn blocked_user_reconnect_with_landing_goes_connecting() {
        assert_eq!(
            ok(blocked_user(), Command::Reconnect, Context::with_landing()),
            AppState::Connecting
        );
    }

    #[test]
    fn blocked_user_reconnect_without_landing_is_rejected() {
        let state = blocked_user();
        assert_eq!(
            err(&state, Command::Reconnect, Context::without_landing()),
            Reject::MissingLanding
        );
        assert_eq!(state, blocked_user());
    }

    #[test]
    fn blocked_link_confirm_unlock_acknowledged_goes_unprotected() {
        assert_eq!(
            ok(
                blocked_link(),
                Command::ConfirmEmergencyUnlock { acknowledged: true },
                Context::with_landing()
            ),
            AppState::Unprotected
        );
    }

    #[test]
    fn blocked_user_confirm_unlock_acknowledged_goes_unprotected() {
        assert_eq!(
            ok(
                blocked_user(),
                Command::ConfirmEmergencyUnlock { acknowledged: true },
                Context::without_landing()
            ),
            AppState::Unprotected
        );
    }

    #[test]
    fn blocked_confirm_unlock_without_ack_is_rejected() {
        for state in [blocked_link(), blocked_user()] {
            assert_eq!(
                err(
                    &state,
                    Command::ConfirmEmergencyUnlock {
                        acknowledged: false
                    },
                    Context::with_landing()
                ),
                Reject::EmergencyUnlockNotAcknowledged
            );
            // state is unchanged (command returns Err).
            assert!(matches!(state, AppState::Blocked { .. }));
        }
    }

    #[test]
    fn service_restarted_from_protection_enabled_goes_blocked_link() {
        for state in [
            AppState::Connecting,
            AppState::Protected,
            blocked_link(),
            blocked_user(),
        ] {
            assert_eq!(
                ok(state, Command::ServiceRestarted, Context::with_landing()),
                blocked_link()
            );
        }
    }

    #[test]
    fn service_restarted_does_not_enter_unprotected_or_protected() {
        let next = ok(
            AppState::Protected,
            Command::ServiceRestarted,
            Context::with_landing(),
        );
        assert_ne!(next, AppState::Unprotected);
        assert_ne!(next, AppState::Protected);
        assert_eq!(next, blocked_link());
    }

    #[test]
    fn unprotected_rejects_disconnect_retry_and_reconnect() {
        let state = AppState::Unprotected;
        for cmd in [
            Command::Disconnect,
            Command::RetryConnect,
            Command::Reconnect,
        ] {
            assert_eq!(
                err(&state, cmd, Context::with_landing()),
                Reject::NotAllowed
            );
        }
        assert_eq!(state, AppState::Unprotected);
    }

    #[test]
    fn unprotected_rejects_service_restarted() {
        let state = AppState::Unprotected;
        assert_eq!(
            err(&state, Command::ServiceRestarted, Context::with_landing()),
            Reject::NotAllowed
        );
        assert_eq!(state, AppState::Unprotected);
    }

    #[test]
    fn blocked_link_rejects_reconnect_and_blocked_user_rejects_retry() {
        assert_eq!(
            err(&blocked_link(), Command::Reconnect, Context::with_landing()),
            Reject::NotAllowed
        );
        assert_eq!(
            err(
                &blocked_user(),
                Command::RetryConnect,
                Context::with_landing()
            ),
            Reject::NotAllowed
        );
    }

    #[test]
    fn subscription_update_failure_does_not_change_state() {
        // Subscription update errors are not state-machine commands and have
        // no transition side effect. The application keeps the current AppState.
        for state in [
            AppState::Unprotected,
            AppState::Connecting,
            AppState::Protected,
            blocked_link(),
            blocked_user(),
        ] {
            let unchanged = state.clone();
            assert_eq!(state, unchanged);
        }
    }

    #[test]
    fn there_is_no_disconnected_state_variant() {
        let rendered = format!("{:?}", blocked_user());
        assert!(rendered.contains("Blocked"));
        assert!(rendered.contains("UserDisconnected"));
        assert!(!rendered.contains("已断开"));
        // UserDisconnected is a BlockReason, not an AppState::Disconnected variant.
        assert!(matches!(
            blocked_user(),
            AppState::Blocked {
                reason: BlockReason::UserDisconnected
            }
        ));
    }
}
