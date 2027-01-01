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
    switched: Option<Instant>,
}

impl Window {
    #[cfg(any(windows, test))]
    pub(super) fn after_exit(&mut self, params: Option<&ConnectParams>) {
        self.retrying = params.is_some_and(|p| p.front_ref.is_some() && !p.unlock_on_exit);
        self.last = None;
    }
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
        self.watch_limited(caller, front_ref, stamp, now, None)
    }
    pub(super) fn watch_limited(
        &mut self,
        caller: Option<&CallerIdentity>,
        front_ref: String,
        stamp: d::SnapshotStamp,
        now: Instant,
        group: Option<&[String]>,
    ) -> Result<Response, ProtocolError> {
        if group.is_some_and(|g| {
            g.len() > crate::protocol::MAX_FRONTS_LISTED || !g.contains(&front_ref)
        }) {
            return Err(refused());
        }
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
        let mut slow = false;
        if !exited && !retrying {
            self.watch_blocking()?;
            let (result, _, elapsed) = self.timed_egress_probe(caller);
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
            if !self.session.watch_sources_current(caller) {
                return Err(refused());
            }
            self.remember_front(caller, result, elapsed);
            match result {
                EgressCheck::MatchesLanding
                    if group.is_some()
                        && elapsed > Duration::from_millis(200)
                        && self.watch.switched.is_none_or(|t| {
                            now.saturating_duration_since(t) >= Duration::from_secs(300)
                        }) =>
                {
                    self.watch.failures = self.watch.failures.saturating_add(1);
                    if self.watch.failures < 3 {
                        return Ok(reply(FrontHealth::Suspect, front_ref));
                    }
                    slow = true;
                }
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
        let next = {
            let ranking =
                self.fronts
                    .ranking(caller, self.session.watch_revision(), Instant::now());
            list.iter()
                .cycle()
                .skip(pos + 1)
                .take(list.len() - 1)
                .filter(|f| f.id != front_ref && !self.watch.tried.contains(&f.id))
                .filter(|f| group.is_none_or(|g| g.contains(&f.id)))
                .filter_map(|f| {
                    let rank = ranking(&f.id)?;
                    let pos = group
                        .and_then(|g| g.iter().position(|id| id == &f.id))
                        .unwrap_or(0);
                    if slow
                        && !group.is_some_and(|g| {
                            g.iter()
                                .take_while(|id| **id != front_ref)
                                .any(|id| id == &f.id)
                        })
                    {
                        return None;
                    }
                    Some(((rank, pos), &f.id))
                })
                .min_by_key(|(rank, _)| *rank)
                .map(|(_, id)| id.clone())
        };
        if !self.session.watch_sources_current(caller) {
            return Err(refused());
        }
        self.watch_blocking()?;
        if slow && next.is_none() {
            return Ok(reply(FrontHealth::Suspect, front_ref));
        }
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
        self.watch.switched = Some(now);
        Ok(reply(FrontHealth::Switched, next))
    }
}
