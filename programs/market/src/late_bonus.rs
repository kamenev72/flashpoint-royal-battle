#![deny(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

//! Instructions and account updates of the late-buyer bonus, rule 1 (plan FP-064).
//!
//! The math and the reserved-byte layout live in `bonus`; this module binds them
//! to accounts. A rule-0 market never reaches past its rule byte here: every
//! existing market keeps today's code path and bytes.

use anchor_lang::prelude::*;
use anchor_spl::token::{self, Mint, Token, TokenAccount, TransferChecked};

use crate::{
    bonus::{
        self, layout, BonusError, BuyRecord, ClaimProgress, Frozen, MarketBonus, PassProgress,
        PassSums, Scalars, FINAL_FALLBACK, FINAL_OPEN, FINAL_PASS, RULE_LATE_BONUS,
    },
    events::{
        self, BonusBatchApplied, BonusFallback, BonusPassClosed, ClaimCursorClosed, ClaimCursorFed,
        LateBonusEnabled, MarketEnvelope, Settled, SettlementKind,
    },
    instructions::prefunded_pda::create_prefunded_pda,
    lifecycle::{self, SettlePosition},
    state::{
        self, seeds, status, BonusPass, ClaimCursor, Config, Market, Position, ACCOUNT_VERSION,
    },
    MarketError,
};

#[derive(Accounts)]
#[event_cpi]
pub struct EnableLateBonus<'info> {
    #[account(seeds = [seeds::CONFIG], bump = config.bump, constraint = config.version == ACCOUNT_VERSION @ MarketError::InvalidVersion)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut, seeds = [seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == ACCOUNT_VERSION @ MarketError::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(address = config.creator_authority @ MarketError::UnauthorizedCreator)]
    pub creator: Signer<'info>,
}

#[derive(Accounts)]
#[event_cpi]
pub struct BonusBatch<'info> {
    #[account(mut, seeds = [seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == ACCOUNT_VERSION @ MarketError::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    /// CHECK: an empty system account, opened here on the first batch, or this
    /// cranker's BonusPass; validated in `bonus_batch`.
    #[account(mut, seeds = [seeds::BONUS_PASS, market.key().as_ref(), cranker.key().as_ref()], bump)]
    pub pass: UncheckedAccount<'info>,
    #[account(mut)]
    pub cranker: Signer<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[event_cpi]
pub struct CloseBonusPass<'info> {
    #[account(mut, seeds = [seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == ACCOUNT_VERSION @ MarketError::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(
        mut,
        seeds = [seeds::BONUS_PASS, market.key().as_ref(), cranker.key().as_ref()],
        bump = pass.bump,
        has_one = market,
        has_one = cranker,
        close = cranker,
        constraint = pass.version == ACCOUNT_VERSION @ MarketError::InvalidVersion
    )]
    pub pass: Box<Account<'info, BonusPass>>,
    #[account(mut)]
    pub cranker: Signer<'info>,
}

#[derive(Accounts)]
#[event_cpi]
pub struct BonusFallbackAccounts<'info> {
    #[account(mut, seeds = [seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == ACCOUNT_VERSION @ MarketError::InvalidVersion)]
    pub market: Box<Account<'info, Market>>,
}

#[derive(Accounts)]
#[event_cpi]
pub struct SettleBonus<'info> {
    #[account(seeds = [seeds::CONFIG], bump = config.bump, constraint = config.version == ACCOUNT_VERSION @ MarketError::SettlementInvalidVersion)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut, seeds = [seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == ACCOUNT_VERSION @ MarketError::SettlementInvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(mut, seeds = [seeds::POSITION, market.key().as_ref(), authority.key().as_ref()], bump = position.bump, has_one = market, has_one = authority, constraint = position.version == ACCOUNT_VERSION @ MarketError::SettlementInvalidVersion)]
    pub position: Box<Account<'info, Position>>,
    #[account(mut)]
    pub authority: Signer<'info>,
    #[account(mut, seeds = [seeds::VAULT, market.key().as_ref()], bump = market.vault_bump, constraint = vault.mint == config.usdc_mint @ MarketError::InvalidVaultMint, constraint = vault.owner == market.key() @ MarketError::InvalidVaultAuthority)]
    pub vault: Box<Account<'info, TokenAccount>>,
    #[account(mut, constraint = destination.mint == config.usdc_mint @ MarketError::InvalidDestinationMint, constraint = destination.owner == authority.key() @ MarketError::InvalidDestinationOwner, constraint = destination.key() != vault.key() @ MarketError::SelfDestination)]
    pub destination: Box<Account<'info, TokenAccount>>,
    #[account(address = config.usdc_mint)]
    pub usdc_mint: Box<Account<'info, Mint>>,
    pub token_program: Program<'info, Token>,
    #[account(
        mut,
        seeds = [seeds::CLAIM_CURSOR, position.key().as_ref()],
        bump = claim_cursor.bump,
        has_one = position,
        has_one = authority,
        close = authority,
        constraint = claim_cursor.version == ACCOUNT_VERSION @ MarketError::SettlementInvalidVersion
    )]
    pub claim_cursor: Option<Account<'info, ClaimCursor>>,
}

