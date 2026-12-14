//! Fail-closed LAN re-apply after a network change (platform-independent).
//!
//! On a debounced change the LAN is re-detected and the *whole* policy is
//! re-applied through [`PolicyApplier::apply_policy`], which must be a single
//! transaction (the real one is `nextfo_guard::apply`, whose re-apply path
//! aborts and keeps the previous filters: `GuardError::KeptPrevious`).
//!
//! Invariants (tested with fakes):
//! - only `lan` changes; the first hop and TUN LUID are copied unchanged;
//! - on detect / policy / apply failure the previous policy stays installed
//!   and the remembered input is unchanged ([`ReapplyOutcome::KeptPrevious`]);
//! - nothing here can unlock: [`PolicyApplier`] has no cleanup method.

use std::net::IpAddr;

use nextfo_guard::{build_policy, GuardInput, GuardPolicy, Prefix};

use crate::debounce::Debouncer;
use crate::lan::select_lan_prefixes;

/// Re-detects the physical NIC subnets.
pub trait LanDetector {
    /// Current subnets (unfiltered; the whitelist is applied afterwards).
    fn detect(&mut self) -> Result<Vec<(IpAddr, u8)>, String>;
}

/// Installs a policy in one transaction. On `Err` the previous policy must
/// still be installed.
pub trait PolicyApplier {
    /// Applies `policy`.
    fn apply_policy(&mut self, policy: &GuardPolicy) -> Result<(), String>;
}

/// Result of [`LanReapplier::poll`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReapplyOutcome {
    /// No debounced change due yet.
    NotDue,
    /// LAN unchanged; nothing applied.
    Unchanged,
    /// New LAN applied in one transaction.
    Applied {
        /// The LAN now in force.
        lan: Vec<Prefix>,
    },
    /// Re-detect or re-apply failed; the previous policy is still in force.
    KeptPrevious {
        /// Why (no addresses or host names).
        reason: String,
    },
}

/// Holds the input of the policy in force and re-applies on change.
#[derive(Debug, Clone)]
pub struct LanReapplier {
    input: GuardInput,
    debouncer: Debouncer,
}

impl LanReapplier {
    /// `input` is the input of the policy currently installed.
    pub fn new(input: GuardInput, debouncer: Debouncer) -> Self {
        Self { input, debouncer }
    }

    /// The input of the policy in force.
    pub fn current(&self) -> &GuardInput {
        &self.input
    }

    /// Records a network-change / resume event.
    pub fn on_event(&mut self, now_ms: u64) {
        self.debouncer.event(now_ms);
    }

    /// Next time [`poll`](Self::poll) can do something.
    pub fn deadline(&self) -> Option<u64> {
        self.debouncer.deadline()
    }

    /// Consume a due event before any fallible preflight work. An error
    /// must wait for a new event rather than spinning on an expired timer.
    pub fn take_due(&mut self, now_ms: u64) -> bool {
        self.debouncer.fire_if_due(now_ms)
    }

    /// If a debounced change is due, re-detects and re-applies.
    pub fn poll(
        &mut self,
        now_ms: u64,
        detector: &mut dyn LanDetector,
        applier: &mut dyn PolicyApplier,
    ) -> ReapplyOutcome {
        if !self.take_due(now_ms) {
            return ReapplyOutcome::NotDue;
        }
        self.reapply_now(detector, applier)
    }

