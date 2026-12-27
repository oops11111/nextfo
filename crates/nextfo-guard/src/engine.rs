//! Engine facade: apply, cleanup, emergency unlock, status.
//!
//! On Windows these call the WFP engine through a **non-dynamic** session,
//! so every Nextfo object is persistent and survives process exit, BFE
//! restart, and reboot until an explicit unlock or cleanup. On other
//! platforms every call returns [`GuardError::WindowsOnly`].

use std::fmt;

use crate::policy::{validate_guard_policy, GuardPolicy, PolicyError};
use crate::rules::{generate_rules, validate_rule_set, Rule};
use crate::status::GuardStatus;
use crate::unlock::{
    require_acknowledgement, require_apply_acknowledgement, AckRequired, ApplyAckRequired,
    CleanupReport,
};

/// Win32 `ERROR_ACCESS_DENIED`.
pub const ERROR_ACCESS_DENIED: u32 = 5;
/// `E_ACCESSDENIED` as an HRESULT.
pub const E_ACCESSDENIED: u32 = 0x8007_0005;

/// Result of a successful apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApplyReport {
    /// Nextfo objects that were replaced (deleted) inside the same transaction.
    pub replaced: CleanupReport,
    /// Number of filters added.
    pub filters_added: usize,
}

/// Guard engine errors. Messages never include first-hop addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuardError {
    /// The engine is only available on Windows.
    WindowsOnly,
    /// The acknowledgement for unlock / cleanup was missing; nothing changed.
    AckRequired,
    /// The acknowledgement for apply was missing; nothing changed.
    ApplyAckRequired,
    /// The policy was invalid; nothing changed.
    Policy(PolicyError),
    /// A WFP call failed.
    Wfp {
        /// API name.
        op: &'static str,
        /// Return code (Win32 error or `FWP_E_*` HRESULT).
        code: u32,
    },
    /// Fault injected by an ignored admin test.
    Injected,
    /// An explicit rule list failed validation (G-25); nothing changed.
    InvalidRuleSet(&'static str),
    /// The transaction abort itself failed (G-24). The staged changes
    /// may or may not have been discarded, so neither "previous policy
    /// kept" nor "rolled back" may be claimed from this error alone.
    AbortFailed {
        /// The original failure that triggered the abort.
        cause: Box<GuardError>,
        /// The abort failure.
        abort: Box<GuardError>,
    },
    /// Re-apply failed while a Nextfo policy was already installed. The
    /// transaction was aborted, so the previous policy is still in force
    /// (fail-closed). No cleanup ran.
    KeptPrevious {
        /// The original failure.
        cause: Box<GuardError>,
    },
    /// The outbound persistent set installed, but the auxiliary set
    /// (inbound recv-accept and/or boot-time filters, installed in a
    /// second transaction so a rejected auxiliary add cannot take the
    /// outbound set down) failed. Outbound fail-closed is in force;
    /// inbound/boot coverage is not. Nothing was rolled back.
    AuxiliaryFiltersFailed {
        /// The auxiliary transaction failure.
        cause: Box<GuardError>,
    },
    /// First install failed; the transaction was aborted and cleanup ran.
    RolledBack {
        /// The original failure.
        cause: Box<GuardError>,
        /// Outcome of the follow-up cleanup.
        cleanup: Result<CleanupReport, Box<GuardError>>,
    },
}

impl GuardError {
    /// Whether the failure looks like missing Administrator rights.
    pub fn is_access_denied(&self) -> bool {
        match self {
            GuardError::Wfp { code, .. } => *code == ERROR_ACCESS_DENIED || *code == E_ACCESSDENIED,
            GuardError::RolledBack { cause, .. }
            | GuardError::KeptPrevious { cause }
            | GuardError::AuxiliaryFiltersFailed { cause } => cause.is_access_denied(),
            GuardError::AbortFailed { cause, abort } => {
                cause.is_access_denied() || abort.is_access_denied()
            }
            _ => false,
        }
    }
}