#[derive(Accounts)]
#[event_cpi]
pub struct FeedClaimCursor<'info> {
    #[account(mut, seeds = [seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == ACCOUNT_VERSION @ MarketError::SettlementInvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(seeds = [seeds::POSITION, market.key().as_ref(), authority.key().as_ref()], bump = position.bump, has_one = market, has_one = authority, constraint = position.version == ACCOUNT_VERSION @ MarketError::SettlementInvalidVersion)]
    pub position: Box<Account<'info, Position>>,
    #[account(mut)]
    pub authority: Signer<'info>,
    /// CHECK: an empty system account, opened here on the first feed, or this
    /// position's ClaimCursor; validated in `feed_claim_cursor`.
    #[account(mut, seeds = [seeds::CLAIM_CURSOR, position.key().as_ref()], bump)]
    pub claim_cursor: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
#[event_cpi]
pub struct CloseClaimCursor<'info> {
    #[account(mut, seeds = [seeds::MARKET, market.market_id.as_ref()], bump = market.bump, constraint = market.version == ACCOUNT_VERSION @ MarketError::SettlementInvalidVersion)]
    pub market: Box<Account<'info, Market>>,
    #[account(seeds = [seeds::POSITION, market.key().as_ref(), authority.key().as_ref()], bump = position.bump, has_one = market, has_one = authority, constraint = position.version == ACCOUNT_VERSION @ MarketError::SettlementInvalidVersion)]
    pub position: Box<Account<'info, Position>>,
    #[account(mut)]
    pub authority: Signer<'info>,
    #[account(
        mut,
        seeds = [seeds::CLAIM_CURSOR, position.key().as_ref()],
        bump = claim_cursor.bump,
        has_one = position,
        has_one = authority,
        close = authority,
        constraint = claim_cursor.version == ACCOUNT_VERSION @ MarketError::SettlementInvalidVersion
    )]
    pub claim_cursor: Box<Account<'info, ClaimCursor>>,
}

// All program errors have one IDL definition; keep this domain-limited path.
pub mod late_bonus_error {
    pub use crate::MarketError::{
        BonusAlreadyEnabled as AlreadyEnabled, BonusAlreadyFinal as AlreadyFinal,
        BonusChainMismatch as ChainMismatch, BonusHasBuys as HasBuys,
        BonusInvalidLayout as InvalidLayout, BonusInvalidRecord as InvalidRecord,
        BonusLamNotTight as LamNotTight, BonusLamTooHigh as LamTooHigh,
        BonusNotEnabled as NotEnabled, BonusNotFinal as NotFinal, BonusOverflow as Overflow,
        BonusPassMismatch as PassMismatch, BonusRecordsRequired as RecordsRequired,
        BonusTooEarly as TooEarly, BonusTooManyRecords as TooManyRecords,
    };
}
pub use late_bonus_error as LateBonusError;

pub fn bonus_error(source: BonusError) -> Error {
    match source {
        BonusError::Overflow => error!(LateBonusError::Overflow),
        BonusError::InvalidRecord => error!(LateBonusError::InvalidRecord),
        BonusError::TooManyRecords => error!(LateBonusError::TooManyRecords),
        BonusError::ChainMismatch => error!(LateBonusError::ChainMismatch),
        BonusError::LamTooHigh => error!(LateBonusError::LamTooHigh),
        BonusError::LamNotTight => error!(LateBonusError::LamNotTight),
        BonusError::InvalidLayout => error!(LateBonusError::InvalidLayout),
    }
}

/// True only for a rule-1 market; reads the rule byte alone, so the status-quo
/// path never decodes anything.
pub fn is_late_bonus(market: &Market) -> bool {
    market._reserved[layout::MARKET_RULE] == RULE_LATE_BONUS
}