    /// Re-detects and re-applies immediately (no debounce).
    pub fn reapply_now(
        &mut self,
        detector: &mut dyn LanDetector,
        applier: &mut dyn PolicyApplier,
    ) -> ReapplyOutcome {
        let subnets = match detector.detect() {
            Ok(s) => s,
            Err(e) => {
                return ReapplyOutcome::KeptPrevious {
                    reason: format!("LAN re-detect failed: {e}"),
                }
            }
        };
        let lan = select_lan_prefixes(&subnets).accepted;
        if lan == self.input.lan {
            return ReapplyOutcome::Unchanged;
        }
        let next = GuardInput {
            lan: lan.clone(),
            ..self.input.clone()
        };
        let policy = match build_policy(&next) {
            Ok(p) => p,
            Err(e) => {
                return ReapplyOutcome::KeptPrevious {
                    reason: format!("policy rejected: {e}"),
                }
            }
        };
        match applier.apply_policy(&policy) {
            Ok(()) => {
                self.input = next;
                ReapplyOutcome::Applied { lan }
            }
            Err(e) => ReapplyOutcome::KeptPrevious {
                reason: format!("re-apply failed, previous policy kept: {e}"),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nextfo_guard::{FirstHopInput, HopRole, Transport, TunPermit};

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn input(lan: &[&str]) -> GuardInput {
        GuardInput {
            first_hop: FirstHopInput {
                role: HopRole::Landing,
                host: "203.0.113.10".into(),
                resolved: vec![],
                port: 443,
                transport: Transport::Tcp,
            },
            tun_luid: Some(0x1234),
            lan: lan.iter().map(|s| s.parse().unwrap()).collect(),
            extra_lan: vec![],
        }
    }

    struct Det(Vec<Result<Vec<(IpAddr, u8)>, String>>);
    impl LanDetector for Det {
        fn detect(&mut self) -> Result<Vec<(IpAddr, u8)>, String> {
            self.0.remove(0)
        }
    }

    #[derive(Default)]
    struct App {
        fail: bool,
        applied: Vec<GuardPolicy>,
    }
    impl PolicyApplier for App {
        fn apply_policy(&mut self, policy: &GuardPolicy) -> Result<(), String> {
            if self.fail {
                return Err("transaction aborted".into());
            }
            self.applied.push(policy.clone());
            Ok(())
        }
    }

    #[test]
    fn nothing_happens_before_debounce_is_due() {
        let mut r = LanReapplier::new(input(&["192.168.50.0/24"]), Debouncer::new(100, 1000));
        let mut d = Det(vec![]);
        let mut a = App::default();
        assert_eq!(r.poll(0, &mut d, &mut a), ReapplyOutcome::NotDue);
        r.on_event(10);
        r.on_event(20);
        assert_eq!(r.poll(119, &mut d, &mut a), ReapplyOutcome::NotDue);
        assert!(a.applied.is_empty());
    }

    #[test]
    fn changed_lan_is_applied_once_with_first_hop_and_tun_unchanged() {
        let before = input(&["192.168.50.0/24"]);
        let expected_hop = build_policy(&before).unwrap();
        let mut r = LanReapplier::new(before, Debouncer::new(100, 1000));
        let mut d = Det(vec![Ok(vec![
            (ip("10.1.2.3"), 24),
            (ip("203.0.113.9"), 24),
        ])]);
        let mut a = App::default();
        r.on_event(0);
        r.on_event(50);
        let out = r.poll(150, &mut d, &mut a);
        assert_eq!(
            out,
            ReapplyOutcome::Applied {
                lan: vec!["10.1.2.0/24".parse().unwrap()]
            }
        );
        assert_eq!(a.applied.len(), 1);
        let p = &a.applied[0];
        assert_eq!(p.first_hop_addrs, expected_hop.first_hop_addrs);
        assert_eq!(p.port, expected_hop.port);
        assert_eq!(p.transport, expected_hop.transport);
        assert_eq!(p.role, expected_hop.role);
        assert_eq!(p.tun, TunPermit::Luid(0x1234));
        assert_eq!(r.current().lan, p.lan);
        assert_eq!(r.current().first_hop, input(&[]).first_hop);
        // Burst consumed: no second apply.
        assert_eq!(r.poll(10_000, &mut d, &mut a), ReapplyOutcome::NotDue);
    }

    #[test]
    fn unchanged_lan_applies_nothing() {
        let mut r = LanReapplier::new(input(&["192.168.50.0/24"]), Debouncer::new(100, 1000));
        let mut d = Det(vec![Ok(vec![(ip("192.168.50.7"), 24)])]);
        let mut a = App::default();
        r.on_event(0);
        assert_eq!(r.poll(100, &mut d, &mut a), ReapplyOutcome::Unchanged);
        assert!(a.applied.is_empty());
    }

    #[test]
    fn apply_failure_keeps_previous_and_never_unlocks() {
        let before = input(&["192.168.50.0/24"]);
        let mut r = LanReapplier::new(before.clone(), Debouncer::new(100, 1000));
        let mut d = Det(vec![Ok(vec![(ip("10.1.2.3"), 24)])]);
        let mut a = App {
            fail: true,
            ..Default::default()
        };
        r.on_event(0);
        let out = r.poll(100, &mut d, &mut a);
        assert!(
            matches!(out, ReapplyOutcome::KeptPrevious { .. }),
            "{out:?}"
        );
        assert_eq!(r.current(), &before);
        assert!(a.applied.is_empty());
    }

    #[test]
    fn detect_failure_keeps_previous() {
        let before = input(&["192.168.50.0/24"]);
        let mut r = LanReapplier::new(before.clone(), Debouncer::new(100, 1000));
        let mut d = Det(vec![Err("adapter query failed".into())]);
        let mut a = App::default();
        r.on_event(0);
        let out = r.poll(100, &mut d, &mut a);
        assert!(
            matches!(out, ReapplyOutcome::KeptPrevious { ref reason } if reason.contains("re-detect"))
        );
        assert_eq!(r.current(), &before);
        assert!(a.applied.is_empty());
    }

    #[test]
    fn losing_the_lan_shrinks_the_exception_never_widens() {
        let mut r = LanReapplier::new(input(&["192.168.50.0/24"]), Debouncer::new(100, 1000));
        let mut d = Det(vec![Ok(vec![(ip("10.0.0.1"), 8), (ip("203.0.113.1"), 24)])]);
        let mut a = App::default();
        r.on_event(0);
        assert_eq!(
            r.poll(100, &mut d, &mut a),
            ReapplyOutcome::Applied { lan: vec![] }
        );
        assert!(a.applied[0].lan.is_empty());
        assert_eq!(a.applied[0].tun, TunPermit::Luid(0x1234));
    }

    #[test]
    fn reasons_carry_no_addresses() {
        let mut r = LanReapplier::new(input(&["192.168.50.0/24"]), Debouncer::new(100, 1000));
        let mut d = Det(vec![Ok(vec![(ip("10.1.2.3"), 24)])]);
        let mut a = App {
            fail: true,
            ..Default::default()
        };
        r.on_event(0);
        let ReapplyOutcome::KeptPrevious { reason } = r.poll(100, &mut d, &mut a) else {
            panic!()
        };
        assert!(!reason.contains("203.0.113") && !reason.contains("10.1.2"));
    }
}
