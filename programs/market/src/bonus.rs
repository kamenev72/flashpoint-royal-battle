#![deny(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

//! Late-buyer bonus, rule 1 (plan FP-064): pure integer math and the byte layout
//! of the rule's fields inside the existing `_reserved` bytes of `Market` and
//! `Position`. Nothing here reads or writes accounts.
//!
//! Every winning buy pays a tax on its status-quo profit (`base - gross`, where
//! `base = floor(R x shares / S)`). The pot first lifts winning buys below their
//! gross toward 1x, then pays each buy made at least `HOLD_SECS` of open time
//! before the pause that ended the market `profit x min(1, lam x since)`. The
//! water level `lam` (Q64 per second) is fixed for a crank pass, and the pass is
//! accepted only if those bonuses fit the pot and a slightly higher level would
//! not. Whatever the pot does not pay out is simply never taxed.
//!
//! Rounding always favours the vault: base, top-up and bonus are floored, the tax
//! is ceiled from a ceiled rate, so any set of claims made against one accepted
//! set of scalars pays at most `R` in total and no claim is negative.

use curve_math::claim_floor;

pub const RULE_STATUS_QUO: u8 = 0;
pub const RULE_LATE_BONUS: u8 = 1;

pub const FINAL_OPEN: u8 = 0;
pub const FINAL_PASS: u8 = 1;
pub const FINAL_FALLBACK: u8 = 2;

/// Q64 one.
pub const ONE: u128 = 1 << 64;
/// The tax on a winning buy's profit, 20%, before the 1x floor raises it.
pub const TAX_Q: u128 = ONE / 5;
/// A bonus never exceeds the buy's own profit.
pub const CAP_Q: u128 = ONE;
/// Open seconds a buy must precede the market's last pause to earn a bonus:
/// the 180 s hold plus 15 s for the pause to land after the answer.
pub const HOLD_SECS: u32 = 195;
/// After this long without a finished pass anyone may switch the market to the
/// status-quo claims.
pub const FALLBACK_SECS: i64 = 7 * 86_400;
/// After this long a position may claim without its records.
pub const VALVE_SECS: i64 = 30 * 86_400;

pub const RECORD_LEN: usize = 29;
pub const EMPTY_CHAIN: [u8; 32] = [0; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BonusError {
    /// Checked arithmetic left its range.
    Overflow,
    /// A record names more shares than the winning supply.
    InvalidRecord,
    /// More records than the account has counted buys.
    TooManyRecords,
    /// The replayed records do not end at the stored chain, count or shares.
    ChainMismatch,
    /// The bonuses at this water level do not fit the pot.
    LamTooHigh,
    /// A slightly higher water level would still fit, so this one underpays.
    LamNotTight,
    /// Reserved bytes hold neither a status-quo nor a valid rule-1 layout.
    InvalidLayout,
}

type Result<T> = core::result::Result<T, BonusError>;

/// One buy as the chains commit to it: 29 bytes, little endian, which is also
/// its Borsh encoding in instruction data.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    anchor_lang::AnchorSerialize,
    anchor_lang::AnchorDeserialize,
)]
pub struct BuyRecord {
    pub outcome: u8,
    /// Open seconds since the market opened, pauses excluded.
    pub since: u32,
    pub shares: u128,
    pub gross: u64,
}

impl BuyRecord {
    pub fn to_bytes(&self) -> [u8; RECORD_LEN] {
        let mut out = [0_u8; RECORD_LEN];
        out[0] = self.outcome;
        out[1..5].copy_from_slice(&self.since.to_le_bytes());
        out[5..21].copy_from_slice(&self.shares.to_le_bytes());
        out[21..29].copy_from_slice(&self.gross.to_le_bytes());
        out
    }
}

/// `sha256(chain || record)`: the `sol_sha256` syscall on chain, `sha2` on a host.
pub fn chain_step(chain: &[u8; 32], record: &BuyRecord) -> [u8; 32] {
    solana_sha256_hasher::hashv(&[chain, &record.to_bytes()]).to_bytes()
}