fn fields(market: &Market) -> Result<MarketBonus> {
    let value = MarketBonus::decode(&market._reserved).map_err(bonus_error)?;
    require!(value.rule == RULE_LATE_BONUS, LateBonusError::NotEnabled);
    Ok(value)
}

/// The values a claim freezes. The cutoff clock is the open seconds at the last
/// pause (resolve runs only from PAUSED), never a resolver-supplied answer time.
fn frozen(market: &Market, value: &MarketBonus) -> Frozen {
    Frozen {
        winning_outcome: market.winning_outcome,
        r_final: market.r_final,
        s_winner: market.s_winner,
        answer_since: value.open_secs,
    }
}

fn next_event_seq(market: &Market) -> Result<u64> {
    market
        .event_seq
        .checked_add(1)
        .ok_or(error!(LateBonusError::Overflow))
}

fn envelope(market_key: Pubkey, event_seq: u64, clock: &Clock) -> MarketEnvelope {
    MarketEnvelope {
        schema_version: events::SCHEMA_VERSION,
        market: market_key,
        event_seq,
        slot: clock.slot,
        unix_ts: clock.unix_timestamp,
    }
}

fn deadline(from: i64, after: i64) -> Result<i64> {
    from.checked_add(after)
        .ok_or(error!(LateBonusError::Overflow))
}

// ------------------------------------------------------------------ state transitions

/// Switches a paused market without buys to rule 1; its open time starts at the
/// next resume. Only PAUSED: a buy quoted under rule 0 must not land under rule 1.
pub(crate) fn enable_state(market: &mut Market, now: i64) -> Result<()> {
    require!(market.status == status::PAUSED, MarketError::InvalidStatus);
    let current = MarketBonus::decode(&market._reserved).map_err(bonus_error)?;
    require!(
        current.rule != RULE_LATE_BONUS,
        LateBonusError::AlreadyEnabled
    );
    require!(market.buy_count == 0, LateBonusError::HasBuys);
    let event_seq = next_event_seq(market)?;
    market._reserved = MarketBonus {
        rule: RULE_LATE_BONUS,
        last_resume_ts: now,
        ..MarketBonus::default()
    }
    .encode();
    market.event_seq = event_seq;
    Ok(())
}

/// Called after a real OPEN -> PAUSED transition: adds the segment to open time.
/// It never fails, so bookkeeping cannot block a pause; a failure leaves open time
/// short, which only shrinks eligibility.
pub(crate) fn note_pause(market: &mut Market, now: i64) {
    if !is_late_bonus(market) {
        return;
    }
    if let Ok(mut value) = MarketBonus::decode(&market._reserved) {
        if let Ok(open_secs) = bonus::open_secs_at(value.open_secs, value.last_resume_ts, now) {
            value.open_secs = open_secs;
            market._reserved = value.encode();
        }
    }
}

/// Called after a PAUSED -> OPEN transition: a new open segment starts now.
pub(crate) fn note_resume(market: &mut Market, now: i64) -> Result<()> {
    if !is_late_bonus(market) {
        return Ok(());
    }
    let mut value = fields(market)?;
    value.last_resume_ts = now;
    market._reserved = value.encode();
    Ok(())
}

/// Called when a market resolves with a winner: the clock for the deadlines.
pub(crate) fn note_resolve(market: &mut Market, now: i64) -> Result<()> {
    if !is_late_bonus(market) {
        return Ok(());
    }
    let mut value = fields(market)?;
    value.resolved_ts = now;
    market._reserved = value.encode();
    Ok(())
}

/// The new reserved bytes of a rule-1 buy: its record appended to both chains.
/// `None` for a rule-0 market.
pub(crate) fn buy_chains(
    market: &Market,
    position: &Position,
    outcome: u8,
    shares: u128,
    gross: u64,
    now: i64,
) -> Result<
    Option<(
        [u8; layout::MARKET_RESERVED],
        [u8; layout::POSITION_RESERVED],
    )>,
> {
    if !is_late_bonus(market) {
        return Ok(None);
    }
    let mut value = fields(market)?;
    let record = BuyRecord {
        outcome,
        since: bonus::open_secs_at(value.open_secs, value.last_resume_ts, now)
            .map_err(bonus_error)?,
        shares,
        gross,
    };
    let position_chain = bonus::decode_position_chain(&position._reserved).map_err(bonus_error)?;
    value.buy_chain = bonus::chain_step(&value.buy_chain, &record);
    Ok(Some((
        value.encode(),
        bonus::encode_position_chain(&bonus::chain_step(&position_chain, &record)),
    )))
}

