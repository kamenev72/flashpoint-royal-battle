//! Lossless integer normalization with an explicit whitelist of semantic fields.

use crate::events::{
    validate_source, ActionV1, ClockV1, CodecError, ControlKindV1, CorrectionTargetV1, InertKindV1,
    PatchV1, Result, RevisionV1, StatsEvidenceV1, UnsupportedCodeV1, REVISION_VERSION,
};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceContext {
    pub source: u8,
    pub fixture: u64,
}

fn object(value: &Value) -> Result<&Map<String, Value>> {
    value.as_object().ok_or(CodecError::Malformed)
}
fn required<'a>(object: &'a Map<String, Value>, key: &str) -> Result<&'a Value> {
    object.get(key).ok_or(CodecError::Malformed)
}
fn unsigned(value: &Value) -> Result<u64> {
    value.as_u64().ok_or(CodecError::Unsigned)
}
fn optional<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    object.get(key).filter(|value| !value.is_null())
}
fn optional_u8(object: &Map<String, Value>, key: &str) -> Result<Option<u8>> {
    optional(object, key)
        .map(|value| u8::try_from(unsigned(value)?).map_err(|_| CodecError::Overflow))
        .transpose()
}
fn optional_bool(object: &Map<String, Value>, key: &str) -> Result<Option<bool>> {
    optional(object, key)
        .map(|value| value.as_bool().ok_or(CodecError::Malformed))
        .transpose()
}
fn side(object: &Map<String, Value>, required_side: bool) -> Result<Option<u8>> {
    let side = optional_u8(object, "Participant")?;
    if matches!(side, Some(1 | 2)) || (side.is_none() && !required_side) {
        Ok(side)
    } else {
        Err(CodecError::InvalidRevision)
    }
}
fn clock(object: &Map<String, Value>) -> Result<Option<ClockV1>> {
    optional(object, "Clock")
        .map(|value| {
            let object = self::object(value)?;
            let milliseconds = unsigned(required(object, "Seconds")?)?
                .checked_mul(1000)
                .ok_or(CodecError::Overflow)?;
            Ok(ClockV1 {
                milliseconds,
                running: optional_bool(object, "Running")?,
            })
        })
        .transpose()
}
fn stats(object: &Map<String, Value>) -> Result<StatsEvidenceV1> {
    let Some(value) = optional(object, "Stats") else {
        return Ok(StatsEvidenceV1::Absent);
    };
    let object = self::object(value)?;
    let count = |key| -> Result<Option<u32>> {
        optional(object, key)
            .map(|value| u32::try_from(unsigned(value)?).map_err(|_| CodecError::Overflow))
            .transpose()
    };
    Ok(match (count("1")?, count("2")?) {
        (None, None) => StatsEvidenceV1::Absent,
        (Some(side1), Some(side2)) => StatsEvidenceV1::Full { side1, side2 },
        (side1, side2) => StatsEvidenceV1::Partial { side1, side2 },
    })
}

fn inert(action: &str) -> Option<InertKindV1> {
    Some(match action {
        "additional_time" => InertKindV1::AdditionalTime,
        "attack_possession" => InertKindV1::AttackPossession,
        "comment" => InertKindV1::Comment,
        "corner" => InertKindV1::Corner,
        "danger_possession" => InertKindV1::DangerPossession,
        "free_kick" => InertKindV1::FreeKick,
        "goal_kick" => InertKindV1::GoalKick,
        "high_danger_possession" => InertKindV1::HighDangerPossession,
        "injury" => InertKindV1::Injury,
        "jersey" => InertKindV1::Jersey,
        "kickoff" => InertKindV1::Kickoff,
        "kickoff_team" => InertKindV1::KickoffTeam,
        "lineup" => InertKindV1::Lineup,
        "lineups" => InertKindV1::Lineups,
        "pitch" => InertKindV1::Pitch,
        "players_on_the_pitch" => InertKindV1::PlayersOnThePitch,
        "players_on_the_pitch_adjustment" => InertKindV1::PlayersOnThePitchAdjustment,
        "players_warming_up" => InertKindV1::PlayersWarmingUp,
        "possession" => InertKindV1::Possession,
        "red_card" => InertKindV1::RedCard,
        "safe_possession" => InertKindV1::SafePossession,
        "shot" => InertKindV1::Shot,
        "substitution" => InertKindV1::Substitution,
        "throw_in" => InertKindV1::ThrowIn,
        "unreliable_corners" => InertKindV1::UnreliableCorners,
        "unreliable_yellow_cards" => InertKindV1::UnreliableYellowCards,
        "venue" => InertKindV1::Venue,
        "weather" => InertKindV1::Weather,
        "yellow_card" => InertKindV1::YellowCard,
        "penalty" => InertKindV1::Penalty,
        _ => return None,
    })
}

