//! L3 pure measurement policy. No clock reads, I/O, task scheduling or routing.
//! All timestamps use one caller-provided monotonic millisecond domain.
use crate::protocol::front_quality::{
    QualityErrorCode, QualityFrontRef, QualityRevision, QualityTier,
};
use crate::protocol::GuardSummary;

pub const FRONT_BUDGET: usize = 24;
pub const CONCURRENCY: usize = 4;
pub const SAMPLES_PER_ROUND: usize = 3;
pub const SAMPLE_INTERVAL_MS: u64 = 300;
pub const READY_TIMEOUT_MS: u64 = 3_000;
pub const CONNECT_TIMEOUT_MS: u64 = 3_000;
pub const SAMPLE_TIMEOUT_MS: u64 = 6_000;
pub const ROUND_TIMEOUT_MS: u64 = 90_000;
pub const COOLDOWN_MS: u64 = 60_000;
pub const VALID_FOR_MS: u64 = 30 * 60 * 1_000;
pub const HISTORY_ROUNDS: usize = 3;

#[derive(Clone)]
pub struct Round {
    pub revision: QualityRevision,
    pub network_generation: u64,
    pub completed_ms: u64,
    /// Successful TTFB in milliseconds; None is a failed sample.
    pub samples: [Option<u32>; SAMPLES_PER_ROUND],
}

/// Internal only: deliberately neither Debug nor Serialize (raw timings).
#[derive(Clone)]
pub struct Evaluation {
    pub tier: QualityTier,
    pub previous_tier: Option<QualityTier>,
    pub rounds: usize,
    score: Option<f64>,
}
impl Evaluation {
    pub fn score(&self) -> Option<f64> {
        self.score
    }
}

fn aggregate(rounds: &[&Round]) -> Evaluation {
    let mut successes: Vec<_> = rounds
        .iter()
        .flat_map(|r| r.samples.iter().flatten().copied())
        .collect();
    successes.sort_unstable();
    let score = if successes.is_empty() {
        None
    } else {
        let n = successes.len();
        let p50 = if n % 2 == 0 {
            (f64::from(successes[n / 2 - 1]) + f64::from(successes[n / 2])) / 2.0
        } else {
            f64::from(successes[n / 2])
        };
        let jitter = if n >= 5 {
            f64::from(successes[(9 * n).div_ceil(10) - 1]) - p50
        } else {
            f64::from(successes[n - 1] - successes[0])
        };
        let total = rounds.len() * SAMPLES_PER_ROUND;
        // Algebraically identical to 1 + 2*(1-ok_rate), but integer
        // numerator first avoids rounding an exact 600ms boundary upward.
        Some(p50 * (3 * total - 2 * n) as f64 / total as f64 + 0.5 * jitter)
    };
    // 2/3 samples is the design's rounded 67%, without rounding other rates up.
    let tier = match score {
        None if rounds.is_empty() => QualityTier::Unmeasured,
        None => QualityTier::Failed,
        Some(s) if successes.len() == rounds.len() * SAMPLES_PER_ROUND && s <= 250.0 => {
            QualityTier::Good
        }
        Some(s) if successes.len() * 3 >= rounds.len() * SAMPLES_PER_ROUND * 2 && s <= 600.0 => {
            QualityTier::Fair
        }
        Some(_) => QualityTier::Poor,
    };
    Evaluation {
        tier,
        previous_tier: None,
        rounds: rounds.len(),
        score,
    }
}

/// Future timestamps and other revisions never enter the window. Exact expiry
/// is stale. Network changes invalidate even recently completed old results.
pub fn evaluate(
    revision: &QualityRevision,
    generation: u64,
    now_ms: u64,
    history: &[Round],
) -> Evaluation {
    let mut matching: Vec<_> = history
        .iter()
        .filter(|r| &r.revision == revision && r.completed_ms <= now_ms)
        .collect();
    matching.sort_by_key(|r| std::cmp::Reverse(r.completed_ms));
    let fresh: Vec<_> = matching
        .iter()
        .copied()
        .filter(|r| r.network_generation == generation && now_ms - r.completed_ms < VALID_FOR_MS)
        .take(HISTORY_ROUNDS)
        .collect();
    if !fresh.is_empty() {
        return aggregate(&fresh);
    }
    if matching.is_empty() {
        return aggregate(&[]);
    }
    // S-34: previous_tier must describe one coherent past state, not
    // a blend across network generations and ages. Aggregate only
    // the most recent generation present in history.
    let latest_generation = matching[0].network_generation;
    let old = aggregate(
        &matching
            .into_iter()
            .filter(|r| r.network_generation == latest_generation)
            .take(HISTORY_ROUNDS)
            .collect::<Vec<_>>(),
    );
    Evaluation {
        tier: QualityTier::Stale,
        previous_tier: Some(old.tier),
        rounds: old.rounds,
        score: None,
    }
}