fn pass_progress(pass: &BonusPass) -> PassProgress {
    PassProgress {
        lam: pass.lam,
        chain: pass.chain,
        count: pass.count,
        sums: PassSums {
            profit: pass.profit,
            need: pass.need,
            give: pass.give,
            give_hi: pass.give_hi,
            give_max: pass.give_max,
        },
    }
}

/// One crank batch against a resolved rule-1 market. `existing` is the
/// cranker's pass, `None` when this batch opens it. Returns the updated pass and,
/// when the batch completes the replay, the scalars to store.
pub(crate) fn batch_state(
    market: &Market,
    existing: Option<&BonusPass>,
    lam: u128,
    expected_count: u64,
    records: &[BuyRecord],
) -> Result<(PassProgress, Option<Scalars>)> {
    require!(market.status == status::RESOLVED, MarketError::NotResolved);
    let value = fields(market)?;
    require!(
        value.final_state == FINAL_OPEN,
        LateBonusError::AlreadyFinal
    );
    let lam = bonus::clamp_lam(lam);
    let mut progress = match existing {
        Some(pass) => {
            require!(
                pass.lam == lam && pass.count == expected_count,
                LateBonusError::PassMismatch
            );
            pass_progress(pass)
        }
        None => {
            require!(expected_count == 0, LateBonusError::PassMismatch);
            PassProgress::new(lam)
        }
    };
    let frozen = frozen(market, &value);
    progress
        .feed(records, &frozen, market.buy_count)
        .map_err(bonus_error)?;
    let scalars = if progress.count == market.buy_count {
        Some(
            progress
                .finish(&value.buy_chain, market.buy_count)
                .map_err(bonus_error)?,
        )
    } else {
        None
    };
    Ok((progress, scalars))
}

/// Without a finished pass after `FALLBACK_SECS`, anyone may set the status-quo
/// scalars, which pay exactly today's claims.
pub(crate) fn fallback_state(market: &mut Market, now: i64) -> Result<()> {
    require!(market.status == status::RESOLVED, MarketError::NotResolved);
    let mut value = fields(market)?;
    require!(
        value.final_state == FINAL_OPEN,
        LateBonusError::AlreadyFinal
    );
    require!(
        now >= deadline(value.resolved_ts, bonus::FALLBACK_SECS)?,
        LateBonusError::TooEarly
    );
    let event_seq = next_event_seq(market)?;
    value.final_state = FINAL_FALLBACK;
    value.scalars = Scalars::default();
    market._reserved = value.encode();
    market.event_seq = event_seq;
    Ok(())
}

/// The scalars a claim of a rule-1 market uses; refused until a pass or the
/// fallback set them.
fn final_scalars(market: &Market) -> Result<(MarketBonus, Frozen)> {
    require!(market.status == status::RESOLVED, MarketError::NotResolved);
    let value = fields(market)?;
    require!(
        value.final_state == FINAL_PASS || value.final_state == FINAL_FALLBACK,
        LateBonusError::NotFinal
    );
    let frozen = frozen(market, &value);
    Ok((value, frozen))
}

fn cursor_progress(cursor: &ClaimCursor) -> ClaimProgress {
    ClaimProgress {
        chain: cursor.chain,
        count: cursor.count,
        adjustment: cursor.adjustment,
        winning_shares: cursor.winning_shares,
    }
}

/// Adds records to a claim that does not fit one transaction.
pub(crate) fn feed_cursor_state(
    market: &Market,
    position: &Position,
    existing: Option<&ClaimCursor>,
    expected_count: u32,
    records: &[BuyRecord],
) -> Result<ClaimProgress> {
    require!(!position.settled, MarketError::AlreadySettled);
    let (value, frozen) = final_scalars(market)?;
    let mut progress = match existing {
        Some(cursor) => cursor_progress(cursor),
        None => ClaimProgress::default(),
    };
    require!(
        progress.count == expected_count,
        LateBonusError::PassMismatch
    );
    progress
        .feed(records, &frozen, &value.scalars, position.buy_count)
        .map_err(bonus_error)?;
    Ok(progress)
}

