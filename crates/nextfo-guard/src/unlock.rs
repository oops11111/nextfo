//! Emergency unlock and cleanup: acknowledgement and planning.
//!
//! This module is platform-independent. It decides *what* cleanup deletes
//! (only Nextfo objects) and checks the user's acknowledgement. The Windows
//! engine executes the plan inside a WFP transaction.

use std::fmt;

use crate::ids::{is_nextfo_filter_key, Guid, PROVIDER_KEY, SUBLAYER_KEY};

/// The line a user must acknowledge before an emergency unlock or cleanup.
pub const ACK_LINE: &str = "我知道此时公网不再经 VPS，保护已关闭";

/// English hint printed next to [`ACK_LINE`].
pub const ACK_HINT: &str =
    "Re-run with --i-understand to remove every Nextfo WFP filter. Public traffic will no longer be forced through the VPS; protection is off.";

/// The acknowledgement was missing; nothing was changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AckRequired;

impl fmt::Display for AckRequired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{ACK_LINE}\n{ACK_HINT}\nNothing was changed.")
    }
}

impl std::error::Error for AckRequired {}

/// Checks the `--i-understand` acknowledgement. Must run before any WFP call.
pub fn require_acknowledgement(i_understand: bool) -> Result<(), AckRequired> {
    if i_understand {
        Ok(())
    } else {
        Err(AckRequired)
    }
}

/// The line a user must acknowledge before `guard apply`.
pub const APPLY_ACK_LINE: &str = "我知道应用后公网将被阻断，只放行第一跳、局域网和隧道";

/// English hint printed next to [`APPLY_ACK_LINE`].
pub const APPLY_ACK_HINT: &str =
    "guard apply installs persistent fail-closed WFP filters that survive exit and reboot. Without --tun-luid all public traffic is cut except the first hop. Re-run with --i-understand to apply; recover with `nextfo-cli guard unlock --i-understand` (see docs/m4-wfp-recovery.md).";

/// The acknowledgement for apply was missing; nothing was changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApplyAckRequired;

impl fmt::Display for ApplyAckRequired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{APPLY_ACK_LINE}\n{APPLY_ACK_HINT}\nNothing was changed."
        )
    }
}

impl std::error::Error for ApplyAckRequired {}

/// Checks the `guard apply --i-understand` acknowledgement. Must run before
/// any WFP call.
pub fn require_apply_acknowledgement(i_understand: bool) -> Result<(), ApplyAckRequired> {
    if i_understand {
        Ok(())
    } else {
        Err(ApplyAckRequired)
    }
}

/// A filter as observed in the WFP engine (only the fields cleanup needs).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedFilter {
    /// Filter key.
    pub key: Guid,
    /// Provider key, if the filter has one.
    pub provider: Option<Guid>,
    /// Sublayer key.
    pub sublayer: Guid,
}

impl ObservedFilter {
    /// Whether this filter belongs to Nextfo.
    ///
    /// A filter is Nextfo's when it names the Nextfo provider, sits in the
    /// Nextfo sublayer (it must go before the sublayer can be deleted), or
    /// uses a Nextfo filter key.
    pub fn is_nextfo(&self) -> bool {
        self.provider == Some(PROVIDER_KEY)
            || self.sublayer == SUBLAYER_KEY
            || is_nextfo_filter_key(self.key)
    }
}

/// Ordered deletion plan: filters first, then the sublayer, then the provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupPlan {
    /// Filter keys to delete (Nextfo only).
    pub filters: Vec<Guid>,
    /// Sublayer to delete (always the Nextfo sublayer).
    pub sublayer: Guid,
    /// Provider to delete (always the Nextfo provider).
    pub provider: Guid,
}

/// Builds the cleanup plan from every filter currently in the engine.
/// Foreign filters are never selected.
pub fn plan_cleanup(observed: &[ObservedFilter]) -> CleanupPlan {
    let mut filters: Vec<Guid> = observed
        .iter()
        .filter(|f| f.is_nextfo())
        .map(|f| f.key)
        .collect();
    filters.sort();
    filters.dedup();
    CleanupPlan {
        filters,
        sublayer: SUBLAYER_KEY,
        provider: PROVIDER_KEY,
    }
}

