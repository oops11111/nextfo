//! Where the guard's LAN exception comes from (moved from `nextfo-cli`'s
//! `connect_guard`, M5 PR-d1).

use std::net::IpAddr;

use nextfo_netwatch::LanDetector;

use crate::plan::PlanError;

/// Why one LAN-refresh validation failed (S-7). The Windows steps map each
/// failure site onto one variant; [`classify_refresh_failure`] then decides
/// whether the session may be kept for a retry on the next network event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshFailureKind {
    /// The physical-NIC snapshot could not be read at all (adapter query /
    /// default-route read failed). Nothing was observed, so nothing about
    /// the plan is disproved: transient.
    SnapshotUnavailable,
    /// The plan's source files could not be re-read / re-verified (e.g. a
    /// client file briefly locked or missing mid-write). Their contents
    /// were not observed to differ: transient, but bounded (see
    /// [`MAX_TRANSIENT_REFRESH_FAILURES`]) so a permanently deleted source
    /// still tears the session down.
    SourceUnavailable,
    /// Validation observed a definite mismatch against the immutable plan
    /// (or a stale ticket): not transient. The one exception is
    /// [`PlanError::PolicyMismatch`] from the refreshed-LAN check, which
    /// only proves the detector snapshot and the validation snapshot
    /// disagree (DHCP/address churn between the two enumerations); the
    /// candidate policy is still refused, so keeping the previous policy
    /// and retrying cannot widen anything.
    Plan(PlanError),
    /// No refresh ticket was minted before validation: an internal
    /// sequencing error, never a transient OS condition.
    MissingTicket,
}

/// What a failed LAN refresh does to the running session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshDisposition {
    /// Keep the session and the previously installed policy; the failed
    /// candidate policy was not applied. Retry on the next network event.
    RetryKeepingSession,
    /// Invalidate the plan: cleanup required, block kept (fail-closed).
    InvalidateSession,
}

/// Consecutive transient refresh failures tolerated before the session is
/// invalidated anyway. Bounds the limbo where a permanent change (adapter
/// removed, source deleted) would otherwise be retried forever while the
/// stale session lingers; a DHCP flap settles well within this many
/// debounced network events.
pub const MAX_TRANSIENT_REFRESH_FAILURES: u32 = 3;

/// S-7 decision layer: transient snapshot/source failures keep the session
/// for a bounded retry; an observed plan mismatch invalidates at once.
/// `consecutive_transient` counts the current failure (1 for the first).
/// Keeping the session never approves the unvalidated candidate policy:
/// callers must still refuse to apply it (the checked applier does).
pub fn classify_refresh_failure(
    kind: RefreshFailureKind,
    consecutive_transient: u32,
) -> RefreshDisposition {
    let transient = match kind {
        RefreshFailureKind::SnapshotUnavailable | RefreshFailureKind::SourceUnavailable => true,
        RefreshFailureKind::Plan(PlanError::PolicyMismatch) => true,
        RefreshFailureKind::Plan(_) | RefreshFailureKind::MissingTicket => false,
    };
    if transient && consecutive_transient <= MAX_TRANSIENT_REFRESH_FAILURES {
        RefreshDisposition::RetryKeepingSession
    } else {
        RefreshDisposition::InvalidateSession
    }
}

/// One live TUN-adapter observation (S-13). Presence is evidence the
/// adapter exists and is up; it is not proof that TUN forwarding or DNS
/// hijacking works, and a deadlocked dataplane with a live adapter still
/// passes. Recorded setup state must never be reported as this evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunPresenceObservation {
    Present,
    Absent,
    /// Enumeration itself failed: no evidence either way.
    Unobservable,
}

/// Consecutive absent/unobservable TUN probes tolerated before the
/// dataplane is declared failed. Probes are throttled by the caller, so
/// this is a grace window for adapter churn, not a single-sample verdict.
pub const MAX_TUN_PRESENCE_MISSES: u32 = 3;

/// True when an adapter snapshot shows the TUN adapter up. Name match is
/// case-insensitive, matching how the detector excludes it.
pub fn tun_adapter_present(adapters: &[nextfo_netwatch::AdapterInfo], tun_name: &str) -> bool {
    adapters
        .iter()
        .any(|a| a.oper_up && a.friendly_name.eq_ignore_ascii_case(tun_name))
}

/// S-13 decision layer: a present adapter is healthy and resets the miss
/// count (caller's job); absent/unobservable only fails the dataplane
/// once the consecutive-miss bound is exceeded.
/// `consecutive_misses` counts the current probe (1 for the first miss).
pub fn tun_presence_miss_is_fatal(consecutive_misses: u32) -> bool {
    consecutive_misses > MAX_TUN_PRESENCE_MISSES
}

/// Source of the current physical NIC's subnets (real: preflight snapshot).
pub trait LanSource {
    fn nic_subnets(&self) -> Vec<(IpAddr, u8)>;
}

/// LAN data from a list (the Windows preflight `PhysicalNic::subnets`, or
/// fake data in tests).
pub struct StaticLan(pub Vec<(IpAddr, u8)>);