/// The winnings of a rule-1 position from its records (and its cursor, if any).
pub(crate) fn bonus_winnings(
    market: &Market,
    position: &Position,
    cursor: Option<&ClaimCursor>,
    records: &[BuyRecord],
) -> Result<u64> {
    require!(!position.settled, MarketError::AlreadySettled);
    let (value, frozen) = final_scalars(market)?;
    require!(
        market.winning_outcome < market.k && market.s_winner != 0,
        MarketError::ClaimRejected
    );
    let mut progress = cursor.map(cursor_progress).unwrap_or_default();
    progress
        .feed(records, &frozen, &value.scalars, position.buy_count)
        .map_err(bonus_error)?;
    let chain = bonus::decode_position_chain(&position._reserved).map_err(bonus_error)?;
    progress
        .finish(
            &chain,
            position.buy_count,
            position.shares[usize::from(market.winning_outcome)],
            &frozen,
        )
        .map_err(bonus_error)
}

/// The winnings of a rule-1 position that lost its records, after `VALVE_SECS`.
pub(crate) fn valve_winnings(market: &Market, position: &Position, now: i64) -> Result<u64> {
    require!(!position.settled, MarketError::AlreadySettled);
    let (value, frozen) = final_scalars(market)?;
    require!(
        market.winning_outcome < market.k && market.s_winner != 0,
        MarketError::ClaimRejected
    );
    require!(
        now >= deadline(value.resolved_ts, bonus::VALVE_SECS)?,
        LateBonusError::TooEarly
    );
    bonus::valve_winnings(
        position.shares[usize::from(market.winning_outcome)],
        position.buy_count,
        &frozen,
        value.scalars.tau,
    )
    .map_err(bonus_error)
}

/// The status-quo claim of a rule-1 position is allowed only without winning
/// shares (cashback only) or after the fallback.
pub(crate) fn check_status_quo_claim(market: &Market, winning_shares: u128) -> Result<()> {
    if !is_late_bonus(market) || winning_shares == 0 {
        return Ok(());
    }
    let value = fields(market)?;
    match value.final_state {
        FINAL_FALLBACK => Ok(()),
        FINAL_OPEN => err!(LateBonusError::NotFinal),
        _ => err!(LateBonusError::RecordsRequired),
    }
}

// ------------------------------------------------------------------ handlers

pub fn enable_late_bonus(ctx: Context<EnableLateBonus>) -> Result<()> {
    let clock = Clock::get()?;
    enable_state(&mut ctx.accounts.market, clock.unix_timestamp)?;
    let market = &ctx.accounts.market;
    emit_cpi!(LateBonusEnabled {
        envelope: envelope(market.key(), market.event_seq, &clock),
        rule: RULE_LATE_BONUS,
    });
    Ok(())
}

pub fn bonus_batch(
    ctx: Context<BonusBatch>,
    lam: u128,
    expected_count: u64,
    records: Vec<BuyRecord>,
) -> Result<()> {
    let market_key = ctx.accounts.market.key();
    let cranker = ctx.accounts.cranker.key();
    let target = ctx.accounts.pass.to_account_info();
    let existing = if target.owner == &crate::ID {
        require!(
            target.data_len() == 8 + BonusPass::INIT_SPACE,
            LateBonusError::PassMismatch
        );
        let data = target.try_borrow_data()?;
        let pass = BonusPass::try_deserialize(&mut data.as_ref())
            .map_err(|_| error!(LateBonusError::PassMismatch))?;
        require!(
            pass.version == ACCOUNT_VERSION
                && pass.bump == ctx.bumps.pass
                && pass.market == market_key
                && pass.cranker == cranker,
            LateBonusError::PassMismatch
        );
        Some(pass)
    } else {
        require_keys_eq!(*target.owner, System::id(), MarketError::InvalidOwner);
        require!(target.data_is_empty(), MarketError::InvalidVacantAccount);
        None
    };
    let (progress, scalars) = batch_state(
        &ctx.accounts.market,
        existing.as_ref(),
        lam,
        expected_count,
        &records,
    )?;
    let event_seq = next_event_seq(&ctx.accounts.market)?;
    if existing.is_none() {
        let bump = [ctx.bumps.pass];
        let signer_seeds = [
            seeds::BONUS_PASS,
            market_key.as_ref(),
            cranker.as_ref(),
            bump.as_ref(),
        ];
        create_prefunded_pda(
            &ctx.accounts.cranker.to_account_info(),
            &target,
            &ctx.accounts.system_program.to_account_info(),
            8 + BonusPass::INIT_SPACE,
            &signer_seeds,
        )?;
    }
    let pass = BonusPass {
        version: ACCOUNT_VERSION,
        bump: ctx.bumps.pass,
        market: market_key,
        cranker,
        lam: progress.lam,
        chain: progress.chain,
        count: progress.count,
        profit: progress.sums.profit,
        need: progress.sums.need,
        give: progress.sums.give,
        give_hi: progress.sums.give_hi,
        give_max: progress.sums.give_max,
        ..BonusPass::default()
    };
    pass.try_serialize(&mut &mut target.try_borrow_mut_data()?[..])?;
    let market = &mut ctx.accounts.market;
    if let Some(found) = scalars {
        let mut value = fields(market)?;
        value.final_state = FINAL_PASS;
        value.scalars = found;
        market._reserved = value.encode();
    }
    market.event_seq = event_seq;
    let stored = scalars.unwrap_or_default();
    let clock = Clock::get()?;
    emit_cpi!(BonusBatchApplied {
        envelope: envelope(market_key, event_seq, &clock),
        pass: target.key(),
        cranker,
        lam: progress.lam,
        count: progress.count,
        finalized: scalars.is_some(),
        tau: stored.tau,
        k: stored.k,
    });
    Ok(())
}

