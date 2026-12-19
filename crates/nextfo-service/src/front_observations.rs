//! Ephemeral history of existing protected checks. Duration covers the entire
//! egress probe. It is not a path witness or a measurement of a single hop.
use super::*;
use crate::protocol::{
    front_quality::QualityFrontRef, FrontBand, FrontObservation, MAX_FRONTS_LISTED,
};
use std::time::{Duration, Instant};

const LIFETIME: Duration = Duration::from_secs(crate::protocol::MAX_FRONT_OBSERVATION_SECS as u64);

fn classify(result: EgressCheck, elapsed: Duration) -> Option<FrontBand> {
    match result {
        EgressCheck::MatchesLanding if elapsed <= Duration::from_millis(250) => {
            Some(FrontBand::Fast)
        }
        EgressCheck::MatchesLanding if elapsed <= Duration::from_millis(600) => {
            Some(FrontBand::Normal)
        }
        EgressCheck::MatchesLanding => Some(FrontBand::Slow),
        EgressCheck::Failed => Some(FrontBand::Failed),
        _ => None,
    }
}

struct Sample {
    id: String,
    band: FrontBand,
    recorded: Instant,
}

impl Sample {
    fn remaining(&self, now: Instant) -> Option<u16> {
        let age = now.checked_duration_since(self.recorded)?;
        let secs = LIFETIME.checked_sub(age)?.as_secs();
        (secs > 0).then_some(secs as u16)
    }
}

// One bounded bucket. Never merge samples across callers, landing changes
// or even subscriptions whose short public revision happens to collide.
#[derive(Default)]
pub(super) struct History {
    scope: Option<(String, SourceRevision)>,
    samples: Vec<Sample>,
}

impl History {
    fn revision(&self, caller: Option<&CallerIdentity>) -> Option<&SourceRevision> {
        let (owner, revision) = self.scope.as_ref()?;
        (owner == &caller?.sid).then_some(revision)
    }

    pub(super) fn invalidate(&mut self, caller: Option<&CallerIdentity>) {
        if self.revision(caller).is_some() {
            *self = Self::default();
        }
    }

    fn remember(
        &mut self,
        caller: &CallerIdentity,
        revision: SourceRevision,
        id: &str,
        band: Option<FrontBand>,
        now: Instant,
    ) {
        let Some(hash) = revision.subscription else {
            return;
        };
        let prefix: String = hash[..6].iter().map(|b| format!("{b:02x}")).collect();
        if !id.starts_with(&prefix) || QualityFrontRef::try_from(id.to_string()).is_err() {
            return;
        }
        if self.revision(Some(caller)) != Some(&revision) {
            self.samples.clear();
            self.scope = Some((caller.sid.clone(), revision));
        }
        self.samples
            .retain(|s| s.id != id && s.remaining(now).is_some());
        if let Some(band) = band.filter(|_| self.samples.len() < MAX_FRONTS_LISTED) {
            self.samples.push(Sample {
                id: id.to_string(),
                band,
                recorded: now,
            });
        }
    }

    // Stable min_by_key preserves the old circular order within each band.
    pub(super) fn ranking(
        &self,
        caller: Option<&CallerIdentity>,
        revision: Option<SourceRevision>,
        now: Instant,
    ) -> impl Fn(&str) -> Option<u8> + '_ {
        let usable = revision.is_some() && self.revision(caller) == revision.as_ref();
        move |id| {
            let sample = self
                .samples
                .iter()
                .find(|s| usable && s.id == id && s.remaining(now).is_some());
            match sample.map(|s| s.band) {
                Some(FrontBand::Fast) => Some(0),
                Some(FrontBand::Normal) => Some(1),
                Some(FrontBand::Slow) => Some(2),
                None => Some(3),
                Some(FrontBand::Failed) => None,
            }
        }
    }
}

impl<G: GuardBackend, S: SessionBackend> ServiceCore<G, S> {
    pub(super) fn timed_egress_probe(
        &mut self,
        caller: Option<&CallerIdentity>,
    ) -> (EgressCheck, Option<CountryCode>, Duration) {
        // An inconclusive result or failed post-check must not leave a
        // previous success in place. A different SID cannot erase it.
        if matches!((&self.session_owner,caller),(SessionOwner::Known(owner),Some(c)) if owner == &c.sid)
            && self.fronts.revision(caller).is_some()
        {
            if let Some(id) = self
                .last_params
                .as_ref()
                .and_then(|p| p.front_ref.as_deref())
            {
                self.fronts.samples.retain(|sample| sample.id != id);
            }
        }
        let start = Instant::now();
        let (result, country) = self.session.egress_probe();
        (result, country, start.elapsed())
    }

