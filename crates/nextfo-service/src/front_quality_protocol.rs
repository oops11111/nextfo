//! Dormant L2 payloads from front-quality-ranking §4. No routing, I/O or scoring.
//! Active v2 decoding must continue to reject both operations as bad_request.
use serde::{Deserialize, Serialize};
use std::num::NonZeroU16;

use super::MAX_FRONTS_LISTED;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum QualityRequest {
    MeasureFronts {},
    FrontQuality {},
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityTier {
    Good,
    Fair,
    Poor,
    Failed,
    Unmeasured,
    Stale,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityJob {
    Idle,
    Running,
    Done,
    Aborted,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityPath {
    Direct,
    ThroughSession,
    PathNotDirect,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityAge {
    Fresh,
    Stale,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityFailure {
    StartFailed,
    Timeout,
    ConnectFailed,
    HttpStatus,
    Aborted,
    PathNotDirect,
}

/// Future operation errors. Existing live ErrorCode and its consumers are
/// unchanged in L2. No arbitrary backend error text is part of these payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityErrorCode {
    BlockedNoSession,
    MeasureBusy,
    NoCheckUrl,
    Failed,
}

/// Same twelve lowercase hex characters as the existing stored-copy revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct QualityRevision(String);
impl TryFrom<String> for QualityRevision {
    type Error = &'static str;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() == 12
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            Ok(Self(value))
        } else {
            Err("invalid quality revision")
        }
    }
}
impl QualityRevision {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl From<QualityRevision> for String {
    fn from(value: QualityRevision) -> Self {
        value.0
    }
}

/// Opaque list_fronts reference, never the address-bearing NodeId or name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct QualityFrontRef(String);
impl TryFrom<String> for QualityFrontRef {
    type Error = &'static str;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        let valid = value.split_once('-').is_some_and(|(revision, index)| {
            QualityRevision::try_from(revision.to_owned()).is_ok()
                && index
                    .parse::<usize>()
                    .is_ok_and(|n| n < MAX_FRONTS_LISTED && n.to_string() == index)
        });
        if valid {
            Ok(Self(value))
        } else {
            Err("invalid quality front reference")
        }
    }
}
impl QualityFrontRef {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl From<QualityFrontRef> for String {
    fn from(value: QualityFrontRef) -> Self {
        value.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct QualityRounds(u8);
impl TryFrom<u8> for QualityRounds {
    type Error = &'static str;
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        if value <= 3 {
            Ok(Self(value))
        } else {
            Err("invalid quality rounds")
        }
    }
}
impl From<QualityRounds> for u8 {
    fn from(value: QualityRounds) -> Self {
        value.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawDirectQuality")]
pub struct DirectQuality {
    tier: QualityTier,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_tier: Option<QualityTier>,
    #[serde(skip_serializing_if = "Option::is_none")]
    age: Option<QualityAge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rounds: Option<QualityRounds>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDirectQuality {
    tier: QualityTier,
    #[serde(default)]
    previous_tier: Option<QualityTier>,
    #[serde(default)]
    age: Option<QualityAge>,
    #[serde(default)]
    rounds: Option<QualityRounds>,
}

/// A stale row retains its previous classification; other rows omit it.
fn validate_previous_tier(
    tier: QualityTier,
    previous: Option<QualityTier>,
) -> Result<(), &'static str> {
    if (tier == QualityTier::Stale) != previous.is_some() {
        return Err("previous tier is required only for stale quality");
    }
    if matches!(previous, Some(QualityTier::Stale | QualityTier::Unmeasured)) {
        return Err("previous tier requires a measured classification");
    }
    Ok(())
}

impl DirectQuality {
    pub fn new(
        tier: QualityTier,
        previous_tier: Option<QualityTier>,
        age: Option<QualityAge>,
        rounds: Option<QualityRounds>,
    ) -> Result<Self, &'static str> {
        validate_previous_tier(tier, previous_tier)?;
        Ok(Self {
            tier,
            previous_tier,
            age,
            rounds,
        })
    }
    pub fn tier(&self) -> QualityTier {
        self.tier
    }
    pub fn previous_tier(&self) -> Option<QualityTier> {
        self.previous_tier
    }
    pub fn age(&self) -> Option<QualityAge> {
        self.age
    }
    pub fn rounds(&self) -> Option<QualityRounds> {
        self.rounds
    }
}
impl TryFrom<RawDirectQuality> for DirectQuality {
    type Error = &'static str;
    fn try_from(raw: RawDirectQuality) -> Result<Self, Self::Error> {
        Self::new(raw.tier, raw.previous_tier, raw.age, raw.rounds)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawFrontQuality")]
pub struct FrontQuality {
    id: QualityFrontRef,
    tier: QualityTier,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_tier: Option<QualityTier>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rank: Option<NonZeroU16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    age: Option<QualityAge>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rounds: Option<QualityRounds>,
    #[serde(skip_serializing_if = "Option::is_none")]
    why: Option<QualityFailure>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFrontQuality {
    id: QualityFrontRef,
    tier: QualityTier,
    #[serde(default)]
    previous_tier: Option<QualityTier>,
    #[serde(default)]
    rank: Option<NonZeroU16>,
    #[serde(default)]
    age: Option<QualityAge>,
    #[serde(default)]
    rounds: Option<QualityRounds>,
    #[serde(default)]
    why: Option<QualityFailure>,
}
impl FrontQuality {
    pub fn new(
        id: QualityFrontRef,
        tier: QualityTier,
        previous_tier: Option<QualityTier>,
        rank: Option<NonZeroU16>,
        age: Option<QualityAge>,
        rounds: Option<QualityRounds>,
        why: Option<QualityFailure>,
    ) -> Result<Self, &'static str> {
        validate_previous_tier(tier, previous_tier)?;
        if why.is_some() && tier != QualityTier::Failed {
            return Err("quality reason requires failed tier");
        }
        Ok(Self {
            id,
            tier,
            previous_tier,
            rank,
            age,
            rounds,
            why,
        })
    }
    pub fn id(&self) -> &QualityFrontRef {
        &self.id
    }
    pub fn tier(&self) -> QualityTier {
        self.tier
    }
    pub fn previous_tier(&self) -> Option<QualityTier> {
        self.previous_tier
    }
    pub fn rank(&self) -> Option<NonZeroU16> {
        self.rank
    }
    pub fn age(&self) -> Option<QualityAge> {
        self.age
    }
    pub fn rounds(&self) -> Option<QualityRounds> {
        self.rounds
    }
    pub fn why(&self) -> Option<QualityFailure> {
        self.why
    }
}
impl TryFrom<RawFrontQuality> for FrontQuality {
    type Error = &'static str;
    fn try_from(raw: RawFrontQuality) -> Result<Self, Self::Error> {
        Self::new(
            raw.id,
            raw.tier,
            raw.previous_tier,
            raw.rank,
            raw.age,
            raw.rounds,
            raw.why,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<FrontQuality>", into = "Vec<FrontQuality>")]
pub struct QualityFronts(Vec<FrontQuality>);
impl TryFrom<Vec<FrontQuality>> for QualityFronts {
    type Error = &'static str;
    fn try_from(value: Vec<FrontQuality>) -> Result<Self, Self::Error> {
        if value.len() > MAX_FRONTS_LISTED {
            return Err("too many quality fronts");
        }
        let mut ids = std::collections::BTreeSet::new();
        if value.iter().any(|front| !ids.insert(front.id.as_str())) {
            return Err("duplicate quality front");
        }
        Ok(Self(value))
    }
}
impl QualityFronts {
    pub fn entries(&self) -> &[FrontQuality] {
        &self.0
    }
}
impl From<QualityFronts> for Vec<FrontQuality> {
    fn from(value: QualityFronts) -> Self {
        value.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum QualityResponse {
    MeasureStarted {
        revision: QualityRevision,
        planned: u16,
    },
    FrontQuality {
        revision: QualityRevision,
        job: QualityJob,
        path: QualityPath,
        done: u16,
        planned: u16,
        direct: DirectQuality,
        fronts: QualityFronts,
    },
}

#[cfg(test)]
#[path = "front_quality_protocol_tests.rs"]
mod tests;