impl LanSource for StaticLan {
    fn nic_subnets(&self) -> Vec<(IpAddr, u8)> {
        self.0.clone()
    }
}

/// LAN data from `GetAdaptersAddresses` (M5 PR-c): the physical adapters
/// that pass `nextfo_netwatch::lan::classify` (up, Ethernet / Wi-Fi, not a
/// tunnel, not the Nextfo TUN, not a known virtual adapter), optionally
/// restricted to the default-route interface. Their actual on-link prefixes
/// are used instead of the preflight snapshot.
pub struct AdapterLan {
    pub adapters: Vec<nextfo_netwatch::AdapterInfo>,
    pub tun_name: String,
    pub only_if_index: Option<u32>,
}

impl LanSource for AdapterLan {
    fn nic_subnets(&self) -> Vec<(IpAddr, u8)> {
        nextfo_netwatch::physical_subnets(&self.adapters, &self.tun_name, self.only_if_index)
    }
}

/// LAN prefixes accepted for the guard, plus how many NIC subnets were
/// skipped (not private / too broad / invalid).
pub type LanSelection = nextfo_netwatch::LanSelection;

/// Picks the NIC subnets that pass the PR-b `--lan` checks (private /
/// CGNAT / link-local IPv4, ULA / link-local IPv6, and not broader than
/// /16 or /48). Everything else is dropped, never widened. The logic lives
/// in `nextfo_netwatch::select_lan_prefixes` so the service re-detect path
/// uses the same filter.
pub fn select_lan(source: &dyn LanSource) -> LanSelection {
    nextfo_netwatch::select_lan_prefixes(&source.nic_subnets())
}

/// Live LAN re-detection for a running session (M5 PR-d1): the
/// default-route adapter chosen at connect time, re-read with
/// `GetAdaptersAddresses` on every debounced network change. If that adapter
/// is gone the LAN exception becomes empty (fail-closed: smaller, never
/// wider).
pub struct AdapterDetector {
    /// Adapter enumeration (real: `nextfo_netwatch::windows::enumerate_adapters`).
    pub enumerate: Box<dyn FnMut() -> Result<Vec<nextfo_netwatch::AdapterInfo>, String> + Send>,
    /// The Nextfo TUN adapter name (always excluded).
    pub tun_name: String,
    /// The default-route interface index chosen at connect time.
    pub only_if_index: Option<u32>,
}