    // Manual checks may also be requested by a different interactive user.
    // They must not contribute samples to either user's history.
    pub(super) fn check_front_stamp(
        &mut self,
        caller: Option<&CallerIdentity>,
        obs: &d::BackendObservation,
        belongs: bool,
    ) -> Option<d::SnapshotStamp> {
        let params = self.last_params.as_ref()?;
        let stamp = self.diagnostic_stamp()?;
        if !matches!(&self.session_owner, SessionOwner::Known(owner) if owner == &caller?.sid)
            || !params.imported_landing
            || !params.stored_subscription
            || params.front_ref.is_none()
            || self.connecting
            || self.session.cleanup_pending()
            || !belongs
            || obs.invalidated
            || obs.process != d::ProcessObservation::Running
            || obs.stamp.as_ref() != Some(&stamp)
            || !self.session.watch_sources_current(caller)
        {
            return None;
        }
        Some(stamp)
    }

    pub(super) fn remember_front(
        &mut self,
        caller: Option<&CallerIdentity>,
        result: EgressCheck,
        elapsed: Duration,
    ) {
        let id = self
            .last_params
            .as_ref()
            .and_then(|p| p.front_ref.as_deref());
        if let (Some(caller), Some(revision), Some(id)) =
            (caller, self.session.watch_revision(), id)
        {
            self.fronts.remember(
                caller,
                revision,
                id,
                classify(result, elapsed),
                Instant::now(),
            );
        }
    }

    pub(super) fn front_observations(
        &mut self,
        caller: Option<&CallerIdentity>,
    ) -> Vec<FrontObservation> {
        let now = Instant::now();
        self.fronts.samples.retain(|s| s.remaining(now).is_some());
        if self.fronts.samples.is_empty() {
            return Vec::new();
        }
        let Some(revision) = self.fronts.revision(caller) else {
            return Vec::new();
        };
        let Ok(list) = self.session.list_fronts(caller) else {
            return Vec::new();
        };
        if !self.session.sources_match(caller, revision) {
            self.fronts.invalidate(caller);
            return Vec::new();
        }
        let now = Instant::now();
        list.fronts
            .into_iter()
            .take(MAX_FRONTS_LISTED)
            .filter_map(|f| {
                let sample = self.fronts.samples.iter().find(|s| s.id == f.id)?;
                Some(FrontObservation {
                    id: f.id,
                    band: sample.band,
                    expires_in_secs: sample.remaining(now)?,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authz::fakes::standard_user;

    #[test]
    fn exact_band_boundaries_apply_only_to_matches() {
        use FrontBand::*;
        for (ms, band) in [
            (0, Fast),
            (250, Fast),
            (251, Normal),
            (600, Normal),
            (601, Slow),
        ] {
            assert_eq!(
                classify(EgressCheck::MatchesLanding, Duration::from_millis(ms)),
                Some(band)
            );
        }
        assert_eq!(classify(EgressCheck::Failed, Duration::ZERO), Some(Failed));
        for result in [
            EgressCheck::NotRequested,
            EgressCheck::NoCheckUrl,
            EgressCheck::DiffersFromLanding,
            EgressCheck::Unverified,
            EgressCheck::NoSession,
            EgressCheck::NotProtected,
        ] {
            assert_eq!(classify(result, Duration::ZERO), None);
        }
    }

    #[test]
    fn bounded_history_ranks_only_matching_full_revisions_before_expiry() {
        let user = standard_user();
        let revision = SourceRevision {
            landing: [0; 32],
            subscription: Some([0; 32]),
        };
        let mut h = History::default();
        let now = Instant::now();
        for i in 0..=MAX_FRONTS_LISTED {
            let band = [
                FrontBand::Fast,
                FrontBand::Normal,
                FrontBand::Slow,
                FrontBand::Failed,
            ][i % 4];
            h.remember(
                &user,
                revision.clone(),
                &format!("000000000000-{i}"),
                Some(band),
                now,
            );
        }
        assert_eq!(h.samples.len(), MAX_FRONTS_LISTED);
        let rank = h.ranking(Some(&user), Some(revision.clone()), now);
        for (i, expected) in [Some(0), Some(1), Some(2), None].into_iter().enumerate() {
            assert_eq!(rank(&format!("000000000000-{i}")), expected);
        }
        let untested = Some(3);
        assert_eq!(
            h.ranking(Some(&user), Some(revision.clone()), now + LIFETIME)("000000000000-3"),
            untested
        );
        assert_eq!(
            h.samples[0].remaining(now + LIFETIME - Duration::from_secs(1)),
            Some(1)
        );
        let mut other = revision.clone();
        other.landing[31] = 1;
        assert_eq!(
            h.ranking(Some(&user), Some(other), now)("000000000000-0"),
            untested
        );
        let mut other = revision;
        other.subscription.as_mut().unwrap()[31] = 1;
        assert_eq!(
            h.ranking(Some(&user), Some(other), now)("000000000000-0"),
            untested
        );
    }
}