/// Open seconds at `now`: `open_secs` plus the current segment, which began at
/// `last_resume_ts`. A clock at or before the segment start adds nothing, so a
/// fence (resume and pause at one timestamp) or a clock stepping back never
/// moves open time.
pub fn open_secs_at(open_secs: u32, last_resume_ts: i64, now: i64) -> Result<u32> {
    if now <= last_resume_ts {
        return Ok(open_secs);
    }
    let segment = now
        .checked_sub(last_resume_ts)
        .ok_or(BonusError::Overflow)?;
    let segment = u32::try_from(segment).map_err(|_| BonusError::Overflow)?;
    open_secs.checked_add(segment).ok_or(BonusError::Overflow)
}

/// What a resolved market freezes for the bonus: the winner, `R`, `S` and the
/// open seconds at its last pause.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frozen {
    pub winning_outcome: u8,
    pub r_final: u64,
    pub s_winner: u128,
    pub answer_since: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A losing buy, or a winning buy exactly at its gross.
    NoEffect,
    /// A winning buy below its gross: the 1x floor needs `need`.
    Under { need: u64 },
    /// A winning buy above its gross.
    Profit { profit: u64, eligible: bool },
}

fn ceil_div(numerator: u128, denominator: u128) -> Result<u128> {
    let quotient = numerator
        .checked_div(denominator)
        .ok_or(BonusError::Overflow)?;
    Ok(quotient + u128::from(numerator % denominator != 0))
}

fn base_of(shares: u128, frozen: &Frozen) -> Result<u64> {
    if shares == 0 {
        return Ok(0);
    }
    claim_floor(frozen.r_final, shares, frozen.s_winner).map_err(|_| BonusError::InvalidRecord)
}

fn classify(record: &BuyRecord, frozen: &Frozen) -> Result<Kind> {
    if record.outcome != frozen.winning_outcome {
        return Ok(Kind::NoEffect);
    }
    let base = base_of(record.shares, frozen)?;
    Ok(if base > record.gross {
        // No subtraction, so an answer within the hold cannot underflow; strict,
        // because both times are whole seconds rounded down.
        let eligible =
            u64::from(record.since) + u64::from(HOLD_SECS) < u64::from(frozen.answer_since);
        Kind::Profit {
            profit: base - record.gross,
            eligible,
        }
    } else if base < record.gross {
        Kind::Under {
            need: record.gross - base,
        }
    } else {
        Kind::NoEffect
    })
}

/// Every level at or above `CAP_Q` pays the same, since a bonus needs `since >= 1`.
pub fn clamp_lam(lam: u128) -> u128 {
    lam.min(CAP_Q)
}

/// The level a pass also sums at, to prove its own level is not too low.
pub fn lam_hi(lam: u128) -> u128 {
    let lam = clamp_lam(lam);
    lam + (lam >> 24).max(1)
}

fn give(profit: u64, since: u32, lam: u128) -> Result<u128> {
    let level = lam
        .checked_mul(u128::from(since))
        .ok_or(BonusError::Overflow)?
        .min(CAP_Q);
    Ok(u128::from(profit)
        .checked_mul(level)
        .ok_or(BonusError::Overflow)?
        >> 64)
}

/// Sums a pass collects over the market's records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PassSums {
    /// Profit of the profitable winning buys (`P`).
    pub profit: u128,
    /// What the 1x floor needs (`N`).
    pub need: u128,
    /// Bonuses of the eligible buys at the pass level (`G`).
    pub give: u128,
    /// The same at `lam_hi` (`G_hi`).
    pub give_hi: u128,
    /// The same at the cap: the most the eligible buys can take.
    pub give_max: u128,
}

