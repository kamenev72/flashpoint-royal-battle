#![deny(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use anchor_lang::prelude::*;
use anchor_spl::token::{self, Mint, Token, TokenAccount, TransferChecked};

use crate::{
    events::{Bought, MarketEnvelope, SCHEMA_VERSION},
    math,
    state::{self, Config, Market, Position, ReferralAccrual},
};

#[derive(Accounts)]
#[event_cpi]
pub struct Buy<'info> {
    #[account(
        seeds = [state::seeds::CONFIG], bump = config.bump,
        constraint = config.version == state::ACCOUNT_VERSION @ BuyError::InvalidAccount,
        constraint = config.usdc_mint == usdc_mint.key() @ BuyError::InvalidAccount
    )]
    pub config: Box<Account<'info, Config>>,
    #[account(
        mut,
        seeds = [state::seeds::MARKET, &market.market_id], bump = market.bump,
        constraint = market.version == state::ACCOUNT_VERSION @ BuyError::InvalidAccount
    )]
    pub market: Box<Account<'info, Market>>,
    #[account(
        mut,
        seeds = [state::seeds::POSITION, market.key().as_ref(), buyer.key().as_ref()], bump = position.bump,
        constraint = position.version == state::ACCOUNT_VERSION @ BuyError::InvalidAccount,
        constraint = position.market == market.key() @ BuyError::InvalidAccount,
        constraint = position.authority == buyer.key() @ BuyError::InvalidAccount,
        constraint = !position.settled @ BuyError::InvalidAccount
    )]
    pub position: Box<Account<'info, Position>>,
    pub buyer: Signer<'info>,
    #[account(
        mut,
        constraint = buyer_token.owner == buyer.key() @ BuyError::InvalidAccount,
        constraint = buyer_token.mint == usdc_mint.key() @ BuyError::InvalidAccount,
        constraint = buyer_token.key() != vault.key() @ BuyError::InvalidAccount
    )]
    pub buyer_token: Box<Account<'info, TokenAccount>>,
    #[account(
        mut,
        seeds = [state::seeds::VAULT, market.key().as_ref()], bump = market.vault_bump,
        constraint = vault.owner == market.key() @ BuyError::InvalidAccount,
        constraint = vault.mint == usdc_mint.key() @ BuyError::InvalidAccount
    )]
    pub vault: Box<Account<'info, TokenAccount>>,
    #[account(constraint = usdc_mint.decimals == state::USDC_DECIMALS @ BuyError::InvalidAccount)]
    pub usdc_mint: Box<Account<'info, Mint>>,
    pub token_program: Program<'info, Token>,
    #[account(mut)]
    pub referral_accrual: Option<Account<'info, ReferralAccrual>>,
}

// All program errors have one IDL definition; keep this domain-limited path.
pub mod buy_error {
    pub use crate::MarketError::{
        AdmissionExpired, InvalidAccount, InvalidOutcome, InvalidReferral, NotOpen, Overflow,
        QuoteRange, QuoteRejected, ReferralPresence, SelfReferral, Slippage, StaleEpoch, ZeroNet,
    };
}
pub use buy_error as BuyError;

fn checked_add_u64(a: u64, b: u64) -> Result<u64> {
    a.checked_add(b).ok_or_else(|| error!(BuyError::Overflow))
}

fn checked_add_u128(a: u128, b: u128) -> Result<u128> {
    a.checked_add(b).ok_or_else(|| error!(BuyError::Overflow))
}

