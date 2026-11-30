use anchor_lang::prelude::*;
use anchor_spl::token::{self, Mint, Token, TokenAccount, TransferChecked};

use crate::{
    events::{self, MarketEnvelope, ReferralSwept},
    state::{self, status, Config, Market, ReferralAccrual, ReferrerLedger},
};

#[derive(Accounts)]
#[event_cpi]
pub struct SweepReferral<'info> {
    #[account(
        seeds = [state::seeds::CONFIG],
        bump,
        constraint = config.version == state::ACCOUNT_VERSION @ ReferralError::InvalidVersion
    )]
    pub config: Box<Account<'info, Config>>,
    #[account(
        mut,
        seeds = [state::seeds::MARKET, market.market_id.as_ref()],
        bump,
        constraint = market.version == state::ACCOUNT_VERSION @ ReferralError::InvalidVersion
    )]
    pub market: Box<Account<'info, Market>>,
    /// CHECK: This is a public key, not an authority; both referral PDAs bind it.
    pub referrer: UncheckedAccount<'info>,
    #[account(
        mut,
        seeds = [state::seeds::REFERRAL_ACCRUAL, market.key().as_ref(), referrer.key().as_ref()],
        bump,
        constraint = referral_accrual.version == state::ACCOUNT_VERSION @ ReferralError::InvalidVersion,
        constraint = referral_accrual.market == market.key() @ ReferralError::InvalidAccrual,
        constraint = referral_accrual.referrer == referrer.key() @ ReferralError::InvalidAccrual
    )]
    pub referral_accrual: Box<Account<'info, ReferralAccrual>>,
    #[account(
        mut,
        seeds = [state::seeds::REFERRER_LEDGER, referrer.key().as_ref()],
        bump,
        constraint = referrer_ledger.version == state::ACCOUNT_VERSION @ ReferralError::InvalidVersion,
        constraint = referrer_ledger.referrer == referrer.key() @ ReferralError::InvalidLedger
    )]
    pub referrer_ledger: Box<Account<'info, ReferrerLedger>>,
    #[account(
        mut,
        seeds = [state::seeds::VAULT, market.key().as_ref()],
        bump,
        constraint = vault.mint == config.usdc_mint @ ReferralError::InvalidVaultMint,
        constraint = vault.owner == market.key() @ ReferralError::InvalidVaultAuthority
    )]
    pub vault: Account<'info, TokenAccount>,
    #[account(
        mut,
        seeds = [state::seeds::REFERRAL_VAULT],
        bump,
        constraint = referral_vault.key() == config.referral_vault @ ReferralError::InvalidReferralVault,
        constraint = referral_vault.mint == config.usdc_mint @ ReferralError::InvalidReferralVaultMint,
        constraint = referral_vault.owner == config.key() @ ReferralError::InvalidReferralVaultAuthority,
        constraint = referral_vault.key() != vault.key() @ ReferralError::SelfDestination
    )]
    pub referral_vault: Account<'info, TokenAccount>,
    #[account(address = config.usdc_mint)]
    pub usdc_mint: Account<'info, Mint>,
    pub token_program: Program<'info, Token>,
}

// One on-chain error enum supplies the IDL; this alias scopes the sweep handler.
pub mod referral_error {
    pub use crate::MarketError::{
        ReferralAlreadySwept as AlreadySwept, ReferralCounterOverflow as CounterOverflow,
        ReferralExceedsAccrued as ExceedsAccrued, ReferralInvalidAccrual as InvalidAccrual,
        ReferralInvalidBump as InvalidBump, ReferralInvalidLedger as InvalidLedger,
        ReferralInvalidReferralVault as InvalidReferralVault,
        ReferralInvalidReferralVaultAuthority as InvalidReferralVaultAuthority,
        ReferralInvalidReferralVaultMint as InvalidReferralVaultMint,
        ReferralInvalidVaultAuthority as InvalidVaultAuthority,
        ReferralInvalidVaultMint as InvalidVaultMint, ReferralInvalidVersion as InvalidVersion,
        ReferralNotResolved as NotResolved, ReferralSelfDestination as SelfDestination,
    };
}
pub use referral_error as ReferralError;

struct PreparedSweep {
    amount: u64,
    ledger_balance: u64,
    referral_swept: u64,
    event_seq: u64,
}

fn prepare_sweep(
    market: &Market,
    accrual: &ReferralAccrual,
    ledger: &ReferrerLedger,
) -> Result<PreparedSweep> {
    require!(
        market.status == status::RESOLVED,
        ReferralError::NotResolved
    );
    require!(!accrual.swept, ReferralError::AlreadySwept);
    let amount = accrual.amount;
    let ledger_balance = ledger
        .balance
        .checked_add(amount)
        .ok_or(error!(ReferralError::CounterOverflow))?;
    let referral_swept = market
        .referral_swept
        .checked_add(amount)
        .ok_or(error!(ReferralError::CounterOverflow))?;
    require!(
        referral_swept <= market.referral_accrued,
        ReferralError::ExceedsAccrued
    );
    let event_seq = market
        .event_seq
        .checked_add(1)
        .ok_or(error!(ReferralError::CounterOverflow))?;
    Ok(PreparedSweep {
        amount,
        ledger_balance,
        referral_swept,
        event_seq,
    })
}

pub fn sweep_referral(ctx: Context<SweepReferral>) -> Result<()> {
    require!(
        ctx.accounts.config.bump == ctx.bumps.config
            && ctx.accounts.config.referral_vault_bump == ctx.bumps.referral_vault
            && ctx.accounts.market.bump == ctx.bumps.market
            && ctx.accounts.market.vault_bump == ctx.bumps.vault
            && ctx.accounts.referral_accrual.bump == ctx.bumps.referral_accrual
            && ctx.accounts.referrer_ledger.bump == ctx.bumps.referrer_ledger,
        ReferralError::InvalidBump
    );
    let prepared = prepare_sweep(
        &ctx.accounts.market,
        &ctx.accounts.referral_accrual,
        &ctx.accounts.referrer_ledger,
    )?;
    let bump = [ctx.accounts.market.bump];
    let signer_seeds: &[&[u8]] = &[
        state::seeds::MARKET,
        ctx.accounts.market.market_id.as_ref(),
        &bump,
    ];
    token::transfer_checked(
        CpiContext::new_with_signer(
            ctx.accounts.token_program.key(),
            TransferChecked {
                from: ctx.accounts.vault.to_account_info(),
                mint: ctx.accounts.usdc_mint.to_account_info(),
                to: ctx.accounts.referral_vault.to_account_info(),
                authority: ctx.accounts.market.to_account_info(),
            },
            &[signer_seeds],
        ),
        prepared.amount,
        state::USDC_DECIMALS,
    )?;

    ctx.accounts.referrer_ledger.balance = prepared.ledger_balance;
    ctx.accounts.market.referral_swept = prepared.referral_swept;
    ctx.accounts.market.event_seq = prepared.event_seq;
    ctx.accounts.referral_accrual.swept = true;

    let clock = Clock::get()?;
    emit_cpi!(ReferralSwept {
        envelope: MarketEnvelope {
            schema_version: events::SCHEMA_VERSION,
            market: ctx.accounts.market.key(),
            event_seq: prepared.event_seq,
            slot: clock.slot,
            unix_ts: clock.unix_timestamp,
        },
        referrer: ctx.accounts.referrer.key(),
        amount: prepared.amount,
    });
    Ok(())
}
