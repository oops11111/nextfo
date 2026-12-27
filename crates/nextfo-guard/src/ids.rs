//! Fixed identities of every WFP object Nextfo owns.
//!
//! These values are part of the recovery contract (`docs/m4-wfp-recovery.md`)
//! and must never change once released: cleanup and emergency unlock find
//! Nextfo objects only through them, and never touch anything else.

use std::fmt;

/// A GUID stored as a single big-endian `u128`, matching the textual form
/// `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx` (and `GUID::from_u128` in the
/// `windows` crate).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Guid(pub u128);

impl Guid {
    /// Builds a GUID from its `u128` form.
    pub const fn from_u128(value: u128) -> Self {
        Self(value)
    }

    /// Returns the `u128` form.
    pub const fn to_u128(self) -> u128 {
        self.0
    }
}

impl fmt::Display for Guid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let v = self.0;
        write!(
            f,
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            (v >> 96) as u32,
            (v >> 80) as u16,
            (v >> 64) as u16,
            (v >> 48) as u16,
            v & 0xffff_ffff_ffff
        )
    }
}

/// Nextfo WFP provider key.
pub const PROVIDER_KEY: Guid = Guid::from_u128(0x14e3bb9a_857b_4c2e_b892_ead698f86c08);

/// Nextfo WFP sublayer key.
pub const SUBLAYER_KEY: Guid = Guid::from_u128(0x9cc6b19d_e14d_45d0_83df_446e33387fd3);

/// Base of every Nextfo filter key. The low 16 bits carry the rule index,
/// so filter keys are deterministic and recognisable offline.
pub const FILTER_KEY_BASE: Guid = Guid::from_u128(0x7f30e8bf_c7ab_49b8_8566_9a4100b40000);

/// Mask selecting the fixed (non-index) part of a Nextfo filter key.
pub const FILTER_KEY_PREFIX_MASK: u128 = !0xffff_u128;

/// Base of every Nextfo boot-time filter key (G-8). A separate key
/// range from the persistent set: `FWPM_FILTER_FLAG_BOOTTIME` and
/// `FWPM_FILTER_FLAG_PERSISTENT` cannot share a filter, so the boot
/// set is a duplicate set with its own keys, removed by the same
/// cleanup/unlock path.
pub const BOOT_FILTER_KEY_BASE: Guid = Guid::from_u128(0x7f30e8bf_c7ab_49b8_8566_9a4100b50000);

/// Number of boot-time filter keys cleanup deletes by key. The
/// generated boot set is 6 filters; the bound leaves room to grow
/// without changing the recovery contract.
pub const MAX_BOOT_FILTERS: u16 = 16;

/// Display name of the provider (visible in `netsh wfp show state`).
pub const PROVIDER_NAME: &str = "Nextfo Guard";

/// Description of the provider.
pub const PROVIDER_DESCRIPTION: &str =
    "Nextfo fail-closed guard (persistent). Remove only with nextfo-cli guard unlock/cleanup.";

/// Display name of the sublayer.
pub const SUBLAYER_NAME: &str = "Nextfo Guard sublayer";

/// Description of the sublayer.
pub const SUBLAYER_DESCRIPTION: &str =
    "Nextfo fail-closed rules: tunnel, first hop, loopback, DHCP and LAN permits; everything else blocked.";

/// Prefix of every Nextfo filter display name.
pub const FILTER_NAME_PREFIX: &str = "Nextfo: ";

/// Sublayer weight. Every sublayer is evaluated; a block in any sublayer
/// still wins, so the exact value only orders Nextfo against peers.
pub const SUBLAYER_WEIGHT: u16 = 0x8000;

/// Deterministic key of the filter at `index` in a generated rule list.
pub const fn filter_key(index: u16) -> Guid {
    Guid::from_u128(FILTER_KEY_BASE.0 | index as u128)
}

/// Deterministic key of the boot-time filter at `index` in the boot set.
pub const fn boot_filter_key(index: u16) -> Guid {
    Guid::from_u128(BOOT_FILTER_KEY_BASE.0 | index as u128)
}

/// Whether `key` is in the Nextfo boot-time filter-key range.
pub const fn is_boot_filter_key(key: Guid) -> bool {
    key.0 & FILTER_KEY_PREFIX_MASK == BOOT_FILTER_KEY_BASE.0
}

/// Whether `key` is in either Nextfo filter-key range (persistent or
/// boot-time), so cleanup and status account for both sets.
pub const fn is_nextfo_filter_key(key: Guid) -> bool {
    key.0 & FILTER_KEY_PREFIX_MASK == FILTER_KEY_BASE.0 || is_boot_filter_key(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guids_format_like_windows() {
        assert_eq!(
            PROVIDER_KEY.to_string(),
            "14e3bb9a-857b-4c2e-b892-ead698f86c08"
        );
        assert_eq!(
            SUBLAYER_KEY.to_string(),
            "9cc6b19d-e14d-45d0-83df-446e33387fd3"
        );
        assert_eq!(
            filter_key(0x2a).to_string(),
            "7f30e8bf-c7ab-49b8-8566-9a4100b4002a"
        );
    }

    #[test]
    fn filter_keys_are_recognised() {
        assert!(is_nextfo_filter_key(filter_key(0)));
        assert!(is_nextfo_filter_key(filter_key(u16::MAX)));
        assert!(!is_nextfo_filter_key(PROVIDER_KEY));
        assert!(!is_nextfo_filter_key(SUBLAYER_KEY));
        // The boot-time range is Nextfo's too (G-8), and distinct.
        assert!(is_nextfo_filter_key(boot_filter_key(0)));
        assert!(is_boot_filter_key(boot_filter_key(MAX_BOOT_FILTERS - 1)));
        assert!(!is_boot_filter_key(filter_key(0)));
        assert!(!is_nextfo_filter_key(Guid::from_u128(
            0x7f30e8bf_c7ab_49b8_8566_9a4100b60000
        )));
    }

    #[test]
    fn identities_are_distinct() {
        assert_ne!(PROVIDER_KEY, SUBLAYER_KEY);
        assert_ne!(PROVIDER_KEY.0 & FILTER_KEY_PREFIX_MASK, FILTER_KEY_BASE.0);
        assert_ne!(SUBLAYER_KEY.0 & FILTER_KEY_PREFIX_MASK, FILTER_KEY_BASE.0);
    }
}
