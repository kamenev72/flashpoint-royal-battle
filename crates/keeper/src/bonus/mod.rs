//! Keeper side of the late-buyer bonus, rule 1 (plan FP-064): check each buy's
//! record against the on-chain chains, plan the crank pass and decide its steps
//! (`crank`). The records come from the accounting replay
//! (`indexer::accounting::late_bonus_records`); the record, chain and pass math
//! stay in the program's `bonus` module.

pub mod cli;
pub mod crank;
pub mod driver;

use anchor_lang::prelude::Pubkey;
use market_client::{
    bonus::{self, BuyRecord, Frozen, MarketBonus},
    state::{status, Market, Position},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BonusKeeperError {
    /// The market is not rule 1, or its reserved bytes do not decode.
    NotLateBonus,
    /// The events are out of order or miss the enabling event.
    Timeline,
    /// The rebuilt records do not hash to the on-chain chain.
    ChainMismatch,
    /// The market is not resolved with a winner yet.
    NotResolved,
    /// The pass math refused (overflow or no accepted level).
    Pass,
    /// The signer is not the config's creator authority.
    Unauthorized,
    /// The market already has buys, so rule 1 cannot be enabled.
    HasBuys,
    /// Rule 1 is enabled only on a PAUSED market.
    NotPaused,
    /// This cranker's pass is not one the program could have written.
    PassState,
}

/// One market event as the clock needs it, in `event_seq` order. `unix_ts` is
/// the event envelope's time, which is the instruction's `Clock::unix_timestamp`.
/// Test oracle only: production records come from the accounting replay.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimelineEvent {
    LateBonusEnabled {
        unix_ts: i64,
    },
    Paused {
        unix_ts: i64,
    },
    Resumed {
        unix_ts: i64,
    },
    Bought {
        unix_ts: i64,
        authority: Pubkey,
        outcome: u8,
        shares: u128,
        gross: u64,
    },
}

/// A buy's record and whose position it went to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalletRecord {
    pub authority: Pubkey,
    pub record: BuyRecord,
}

/// Replays the program's open-time clock over a rule-1 market's events and
/// returns every buy's record in chain order. It mirrors `late_bonus`: the rule
/// is enabled only while paused, every resume starts an open segment, a pause
/// (emitted only on a real OPEN -> PAUSED transition) adds the segment, and a
/// pause whose bookkeeping overflows is skipped exactly as on chain. Test oracle
/// only.
#[cfg(test)]
pub fn replay_records(events: &[TimelineEvent]) -> Result<Vec<WalletRecord>, BonusKeeperError> {
    let mut enabled = false;
    let mut paused = false;
    let mut open_secs = 0_u32;
    let mut last_resume_ts = 0_i64;
    let mut records = Vec::new();
    for event in events {
        match *event {
            TimelineEvent::LateBonusEnabled { unix_ts } => {
                if enabled || !paused || !records.is_empty() {
                    return Err(BonusKeeperError::Timeline);
                }
                enabled = true;
                last_resume_ts = unix_ts;
            }
            TimelineEvent::Paused { unix_ts } => {
                if enabled {
                    if let Ok(next) = bonus::open_secs_at(open_secs, last_resume_ts, unix_ts) {
                        open_secs = next;
                    }
                }
                paused = true;
            }
            TimelineEvent::Resumed { unix_ts } => {
                if enabled {
                    last_resume_ts = unix_ts;
                }
                paused = false;
            }
            _ if !enabled => return Err(BonusKeeperError::Timeline),
            TimelineEvent::Bought {
                unix_ts,
                authority,
                outcome,
                shares,
                gross,
            } => {
                let since = bonus::open_secs_at(open_secs, last_resume_ts, unix_ts)
                    .map_err(|_| BonusKeeperError::Timeline)?;
                records.push(WalletRecord {
                    authority,
                    record: BuyRecord {
                        outcome,
                        since,
                        shares,
                        gross,
                    },
                });
            }
        }
    }
    Ok(records)
}

