//! Absolute operation budgets. Cleanup deliberately does not inherit cancellation.
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Setup includes all helpers, not a fresh budget per command.
pub const SETUP_BUDGET: Duration = Duration::from_secs(120);
/// One recovery attempt; subsequent explicit recovery gets a fresh budget.
pub const CLEANUP_BUDGET: Duration = Duration::from_secs(30);
pub const HELPER_BUDGET: Duration = Duration::from_secs(10);
/// One explicit check shares this budget across HTTP and comparison DNS.
pub const PROBE_BUDGET: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct OperationContext {
    deadline: Instant,
    cancelled: Arc<dyn Fn() -> bool + Send + Sync>,
    cleanup: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationFailure {
    Cancelled,
    Deadline,
}

impl OperationContext {
    pub fn setup(cancelled: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        Self::with_budget(SETUP_BUDGET, cancelled)
    }
    pub fn with_budget(budget: Duration, cancelled: Arc<dyn Fn() -> bool + Send + Sync>) -> Self {
        Self {
            deadline: Instant::now() + budget,
            cancelled,
            cleanup: false,
        }
    }
    pub fn cleanup() -> Self {
        Self {
            deadline: Instant::now() + CLEANUP_BUDGET,
            cancelled: Arc::new(|| false),
            cleanup: true,
        }
    }
    pub fn is_cleanup(&self) -> bool {
        self.cleanup
    }
    pub fn deadline(&self) -> Instant {
        self.deadline
    }
    pub fn remaining(&self) -> Result<Duration, OperationFailure> {
        self.remaining_at(Instant::now())
    }
    pub fn remaining_at(&self, now: Instant) -> Result<Duration, OperationFailure> {
        if (self.cancelled)() {
            return Err(OperationFailure::Cancelled);
        }
        self.deadline
            .checked_duration_since(now)
            .filter(|d| !d.is_zero())
            .ok_or(OperationFailure::Deadline)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clones_share_absolute_deadline_and_cleanup_ignores_setup_cancel() {
        let op = OperationContext::with_budget(Duration::from_secs(1), Arc::new(|| false));
        let later = Instant::now() + Duration::from_secs(2);
        assert_eq!(
            op.clone().remaining_at(later),
            Err(OperationFailure::Deadline)
        );
        assert_eq!(
            OperationContext::setup(Arc::new(|| true)).remaining(),
            Err(OperationFailure::Cancelled)
        );
        assert!(OperationContext::cleanup().remaining().is_ok());
    }
}