impl PassSums {
    fn add(&mut self, record: &BuyRecord, frozen: &Frozen, lam: u128) -> Result<()> {
        match classify(record, frozen)? {
            Kind::NoEffect => {}
            Kind::Under { need } => {
                self.need = self
                    .need
                    .checked_add(u128::from(need))
                    .ok_or(BonusError::Overflow)?;
            }
            Kind::Profit { profit, eligible } => {
                self.profit = self
                    .profit
                    .checked_add(u128::from(profit))
                    .ok_or(BonusError::Overflow)?;
                if eligible {
                    let lam = clamp_lam(lam);
                    for (sum, level) in [
                        (&mut self.give, lam),
                        (&mut self.give_hi, lam_hi(lam)),
                        (&mut self.give_max, CAP_Q),
                    ] {
                        *sum = sum
                            .checked_add(give(profit, record.since, level)?)
                            .ok_or(BonusError::Overflow)?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// The three claim scalars; all zero is the status quo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scalars {
    /// Effective tax rate on profit (Q64), at most `ONE`.
    pub tau: u128,
    /// Fraction of the 1x floor paid (Q64), at most `ONE`.
    pub k: u128,
    /// Water level (Q64 per open second), at most `CAP_Q`.
    pub lam: u128,
}

/// `(k, top, pot2)`: the floor fraction, what the floor pays at most and the pot
/// left for bonuses.
fn floor_and_pot(profit: u128, need: u128) -> Result<(u128, u128, u128)> {
    let need_rate = ceil_div(need.checked_mul(ONE).ok_or(BonusError::Overflow)?, profit)?;
    let rate = need_rate.clamp(TAX_Q, ONE);
    let pot = rate.checked_mul(profit).ok_or(BonusError::Overflow)? >> 64;
    let k = if need == 0 {
        0
    } else {
        (pot.checked_mul(ONE).ok_or(BonusError::Overflow)? / need).min(ONE)
    };
    let top = need.checked_mul(k).ok_or(BonusError::Overflow)? >> 64;
    let pot2 = pot.checked_sub(top).ok_or(BonusError::Overflow)?;
    Ok((k, top, pot2))
}

/// The scalars of a complete pass at level `lam`, or why the level is refused.
pub fn finalize(sums: &PassSums, lam: u128) -> Result<Scalars> {
    if sums.profit == 0 {
        // No profitable winning buy: no tax, no floor money, no bonus.
        return Ok(Scalars::default());
    }
    let (k, top, pot2) = floor_and_pot(sums.profit, sums.need)?;
    if sums.give > pot2 {
        return Err(BonusError::LamTooHigh);
    }
    if !(sums.give_hi > pot2 || sums.give == sums.give_max) {
        return Err(BonusError::LamNotTight);
    }
    let collected = top.checked_add(sums.give).ok_or(BonusError::Overflow)?;
    let tau = ceil_div(
        collected.checked_mul(ONE).ok_or(BonusError::Overflow)?,
        sums.profit,
    )?;
    Ok(Scalars {
        tau,
        k,
        lam: clamp_lam(lam),
    })
}

/// A crank pass: the level it was opened with, the chain and count replayed so
/// far and its sums.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PassProgress {
    pub lam: u128,
    pub chain: [u8; 32],
    pub count: u64,
    pub sums: PassSums,
}

impl PassProgress {
    pub fn new(lam: u128) -> Self {
        Self {
            lam: clamp_lam(lam),
            chain: EMPTY_CHAIN,
            count: 0,
            sums: PassSums::default(),
        }
    }

    /// Replays the next records; on any error nothing changes.
    pub fn feed(&mut self, records: &[BuyRecord], frozen: &Frozen, buy_count: u64) -> Result<()> {
        let mut next = *self;
        for record in records {
            next.count = next.count.checked_add(1).ok_or(BonusError::Overflow)?;
            if next.count > buy_count {
                return Err(BonusError::TooManyRecords);
            }
            next.chain = chain_step(&next.chain, record);
            next.sums.add(record, frozen, next.lam)?;
        }
        *self = next;
        Ok(())
    }

    /// The scalars, once every buy is replayed and the chain matches the market's.
    pub fn finish(&self, market_chain: &[u8; 32], buy_count: u64) -> Result<Scalars> {
        if self.count != buy_count || self.chain != *market_chain {
            return Err(BonusError::ChainMismatch);
        }
        finalize(&self.sums, self.lam)
    }
}

/// One buy's change to the status-quo claim: minus its tax, plus its floor
/// top-up or its bonus.
pub fn adjustment(record: &BuyRecord, frozen: &Frozen, scalars: &Scalars) -> Result<i128> {
    match classify(record, frozen)? {
        Kind::NoEffect => Ok(0),
        Kind::Under { need } => {
            let top_up = u128::from(need)
                .checked_mul(scalars.k)
                .ok_or(BonusError::Overflow)?
                >> 64;
            i128::try_from(top_up).map_err(|_| BonusError::Overflow)
        }
        Kind::Profit { profit, eligible } => {
            let tax = ceil_div(
                u128::from(profit)
                    .checked_mul(scalars.tau)
                    .ok_or(BonusError::Overflow)?,
                ONE,
            )?;
            let bonus = if eligible {
                give(profit, record.since, scalars.lam)?
            } else {
                0
            };
            let bonus = i128::try_from(bonus).map_err(|_| BonusError::Overflow)?;
            let tax = i128::try_from(tax).map_err(|_| BonusError::Overflow)?;
            bonus.checked_sub(tax).ok_or(BonusError::Overflow)
        }
    }
}

/// A position's winnings: the status-quo claim on its winning shares plus the
/// sum of its buys' adjustments.
pub fn claim_winnings(winning_shares: u128, frozen: &Frozen, adjustment: i128) -> Result<u64> {
    let base = base_of(winning_shares, frozen)?;
    let total = i128::from(base)
        .checked_add(adjustment)
        .ok_or(BonusError::Overflow)?;
    u64::try_from(total).map_err(|_| BonusError::Overflow)
}

/// A claim replaying a position's records, possibly over several transactions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClaimProgress {
    pub chain: [u8; 32],
    pub count: u32,
    pub adjustment: i128,
    pub winning_shares: u128,
}

impl ClaimProgress {
    /// Replays the next records; on any error nothing changes.
    pub fn feed(
        &mut self,
        records: &[BuyRecord],
        frozen: &Frozen,
        scalars: &Scalars,
        buy_count: u32,
    ) -> Result<()> {
        let mut next = *self;
        for record in records {
            next.count = next.count.checked_add(1).ok_or(BonusError::Overflow)?;
            if next.count > buy_count {
                return Err(BonusError::TooManyRecords);
            }
            next.chain = chain_step(&next.chain, record);
            next.adjustment = next
                .adjustment
                .checked_add(adjustment(record, frozen, scalars)?)
                .ok_or(BonusError::Overflow)?;
            if record.outcome == frozen.winning_outcome {
                next.winning_shares = next
                    .winning_shares
                    .checked_add(record.shares)
                    .ok_or(BonusError::Overflow)?;
            }
        }
        *self = next;
        Ok(())
    }

    /// The winnings, once every buy of the position is replayed against its chain.
    pub fn finish(
        &self,
        position_chain: &[u8; 32],
        buy_count: u32,
        position_winning_shares: u128,
        frozen: &Frozen,
    ) -> Result<u64> {
        if self.count != buy_count
            || self.chain != *position_chain
            || self.winning_shares != position_winning_shares
        {
            return Err(BonusError::ChainMismatch);
        }
        claim_winnings(position_winning_shares, frozen, self.adjustment)
    }
}

/// Winnings without records: the base minus the tax on the whole base, minus one
/// micro per buy for the per-buy tax ceilings, so never above the records claim.
pub fn valve_winnings(
    winning_shares: u128,
    buy_count: u32,
    frozen: &Frozen,
    tau: u128,
) -> Result<u64> {
    let base = base_of(winning_shares, frozen)?;
    let tax = ceil_div(
        u128::from(base)
            .checked_mul(tau)
            .ok_or(BonusError::Overflow)?,
        ONE,
    )?;
    let tax = u64::try_from(tax).map_err(|_| BonusError::Overflow)?;
    Ok(base
        .saturating_sub(tax)
        .saturating_sub(u64::from(buy_count)))
}

/// The highest level whose bonuses fit the pot: the level a pass should be
/// opened with (binary search over the same integer formula).
pub fn find_lam(records: &[BuyRecord], frozen: &Frozen) -> Result<u128> {
    let mut sums = PassSums::default();
    let mut eligible = Vec::new();
    for record in records {
        sums.add(record, frozen, 0)?;
        if let Kind::Profit {
            profit,
            eligible: true,
        } = classify(record, frozen)?
        {
            eligible.push((profit, record.since));
        }
    }
    if sums.profit == 0 || eligible.is_empty() {
        return Ok(0);
    }
    let (_, _, pot2) = floor_and_pot(sums.profit, sums.need)?;
    let total = |lam: u128| -> Result<u128> {
        eligible.iter().try_fold(0_u128, |acc, &(profit, since)| {
            acc.checked_add(give(profit, since, lam)?)
                .ok_or(BonusError::Overflow)
        })
    };
    if total(CAP_Q)? <= pot2 {
        return Ok(CAP_Q);
    }
    let (mut low, mut high) = (0_u128, CAP_Q);
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if total(middle)? <= pot2 {
            low = middle;
        } else {
            high = middle;
        }
    }
    Ok(low)
}

/// Byte offsets of the rule's fields; everything past `*_USED` stays zero.
pub mod layout {
    pub const MARKET_RESERVED: usize = 128;
    pub const MARKET_RULE: usize = 0;
    pub const MARKET_FINAL: usize = 1;
    /// `u32`: open seconds up to the last pause.
    pub const MARKET_OPEN_SECS: usize = 2;
    /// `i64`: unix time the current open segment began.
    pub const MARKET_LAST_RESUME_TS: usize = 6;
    /// `i64`: unix time of the resolve.
    pub const MARKET_RESOLVED_TS: usize = 14;
    /// `[u8; 32]`: chain over every buy's record.
    pub const MARKET_BUY_CHAIN: usize = 22;
    /// `u128` each: the claim scalars.
    pub const MARKET_TAU: usize = 54;
    pub const MARKET_K: usize = 70;
    pub const MARKET_LAM: usize = 86;
    pub const MARKET_USED: usize = 102;

    pub const POSITION_RESERVED: usize = 64;
    /// `[u8; 32]`: chain over the position's own buys.
    pub const POSITION_BUY_CHAIN: usize = 0;
    pub const POSITION_USED: usize = 32;
}

/// The rule's fields of a `Market`. All zero, rule 0, is the status quo.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarketBonus {
    pub rule: u8,
    pub final_state: u8,
    pub open_secs: u32,
    pub last_resume_ts: i64,
    pub resolved_ts: i64,
    pub buy_chain: [u8; 32],
    pub scalars: Scalars,
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    let mut out = [0_u8; N];
    out.copy_from_slice(&bytes[at..at + N]);
    out
}

impl MarketBonus {
    /// Reads and checks the layout: rule 0 must be all zero; rule 1 keeps its tail
    /// zero, a known `final_state`, scalars in range and zero scalars unless a
    /// pass set them.
    pub fn decode(reserved: &[u8; layout::MARKET_RESERVED]) -> Result<Self> {
        use layout::*;
        let value = Self {
            rule: reserved[MARKET_RULE],
            final_state: reserved[MARKET_FINAL],
            open_secs: u32::from_le_bytes(array(reserved, MARKET_OPEN_SECS)),
            last_resume_ts: i64::from_le_bytes(array(reserved, MARKET_LAST_RESUME_TS)),
            resolved_ts: i64::from_le_bytes(array(reserved, MARKET_RESOLVED_TS)),
            buy_chain: array(reserved, MARKET_BUY_CHAIN),
            scalars: Scalars {
                tau: u128::from_le_bytes(array(reserved, MARKET_TAU)),
                k: u128::from_le_bytes(array(reserved, MARKET_K)),
                lam: u128::from_le_bytes(array(reserved, MARKET_LAM)),
            },
        };
        let valid = match value.rule {
            RULE_STATUS_QUO => reserved.iter().all(|&byte| byte == 0),
            RULE_LATE_BONUS => {
                reserved[MARKET_USED..].iter().all(|&byte| byte == 0)
                    && value.scalars.tau <= ONE
                    && value.scalars.k <= ONE
                    && value.scalars.lam <= CAP_Q
                    && match value.final_state {
                        FINAL_PASS => true,
                        FINAL_OPEN | FINAL_FALLBACK => value.scalars == Scalars::default(),
                        _ => false,
                    }
            }
            _ => false,
        };
        if valid {
            Ok(value)
        } else {
            Err(BonusError::InvalidLayout)
        }
    }

