//! One explicit selection, one operation. The service core remains serialized
//! from authorization through final guard, process and source verification.
use super::*;
use crate::protocol::{
    front_quality::QualityFrontRef, FrontCheckPath, FrontCheckResult as Outcome,
};
use std::time::{Duration, Instant};

const PORT_COOLDOWN: Duration = Duration::from_secs(3);

impl<G: GuardBackend, S: SessionBackend> ServiceCore<G, S> {
    pub(super) fn check_front(
        &mut self,
        caller: Option<&CallerIdentity>,
        front_ref: String,
        path: FrontCheckPath,
        now: Instant,
    ) -> Outcome {
        self.measured_check(
            caller,
            QualityFrontRef::try_from(front_ref)
                .ok()
                .map(PortTarget::Front),
            path,
            now,
            &mut None,
        )
    }
    pub(super) fn measured_check(
        &mut self,
        caller: Option<&CallerIdentity>,
        target: Option<PortTarget>,
        path: FrontCheckPath,
        now: Instant,
        ms: &mut Option<u32>,
    ) -> Outcome {
        let Some(user) = caller.filter(|user| {
            user.is_interactive && crate::service_session::store_dir_name(&user.sid).is_some()
        }) else {
            return Outcome::Unavailable;
        };
        let Some(id) = target else {
            return Outcome::Unavailable;
        };
        if self.session.cleanup_pending() || self.connecting {
            return Outcome::Unavailable;
        }
        match path {
            FrontCheckPath::Port => {
                if self.state != SessionState::Idle
                    || self.session_owner != SessionOwner::None
                    || !self.guard.status().is_ok_and(|g| g.is_clean())
                {
                    return Outcome::Unavailable;
                }
                if self
                    .last_port_check
                    .is_some_and(|last| now.saturating_duration_since(last) < PORT_COOLDOWN)
                {
                    return Outcome::Busy;
                }
                self.last_port_check = Some(now);
                let result = self.session.check_front_port(
                    user,
                    &id,
                    &mut || self.guard.status().is_ok_and(|g| g.is_clean()),
                    ms,
                );
                if self.session.cleanup_pending()
                    || !self.guard.status().is_ok_and(|g| g.is_clean())
                {
                    return Outcome::Unavailable;
                }
                result
            }
            FrontCheckPath::Protected { stamp } => {
                let PortTarget::Front(id) = id else {
                    return Outcome::Unavailable;
                };
                if self.state != SessionState::Connected
                    || !matches!(&self.session_owner, SessionOwner::Known(sid) if sid == &user.sid)
                    || self
                        .last_params
                        .as_ref()
                        .and_then(|p| p.front_ref.as_deref())
                        != Some(id.as_str())
                    || self.diagnostic_stamp().as_ref() != Some(&stamp)
                {
                    return Outcome::NotActive;
                }
                if !self.check_active_front(user, &stamp) {
                    return Outcome::Unavailable;
                }
                let (egress, _, elapsed) = self.timed_egress_probe(caller);
                if !self.check_active_front(user, &stamp) {
                    return Outcome::Unavailable;
                }
                self.remember_front(caller, egress, elapsed);
                Outcome::Protected { egress }
            }
        }
    }

    fn check_active_front(&mut self, user: &CallerIdentity, stamp: &d::SnapshotStamp) -> bool {
        let (obs, belongs) = self.observe_owner();
        self.effective_session() == SessionState::Connected
            && self.session.first_hop_check(true) == FirstHopCheck::Pinned
            && self.check_front_stamp(Some(user), &obs, belongs).as_ref() == Some(stamp)
            && self
                .guard
                .status()
                .is_ok_and(|guard| guard.blocking_shape())
    }
}