fn tier_order(tier: QualityTier) -> u8 {
    match tier {
        QualityTier::Good => 0,
        QualityTier::Fair => 1,
        QualityTier::Poor => 2,
        QualityTier::Unmeasured => 3,
        QualityTier::Stale => 4,
        QualityTier::Failed => 5,
    }
}

/// Call once after a completed round; callers keep their displayed snapshot
/// unchanged while measuring. Adjacent stable insertion avoids a non-transitive
/// tolerance comparator in sort: no close/under-sampled pair crosses.
pub fn rank_fronts(fronts: &[Evaluation]) -> Vec<usize> {
    let mut order: Vec<_> = (0..fronts.len()).collect();
    for i in 1..order.len() {
        let mut j = i;
        while j > 0 {
            let (a, b) = (&fronts[order[j]], &fronts[order[j - 1]]);
            let precedes = if a.tier != b.tier {
                tier_order(a.tier) < tier_order(b.tier)
            } else {
                a.rounds >= 2
                    && b.rounds >= 2
                    && matches!((a.score, b.score), (Some(x), Some(y)) if x < y && x <= y * 0.8)
            };
            if !precedes {
                break;
            }
            order.swap(j, j - 1);
            j -= 1;
        }
    }
    order
}

pub fn faster_than_direct(front: &Evaluation, direct: &Evaluation) -> bool {
    matches!((front.score, direct.score), (Some(a), Some(b)) if a < b * 0.8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionPhase {
    Idle,
    Connected,
    Transitioning,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeasureScope {
    All,
    Current,
}

/// Unreadable/partial/transitioning states never gain a measurement exit.
pub fn admit(
    guard: Option<&GuardSummary>,
    guard_error: bool,
    session: SessionPhase,
) -> Result<MeasureScope, QualityErrorCode> {
    if !guard_error {
        if let Some(g) = guard {
            if session == SessionPhase::Idle && g.is_clean() {
                return Ok(MeasureScope::All);
            }
            if session == SessionPhase::Connected
                && g.provider_present
                && g.sublayer_present
                && g.block_filters > 0
            {
                return Ok(MeasureScope::Current);
            }
        }
    }
    Err(QualityErrorCode::BlockedNoSession)
}

pub fn cooldown_ready(now_ms: u64, last_started_ms: Option<u64>) -> bool {
    last_started_ms.is_none_or(|last| {
        now_ms
            .checked_sub(last)
            .is_some_and(|elapsed| elapsed >= COOLDOWN_MS)
    })
}

pub struct Candidate {
    pub id: QualityFrontRef,
    pub last_measured_ms: Option<u64>,
    pub consecutive_failed_rounds: u8,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeTarget {
    Direct,
    Front(usize),
}

/// The default/direct row never participates in front position ranking.
pub fn ranked_paths(fronts: &[Evaluation]) -> Vec<ProbeTarget> {
    std::iter::once(ProbeTarget::Direct)
        .chain(rank_fronts(fronts).into_iter().map(ProbeTarget::Front))
        .collect()
}

/// Direct is always first; up to 24 rotated fronts plus selected if outside the
/// budget. Indices reference the original subscription order, never a new ID.
pub fn rotate(
    candidates: &[Candidate],
    selected: Option<usize>,
) -> Result<Vec<ProbeTarget>, &'static str> {
    if candidates.len() > crate::protocol::MAX_FRONTS_LISTED
        || selected.is_some_and(|i| i >= candidates.len())
    {
        return Err("invalid candidate set");
    }
    let mut ids = std::collections::BTreeSet::new();
    if candidates.iter().any(|c| !ids.insert(c.id.as_str())) {
        return Err("duplicate candidate");
    }
    let mut order: Vec<_> = (0..candidates.len()).collect();
    order.sort_by_key(|&i| {
        let c = &candidates[i];
        (
            c.consecutive_failed_rounds >= 2,
            c.last_measured_ms.is_some(),
            c.last_measured_ms,
            i,
        )
    });
    order.truncate(FRONT_BUDGET);
    if let Some(i) = selected {
        if !order.contains(&i) {
            order.push(i);
        }
    }
    Ok(std::iter::once(ProbeTarget::Direct)
        .chain(order.into_iter().map(ProbeTarget::Front))
        .collect())
}

#[cfg(test)]
#[path = "front_quality_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "front_quality_cancel_contract_tests.rs"]
mod cancel_contract_tests;
