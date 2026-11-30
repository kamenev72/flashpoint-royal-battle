use anchor_lang::prelude::*;

use crate::instructions::prefunded_pda::create_prefunded_pda;
use crate::state::{seeds, Market, Position, ReferralAccrual, ReferrerLedger, ACCOUNT_VERSION};

#[derive(Accounts)]
pub struct OpenPosition<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(seeds = [seeds::MARKET, market.market_id.as_ref()], bump)]
    pub market: Box<Account<'info, Market>>,
    /// CHECK: no signature is required; this key is bound to the position PDA.
    pub authority: UncheckedAccount<'info>,
    /// CHECK: validated as an empty system account or an exact Position below.
    #[account(mut, seeds = [seeds::POSITION, market.key().as_ref(), authority.key().as_ref()], bump)]
    pub position: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct OpenReferralAccrual<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(seeds = [seeds::MARKET, market.market_id.as_ref()], bump)]
    pub market: Box<Account<'info, Market>>,
    /// CHECK: no signature is required; this key is bound to the accrual PDA.
    pub referrer: UncheckedAccount<'info>,
    /// CHECK: validated as an empty system account or an exact accrual below.
    #[account(mut, seeds = [seeds::REFERRAL_ACCRUAL, market.key().as_ref(), referrer.key().as_ref()], bump)]
    pub referral_accrual: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct OpenReferrerLedger<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    /// CHECK: no signature is required; this key is bound to the ledger PDA.
    pub referrer: UncheckedAccount<'info>,
    /// CHECK: validated as an empty system account or an exact ledger below.
    #[account(mut, seeds = [seeds::REFERRER_LEDGER, referrer.key().as_ref()], bump)]
    pub referrer_ledger: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

// All program errors have one IDL definition; keep this domain-limited path.
pub mod open_error {
    pub use crate::MarketError::{
        InvalidExistingAccount, InvalidMarket, InvalidOwner, InvalidVacantAccount,
    };
}
pub use open_error as OpenError;

pub fn open_position(ctx: Context<OpenPosition>) -> Result<()> {
    let market = &ctx.accounts.market;
    require!(
        market.version == ACCOUNT_VERSION && market.bump == ctx.bumps.market,
        OpenError::InvalidMarket
    );
    let target = ctx.accounts.position.to_account_info();
    if target.owner == &crate::ID {
        require!(
            target.data_len() == 8 + Position::INIT_SPACE,
            OpenError::InvalidExistingAccount
        );
        let data = target.try_borrow_data()?;
        let position = Position::try_deserialize(&mut data.as_ref())
            .map_err(|_| error!(OpenError::InvalidExistingAccount))?;
        require!(
            position.version == ACCOUNT_VERSION
                && position.bump == ctx.bumps.position
                && position.market == market.key()
                && position.authority == ctx.accounts.authority.key()
                && position.rent_refund_to == ctx.accounts.authority.key(),
            OpenError::InvalidExistingAccount
        );
        return Ok(());
    }
    require_keys_eq!(*target.owner, System::id(), OpenError::InvalidOwner);
    require!(target.data_is_empty(), OpenError::InvalidVacantAccount);

    let bump = [ctx.bumps.position];
    let market_key = market.key();
    let authority_key = ctx.accounts.authority.key();
    let signer_seeds = [
        seeds::POSITION,
        market_key.as_ref(),
        authority_key.as_ref(),
        bump.as_ref(),
    ];
    create_prefunded_pda(
        &ctx.accounts.payer.to_account_info(),
        &target,
        &ctx.accounts.system_program.to_account_info(),
        8 + Position::INIT_SPACE,
        &signer_seeds,
    )?;
    let position = Position {
        version: ACCOUNT_VERSION,
        bump: ctx.bumps.position,
        market: market_key,
        authority: authority_key,
        rent_refund_to: authority_key,
        ..Position::default()
    };
    position.try_serialize(&mut &mut target.try_borrow_mut_data()?[..])?;
    Ok(())
}

