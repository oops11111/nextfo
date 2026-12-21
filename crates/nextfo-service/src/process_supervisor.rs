//! Recovery belongs to the service regardless of UI presence, front
//! selection or how an observation was triggered. No external notification
//! can identify a process or grant authority to reconnect or unlock.
use super::*;

impl<G: GuardBackend, S: SessionBackend> ServiceCore<G, S> {
    /// The worker owns cleanup even when the UI closes. Retain the opt-in
    /// watch's handoff, but never start another front on a timer alone.
    pub(crate) fn reap_exited_child(&mut self) {
        if self.state != SessionState::Connected {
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
