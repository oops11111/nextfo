//! Real guard backend: `nextfo-guard` status / cleanup.

use crate::core::{GuardBackend, UnlockSummary};
use crate::protocol::GuardSummary;

/// Wraps `nextfo_guard::status` / `nextfo_guard::cleanup`.
#[derive(Debug, Default, Clone, Copy)]
pub struct RealGuard;

impl GuardBackend for RealGuard {
    fn status(&mut self) -> Result<GuardSummary, String> {
        crate::service_timing::guard(|| {
            #[cfg(feature = "private-native-status-timing")]
            let result = crate::service_timing::read_guard(
                nextfo_guard::status,
                nextfo_guard::private_native_status_timing::status_once,
            );
            #[cfg(not(feature = "private-native-status-timing"))]
            let result = nextfo_guard::status();
            crate::service_timing::observe_native(&result);
            result
                .map_err(|e| e.to_string())
                .and_then(|s| GuardSummary::try_from(&s).map_err(str::to_owned))
        })
    }

    fn unlock(&mut self) -> Result<UnlockSummary, String> {
        nextfo_guard::cleanup()
            .map(|r| UnlockSummary {
                filters_deleted: r.filters_deleted,
                was_noop: r.was_noop(),
            })
            .map_err(|e| e.to_string())
    }
}