pub fn open_referral_accrual(ctx: Context<OpenReferralAccrual>) -> Result<()> {
    let market = &ctx.accounts.market;
    require!(
        market.version == ACCOUNT_VERSION && market.bump == ctx.bumps.market,
        OpenError::InvalidMarket
    );
    let target = ctx.accounts.referral_accrual.to_account_info();
    if target.owner == &crate::ID {
        require!(
            target.data_len() == 8 + ReferralAccrual::INIT_SPACE,
            OpenError::InvalidExistingAccount
        );
        let data = target.try_borrow_data()?;
        let accrual = ReferralAccrual::try_deserialize(&mut data.as_ref())
            .map_err(|_| error!(OpenError::InvalidExistingAccount))?;
        require!(
            accrual.version == ACCOUNT_VERSION
                && accrual.bump == ctx.bumps.referral_accrual
                && accrual.market == market.key()
                && accrual.referrer == ctx.accounts.referrer.key(),
            OpenError::InvalidExistingAccount
        );
        return Ok(());
    }
    require_keys_eq!(*target.owner, System::id(), OpenError::InvalidOwner);
    require!(target.data_is_empty(), OpenError::InvalidVacantAccount);

    let bump = [ctx.bumps.referral_accrual];
    let market_key = market.key();
    let referrer_key = ctx.accounts.referrer.key();
    let signer_seeds = [
        seeds::REFERRAL_ACCRUAL,
        market_key.as_ref(),
        referrer_key.as_ref(),
        bump.as_ref(),
    ];
    create_prefunded_pda(
        &ctx.accounts.payer.to_account_info(),
        &target,
        &ctx.accounts.system_program.to_account_info(),
        8 + ReferralAccrual::INIT_SPACE,
        &signer_seeds,
    )?;
    let accrual = ReferralAccrual {
        version: ACCOUNT_VERSION,
        bump: ctx.bumps.referral_accrual,
        market: market_key,
        referrer: referrer_key,
        rent_refund_to: ctx.accounts.payer.key(),
        ..ReferralAccrual::default()
    };
    accrual.try_serialize(&mut &mut target.try_borrow_mut_data()?[..])?;
    Ok(())
}

pub fn open_referrer_ledger(ctx: Context<OpenReferrerLedger>) -> Result<()> {
    let target = ctx.accounts.referrer_ledger.to_account_info();
    if target.owner == &crate::ID {
        require!(
            target.data_len() == 8 + ReferrerLedger::INIT_SPACE,
            OpenError::InvalidExistingAccount
        );
        let data = target.try_borrow_data()?;
        let ledger = ReferrerLedger::try_deserialize(&mut data.as_ref())
            .map_err(|_| error!(OpenError::InvalidExistingAccount))?;
        require!(
            ledger.version == ACCOUNT_VERSION
                && ledger.bump == ctx.bumps.referrer_ledger
                && ledger.referrer == ctx.accounts.referrer.key(),
            OpenError::InvalidExistingAccount
        );
        return Ok(());
    }
    require_keys_eq!(*target.owner, System::id(), OpenError::InvalidOwner);
    require!(target.data_is_empty(), OpenError::InvalidVacantAccount);

    let referrer_key = ctx.accounts.referrer.key();
    let bump = [ctx.bumps.referrer_ledger];
    let signer_seeds = [seeds::REFERRER_LEDGER, referrer_key.as_ref(), bump.as_ref()];
    create_prefunded_pda(
        &ctx.accounts.payer.to_account_info(),
        &target,
        &ctx.accounts.system_program.to_account_info(),
        8 + ReferrerLedger::INIT_SPACE,
        &signer_seeds,
    )?;
    let ledger = ReferrerLedger {
        version: ACCOUNT_VERSION,
        bump: ctx.bumps.referrer_ledger,
        referrer: referrer_key,
        rent_refund_to: ctx.accounts.payer.key(),
        ..ReferrerLedger::default()
    };
    ledger.try_serialize(&mut &mut target.try_borrow_mut_data()?[..])?;
    Ok(())
}
