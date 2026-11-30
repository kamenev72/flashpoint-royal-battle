use anchor_lang::prelude::*;
use anchor_spl::token::{self, InitializeAccount3, Mint, Token, TokenAccount};

use crate::{
    events::{ConfigChanged, GlobalEnvelope, SCHEMA_VERSION},
    state::{seeds, Config, ACCOUNT_VERSION, USDC_DECIMALS},
    MarketError,
};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct InitAuthorities {
    pub admin: Pubkey,
    pub creator_authority: Pubkey,
    pub resolver_authority: Pubkey,
    pub pauser_authority: Pubkey,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct SetAuthoritiesArgs {
    pub admin: Pubkey,
    pub creator_authority: Pubkey,
    pub resolver_authority: Pubkey,
    pub pauser_authority: Pubkey,
}

#[event_cpi]
#[derive(Accounts)]
pub struct InitConfig<'info> {
    #[account(init, payer = payer, seeds = [seeds::CONFIG], bump, space = 8 + Config::INIT_SPACE)]
    pub config: Box<Account<'info, Config>>,
    #[account(
        init,
        payer = payer,
        seeds = [seeds::REFERRAL_VAULT],
        bump,
        space = TokenAccount::LEN,
        owner = token_program.key()
    )]
    /// CHECK: Created as an SPL Token account and initialized by the Token CPI below.
    pub referral_vault: UncheckedAccount<'info>,
    #[account(mut)]
    pub payer: Signer<'info>,
    pub upgrade_authority: Signer<'info>,
    #[account(
        constraint = program_data.key() == Pubkey::find_program_address(
            &[crate::ID.as_ref()],
            &anchor_lang::solana_program::bpf_loader_upgradeable::ID
        ).0 @ MarketError::ForeignProgramData,
        constraint = program_data.upgrade_authority_address == Some(upgrade_authority.key())
            @ MarketError::WrongUpgradeAuthority
    )]
    pub program_data: Account<'info, ProgramData>,
    pub usdc_mint: Account<'info, Mint>,
    /// CHECK: Compared with ReferralVault before parsing as a classic SPL account.
    pub treasury_destination: UncheckedAccount<'info>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[event_cpi]
#[derive(Accounts)]
pub struct SetAuthorities<'info> {
    #[account(mut, seeds = [seeds::CONFIG], bump = config.bump,
        constraint = config.version == ACCOUNT_VERSION @ ConfigError::InvalidConfigVersion)]
    pub config: Box<Account<'info, Config>>,
    pub admin: Signer<'info>,
    /// CHECK: Key and signer bit are checked only when admin rotates.
    pub new_admin: UncheckedAccount<'info>,
    /// CHECK: Compared with ReferralVault before parsing as a classic SPL account.
    pub treasury_destination: UncheckedAccount<'info>,
    pub token_program: Program<'info, Token>,
}

fn treasury_mint(info: &AccountInfo) -> Result<Pubkey> {
    require_keys_eq!(
        *info.owner,
        token::ID,
        anchor_lang::error::ErrorCode::AccountOwnedByWrongProgram
    );
    let data = info.try_borrow_data()?;
    let treasury = TokenAccount::try_deserialize(&mut &data[..])?;
    Ok(treasury.mint)
}

pub fn init_config(ctx: Context<InitConfig>, authorities: InitAuthorities) -> Result<()> {
    require_keys_eq!(
        ctx.accounts.program.key(),
        crate::ID,
        MarketError::ForeignProgramData
    );
    require_eq!(
        ctx.accounts.usdc_mint.decimals,
        USDC_DECIMALS,
        ConfigError::InvalidUsdcDecimals
    );
    require_keys_neq!(
        ctx.accounts.treasury_destination.key(),
        ctx.accounts.referral_vault.key(),
        ConfigError::TreasuryIsReferralVault
    );
    let treasury_mint = treasury_mint(&ctx.accounts.treasury_destination)?;
    require_keys_eq!(
        treasury_mint,
        ctx.accounts.usdc_mint.key(),
        ConfigError::InvalidTreasuryMint
    );

    token::initialize_account3(CpiContext::new(
        ctx.accounts.token_program.key(),
        InitializeAccount3 {
            account: ctx.accounts.referral_vault.to_account_info(),
            mint: ctx.accounts.usdc_mint.to_account_info(),
            authority: ctx.accounts.config.to_account_info(),
        },
    ))?;

    let config = &mut ctx.accounts.config;
    config.version = ACCOUNT_VERSION;
    config.bump = ctx.bumps.config;
    config.admin = authorities.admin;
    config.creator_authority = authorities.creator_authority;
    config.resolver_authority = authorities.resolver_authority;
    config.pauser_authority = authorities.pauser_authority;
    config.treasury_destination = ctx.accounts.treasury_destination.key();
    config.usdc_mint = ctx.accounts.usdc_mint.key();
    config.referral_vault = ctx.accounts.referral_vault.key();
    config.referral_vault_bump = ctx.bumps.referral_vault;
    config.seq = 1;

    let clock = Clock::get()?;
    emit_cpi!(ConfigChanged {
        envelope: GlobalEnvelope {
            schema_version: SCHEMA_VERSION,
            subject: config.key(),
            subject_seq: config.seq,
            slot: clock.slot,
            unix_ts: clock.unix_timestamp,
        },
    });
    Ok(())
}

pub fn set_authorities(ctx: Context<SetAuthorities>, args: SetAuthoritiesArgs) -> Result<()> {
    require_keys_eq!(
        ctx.accounts.program.key(),
        crate::ID,
        MarketError::ForeignProgramData
    );
    let config = &mut ctx.accounts.config;
    require_keys_eq!(
        config.admin,
        ctx.accounts.admin.key(),
        ConfigError::UnauthorizedAdmin
    );
    require_keys_neq!(
        ctx.accounts.treasury_destination.key(),
        config.referral_vault,
        ConfigError::TreasuryIsReferralVault
    );
    let treasury_mint = treasury_mint(&ctx.accounts.treasury_destination)?;
    require_keys_eq!(
        treasury_mint,
        config.usdc_mint,
        ConfigError::InvalidTreasuryMint
    );
    if args.admin != config.admin {
        require_keys_eq!(
            ctx.accounts.new_admin.key(),
            args.admin,
            ConfigError::NewAdminMismatch
        );
        require!(
            ctx.accounts.new_admin.is_signer,
            ConfigError::NewAdminSignatureRequired
        );
    }
    let next_seq = config
        .seq
        .checked_add(1)
        .ok_or(ConfigError::SequenceOverflow)?;
    config.admin = args.admin;
    config.creator_authority = args.creator_authority;
    config.resolver_authority = args.resolver_authority;
    config.pauser_authority = args.pauser_authority;
    config.treasury_destination = ctx.accounts.treasury_destination.key();
    config.seq = next_seq;

    let clock = Clock::get()?;
    emit_cpi!(ConfigChanged {
        envelope: GlobalEnvelope {
            schema_version: SCHEMA_VERSION,
            subject: config.key(),
            subject_seq: config.seq,
            slot: clock.slot,
            unix_ts: clock.unix_timestamp,
        },
    });
    Ok(())
}

// All program errors have one IDL definition; keep this domain-limited path.
pub mod config_error {
    pub use crate::MarketError::{
        InvalidConfigVersion, InvalidTreasuryMint, InvalidUsdcDecimals, NewAdminMismatch,
        NewAdminSignatureRequired, SequenceOverflow, TreasuryIsReferralVault, UnauthorizedAdmin,
    };
}
pub use config_error as ConfigError;