impl LanDetector for AdapterDetector {
    fn detect(&mut self) -> Result<Vec<(IpAddr, u8)>, String> {
        let adapters = (self.enumerate)()?;
        Ok(nextfo_netwatch::physical_subnets(
            &adapters,
            &self.tun_name,
            self.only_if_index,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hop::fixtures::ip;

    // ---------- LAN ----------

    #[test]
    fn lan_autodetect_keeps_only_private_prefixes() {
        let fake = StaticLan(vec![
            (ip("192.168.50.23"), 24),
            (ip("10.20.30.40"), 8),        // too broad
            (ip("203.0.113.5"), 24),       // public
            (ip("fe80::1234"), 64),        // link-local v6
            (ip("2001:db8:1::5"), 64),     // public v6
            (ip("fd12:3456:789a::1"), 64), // ULA
            (ip("192.168.50.99"), 24),     // duplicate after masking
            (ip("100.64.1.2"), 16),        // CGNAT
            (ip("192.168.1.1"), 40),       // invalid length
        ]);
        let sel = select_lan(&fake);
        let got: Vec<String> = sel.accepted.iter().map(|p| p.to_string()).collect();
        assert_eq!(
            got,
            vec![
                "192.168.50.0/24",
                "fe80::/64",
                "fd12:3456:789a::/64",
                "100.64.0.0/16"
            ]
        );
        assert_eq!(sel.skipped, 4);
    }

    #[test]
    fn adapter_lan_uses_physical_adapter_prefixes_only() {
        use nextfo_netwatch::AdapterInfo;
        let a =
            |index: u32, name: &str, desc: &str, if_type: u32, addrs: &[(&str, u8)]| AdapterInfo {
                if_index: index,
                friendly_name: name.into(),
                description: desc.into(),
                if_type,
                oper_up: true,
                tunnel_type: 0,
                addresses: addrs.iter().map(|(s, l)| (ip(s), *l)).collect(),
            };
        let src = AdapterLan {
            adapters: vec![
                a(
                    3,
                    "Ethernet",
                    "Intel(R) Ethernet",
                    6,
                    &[("192.168.50.23", 24), ("fe80::1", 64)],
                ),
                a(4, "Wi-Fi", "Intel(R) Wi-Fi 6", 71, &[("10.20.30.40", 24)]),
                a(20, "nextfo", "Nextfo Tunnel", 53, &[("192.168.200.1", 30)]),
                a(
                    21,
                    "NEXTFO",
                    "Looks like Ethernet",
                    6,
                    &[("172.19.0.1", 30)],
                ),
                a(
                    1,
                    "Loopback",
                    "Software Loopback Interface 1",
                    24,
                    &[("127.0.0.1", 8)],
                ),
                a(
                    22,
                    "vEthernet",
                    "Hyper-V Virtual Ethernet Adapter",
                    6,
                    &[("172.30.16.1", 20)],
                ),
            ],
            tun_name: "nextfo".into(),
            only_if_index: Some(3),
        };
        let got: Vec<String> = select_lan(&src)
            .accepted
            .iter()
            .map(|p| p.to_string())
            .collect();
        assert_eq!(got, vec!["192.168.50.0/24", "fe80::/64"]);
        let all = AdapterLan {
            only_if_index: None,
            ..src
        };
        let got: Vec<String> = select_lan(&all)
            .accepted
            .iter()
            .map(|p| p.to_string())
            .collect();
        assert_eq!(got, vec!["192.168.50.0/24", "fe80::/64", "10.20.30.0/24"]);
    }

    #[test]
    fn adapter_detector_follows_the_chosen_interface() {
        use nextfo_netwatch::AdapterInfo;
        let mut round = 0;
        let mut det = AdapterDetector {
            enumerate: Box::new(move || {
                round += 1;
                let addr = if round == 1 {
                    "192.168.50.23"
                } else {
                    "10.1.2.3"
                };
                Ok(vec![AdapterInfo {
                    if_index: 3,
                    friendly_name: "Wi-Fi".into(),
                    description: "Intel(R) Wi-Fi 6".into(),
                    if_type: 71,
                    oper_up: true,
                    tunnel_type: 0,
                    addresses: vec![(addr.parse().unwrap(), 24)],
                }])
            }),
            tun_name: "nextfo".into(),
            only_if_index: Some(3),
        };
        assert_eq!(det.detect().unwrap(), vec![(ip("192.168.50.0"), 24)]);
        assert_eq!(det.detect().unwrap(), vec![(ip("10.1.2.0"), 24)]);
        let mut gone = AdapterDetector {
            enumerate: Box::new(|| Ok(vec![])),
            tun_name: "nextfo".into(),
            only_if_index: Some(3),
        };
        assert!(gone.detect().unwrap().is_empty());
        let mut broken = AdapterDetector {
            enumerate: Box::new(|| Err("query failed".into())),
            tun_name: "nextfo".into(),
            only_if_index: Some(3),
        };
        assert!(broken.detect().is_err());
    }

    // ---------- S-7: transient refresh failures keep the session ----------

    #[test]
    fn transient_refresh_failures_retry_then_invalidate_after_the_bound() {
        use RefreshDisposition::{InvalidateSession, RetryKeepingSession};
        for kind in [
            RefreshFailureKind::SnapshotUnavailable,
            RefreshFailureKind::SourceUnavailable,
            RefreshFailureKind::Plan(PlanError::PolicyMismatch),
        ] {
            for n in 1..=MAX_TRANSIENT_REFRESH_FAILURES {
                assert_eq!(classify_refresh_failure(kind, n), RetryKeepingSession);
            }
            assert_eq!(
                classify_refresh_failure(kind, MAX_TRANSIENT_REFRESH_FAILURES + 1),
                InvalidateSession,
                "a permanent change must not be retried forever: {kind:?}"
            );
        }
    }

    #[test]
    fn tun_presence_requires_the_named_adapter_up_and_misses_are_bounded() {
        use nextfo_netwatch::AdapterInfo;
        let a = |name: &str, up: bool| AdapterInfo {
            if_index: 20,
            friendly_name: name.into(),
            description: "fixture".into(),
            if_type: 53,
            oper_up: up,
            tunnel_type: 0,
            addresses: Vec::new(),
        };
        assert!(tun_adapter_present(&[a("NEXTFO", true)], "nextfo"));
        assert!(!tun_adapter_present(&[a("nextfo", false)], "nextfo"));
        assert!(!tun_adapter_present(&[a("Ethernet", true)], "nextfo"));
        assert!(!tun_adapter_present(&[], "nextfo"));
        for n in 1..=MAX_TUN_PRESENCE_MISSES {
            assert!(!tun_presence_miss_is_fatal(n));
        }
        assert!(tun_presence_miss_is_fatal(MAX_TUN_PRESENCE_MISSES + 1));
    }

    #[test]
    fn observed_plan_mismatch_invalidates_at_once() {
        for kind in [
            RefreshFailureKind::Plan(PlanError::Stale),
            RefreshFailureKind::Plan(PlanError::SourcesChanged),
            RefreshFailureKind::Plan(PlanError::EgressChanged),
            RefreshFailureKind::Plan(PlanError::NoPhysicalEgress),
            RefreshFailureKind::Plan(PlanError::Unsupported),
            RefreshFailureKind::Plan(PlanError::Ipv6OnlyFirstHop),
            RefreshFailureKind::MissingTicket,
        ] {
            assert_eq!(
                classify_refresh_failure(kind, 1),
                RefreshDisposition::InvalidateSession,
                "{kind:?}"
            );
        }
    }
}
