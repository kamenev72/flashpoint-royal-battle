//! Versioned normalized feed syntax. Historical safety belongs to the reducer.

use crate::store::{digest_bytes, NormalizedRevision, RevisionKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

pub const REVISION_VERSION: u16 = 1;
pub type Result<T> = std::result::Result<T, CodecError>;

/// Fixed codes deliberately contain no source payload or parser diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodecError {
    Malformed,
    Unsigned,
    Overflow,
    ForeignSource,
    ForeignFixture,
    ForeignSport,
    InvalidRevision,
    InvalidWitness,
    NonCanonical,
    OuterMismatch,
}
impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "normalized source refused: {self:?}")
    }
}
impl std::error::Error for CodecError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClockV1 {
    pub milliseconds: u64,
    pub running: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StatsEvidenceV1 {
    Absent,
    Partial {
        side1: Option<u32>,
        side2: Option<u32>,
    },
    Full {
        side1: u32,
        side2: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InertKindV1 {
    AdditionalTime,
    AttackPossession,
    Comment,
    Corner,
    DangerPossession,
    FreeKick,
    GoalKick,
    HighDangerPossession,
    Injury,
    Jersey,
    Kickoff,
    KickoffTeam,
    Lineup,
    Lineups,
    Pitch,
    PlayersOnThePitch,
    PlayersOnThePitchAdjustment,
    PlayersWarmingUp,
    Possession,
    RedCard,
    SafePossession,
    Shot,
    Substitution,
    ThrowIn,
    UnreliableCorners,
    UnreliableYellowCards,
    Venue,
    Weather,
    YellowCard,
    Penalty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlKindV1 {
    ClockAdjustment,
    ScoreAdjustment,
    Standby,
    Possible,
    PenaltyOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnsupportedCodeV1 {
    Action,
    Correction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum CorrectionTargetV1 {
    Goal,
    Inert(InertKindV1),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchV1 {
    pub clock: Option<ClockV1>,
    pub status_id: Option<u8>,
    pub scoring_side: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum ActionV1 {
    Goal,
    Amend {
        target: CorrectionTargetV1,
        new: PatchV1,
        previous: PatchV1,
    },
    Discard,
    Suspend {
        reliable: Option<bool>,
    },
    Var,
    VarEnd,
    Status,
    Connected,
    Disconnected,
    HalfTimeFinalised,
    GameFinalised,
    Control(ControlKindV1),
    Inert(InertKindV1),
    Unsupported {
        code: UnsupportedCodeV1,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EndActionV1 {
    HalfTimeFinalised,
    GameFinalised,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalFinalityWitnessV1 {
    pub version: u16,
    pub source: u8,
    pub fixture: u64,
    pub period: u8,
    pub archive_digest: [u8; 32],
    pub end_action: EndActionV1,
    pub end_seq: u64,
    pub through_seq: u64,
    pub corrected_score: [u32; 2],
    pub prefix_digest: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevisionV1 {
    pub version: u16,
    pub source: u8,
    pub fixture: u64,
    pub seq: u64,
    pub action_id: u64,
    pub ts: u64,
    pub clock: Option<ClockV1>,
    pub status_id: Option<u8>,
    pub confirmed: Option<bool>,
    pub scoring_side: Option<u8>,
    pub stats: StatsEvidenceV1,
    pub action: ActionV1,
    pub witness: Option<LocalFinalityWitnessV1>,
}

pub(crate) fn validate_source(source: u8) -> Result<()> {
    if matches!(source, 1 | 2 | 7) {
        Ok(())
    } else {
        Err(CodecError::ForeignSource)
    }
}

fn valid_side(side: Option<u8>) -> bool {
    matches!(side, None | Some(1 | 2))
}

impl RevisionV1 {
    pub fn validate(&self) -> Result<()> {
        validate_source(self.source)?;
        if self.version != REVISION_VERSION || !valid_side(self.scoring_side) {
            return Err(CodecError::InvalidRevision);
        }
        if matches!(self.stats, StatsEvidenceV1::Partial { side1, side2 }
            if side1.is_some() == side2.is_some())
        {
            return Err(CodecError::InvalidRevision);
        }
        match &self.action {
            ActionV1::Goal if self.scoring_side.is_none() => {
                return Err(CodecError::InvalidRevision)
            }
            ActionV1::Amend {
                target,
                new,
                previous,
            } => {
                if !valid_side(new.scoring_side) || !valid_side(previous.scoring_side) {
                    return Err(CodecError::InvalidRevision);
                }
                if matches!(target, CorrectionTargetV1::Inert(_))
                    && (self.scoring_side.is_some()
                        || new.scoring_side.is_some()
                        || previous.scoring_side.is_some())
                {
                    return Err(CodecError::InvalidRevision);
                }
            }
            ActionV1::Status if self.status_id.is_none() => {
                return Err(CodecError::InvalidRevision)
            }
            ActionV1::Goal => {}
            _ if self.scoring_side.is_some() => return Err(CodecError::InvalidRevision),
            _ => {}
        }
        if let Some(witness) = &self.witness {
            let end = match self.action {
                ActionV1::HalfTimeFinalised => (EndActionV1::HalfTimeFinalised, 1),
                ActionV1::GameFinalised => (EndActionV1::GameFinalised, 2),
                _ => return Err(CodecError::InvalidWitness),
            };
            if witness.version != REVISION_VERSION
                || witness.source != self.source
                || witness.fixture != self.fixture
                || witness.period != end.1
                || witness.end_action != end.0
                || witness.end_seq != self.seq
                || witness.through_seq != self.seq
            {
                return Err(CodecError::InvalidWitness);
            }
        }
        Ok(())
    }
}

fn canonical_bytes(revision: &RevisionV1) -> Result<Vec<u8>> {
    revision.validate()?;
    serde_json::to_vec(revision).map_err(|_| CodecError::Malformed)
}

pub fn encode_revision(revision: &RevisionV1) -> Result<NormalizedRevision> {
    let normalized = canonical_bytes(revision)?;
    Ok(NormalizedRevision {
        key: RevisionKey {
            source: revision.source,
            fixture: revision.fixture,
            seq: revision.seq,
        },
        action_id: revision.action_id,
        codec_version: REVISION_VERSION,
        digest: digest_bytes(&normalized),
        normalized,
    })
}

pub fn decode_revision(bytes: &[u8]) -> Result<RevisionV1> {
    let revision: RevisionV1 = serde_json::from_slice(bytes).map_err(|_| CodecError::Malformed)?;
    if canonical_bytes(&revision)? != bytes {
        return Err(CodecError::NonCanonical);
    }
    Ok(revision)
}

pub fn decode_normalized(revision: &NormalizedRevision) -> Result<RevisionV1> {
    if revision.codec_version != REVISION_VERSION
        || digest_bytes(&revision.normalized) != revision.digest
    {
        return Err(CodecError::OuterMismatch);
    }
    let decoded = decode_revision(&revision.normalized)?;
    if (
        decoded.source,
        decoded.fixture,
        decoded.seq,
        decoded.action_id,
    ) != (
        revision.key.source,
        revision.key.fixture,
        revision.key.seq,
        revision.action_id,
    ) {
        return Err(CodecError::OuterMismatch);
    }
    Ok(decoded)
}

/// The fixed null witness field carries no witness or expected outcome into a feed prefix.
pub fn canonical_feed_bytes(revision: &RevisionV1) -> Result<Vec<u8>> {
    revision.validate()?;
    let mut feed = revision.clone();
    feed.witness = None;
    canonical_bytes(&feed)
}

pub fn prefix_seed(source: u8, fixture: u64, archive_digest: [u8; 32]) -> Result<[u8; 32]> {
    validate_source(source)?;
    let mut hash = Sha256::new();
    hash.update(b"FP002:feed-prefix-seed:v1\0");
    hash.update([source]);
    hash.update(fixture.to_be_bytes());
    hash.update(archive_digest);
    Ok(hash.finalize().into())
}

pub fn advance_prefix(previous: [u8; 32], revision: &RevisionV1) -> Result<[u8; 32]> {
    let feed = canonical_feed_bytes(revision)?;
    let length = u64::try_from(feed.len()).map_err(|_| CodecError::Overflow)?;
    let mut hash = Sha256::new();
    hash.update(b"FP002:feed-prefix-step:v1\0");
    hash.update(previous);
    hash.update(length.to_be_bytes());
    hash.update(feed);
    Ok(hash.finalize().into())
}
