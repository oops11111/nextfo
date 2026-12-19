//! Explicit ticks only. Status/snapshot reads cannot trigger a probe or reconnect.
//! No detached task, persisted token, direct fallback or WFP unlock.
use super::*;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Window {
    last: Option<Instant>,
    failures: u8,
    tried: Vec<String>,
    retrying: bool,
}

fn refused() -> ProtocolError {
    ProtocolError::new(
        ErrorCode::Failed,
        "automatic front check paused; verify session and selection",
    )
}

fn reply(state: FrontHealth, front_ref: String) -> Response {
    Response::FrontWatch { state, front_ref }
}

impl<G: GuardBackend, S: SessionBackend> ServiceCore<G, S> {
    /// The worker owns cleanup even when the UI closes. Retain the opt-in
    /// watch's handoff, but never start another front on a timer alone.
    #[cfg(any(windows, test))]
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
                    kind: d::FailureKind::Exited
                })
            )
        {
            return;
        }

        // observe_owner already invalidated the old generation. A failed
        // restore is left to an explicit owner/admin retry.
        if self.session.disconnect().is_err() || self.session.cleanup_pending() {
            self.note_diagnostic_failure(d::FailureStage::Restore, d::FailureKind::Failed);
        } else {
            self.state = SessionState::Idle;
            self.unlock_on_exit = false;
            self.watch.retrying = self
                .last_params
                .as_ref()
                .is_some_and(|p| p.front_ref.is_some() && !p.unlock_on_exit);
            self.watch.last = None;
        }
        self.bump();
    }

    fn watch_blocking(&mut self) -> Result<(), ProtocolError> {
        if self.guard.status().is_ok_and(|g| g.blocking_shape()) {
            Ok(())
        } else {
            Err(refused())
        }
    }

    pub(super) fn watch_front(
        &mut self,
        caller: Option<&CallerIdentity>,
        front_ref: String,
        stamp: d::SnapshotStamp,
        now: Instant,
    ) -> Result<Response, ProtocolError> {
        authorize(Op::Check, caller)?;
        authorize(
            Op::Connect {
                unlock_on_exit: false,
            },
            caller,
        )?;
        authorize(
            Op::Disconnect {
                unlock_effect: false,
            },
            caller,
        )?;
        if !matches!((&self.session_owner,caller),(SessionOwner::Known(owner),Some(c)) if *owner==c.sid)
            || self.diagnostic_stamp().as_ref() != Some(&stamp)
            || self.unlock_on_exit
            || self.connecting
        {
            return Err(refused());
        }
        let mut params = self.last_params.clone().ok_or_else(refused)?;
        if !params.imported_landing
            || !params.stored_subscription
            || params.unlock_on_exit
            || params.front_ref.as_deref() != Some(&front_ref)
            || params.front_id.is_some()
            || params.front_name.is_some()
            || params.sub_file.is_some()
            || params.clash_bin.is_some()
            || params.wintun_dll.is_some()
            || !params.exit_file.is_empty()
            || front_ref.is_empty()
        {
            return Err(refused());
        }
        let retrying = self.watch.retrying
            && self.state == SessionState::Idle
            && !self.session.cleanup_pending();
        if !retrying && self.state != SessionState::Connected {
            return Err(refused());
        }
        let (obs, belongs) = self.observe_owner();
        if !belongs
            || obs.stamp.as_ref() != Some(&stamp)
            || self.diagnostic_stamp().as_ref() != Some(&stamp)
        {
            return Err(refused());
        }
        let exited = self.session.cleanup_pending()
            && obs.process == d::ProcessObservation::Exited
            && matches!(
                self.diagnostic_failure,
                Some(d::DiagnosticFailure {
                    stage: d::FailureStage::DataPlane,
                    kind: d::FailureKind::Exited
                })
            );
        if !(exited
            || (retrying && obs.process == d::ProcessObservation::NotStarted)
            || (!self.session.cleanup_pending()
                && self.state == SessionState::Connected
                && obs.process == d::ProcessObservation::Running))
        {
            return Err(refused());
        }
        self.watch_blocking()?;
        if let Some(last) = self.watch.last {
            let elapsed = now.saturating_duration_since(last);
            if !exited && elapsed < Duration::from_secs(30) {
                return Ok(reply(FrontHealth::Waiting, front_ref));
            }
            if elapsed > Duration::from_secs(100) {
                self.watch.failures = 0;
            }
        }
        if !self.session.watch_sources_current(caller) {
            return Err(refused());
        }
        self.watch.last = Some(now);
        if !exited && !retrying {
            self.watch_blocking()?;
            let (result, _) = self.session.egress_probe();
            let (after, current) = self.observe_owner();
            if !current
                || after.stamp.as_ref() != Some(&stamp)
                || after.process != d::ProcessObservation::Running
                || self.diagnostic_stamp().as_ref() != Some(&stamp)
                || self.session.cleanup_pending()
            {
                return Err(refused());
            }
            self.watch_blocking()?;
            match result {
                EgressCheck::MatchesLanding => {
                    self.watch.failures = 0;
                    self.watch.tried.clear();
                    return Ok(reply(FrontHealth::Healthy, front_ref));
                }
                EgressCheck::Failed => {
                    self.watch.failures = self.watch.failures.saturating_add(1);
                    if self.watch.failures < 3 {
                        return Ok(reply(FrontHealth::Suspect, front_ref));
                    }
                }
                _ => {
                    self.watch.failures = 0;
                    return Ok(reply(FrontHealth::Unknown, front_ref));
                }
            }
        }
        // Use only the same local subscription. Never fetch to find more candidates.
        let list = self
            .session
            .list_fronts(caller)
            .map_err(|_| refused())?
            .fronts;
        let pos = list
            .iter()
            .position(|f| f.id == front_ref)
            .ok_or_else(refused)?;
        let next = list
            .iter()
            .cycle()
            .skip(pos + 1)
            .take(list.len() - 1)
            .find(|f| f.id != front_ref && !self.watch.tried.contains(&f.id))
            .map(|f| f.id.clone());
        if !self.session.watch_sources_current(caller) {
            return Err(refused());
        }
        self.watch_blocking()?;
        self.watch.retrying = false;
        if !retrying {
            if !self.advance_diagnostics() {
                return Err(refused());
            }
            if self.session.disconnect().is_err() || self.session.cleanup_pending() {
                self.note_diagnostic_failure(d::FailureStage::Restore, d::FailureKind::Failed);
                self.block_reason = Some(BlockReason::ConnectFailed);
                self.bump();
                return Err(refused());
            }
            self.state = SessionState::Idle;
            self.block_reason = Some(BlockReason::ConnectFailed);
            self.bump();
        }
        self.watch_blocking()?;
        let Some(next) = next else {
            self.session_owner = SessionOwner::None;
            self.watch = Window::default();
            return Ok(reply(FrontHealth::Exhausted, front_ref));
        };
        self.watch.tried.push(front_ref);
        self.watch.failures = 0;
        params.front_ref = Some(next.clone());
        let started = self.start_session(params, caller, true);
        self.watch_blocking()?;
        if started.is_err() {
            if self.session.cleanup_pending()
                || self.generation_exhausted
                || !self.session.watch_sources_current(caller)
            {
                return Err(refused());
            }
            self.watch.retrying = true;
            return Ok(reply(FrontHealth::Trying, next));
        }
        Ok(reply(FrontHealth::Switched, next))
    }
}