    pub fn encode(&self) -> [u8; layout::MARKET_RESERVED] {
        use layout::*;
        let mut out = [0_u8; MARKET_RESERVED];
        out[MARKET_RULE] = self.rule;
        out[MARKET_FINAL] = self.final_state;
        out[MARKET_OPEN_SECS..MARKET_OPEN_SECS + 4].copy_from_slice(&self.open_secs.to_le_bytes());
        out[MARKET_LAST_RESUME_TS..MARKET_LAST_RESUME_TS + 8]
            .copy_from_slice(&self.last_resume_ts.to_le_bytes());
        out[MARKET_RESOLVED_TS..MARKET_RESOLVED_TS + 8]
            .copy_from_slice(&self.resolved_ts.to_le_bytes());
        out[MARKET_BUY_CHAIN..MARKET_BUY_CHAIN + 32].copy_from_slice(&self.buy_chain);
        out[MARKET_TAU..MARKET_TAU + 16].copy_from_slice(&self.scalars.tau.to_le_bytes());
        out[MARKET_K..MARKET_K + 16].copy_from_slice(&self.scalars.k.to_le_bytes());
        out[MARKET_LAM..MARKET_LAM + 16].copy_from_slice(&self.scalars.lam.to_le_bytes());
        out
    }
}

/// The position's buy chain on a rule-1 market; the rest of its reserved bytes
/// must stay zero. It does not know the market's rule: on a rule-0 market all 64
/// bytes must be zero, so a rule-0 caller requires `EMPTY_CHAIN` itself.
pub fn decode_position_chain(reserved: &[u8; layout::POSITION_RESERVED]) -> Result<[u8; 32]> {
    if reserved[layout::POSITION_USED..]
        .iter()
        .any(|&byte| byte != 0)
    {
        return Err(BonusError::InvalidLayout);
    }
    Ok(array(reserved, layout::POSITION_BUY_CHAIN))
}

/// Whether a market's reserved bytes are a valid layout: all zero on rule 0; on
/// rule 1 a valid decode whose buy chain is empty exactly when it has no buys.
pub fn market_reserved_valid(reserved: &[u8; layout::MARKET_RESERVED], buy_count: u64) -> bool {
    match MarketBonus::decode(reserved) {
        Ok(value) if value.rule == RULE_LATE_BONUS => {
            (value.buy_chain == EMPTY_CHAIN) == (buy_count == 0)
        }
        Ok(_) => true,
        Err(_) => false,
    }
}

/// Whether a position's reserved bytes fit its market's rule byte: all zero on
/// rule 0; on rule 1 a chain with a zero tail, empty exactly when it has no buys.
pub fn position_reserved_valid(
    rule: u8,
    reserved: &[u8; layout::POSITION_RESERVED],
    buy_count: u32,
) -> bool {
    match rule {
        RULE_STATUS_QUO => reserved.iter().all(|&byte| byte == 0),
        RULE_LATE_BONUS => decode_position_chain(reserved)
            .is_ok_and(|chain| (chain == EMPTY_CHAIN) == (buy_count == 0)),
        _ => false,
    }
}

pub fn encode_position_chain(chain: &[u8; 32]) -> [u8; layout::POSITION_RESERVED] {
    let mut out = [0_u8; layout::POSITION_RESERVED];
    out[layout::POSITION_BUY_CHAIN..layout::POSITION_BUY_CHAIN + 32].copy_from_slice(chain);
    out
}

#[cfg(test)]
mod tests;
