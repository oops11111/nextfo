//! Guard status as read back from the engine (platform-independent view).

use std::fmt;

use crate::ids::{PROVIDER_KEY, SUBLAYER_KEY};

/// One Nextfo filter as read back from WFP. Only non-sensitive fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusFilter {
    /// Display name (`Nextfo: <action> <kind> <label> (<family>)`).
    pub name: String,
    /// `v4`, `v6`, or `other`.
    pub family: &'static str,
    /// `permit`, `block`, or `other`.
    pub action: &'static str,
    /// Read back as an enabled, persistent, unconditional owned ALE block.
    /// A name or key prefix alone cannot establish this property.
    pub default_block: bool,
}

/// Nextfo objects currently present in the engine.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GuardStatus {
    /// Whether the Nextfo provider exists.
    pub provider_present: bool,
    /// Whether the Nextfo sublayer exists.
    pub sublayer_present: bool,
    /// Nextfo filters.
    pub filters: Vec<StatusFilter>,
}

impl GuardStatus {
    /// True when no Nextfo object is present.
    pub fn is_clean(&self) -> bool {
        !self.provider_present && !self.sublayer_present && self.filters.is_empty()
    }

    /// Both default blocks are required even if other blocking rules remain.
    pub fn has_default_blocks(&self) -> bool {
        self.provider_present
            && self.sublayer_present
            && ["v4", "v6"].iter().all(|family| {
                self.filters
                    .iter()
                    .any(|f| f.family == *family && f.action == "block" && f.default_block)
            })
    }

    fn count(&self, action: &str) -> usize {
        self.filters.iter().filter(|f| f.action == action).count()
    }
}

impl fmt::Display for GuardStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "provider {PROVIDER_KEY}: {}",
            if self.provider_present {
                "present"
            } else {
                "absent"
            }
        )?;
        writeln!(
            f,
            "sublayer {SUBLAYER_KEY}: {}",
            if self.sublayer_present {
                "present"
            } else {
                "absent"
            }
        )?;
        writeln!(
            f,
            "filters: {} (permit {}, block {})",
            self.filters.len(),
            self.count("permit"),
            self.count("block")
        )?;
        for flt in &self.filters {
            writeln!(f, "  [{} {}] {}", flt.action, flt.family, flt.name)?;
        }
        if self.is_clean() {
            write!(f, "state: no Nextfo WFP objects (guard off)")
        } else if !self.has_default_blocks() {
            write!(f, "state: incomplete Nextfo guard, not a \"protected\" status. Remove with `nextfo-cli guard unlock --i-understand`.")
        } else {
            write!(
                f,
                "state: Nextfo fail-closed filters are installed. This is a block, not a \"protected\" status: it does not prove the tunnel is up. Remove with `nextfo-cli guard unlock --i-understand`."
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_status_says_guard_off() {
        let s = GuardStatus::default();
        assert!(s.is_clean());
        let text = s.to_string();
        assert!(text.contains("filters: 0"));
        assert!(text.contains("guard off"));
        assert!(text.contains("14e3bb9a-857b-4c2e-b892-ead698f86c08"));
    }

    #[test]
    fn installed_status_never_claims_protected() {
        let s = GuardStatus {
            provider_present: true,
            sublayer_present: true,
            filters: vec![
                StatusFilter {
                    name: "Nextfo: permit loopback 127.0.0.0/8 (v4)".into(),
                    family: "v4",
                    action: "permit",
                    default_block: false,
                },
                StatusFilter {
                    name: "Nextfo: block default all (v4)".into(),
                    family: "v4",
                    action: "block",
                    default_block: true,
                },
            ],
        };
        let text = s.to_string();
        assert!(text.contains("filters: 2 (permit 1, block 1)"));
        assert!(text.contains("not a \"protected\" status"));
        assert!(text.contains("guard unlock --i-understand"));
    }
}
