use anchor_lang::prelude::*;
use anchor_spl::token::{self, Mint, Token, TokenAccount, TransferChecked};

use crate::{
    events::{self, GlobalEnvelope, ReferralClaimed},
    state::{self, Config, ReferrerLedger},
};

#[derive(Accounts)]
#[event_cpi]
pub struct ClaimReferral<'info> {
    #[account(
        seeds = [state::seeds::CONFIG],
        bump = config.bump,
        constraint = config.version == state::ACCOUNT_VERSION @ ClaimError::InvalidVersion
    )]
    pub config: Box<Account<'info, Config>>,
    #[account(
        mut,
        seeds = [state::seeds::REFERRER_LEDGER, referrer.key().as_ref()],
        bump = referrer_ledger.bump,
        constraint = referrer_ledger.version == state::ACCOUNT_VERSION @ ClaimError::InvalidVersion,
        constraint = referrer_ledger.referrer == referrer.key() @ ClaimError::InvalidLedger
    )]
    pub referrer_ledger: Box<Account<'info, ReferrerLedger>>,
    pub referrer: Signer<'info>,
    #[account(
        mut,
        seeds = [state::seeds::REFERRAL_VAULT],
        bump = config.referral_vault_bump,
        constraint = referral_vault.key() == config.referral_vault @ ClaimError::InvalidReferralVault,
        constraint = referral_vault.mint == config.usdc_mint @ ClaimError::InvalidVaultMint,
        constraint = referral_vault.owner == config.key() @ ClaimError::InvalidVaultAuthority
    )]
    pub referral_vault: Account<'info, TokenAccount>,
    #[account(
        mut,
        constraint = recipient.key() != config.referral_vault @ ClaimError::RecipientIsReferralVault,
        constraint = recipient.mint == config.usdc_mint @ ClaimError::InvalidRecipientMint
    )]
    pub recipient: Account<'info, TokenAccount>,
    #[account(address = config.usdc_mint)]
    pub usdc_mint: Account<'info, Mint>,
    pub token_program: Program<'info, Token>,
}

// Keep the single Anchor IDL error enum, with this module's stable 6900 domain.
pub mod claim_error {
    pub use crate::MarketError::{
        ClaimBelowMinimum as BelowMinimum, ClaimCounterOverflow as CounterOverflow,
        ClaimExceedsBalance as ExceedsBalance, ClaimInvalidLedger as InvalidLedger,
        ClaimInvalidRecipientMint as InvalidRecipientMint,
        ClaimInvalidReferralVault as InvalidReferralVault,
        ClaimInvalidVaultAuthority as InvalidVaultAuthority,
        ClaimInvalidVaultMint as InvalidVaultMint, ClaimInvalidVersion as InvalidVersion,
        ClaimRecipientIsReferralVault as RecipientIsReferralVault,
    };
}
pub use claim_error as ClaimError;

pub fn claim_referral(ctx: Context<ClaimReferral>, amount: u64) -> Result<()> {
    require!(
        amount >= state::REFERRER_MIN_CLAIM,
        ClaimError::BelowMinimum
    );
    let ledger = &ctx.accounts.referrer_ledger;
    require!(amount <= ledger.balance, ClaimError::ExceedsBalance);
    let remaining = ledger
        .balance
        .checked_sub(amount)
        .ok_or(error!(ClaimError::CounterOverflow))?;
    let claimed_total = ledger
        .claimed_total
        .checked_add(amount)
        .ok_or(error!(ClaimError::CounterOverflow))?;
    let seq = ledger
        .seq
        .checked_add(1)
        .ok_or(error!(ClaimError::CounterOverflow))?;

    let bump = [ctx.accounts.config.bump];
    let signer_seeds: &[&[u8]] = &[state::seeds::CONFIG, &bump];
    token::transfer_checked(
        CpiContext::new_with_signer(
            ctx.accounts.token_program.key(),
            TransferChecked {
                from: ctx.accounts.referral_vault.to_account_info(),
                mint: ctx.accounts.usdc_mint.to_account_info(),
                to: ctx.accounts.recipient.to_account_info(),
                authority: ctx.accounts.config.to_account_info(),
            },
            &[signer_seeds],
        ),
        amount,
        state::USDC_DECIMALS,
    )?;

    let ledger = &mut ctx.accounts.referrer_ledger;
    ledger.balance = remaining;
    ledger.claimed_total = claimed_total;
    ledger.seq = seq;
    let clock = Clock::get()?;
    emit_cpi!(ReferralClaimed {
        envelope: GlobalEnvelope {
            schema_version: events::SCHEMA_VERSION,
            subject: ledger.key(),
            subject_seq: seq,
            slot: clock.slot,
            unix_ts: clock.unix_timestamp,
        },
        referrer: ctx.accounts.referrer.key(),
        recipient: ctx.accounts.recipient.key(),
        amount,
    });
    Ok(())
}
