//! Recovery belongs to the service regardless of UI presence, front
//! selection or how an observation was triggered. No external notification
//! can identify a process or grant authority to reconnect or unlock.
use super::*;

impl<G: GuardBackend, S: SessionBackend> ServiceCore<G, S> {
    // The retained backend owns the exact journal and pins. Each retry
    // gets a fresh cleanup budget, never an unlock or a new connection.
    pub(crate) fn retry_supervised_restore(&mut self, now: std::time::Instant) -> bool {
        let Some((due, left)) = self.restore_retry else {
            return false;
        };
        if self.state != SessionState::Connected || !self.session.cleanup_pending() {
            self.restore_retry = None;
            return false;
        }
        if now < due {
            return true;
        }
        self.restore_retry = None;
        if self.session.disconnect().is_ok() && !self.session.cleanup_pending() {
            self.state = SessionState::Idle;
            self.unlock_on_exit = false;
            self.advance_diagnostics();
        } else if left > 1 && self.session.cleanup_pending() {
            self.restore_retry = Some((
                std::time::Instant::now() + std::time::Duration::from_secs(5),
                left - 1,
            ));
        } else {
            self.note_diagnostic_failure(d::FailureStage::Restore, d::FailureKind::Failed);
        }
        self.bump();
        true
    }
    /// The worker owns cleanup even when the UI closes. Retain the opt-in
    /// watch's handoff, but never start another front on a timer alone.
    pub(crate) fn reap_exited_child(&mut self) {
        if self.state != SessionState::Connected {
            return;
        }
        if self.retry_supervised_restore(std::time::Instant::now()) {
            return;
        }
        let (obs, current) = self.observe_owner();
        if !current
            || obs.process != d::ProcessObservation::Exited
            || !self.session.cleanup_pending()
            || !matches!(
                self.diagnostic_failure,
                Some(d::DiagnosticFailure {
                    stage: d::FailureStage::DataPlane,
                    kind: d::FailureKind::Exited | d::FailureKind::Unknown
                })
            )
        {
            return;
        }

        // An earlier Unknown invalidated the session but was not proof of
        // death. Only a fresh Exited for this owner can promote it.
        self.note_diagnostic_failure(d::FailureStage::DataPlane, d::FailureKind::Exited);
        // observe_owner already invalidated the old generation. A failed
        // restore is left to an explicit owner/admin retry.
        if self.session.disconnect().is_err() || self.session.cleanup_pending() {
            self.note_diagnostic_failure(d::FailureStage::Restore, d::FailureKind::Failed);
        } else {
            self.state = SessionState::Idle;
            self.unlock_on_exit = false;
            self.watch.after_exit(self.last_params.as_ref());
        }
        self.bump();
    }
}