#[allow(clippy::too_many_arguments)]
pub fn execute(
    ctx: Context<Buy>,
    outcome: u8,
    gross: u64,
    min_shares: u128,
    expected_epoch: u32,
    client_intent_id: [u8; 16],
    referrer: Option<Pubkey>,
) -> Result<()> {
    let market = &ctx.accounts.market;
    require!(market.status == state::status::OPEN, BuyError::NotOpen);
    let clock = Clock::get()?;
    require!(
        market.admission_deadline_slot == 0 || clock.slot <= market.admission_deadline_slot,
        BuyError::AdmissionExpired
    );
    require!(expected_epoch == market.epoch, BuyError::StaleEpoch);
    require!(
        outcome < market.k && market.k >= state::K_MIN && market.k <= state::K_MAX,
        BuyError::InvalidOutcome
    );

    // Check Option presence before deriving the optional account's PDA.
    require!(
        referrer.is_some() == ctx.accounts.referral_accrual.is_some(),
        BuyError::ReferralPresence
    );
    if let Some(key) = referrer {
        require!(key != ctx.accounts.buyer.key(), BuyError::SelfReferral);
        let accrual = ctx
            .accounts
            .referral_accrual
            .as_ref()
            .ok_or(BuyError::ReferralPresence)?;
        let (expected, bump) = Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                market.key().as_ref(),
                key.as_ref(),
            ],
            ctx.program_id,
        );
        require!(
            accrual.key() == expected
                && accrual.bump == bump
                && accrual.version == state::ACCOUNT_VERSION
                && accrual.market == market.key()
                && accrual.referrer == key
                && !accrual.swept,
            BuyError::InvalidReferral
        );
    }

    let (fee, net) = curve_math::fee_ceil(gross);
    require!(net > 0, BuyError::ZeroNet);
    let index = usize::from(outcome);
    let old_outcome = market.outcomes[index];
    let quote = math::quote(curve_math::QuoteInput {
        total_micro: market.reserve_r,
        own_micro: old_outcome.r,
        supply_q64: old_outcome.s,
        price_q64: old_outcome.p,
        net_micro: net,
        alpha_q64: market.alpha_q64,
    })
    .map_err(|source| match source {
        curve_math::Error::Range => error!(BuyError::QuoteRange),
        curve_math::Error::Input | curve_math::Error::ZeroOutput => error!(BuyError::QuoteRejected),
    })?;
    require!(quote.quantity_q64 >= min_shares, BuyError::Slippage);
    let part = if referrer.is_some() {
        curve_math::referral_part(gross)
    } else {
        0
    };

    // All changes, including optional referral liabilities, are checked before CPI.
    let new_reserve = checked_add_u64(market.reserve_r, net)?;
    let new_own_r = checked_add_u64(old_outcome.r, net)?;
    let new_own_s = checked_add_u128(old_outcome.s, quote.quantity_q64)?;
    let new_fee = checked_add_u64(market.fee_locked, fee)?;
    let new_total = checked_add_u64(market.total_gross, gross)?;
    let new_buy_count = checked_add_u64(market.buy_count, 1)?;
    let new_event_seq = checked_add_u64(market.event_seq, 1)?;
    let new_cashback = checked_add_u64(market.cashback_accrued, part)?;
    let new_referral = checked_add_u64(market.referral_accrued, part)?;
    let new_position_shares =
        checked_add_u128(ctx.accounts.position.shares[index], quote.quantity_q64)?;
    let new_position_gross = checked_add_u64(ctx.accounts.position.gross_paid, gross)?;
    let new_position_cashback = checked_add_u64(ctx.accounts.position.cashback_accrued, part)?;
    let new_position_count = ctx
        .accounts
        .position
        .buy_count
        .checked_add(1)
        .ok_or(BuyError::Overflow)?;
    let new_accrual_amount = match &ctx.accounts.referral_accrual {
        Some(accrual) => Some(checked_add_u64(accrual.amount, part)?),
        None => None,
    };
    // Rule 1 (FP-064) appends the buy's record to both chains; None for rule 0.
    let bonus_chains = crate::late_bonus::buy_chains(
        market,
        &ctx.accounts.position,
        outcome,
        quote.quantity_q64,
        gross,
        clock.unix_timestamp,
    )?;

    token::transfer_checked(
        CpiContext::new(
            ctx.accounts.token_program.key(),
            TransferChecked {
                from: ctx.accounts.buyer_token.to_account_info(),
                mint: ctx.accounts.usdc_mint.to_account_info(),
                to: ctx.accounts.vault.to_account_info(),
                authority: ctx.accounts.buyer.to_account_info(),
            },
        ),
        gross,
        state::USDC_DECIMALS,
    )?;

    let market = &mut ctx.accounts.market;
    market.reserve_r = new_reserve;
    market.outcomes[index].r = new_own_r;
    market.outcomes[index].s = new_own_s;
    market.outcomes[index].p = quote.price_q64;
    market.fee_locked = new_fee;
    market.total_gross = new_total;
    market.buy_count = new_buy_count;
    market.event_seq = new_event_seq;
    market.cashback_accrued = new_cashback;
    market.referral_accrued = new_referral;
    if let Some((market_reserved, _)) = &bonus_chains {
        market._reserved = *market_reserved;
    }
    let position = &mut ctx.accounts.position;
    position.shares[index] = new_position_shares;
    position.gross_paid = new_position_gross;
    position.cashback_accrued = new_position_cashback;
    position.buy_count = new_position_count;
    if let Some((_, position_reserved)) = &bonus_chains {
        position._reserved = *position_reserved;
    }
    if let (Some(accrual), Some(amount)) = (&mut ctx.accounts.referral_accrual, new_accrual_amount)
    {
        accrual.amount = amount;
    }

    emit_cpi!(Bought {
        envelope: MarketEnvelope {
            schema_version: SCHEMA_VERSION,
            market: market.key(),
            event_seq: new_event_seq,
            slot: clock.slot,
            unix_ts: clock.unix_timestamp,
        },
        authority: ctx.accounts.buyer.key(),
        outcome,
        gross,
        fee,
        net,
        shares: quote.quantity_q64,
        cashback: part,
        referrer,
        referral_amount: part,
        epoch: expected_epoch,
        client_intent_id,
        post_r: new_reserve,
        post_s: new_own_s,
        post_p: quote.price_q64,
    });
    Ok(())
}