pub fn close_bonus_pass(ctx: Context<CloseBonusPass>) -> Result<()> {
    let event_seq = next_event_seq(&ctx.accounts.market)?;
    ctx.accounts.market.event_seq = event_seq;
    let clock = Clock::get()?;
    emit_cpi!(BonusPassClosed {
        envelope: envelope(ctx.accounts.market.key(), event_seq, &clock),
        pass: ctx.accounts.pass.key(),
        cranker: ctx.accounts.cranker.key(),
    });
    Ok(())
}

pub fn bonus_fallback(ctx: Context<BonusFallbackAccounts>) -> Result<()> {
    let clock = Clock::get()?;
    fallback_state(&mut ctx.accounts.market, clock.unix_timestamp)?;
    let market = &ctx.accounts.market;
    emit_cpi!(BonusFallback {
        envelope: envelope(market.key(), market.event_seq, &clock),
    });
    Ok(())
}

pub fn feed_claim_cursor(
    ctx: Context<FeedClaimCursor>,
    expected_count: u32,
    records: Vec<BuyRecord>,
) -> Result<()> {
    let position_key = ctx.accounts.position.key();
    let authority = ctx.accounts.authority.key();
    let target = ctx.accounts.claim_cursor.to_account_info();
    let existing = if target.owner == &crate::ID {
        require!(
            target.data_len() == 8 + ClaimCursor::INIT_SPACE,
            LateBonusError::PassMismatch
        );
        let data = target.try_borrow_data()?;
        let cursor = ClaimCursor::try_deserialize(&mut data.as_ref())
            .map_err(|_| error!(LateBonusError::PassMismatch))?;
        require!(
            cursor.version == ACCOUNT_VERSION
                && cursor.bump == ctx.bumps.claim_cursor
                && cursor.position == position_key
                && cursor.authority == authority,
            LateBonusError::PassMismatch
        );
        Some(cursor)
    } else {
        require_keys_eq!(*target.owner, System::id(), MarketError::InvalidOwner);
        require!(target.data_is_empty(), MarketError::InvalidVacantAccount);
        None
    };
    let progress = feed_cursor_state(
        &ctx.accounts.market,
        &ctx.accounts.position,
        existing.as_ref(),
        expected_count,
        &records,
    )?;
    let event_seq = next_event_seq(&ctx.accounts.market)?;
    if existing.is_none() {
        let bump = [ctx.bumps.claim_cursor];
        let signer_seeds = [seeds::CLAIM_CURSOR, position_key.as_ref(), bump.as_ref()];
        create_prefunded_pda(
            &ctx.accounts.authority.to_account_info(),
            &target,
            &ctx.accounts.system_program.to_account_info(),
            8 + ClaimCursor::INIT_SPACE,
            &signer_seeds,
        )?;
    }
    let cursor = ClaimCursor {
        version: ACCOUNT_VERSION,
        bump: ctx.bumps.claim_cursor,
        position: position_key,
        authority,
        chain: progress.chain,
        count: progress.count,
        adjustment: progress.adjustment,
        winning_shares: progress.winning_shares,
        ..ClaimCursor::default()
    };
    cursor.try_serialize(&mut &mut target.try_borrow_mut_data()?[..])?;
    ctx.accounts.market.event_seq = event_seq;
    let clock = Clock::get()?;
    emit_cpi!(ClaimCursorFed {
        envelope: envelope(ctx.accounts.market.key(), event_seq, &clock),
        cursor: target.key(),
        authority,
        count: progress.count,
    });
    Ok(())
}