/// What a cleanup actually removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CleanupReport {
    /// Number of Nextfo filters deleted.
    pub filters_deleted: usize,
    /// Whether the Nextfo sublayer existed and was deleted.
    pub sublayer_deleted: bool,
    /// Whether the Nextfo provider existed and was deleted.
    pub provider_deleted: bool,
}

impl CleanupReport {
    /// True when there was nothing to delete (idempotent second run).
    pub fn was_noop(&self) -> bool {
        self.filters_deleted == 0 && !self.sublayer_deleted && !self.provider_deleted
    }
}

impl fmt::Display for CleanupReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.was_noop() {
            return write!(f, "nothing to delete: no Nextfo WFP objects were present");
        }
        write!(
            f,
            "deleted {} Nextfo filter(s); sublayer {}; provider {}",
            self.filters_deleted,
            if self.sublayer_deleted {
                "deleted"
            } else {
                "not present"
            },
            if self.provider_deleted {
                "deleted"
            } else {
                "not present"
            }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::filter_key;

    fn foreign(n: u128) -> ObservedFilter {
        ObservedFilter {
            key: Guid::from_u128(0x0123_4567_89ab_cdef_0000_0000_0000_0000 | n),
            provider: Some(Guid::from_u128(0xdead_beef)),
            sublayer: Guid::from_u128(0xfeed),
        }
    }

    #[test]
    fn missing_acknowledgement_is_rejected() {
        assert_eq!(require_acknowledgement(false), Err(AckRequired));
        assert_eq!(require_acknowledgement(true), Ok(()));
        let text = AckRequired.to_string();
        assert!(text.contains(ACK_LINE));
        assert!(text.contains("--i-understand"));
        assert!(text.contains("Nothing was changed"));
    }

    #[test]
    fn plan_targets_only_nextfo_objects() {
        let observed = vec![
            foreign(1),
            ObservedFilter {
                key: filter_key(3),
                provider: Some(PROVIDER_KEY),
                sublayer: SUBLAYER_KEY,
            },
            foreign(2),
            ObservedFilter {
                // Nextfo provider, unexpected key.
                key: Guid::from_u128(0x1111),
                provider: Some(PROVIDER_KEY),
                sublayer: Guid::from_u128(0x2222),
            },
            ObservedFilter {
                // Something in our sublayer without a provider.
                key: Guid::from_u128(0x3333),
                provider: None,
                sublayer: SUBLAYER_KEY,
            },
            ObservedFilter {
                // Foreign provider/sublayer but a Nextfo key.
                key: filter_key(9),
                provider: None,
                sublayer: Guid::from_u128(0x4444),
            },
        ];
        let plan = plan_cleanup(&observed);
        let mut expected = vec![
            filter_key(3),
            Guid::from_u128(0x1111),
            Guid::from_u128(0x3333),
            filter_key(9),
        ];
        expected.sort();
        assert_eq!(plan.filters, expected);
        assert_eq!(plan.sublayer, SUBLAYER_KEY);
        assert_eq!(plan.provider, PROVIDER_KEY);
        for f in [foreign(1), foreign(2)] {
            assert!(!plan.filters.contains(&f.key));
        }
    }

    #[test]
    fn plan_on_clean_engine_is_empty() {
        let plan = plan_cleanup(&[foreign(1), foreign(2)]);
        assert!(plan.filters.is_empty());
        let plan = plan_cleanup(&[]);
        assert!(plan.filters.is_empty());
    }

    #[test]
    fn report_is_idempotent_friendly() {
        let none = CleanupReport::default();
        assert!(none.was_noop());
        assert!(none.to_string().contains("nothing to delete"));
        let some = CleanupReport {
            filters_deleted: 4,
            sublayer_deleted: true,
            provider_deleted: true,
        };
        assert!(!some.was_noop());
        assert_eq!(
            some.to_string(),
            "deleted 4 Nextfo filter(s); sublayer deleted; provider deleted"
        );
    }
}