fn patch(value: &Value, is_goal: bool) -> Result<PatchV1> {
    let object = object(value)?;
    Ok(PatchV1 {
        clock: clock(object)?,
        status_id: optional_u8(object, "StatusId")?,
        scoring_side: if is_goal { side(object, false)? } else { None },
    })
}

fn action(name: &str, envelope: &Map<String, Value>) -> Result<ActionV1> {
    Ok(match name {
        "goal" => ActionV1::Goal,
        "action_amend" => {
            let data = object(required(envelope, "Data")?)?;
            let target_name = required(data, "Action")?
                .as_str()
                .ok_or(CodecError::Malformed)?;
            let target = if target_name == "goal" {
                CorrectionTargetV1::Goal
            } else if let Some(inert) = inert(target_name) {
                CorrectionTargetV1::Inert(inert)
            } else {
                return Ok(ActionV1::Unsupported {
                    code: UnsupportedCodeV1::Correction,
                });
            };
            ActionV1::Amend {
                target,
                new: patch(required(data, "New")?, target == CorrectionTargetV1::Goal)?,
                previous: patch(
                    required(data, "Previous")?,
                    target == CorrectionTargetV1::Goal,
                )?,
            }
        }
        "action_discarded" => ActionV1::Discard,
        "var" => ActionV1::Var,
        "var_end" => ActionV1::VarEnd,
        "status" => ActionV1::Status,
        "connected" => ActionV1::Connected,
        "disconnected" => ActionV1::Disconnected,
        "halftime_finalised" => ActionV1::HalfTimeFinalised,
        "game_finalised" => ActionV1::GameFinalised,
        "clock_adjustment" => ActionV1::Control(ControlKindV1::ClockAdjustment),
        "score_adjustment" => ActionV1::Control(ControlKindV1::ScoreAdjustment),
        "suspend" => {
            let reliable = match envelope.get("Data") {
                None | Some(Value::Null) => None,
                Some(data) => match object(data)?.get("Reliable") {
                    None | Some(Value::Null) => None,
                    Some(value) => Some(value.as_bool().ok_or(CodecError::Malformed)?),
                },
            };
            ActionV1::Suspend { reliable }
        }
        "standby" => ActionV1::Control(ControlKindV1::Standby),
        "possible" => ActionV1::Control(ControlKindV1::Possible),
        "penalty_outcome" => ActionV1::Control(ControlKindV1::PenaltyOutcome),
        other => match inert(other) {
            Some(inert) => ActionV1::Inert(inert),
            None => ActionV1::Unsupported {
                code: UnsupportedCodeV1::Action,
            },
        },
    })
}

pub fn normalize_txline(bytes: &[u8], context: &SourceContext) -> Result<RevisionV1> {
    validate_source(context.source)?;
    let value: Value = serde_json::from_slice(bytes).map_err(|_| CodecError::Malformed)?;
    let envelope = object(&value)?;
    let fixture = unsigned(required(envelope, "FixtureId")?)?;
    if fixture != context.fixture {
        return Err(CodecError::ForeignFixture);
    }
    let name = required(envelope, "Action")?
        .as_str()
        .ok_or(CodecError::Malformed)?;
    let bootstrap = name == "lineups"
        && optional(envelope, "StatusId").is_none()
        && optional(envelope, "Clock").is_none()
        && matches!(envelope.get("Stats"), Some(Value::Object(stats)) if stats.is_empty());
    match optional(envelope, "Type") {
        Some(Value::String(sport)) if sport == "Soccer" => {}
        None if bootstrap => {}
        _ => return Err(CodecError::ForeignSport),
    }
    let action = action(name, envelope)?;
    let scoring_side = match action {
        ActionV1::Goal => side(envelope, true)?,
        ActionV1::Amend {
            target: CorrectionTargetV1::Goal,
            ..
        } => side(envelope, false)?,
        _ => None,
    };
    let revision = RevisionV1 {
        version: REVISION_VERSION,
        source: context.source,
        fixture,
        seq: unsigned(required(envelope, "Seq")?)?,
        action_id: unsigned(required(envelope, "Id")?)?,
        ts: unsigned(required(envelope, "Ts")?)?,
        clock: clock(envelope)?,
        status_id: optional_u8(envelope, "StatusId")?,
        confirmed: optional_bool(envelope, "Confirmed")?,
        scoring_side,
        stats: stats(envelope)?,
        action,
        witness: None,
    };
    revision.validate()?;
    Ok(revision)
}
