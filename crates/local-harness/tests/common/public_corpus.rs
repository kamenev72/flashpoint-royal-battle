//! Public source adapter. Outcome labels are deliberately outside its inputs.
use flashpoint_keeper::{
    events,
    reducer::{self, ReducerConfig},
    store::{digest_bytes, NormalizedRevision, Projection},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublicError {
    Malformed,
    InvalidHistory,
}
#[derive(Debug)]
pub struct PublicHistory {
    pub config: ReducerConfig,
    pub revisions: Vec<NormalizedRevision>,
}
use events::{ActionV1, ClockV1, EndActionV1, LocalFinalityWitnessV1, RevisionV1, StatsEvidenceV1};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, PublicError>;
fn invalid<T>() -> Result<T> {
    Err(PublicError::InvalidHistory)
}
fn millis(v: &Value) -> Result<u64> {
    let sec = v.as_f64().ok_or(PublicError::InvalidHistory)?;
    // Keep milliseconds inside the exact-integer range of the source float.
    if !sec.is_finite() || sec < 0.0 || sec * 1000.0 > (1u64 << 53) as f64 {
        return invalid();
    }
    Ok((sec * 1000.0).round() as u64)
}
fn score(v: &Value) -> Result<[u32; 2]> {
    let a = v.as_array().ok_or(PublicError::InvalidHistory)?;
    if a.len() != 2 {
        return invalid();
    }
    Ok([
        u32::try_from(a[0].as_u64().ok_or(PublicError::InvalidHistory)?)
            .map_err(|_| PublicError::InvalidHistory)?,
        u32::try_from(a[1].as_u64().ok_or(PublicError::InvalidHistory)?)
            .map_err(|_| PublicError::InvalidHistory)?,
    ])
}
struct Builder {
    history: PublicHistory,
    projection: Option<Projection>,
}
impl Builder {
    fn revision(&self, action: ActionV1, ts: u64, clock: u64, status: u8) -> RevisionV1 {
        let seq = self.history.config.first_seq + self.history.revisions.len() as u64;
        RevisionV1 {
            version: 1,
            source: 2,
            fixture: self.history.config.fixture,
            seq,
            action_id: (1u64 << 63) + seq,
            ts,
            clock: Some(ClockV1 {
                milliseconds: clock,
                running: Some(true),
            }),
            status_id: Some(status),
            confirmed: Some(true),
            scoring_side: None,
            stats: StatsEvidenceV1::Absent,
            action,
            witness: None,
        }
    }
    fn state(&self) -> Result<reducer::DesiredSourceV1> {
        reducer::decode_projection(
            self.projection
                .as_ref()
                .ok_or(PublicError::InvalidHistory)?,
            &self.history.config,
        )
        .map_err(|_| PublicError::InvalidHistory)
    }
    fn push(&mut self, event: RevisionV1) -> Result<()> {
        let revision = events::encode_revision(&event).map_err(|_| PublicError::InvalidHistory)?;
        let effects = reducer::reduce(self.projection.as_ref(), &revision, &self.history.config)
            .map_err(|_| PublicError::InvalidHistory)?;
        if !effects.quarantine.is_empty() {
            return invalid();
        }
        self.projection = Some(Projection {
            cursor: revision.key,
            digest: digest_bytes(&effects.projection),
            bytes: effects.projection,
        });
        let state = self.state()?;
        if state.fault.is_some() || state.stats_conflict {
            return invalid();
        }
        self.history.revisions.push(revision);
        Ok(())
    }
    fn status(&mut self, ts: u64, status: u8) -> Result<()> {
        let mut r = self.revision(ActionV1::Status, ts, 0, status);
        let s = if self.projection.is_some() {
            self.state()?.corrected_score()
        } else {
            [0, 0]
        };
        r.stats = StatsEvidenceV1::Full {
            side1: s[0],
            side2: s[1],
        };
        self.push(r)
    }
    fn end(&mut self, period: u8, ts: u64, clock: u64) -> Result<()> {
        let action = if period == 1 {
            ActionV1::HalfTimeFinalised
        } else {
            ActionV1::GameFinalised
        };
        let end_action = if period == 1 {
            EndActionV1::HalfTimeFinalised
        } else {
            EndActionV1::GameFinalised
        };
        let state = self.state()?;
        let s = state.corrected_score();
        let mut r = self.revision(action, ts, clock, if period == 1 { 2 } else { 4 });
        r.stats = StatsEvidenceV1::Full {
            side1: s[0],
            side2: s[1],
        };
        r.witness = Some(LocalFinalityWitnessV1 {
            version: 1,
            source: 2,
            fixture: self.history.config.fixture,
            period,
            archive_digest: self.history.config.archive_digest,
            end_action,
            end_seq: r.seq,
            through_seq: r.seq,
            corrected_score: s,
            prefix_digest: events::advance_prefix(state.prefix_digest, &r)
                .map_err(|_| PublicError::InvalidHistory)?,
        });
        self.push(r)?;
        if !self.state()?.ends.get(&period).is_some_and(|e| e.validated) {
            return invalid();
        }
        Ok(())
    }
}
/// Convert only public event identities/times/sides and observed period boundaries.
/// Future outcomes and opportunity summaries never enter admission or witnesses.
pub fn causal_histories(bytes: &[u8]) -> Result<Vec<PublicHistory>> {
    let root: Value = serde_json::from_slice(bytes).map_err(|_| PublicError::Malformed)?;
    let periods = root
        .get("periods")
        .and_then(Value::as_array)
        .ok_or(PublicError::InvalidHistory)?;
    if periods.is_empty() {
        return invalid();
    }
    let mut fixtures: BTreeMap<u64, BTreeMap<u8, &Value>> = BTreeMap::new();
    for p in periods {
        let fixture = p["match_id"]
            .as_u64()
            .filter(|v| *v > 0)
            .ok_or(PublicError::InvalidHistory)?;
        let period = match p["period"].as_str() {
            Some("1H") => 1,
            Some("2H") => 2,
            _ => return invalid(),
        };
        if fixtures
            .entry(fixture)
            .or_default()
            .insert(period, p)
            .is_some()
        {
            return invalid();
        }
    }
    let mut result = Vec::new();
    for (fixture, periods) in fixtures {
        if periods.len() != 2 {
            return invalid();
        }
        let config = ReducerConfig {
            source: 2,
            fixture,
            archive_digest: digest_bytes(bytes),
            first_seq: 2,
            ttl_ms: 300_000,
        };
        let mut b = Builder {
            history: PublicHistory {
                config,
                revisions: Vec::new(),
            },
            projection: None,
        };
        b.status(0, 1)?;
        b.push(b.revision(ActionV1::Connected, 0, 0, 1))?;
        let mut offset = 0u64;
        let mut ids = BTreeSet::new();
        for period in [1, 2] {
            let p = periods.get(&period).ok_or(PublicError::InvalidHistory)?;
            if let Some(v) = p.get("starting_score") {
                if score(v)? != b.state()?.corrected_score() {
                    return invalid();
                }
            }
            b.status(offset, if period == 1 { 2 } else { 4 })?;
            let last = millis(&p["last_event_sec"])?;
            let last_sec = p["last_event_sec"]
                .as_f64()
                .ok_or(PublicError::InvalidHistory)?;
            let mut previous_sec = 0.0;
            for g in p["goals"].as_array().ok_or(PublicError::InvalidHistory)? {
                let id = g["event_id"]
                    .as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .filter(|id| *id > 0 && *id < (1u64 << 63))
                    .ok_or(PublicError::InvalidHistory)?;
                if !ids.insert(id) {
                    return invalid();
                }
                let clock = millis(&g["event_sec"])?;
                let sec = g["event_sec"].as_f64().ok_or(PublicError::InvalidHistory)?;
                if sec < previous_sec || sec > last_sec {
                    return invalid();
                }
                previous_sec = sec;
                let side = match g["scoring_side"].as_str() {
                    Some("home") => 1,
                    Some("away") => 2,
                    _ => return invalid(),
                };
                let mut r = b.revision(
                    ActionV1::Goal,
                    offset
                        .checked_add(clock)
                        .ok_or(PublicError::InvalidHistory)?,
                    clock,
                    if period == 1 { 2 } else { 4 },
                );
                r.action_id = id;
                r.scoring_side = Some(side);
                b.push(r)?;
            }
            let end_ts = offset
                .checked_add(last)
                .ok_or(PublicError::InvalidHistory)?;
            b.end(period, end_ts, last)?;
            offset = end_ts.checked_add(1).ok_or(PublicError::InvalidHistory)?;
        }
        result.push(b.history);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    fn sample() -> Value {
        json!({"periods": [
            {"match_id":42,"period":"1H","starting_score":[0,0],"last_event_sec":2800.5,
             "goals":[{"event_id":"101","event_sec":100.25,"scoring_side":"home","score_after":[1,0]}]},
            {"match_id":42,"period":"2H","starting_score":[1,0],"last_event_sec":2900.25,
             "goals":[{"event_id":"102","event_sec":90.5,"scoring_side":"away","score_after":[1,1]}]}
        ]})
    }
    fn parse(v: &Value) -> Result<Vec<PublicHistory>> {
        causal_histories(&serde_json::to_vec(v).unwrap())
    }
    fn fold(h: &PublicHistory) -> reducer::DesiredSourceV1 {
        let mut p = None;
        for r in &h.revisions {
            let effects = reducer::reduce(p.as_ref(), r, &h.config).unwrap();
            assert!(effects.quarantine.is_empty());
            p = Some(Projection {
                cursor: r.key,
                digest: digest_bytes(&effects.projection),
                bytes: effects.projection,
            });
        }
        reducer::decode_projection(p.as_ref().unwrap(), &h.config).unwrap()
    }
    #[test]
    fn complete_two_period_history_has_typed_contiguous_stream_and_valid_witnesses() {
        let histories = parse(&sample()).unwrap();
        assert_eq!(histories.len(), 1);
        let h = &histories[0];
        assert_eq!(
            (
                h.config.source,
                h.config.fixture,
                h.config.first_seq,
                h.config.ttl_ms
            ),
            (2, 42, 2, 300_000)
        );
        assert_eq!(
            h.config.archive_digest,
            digest_bytes(&serde_json::to_vec(&sample()).unwrap())
        );
        let mut ts = 0;
        for (i, r) in h.revisions.iter().enumerate() {
            assert_eq!(r.key.seq, i as u64 + 2);
            let e = events::decode_normalized(r).unwrap();
            assert!(e.ts >= ts);
            ts = e.ts;
        }
        let state = fold(h);
        assert_eq!(state.corrected_score(), [1, 1]);
        assert!(state.fault.is_none());
        assert!(!state.stats_conflict);
        assert!(state.ends[&1].validated);
        assert!(state.ends[&2].validated);
        assert_eq!(state.ends[&1].corrected_score, [1, 0]);
        assert_eq!(state.goals[&101].period, 1);
        assert_eq!(state.goals[&102].period, 2);
    }
    #[test]
    fn future_labels_do_not_change_causal_events() {
        let a = sample();
        let mut b = a.clone();
        for p in b["periods"].as_array_mut().unwrap() {
            p["expected_score"] = json!([900, 800]);
            p["opportunities"] = json!([{"outcome":"VOID"}]);
            for g in p["goals"].as_array_mut().unwrap() {
                g["score_after"] = json!([500, 600]);
            }
        }
        let a = parse(&a).unwrap();
        let b = parse(&b).unwrap();
        // Archive pin necessarily changes with bytes; compare feed without witness archive binding.
        let feed = |h: &PublicHistory| {
            h.revisions
                .iter()
                .map(|r| {
                    let mut e = events::decode_normalized(r).unwrap();
                    e.witness = None;
                    events::canonical_feed_bytes(&e).unwrap()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(feed(&a[0]), feed(&b[0]));
        assert_eq!(fold(&a[0]).corrected_score(), fold(&b[0]).corrected_score());
    }
    #[test]
    fn malformed_duplicate_missing_period_and_invalid_time_are_fixed_refusals() {
        assert!(matches!(
            causal_histories(b"bad"),
            Err(PublicError::Malformed)
        ));
        let mut missing = sample();
        missing["periods"].as_array_mut().unwrap().pop();
        let mut duplicate = sample();
        duplicate["periods"][1]["goals"][0]["event_id"] = json!("101");
        let mut bad_time = sample();
        bad_time["periods"][0]["goals"][0]["event_sec"] = json!(-1);
        let mut nonfinite = sample();
        nonfinite["periods"][0]["last_event_sec"] = Value::Null;
        let mut duplicate_period = sample();
        duplicate_period["periods"][1]["period"] = json!("1H");
        let mut late_goal = sample();
        late_goal["periods"][0]["last_event_sec"] = json!(1);
        let mut bad_order = sample();
        bad_order["periods"][0]["goals"]
            .as_array_mut()
            .unwrap()
            .push(json!({"event_id":"103","event_sec":50,"scoring_side":"away"}));
        let mut wrong_start = sample();
        wrong_start["periods"][1]["starting_score"] = json!([0, 0]);
        for v in [
            missing,
            duplicate,
            bad_time,
            nonfinite,
            duplicate_period,
            late_goal,
            bad_order,
            wrong_start,
        ] {
            assert!(matches!(parse(&v), Err(PublicError::InvalidHistory)));
        }
    }
    #[test]
    fn public_pinned_sample_covers_fifty_one_fixtures_and_one_hundred_six_goals() {
        let bytes = include_bytes!("../../../../docs/research/FP008_PUBLIC_REPLAY.json");
        let histories = causal_histories(bytes).unwrap();
        assert_eq!(histories.len(), 51);
        let mut goals = 0;
        for h in &histories {
            let s = fold(h);
            goals += s.goals.len();
            assert!(s.ends[&1].validated && s.ends[&2].validated);
            assert!(s.fault.is_none());
            assert!(!s.stats_conflict);
        }
        assert_eq!(goals, 106);
    }
}
