//! Debounce for network-change / resume events (platform-independent).
//!
//! Interface, address and power-resume notifications arrive in bursts (a
//! Wi-Fi reconnect fires several of each). The debouncer fires once the
//! events have been quiet for `quiet_ms`, or at the latest `max_delay_ms`
//! after the first event of a burst, so a flapping link cannot postpone the
//! re-detect forever. Time is a caller-supplied millisecond clock so tests
//! use a fake clock.

/// Default quiet period.
pub const DEFAULT_QUIET_MS: u64 = 2_000;
/// Default upper bound from the first event of a burst.
pub const DEFAULT_MAX_DELAY_MS: u64 = 10_000;

/// Burst-coalescing state machine: `Idle` or `Pending { first, last }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Debouncer {
    quiet_ms: u64,
    max_delay_ms: u64,
    pending: Option<(u64, u64)>,
}

impl Default for Debouncer {
    fn default() -> Self {
        Self::new(DEFAULT_QUIET_MS, DEFAULT_MAX_DELAY_MS)
    }
}

impl Debouncer {
    /// New idle debouncer. `max_delay_ms` is raised to at least `quiet_ms`.
    pub fn new(quiet_ms: u64, max_delay_ms: u64) -> Self {
        Self {
            quiet_ms,
            max_delay_ms: max_delay_ms.max(quiet_ms),
            pending: None,
        }
    }

    /// Records an event at `now_ms`.
    pub fn event(&mut self, now_ms: u64) {
        self.pending = Some(match self.pending {
            None => (now_ms, now_ms),
            Some((first, last)) => (first, last.max(now_ms)),
        });
    }

    /// Whether an event is waiting.
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// When the pending burst becomes due, if any.
    pub fn deadline(&self) -> Option<u64> {
        self.pending.map(|(first, last)| {
            (last.saturating_add(self.quiet_ms)).min(first.saturating_add(self.max_delay_ms))
        })
    }

    /// Returns `true` exactly once per burst, when it is due, and goes idle.
    pub fn fire_if_due(&mut self, now_ms: u64) -> bool {
        match self.deadline() {
            Some(d) if now_ms >= d => {
                self.pending = None;
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_never_fires() {
        let mut d = Debouncer::new(100, 1000);
        assert!(!d.fire_if_due(0));
        assert!(!d.fire_if_due(u64::MAX));
        assert_eq!(d.deadline(), None);
    }

    #[test]
    fn single_event_fires_after_quiet_period_once() {
        let mut d = Debouncer::new(100, 1000);
        d.event(50);
        assert!(!d.fire_if_due(149));
        assert!(d.fire_if_due(150));
        assert!(!d.fire_if_due(151));
        assert!(!d.is_pending());
    }

    #[test]
    fn burst_is_coalesced_into_one_fire() {
        let mut d = Debouncer::new(100, 1000);
        let mut fires = 0;
        for t in (0..500).step_by(10) {
            d.event(t);
            if d.fire_if_due(t) {
                fires += 1;
            }
        }
        assert_eq!(fires, 0);
        assert_eq!(d.deadline(), Some(590));
        assert!(d.fire_if_due(590));
    }

    #[test]
    fn flapping_link_is_bounded_by_max_delay() {
        let mut d = Debouncer::new(100, 1000);
        let mut fired_at = None;
        for t in (0..5000).step_by(50) {
            if d.fire_if_due(t) {
                fired_at = Some(t);
                break;
            }
            d.event(t);
        }
        assert_eq!(fired_at, Some(1000));
    }

    #[test]
    fn new_burst_after_fire_starts_fresh() {
        let mut d = Debouncer::new(100, 1000);
        d.event(0);
        assert!(d.fire_if_due(100));
        d.event(5000);
        assert_eq!(d.deadline(), Some(5100));
    }

    #[test]
    fn max_delay_not_below_quiet() {
        let mut d = Debouncer::new(500, 10);
        d.event(0);
        assert_eq!(d.deadline(), Some(500));
    }
}