impl fmt::Display for GuardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GuardError::WindowsOnly => write!(
                f,
                "the WFP guard is Windows only; nothing was changed on this platform"
            ),
            GuardError::AckRequired => write!(f, "{AckRequired}"),
            GuardError::ApplyAckRequired => write!(f, "{ApplyAckRequired}"),
            GuardError::Policy(e) => write!(f, "invalid guard policy: {e}"),
            GuardError::Wfp { op, code } => {
                write!(f, "{op} failed with 0x{code:08X}")?;
                if self.is_access_denied() {
                    write!(
                        f,
                        " (access denied: run from an elevated Administrator prompt)"
                    )?;
                }
                Ok(())
            }
            GuardError::Injected => write!(f, "injected test fault"),
            GuardError::InvalidRuleSet(reason) => {
                write!(f, "invalid rule set: {reason}; nothing was changed")
            }
            GuardError::AbortFailed { cause, abort } => write!(
                f,
                "apply/cleanup failed ({cause}) and aborting the WFP transaction also failed ({abort}); the installed state is unknown. Check `nextfo-cli guard status` before trusting the block, and remove it with `nextfo-cli guard unlock --i-understand` if it is not the intended policy"
            ),
            GuardError::KeptPrevious { cause } => write!(
                f,
                "re-apply failed ({cause}); transaction aborted; the previous Nextfo policy is still installed and enforced (fail-closed). Fix the cause and re-run apply, or remove it with `nextfo-cli guard unlock --i-understand`"
            ),
            GuardError::AuxiliaryFiltersFailed { cause } => write!(
                f,
                "outbound fail-closed filters are installed, but the auxiliary inbound/boot-time filters failed ({cause}); inbound and boot-window coverage is NOT in force. Fix the cause and re-run apply, or remove everything with `nextfo-cli guard unlock --i-understand`"
            ),
            GuardError::RolledBack { cause, cleanup } => {
                write!(f, "first install failed ({cause}); transaction aborted")?;
                match cleanup {
                    Ok(report) => write!(f, "; cleanup: {report}"),
                    Err(e) => write!(
                        f,
                        "; CLEANUP ALSO FAILED ({e}). Run `nextfo-cli guard cleanup --i-understand` as Administrator, see docs/m4-wfp-recovery.md"
                    ),
                }
            }
        }
    }
}

impl std::error::Error for GuardError {}

impl From<PolicyError> for GuardError {
    fn from(e: PolicyError) -> Self {
        GuardError::Policy(e)
    }
}

impl From<ApplyAckRequired> for GuardError {
    fn from(_: ApplyAckRequired) -> Self {
        GuardError::ApplyAckRequired
    }
}

impl From<AckRequired> for GuardError {
    fn from(_: AckRequired) -> Self {
        GuardError::AckRequired
    }
}

/// Removes every Nextfo provider / sublayer / filter in one transaction.
/// Idempotent: a second run reports nothing to delete. Safe when nothing
/// is installed, when no state file exists, and when the dataplane or a
/// previous CLI crashed.
pub fn cleanup() -> Result<CleanupReport, GuardError> {
    imp::cleanup()
}

/// `guard cleanup --i-understand`: acknowledgement, then [`cleanup`].
pub fn cleanup_acknowledged(i_understand: bool) -> Result<CleanupReport, GuardError> {
    require_acknowledgement(i_understand)?;
    cleanup()
}

/// `guard unlock` / `guard emergency-unlock`: acknowledgement, then
/// [`cleanup`]. After success protection is disabled.
pub fn emergency_unlock(i_understand: bool) -> Result<CleanupReport, GuardError> {
    require_acknowledgement(i_understand)?;
    cleanup()
}

/// Reads Nextfo objects from the engine.
pub fn status() -> Result<GuardStatus, GuardError> {
    imp::status()
}

/// Generates rules for `policy` and installs them as persistent filters in
/// one transaction, replacing any previous Nextfo objects.
///
/// On failure the transaction is aborted (also when the commit itself
/// fails). If a Nextfo policy was already installed it stays in force
/// ([`GuardError::KeptPrevious`]); only a failed first install runs
/// [`cleanup`] ([`GuardError::RolledBack`]).
pub fn apply(policy: &GuardPolicy) -> Result<ApplyReport, GuardError> {
    // G-25: `GuardPolicy` fields are public, so re-validate instead of
    // trusting that `build_policy` produced this value.
    validate_guard_policy(policy)?;
    apply_rules(&generate_rules(policy))
}

/// `guard apply --i-understand`: acknowledgement first (before any WFP
/// call, on every platform), then [`apply`].
pub fn apply_acknowledged(
    policy: &GuardPolicy,
    i_understand: bool,
) -> Result<ApplyReport, GuardError> {
    require_apply_acknowledgement(i_understand)?;
    apply(policy)
}

/// Installs an explicit rule list after validating it as a complete
/// fail-closed set (G-25): an empty or partial list can never replace
/// the installed policy through this entry point.
pub fn apply_rules(rules: &[Rule]) -> Result<ApplyReport, GuardError> {
    validate_rule_set(rules).map_err(GuardError::InvalidRuleSet)?;
    imp::apply_rules(rules, None)
}