/// Rows of `indexer::accounting::late_bonus_records` as wallet records.
pub fn wallet_records(rows: &[([u8; 32], BuyRecord)]) -> Vec<WalletRecord> {
    rows.iter()
        .map(|(authority, record)| WalletRecord {
            authority: Pubkey::new_from_array(*authority),
            record: *record,
        })
        .collect()
}

fn chain_of<'a>(records: impl IntoIterator<Item = &'a BuyRecord>) -> [u8; 32] {
    records
        .into_iter()
        .fold(bonus::EMPTY_CHAIN, |chain, record| {
            bonus::chain_step(&chain, record)
        })
}

fn market_fields(market: &Market) -> Result<MarketBonus, BonusKeeperError> {
    let value =
        MarketBonus::decode(&market._reserved).map_err(|_| BonusKeeperError::NotLateBonus)?;
    if value.rule != bonus::RULE_LATE_BONUS {
        return Err(BonusKeeperError::NotLateBonus);
    }
    Ok(value)
}

/// The market's records, checked against its on-chain chain and buy count.
pub fn market_records(
    market: &Market,
    replayed: &[WalletRecord],
) -> Result<Vec<BuyRecord>, BonusKeeperError> {
    let value = market_fields(market)?;
    let records: Vec<BuyRecord> = replayed.iter().map(|row| row.record).collect();
    if u64::try_from(records.len()).ok() != Some(market.buy_count)
        || chain_of(&records) != value.buy_chain
    {
        return Err(BonusKeeperError::ChainMismatch);
    }
    Ok(records)
}

/// One position's records in order, checked against its on-chain chain.
pub fn position_records(
    market: &Market,
    position: &Position,
    replayed: &[WalletRecord],
) -> Result<Vec<BuyRecord>, BonusKeeperError> {
    market_fields(market)?;
    let records: Vec<BuyRecord> = replayed
        .iter()
        .filter(|row| row.authority == position.authority)
        .map(|row| row.record)
        .collect();
    let chain = bonus::decode_position_chain(&position._reserved)
        .map_err(|_| BonusKeeperError::NotLateBonus)?;
    if u32::try_from(records.len()).ok() != Some(position.buy_count) || chain_of(&records) != chain
    {
        return Err(BonusKeeperError::ChainMismatch);
    }
    Ok(records)
}

/// The values a claim freezes, read the way the program reads them: the cutoff
/// clock is the open seconds at the last pause.
pub fn frozen(market: &Market) -> Result<Frozen, BonusKeeperError> {
    let value = market_fields(market)?;
    if market.status != status::RESOLVED || market.s_winner == 0 {
        return Err(BonusKeeperError::NotResolved);
    }
    Ok(Frozen {
        winning_outcome: market.winning_outcome,
        r_final: market.r_final,
        s_winner: market.s_winner,
        answer_since: value.open_secs,
    })
}

/// A crank pass checked end to end: the level and the record batches of an
/// uninterrupted run. A driver resumes from the pass's on-chain count instead
/// (`crank::crank_step`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CrankPlan {
    pub lam: u128,
    pub batches: Vec<Vec<BuyRecord>>,
}

/// Finds the highest accepted level and splits the records into batches. The
/// plan is checked here with the program's own pass math, so a sent batch only
/// fails if the market became final first (7005) or the pass moved (7008).
pub fn plan_crank(
    market: &Market,
    records: &[BuyRecord],
    batch: usize,
) -> Result<CrankPlan, BonusKeeperError> {
    let value = market_fields(market)?;
    let frozen = frozen(market)?;
    if batch == 0 {
        return Err(BonusKeeperError::Pass);
    }
    let lam = bonus::find_lam(records, &frozen).map_err(|_| BonusKeeperError::Pass)?;
    let mut progress = bonus::PassProgress::new(lam);
    for chunk in records.chunks(batch) {
        progress
            .feed(chunk, &frozen, market.buy_count)
            .map_err(|_| BonusKeeperError::Pass)?;
    }
    progress
        .finish(&value.buy_chain, market.buy_count)
        .map_err(|_| BonusKeeperError::Pass)?;
    Ok(CrankPlan {
        lam,
        batches: records.chunks(batch).map(<[BuyRecord]>::to_vec).collect(),
    })
}

#[cfg(test)]
mod tests;