pub fn close_claim_cursor(ctx: Context<CloseClaimCursor>) -> Result<()> {
    let event_seq = next_event_seq(&ctx.accounts.market)?;
    ctx.accounts.market.event_seq = event_seq;
    let clock = Clock::get()?;
    emit_cpi!(ClaimCursorClosed {
        envelope: envelope(ctx.accounts.market.key(), event_seq, &clock),
        cursor: ctx.accounts.claim_cursor.key(),
        authority: ctx.accounts.authority.key(),
    });
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn pay<'info>(
    market: &mut Account<'info, Market>,
    position: &mut Account<'info, Position>,
    vault: &AccountInfo<'info>,
    destination: &AccountInfo<'info>,
    usdc_mint: &AccountInfo<'info>,
    token_program: Pubkey,
    winnings: u64,
) -> Result<(u64, u64)> {
    let prepared = lifecycle::prepare_claim(market, position, winnings)?;
    if prepared.amount > 0 {
        let bump = [market.bump];
        let signer_seeds: &[&[u8]] = &[seeds::MARKET, market.market_id.as_ref(), &bump];
        token::transfer_checked(
            CpiContext::new_with_signer(
                token_program,
                TransferChecked {
                    from: vault.clone(),
                    mint: usdc_mint.clone(),
                    to: destination.clone(),
                    authority: market.to_account_info(),
                },
                &[signer_seeds],
            ),
            prepared.amount,
            state::USDC_DECIMALS,
        )?;
    }
    let cashback = prepared.cashback;
    lifecycle::complete_resolved_claim(market, position, prepared);
    Ok((winnings, cashback))
}

fn settled_kind(winnings: u64) -> SettlementKind {
    if winnings > 0 {
        SettlementKind::Win
    } else {
        SettlementKind::CashbackOnly
    }
}

pub fn settle_bonus(ctx: Context<SettleBonus>, records: Vec<BuyRecord>) -> Result<()> {
    let winnings = bonus_winnings(
        &ctx.accounts.market,
        &ctx.accounts.position,
        ctx.accounts.claim_cursor.as_deref(),
        &records,
    )?;
    let accounts = &mut *ctx.accounts;
    let (winnings, cashback) = pay(
        &mut accounts.market,
        &mut accounts.position,
        &accounts.vault.to_account_info(),
        &accounts.destination.to_account_info(),
        &accounts.usdc_mint.to_account_info(),
        accounts.token_program.key(),
        winnings,
    )?;
    let clock = Clock::get()?;
    emit_cpi!(Settled {
        envelope: envelope(
            ctx.accounts.market.key(),
            ctx.accounts.market.event_seq,
            &clock
        ),
        kind: settled_kind(winnings),
        authority: ctx.accounts.authority.key(),
        destination: ctx.accounts.destination.key(),
        winnings,
        cashback,
        refund: 0,
    });
    Ok(())
}

pub fn settle_bonus_valve(ctx: Context<SettlePosition>) -> Result<()> {
    let clock = Clock::get()?;
    let winnings = valve_winnings(
        &ctx.accounts.market,
        &ctx.accounts.position,
        clock.unix_timestamp,
    )?;
    let accounts = &mut *ctx.accounts;
    let (winnings, cashback) = pay(
        &mut accounts.market,
        &mut accounts.position,
        &accounts.vault.to_account_info(),
        &accounts.destination.to_account_info(),
        &accounts.usdc_mint.to_account_info(),
        accounts.token_program.key(),
        winnings,
    )?;
    emit_cpi!(Settled {
        envelope: envelope(
            ctx.accounts.market.key(),
            ctx.accounts.market.event_seq,
            &clock
        ),
        kind: settled_kind(winnings),
        authority: ctx.accounts.authority.key(),
        destination: ctx.accounts.destination.key(),
        winnings,
        cashback,
        refund: 0,
    });
    Ok(())
}

#[cfg(test)]
mod tests;