/// Installs an explicit rule list without validation, for the ignored
/// real-WFP admin tests with narrow documentation-range rules only.
/// Never use in production: a partial set replaces the whole policy.
/// Only built with the `fault-injection` cargo feature (off by
/// default).
#[cfg(feature = "fault-injection")]
#[doc(hidden)]
pub fn apply_rules_unchecked(rules: &[Rule]) -> Result<ApplyReport, GuardError> {
    imp::apply_rules(rules, None)
}

/// Like [`apply_rules`] but fails deliberately before adding the filter at
/// `fail_before` (`rules.len()` = just before commit), to exercise abort,
/// keep-previous and cleanup on a real engine. Only built with the
/// `fault-injection` cargo feature (off by default); for ignored admin
/// tests only.
#[cfg(feature = "fault-injection")]
#[doc(hidden)]
pub fn apply_rules_with_fault(
    rules: &[Rule],
    fail_before: usize,
) -> Result<ApplyReport, GuardError> {
    imp::apply_rules(rules, Some(fail_before))
}

#[cfg(windows)]
use crate::wfp_windows as imp;

#[cfg(not(windows))]
mod imp {
    use super::{ApplyReport, GuardError};
    use crate::rules::Rule;
    use crate::status::GuardStatus;
    use crate::unlock::CleanupReport;

    pub fn cleanup() -> Result<CleanupReport, GuardError> {
        Err(GuardError::WindowsOnly)
    }

    pub fn status() -> Result<GuardStatus, GuardError> {
        Err(GuardError::WindowsOnly)
    }

    pub fn apply_rules(_rules: &[Rule], _fault: Option<usize>) -> Result<ApplyReport, GuardError> {
        Err(GuardError::WindowsOnly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlock_and_cleanup_without_ack_change_nothing() {
        // The acknowledgement is checked before any engine call, on every
        // platform, so this never touches WFP.
        assert_eq!(emergency_unlock(false), Err(GuardError::AckRequired));
        assert_eq!(cleanup_acknowledged(false), Err(GuardError::AckRequired));
        assert!(GuardError::ApplyAckRequired
            .to_string()
            .contains(crate::unlock::APPLY_ACK_LINE));
        let text = GuardError::AckRequired.to_string();
        assert!(text.contains(crate::unlock::ACK_LINE));
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_engine_calls_are_windows_only() {
        assert_eq!(cleanup(), Err(GuardError::WindowsOnly));
        assert_eq!(emergency_unlock(true), Err(GuardError::WindowsOnly));
        assert_eq!(status(), Err(GuardError::WindowsOnly));
        assert!(matches!(
            apply_rules(&[]),
            Err(GuardError::InvalidRuleSet(_))
        ));
    }

    #[test]
    fn access_denied_is_explained() {
        let e = GuardError::Wfp {
            op: "FwpmEngineOpen0",
            code: ERROR_ACCESS_DENIED,
        };
        assert!(e.is_access_denied());
        assert!(e.to_string().contains("Administrator"));
        let rolled = GuardError::RolledBack {
            cause: Box::new(GuardError::Injected),
            cleanup: Err(Box::new(GuardError::Wfp {
                op: "FwpmFilterDeleteByKey0",
                code: 0x8032_000A,
            })),
        };
        let text = rolled.to_string();
        assert!(text.contains("transaction aborted"));
        assert!(text.contains("guard cleanup --i-understand"));
        assert!(text.contains("m4-wfp-recovery.md"));
    }

    #[test]
    fn public_apply_entries_validate_before_any_engine_call() {
        // G-25: empty/partial rule sets and hand-built policies are
        // rejected on every platform, before WFP is touched.
        assert!(matches!(
            apply_rules(&[]),
            Err(GuardError::InvalidRuleSet(_))
        ));
        let block_only = GuardPolicy {
            role: crate::policy::HopRole::Landing,
            first_hop_addrs: vec![],
            port: 443,
            transport: crate::policy::Transport::Tcp,
            tun: crate::policy::TunPermit::Pending,
            lan: vec![],
        };
        // Block-only is a valid policy; on non-Windows it reaches the
        // engine stub, on Windows this test would install filters, so
        // only assert the validation half there via apply_rules.
        #[cfg(not(windows))]
        assert_eq!(apply(&block_only), Err(GuardError::WindowsOnly));
        let mut private_hop = block_only.clone();
        private_hop.first_hop_addrs = vec!["192.168.1.1".parse().unwrap()];
        assert_eq!(
            apply(&private_hop),
            Err(GuardError::Policy(PolicyError::BadFirstHopAddr))
        );
        let mut public_lan = block_only;
        public_lan.lan = vec!["203.0.113.0/24".parse().unwrap()];
        assert!(matches!(
            apply(&public_lan),
            Err(GuardError::Policy(PolicyError::LanNotPrivate(_)))
        ));
    }
}
