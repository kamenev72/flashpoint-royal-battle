//! FlashPoint Battle: one football match, one pool. Players buy tickets at a fixed USDC price
//! (as many as they like, until the join deadline), pick an outcome in each flash round inside
//! a chain-clock window for all their tickets, lose a life on a wrong pick (rule s1_h2: one
//! life for the match, a second one for a right minority pick in the second half, never more
//! than two) and surviving tickets split the pool at full time. Lives are tracked on chain by
//! histograms (`engine`), not by the keeper.
#![deny(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use anchor_lang::prelude::*;
use anchor_spl::token::{self, InitializeAccount3, Mint, Token, TokenAccount, TransferChecked};

pub mod engine;
pub mod logic;
pub mod state;

use state::{battle_state as bs, seeds, Battle, Config, Entry, USDC_DECIMALS};

// The operator's program address (FP-065 step 4b; its key stays on the operator's machine).
// Changing it means re-pinning the ELF and regenerating the IDL, client, fixtures and CU profile.
declare_id!("CjRZ9JiX4wp7MtTFnSdHszFJSV7kZpC1Kyapxp1xpfsk");

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct CreateBattleArgs {
    pub battle_id: u64,
    pub match_id: [u8; 32],
    pub rules_hash: [u8; 32],
    pub entry_amount: u64,
    pub min_players: u32,
    pub join_deadline: i64,
    pub window_secs: i64,
    pub delta_secs: i64,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug)]
pub struct OpenRoundArgs {
    /// 0 next goal, 1 equaliser, 2 red card (informational, shown by clients).
    pub kind: u8,
    /// 0 none, 1 home, 2 away.
    pub team: u8,
    pub outcomes: u8,
    pub crosses_half: bool,
    /// Journal sequence number of the event that caused the round (informational).
    pub cause_seq: u16,
}

fn now() -> Result<i64> {
    Ok(Clock::get()?.unix_timestamp)
}

fn tie_rand(battle: &Pubkey, k: u8, tally: &[u32; 3]) -> u64 {
    let mut t = [0u8; 12];
    for (i, v) in tally.iter().enumerate() {
        t[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    let h = solana_sha256_hasher::hashv(&[b"battle-tie", battle.as_ref(), &[k], &t]).to_bytes();
    let mut first = [0u8; 8];
    first.copy_from_slice(&h[..8]);
    u64::from_le_bytes(first)
}

fn vault_transfer<'info>(
    token_program: &Program<'info, Token>,
    vault: &Account<'info, TokenAccount>,
    mint: &Account<'info, Mint>,
    to: &Account<'info, TokenAccount>,
    battle: &AccountLoader<'info, Battle>,
    (battle_id, bump): (u64, u8),
    amount: u64,
) -> Result<()> {
    let id = battle_id.to_le_bytes();
    let bump = [bump];
    let signer: &[&[u8]] = &[seeds::BATTLE, &id, &bump];
    token::transfer_checked(
        CpiContext::new_with_signer(
            token_program.key(),
            TransferChecked {
                from: vault.to_account_info(),
                mint: mint.to_account_info(),
                to: to.to_account_info(),
                authority: battle.to_account_info(),
            },
            &[signer],
        ),
        amount,
        USDC_DECIMALS,
    )
}

/// The player pays `amount` for tickets into the vault.
fn pay_in<'info>(
    token_program: &Program<'info, Token>,
    from: &Account<'info, TokenAccount>,
    mint: &Account<'info, Mint>,
    vault: &Account<'info, TokenAccount>,
    player: &Signer<'info>,
    amount: u64,
) -> Result<()> {
    token::transfer_checked(
        CpiContext::new(
            token_program.key(),
            TransferChecked {
                from: from.to_account_info(),
                mint: mint.to_account_info(),
                to: vault.to_account_info(),
                authority: player.to_account_info(),
            },
        ),
        amount,
        USDC_DECIMALS,
    )
}

#[program]
pub mod flashpoint_battle {
    use super::*;

    pub fn init_config(ctx: Context<InitConfig>, admin: Pubkey, keeper: Pubkey) -> Result<()> {
        require_eq!(
            ctx.accounts.mint.decimals,
            USDC_DECIMALS,
            BattleError::InvalidMint
        );
        let c = &mut ctx.accounts.config;
        c.admin = admin;
        c.keeper = keeper;
        c.treasury = ctx.accounts.treasury.key();
        c.mint = ctx.accounts.mint.key();
        c.bump = ctx.bumps.config;
        Ok(())
    }

    /// The admin rotates admin, keeper and treasury. The admin after the call signs too (an
    /// unchanged admin signs both roles), so a mistyped key cannot lock Config for good.
    pub fn set_config(ctx: Context<SetConfig>, admin: Pubkey, keeper: Pubkey) -> Result<()> {
        require_keys_eq!(
            ctx.accounts.new_admin.key(),
            admin,
            BattleError::NewAdminSignatureRequired
        );
        let c = &mut ctx.accounts.config;
        c.admin = admin;
        c.keeper = keeper;
        c.treasury = ctx.accounts.treasury.key();
        Ok(())
    }

    pub fn create_battle(ctx: Context<CreateBattle>, args: CreateBattleArgs) -> Result<()> {
        token::initialize_account3(CpiContext::new(
            ctx.accounts.token_program.key(),
            InitializeAccount3 {
                account: ctx.accounts.vault.to_account_info(),
                mint: ctx.accounts.mint.to_account_info(),
                authority: ctx.accounts.battle.to_account_info(),
            },
        ))?;
        let mut b = ctx.accounts.battle.load_init()?;
        let p = logic::Params {
            battle_id: args.battle_id,
            match_id: args.match_id,
            rules_hash: args.rules_hash,
            entry_amount: args.entry_amount,
            min_players: args.min_players,
            join_deadline: args.join_deadline,
            window_secs: args.window_secs,
            delta_secs: args.delta_secs,
        };
        logic::create(&mut b, &p, now()?)?;
        b.mint = ctx.accounts.mint.key();
        b.vault = ctx.accounts.vault.key();
        b.bump = ctx.bumps.battle;
        b.vault_bump = ctx.bumps.vault;
        emit!(BattleCreated {
            battle: ctx.accounts.battle.key(),
            battle_id: args.battle_id,
            match_id: args.match_id,
            entry_amount: args.entry_amount,
            min_players: args.min_players,
            join_deadline: args.join_deadline,
            window_secs: args.window_secs,
        });
        Ok(())
    }

    /// Enter with `tickets` tickets at `entry_amount` each.
    pub fn join(ctx: Context<Join>, tickets: u32) -> Result<()> {
        let amount = {
            let mut b = ctx.accounts.battle.load_mut()?;
            logic::join(&mut b, &mut ctx.accounts.entry, tickets, now()?)?
        };
        let e = &mut ctx.accounts.entry;
        e.battle = ctx.accounts.battle.key();
        e.player = ctx.accounts.player.key();
        e.bump = ctx.bumps.entry;
        let a = &ctx.accounts;
        pay_in(
            &a.token_program,
            &a.player_token,
            &a.mint,
            &a.vault,
            &a.player,
            amount,
        )?;
        emit!(Joined {
            battle: a.battle.key(),
            player: a.player.key(),
            tickets,
        });
        Ok(())
    }

    /// Buy `tickets` more tickets for a joined entry before the join deadline.
    pub fn add_tickets(ctx: Context<AddTickets>, tickets: u32) -> Result<()> {
        let amount = {
            let mut b = ctx.accounts.battle.load_mut()?;
            logic::add_tickets(&mut b, &mut ctx.accounts.entry, tickets, now()?)?
        };
        let a = &ctx.accounts;
        pay_in(
            &a.token_program,
            &a.player_token,
            &a.mint,
            &a.vault,
            &a.player,
            amount,
        )?;
        emit!(TicketsAdded {
            battle: a.battle.key(),
            player: a.player.key(),
            added: tickets,
            tickets: a.entry.tickets,
        });
        Ok(())
    }

    pub fn start_battle(ctx: Context<Permissionless>) -> Result<()> {
        let mut b = ctx.accounts.battle.load_mut()?;
        let started = logic::start(&mut b, now()?)?;
        emit!(BattleStarted {
            battle: ctx.accounts.battle.key(),
            started,
            players: b.players,
            tickets: b.tickets,
            pot: b.pot,
        });
        Ok(())
    }

    pub fn open_round(ctx: Context<KeeperAction>, args: OpenRoundArgs) -> Result<()> {
        let mut b = ctx.accounts.battle.load_mut()?;
        let k = logic::open_round(
            &mut b,
            args.cause_seq,
            args.kind,
            args.team,
            args.outcomes,
            args.crosses_half,
            now()?,
        )?;
        let r = b.rounds[usize::from(k)];
        emit!(RoundOpened {
            battle: ctx.accounts.battle.key(),
            round: k,
            kind: args.kind,
            team: args.team,
            outcomes: args.outcomes,
            cause_seq: args.cause_seq,
            open_ts: r.open_ts,
            window_end: r.window_end,
            open_half: r.open_half,
        });
        Ok(())
    }

    pub fn close_window(ctx: Context<KeeperAction>, round: u8) -> Result<()> {
        let mut b = ctx.accounts.battle.load_mut()?;
        logic::close_window(&mut b, round, now()?)?;
        emit!(WindowClosed {
            battle: ctx.accounts.battle.key(),
            round,
        });
        Ok(())
    }

    pub fn submit_pick(ctx: Context<SubmitPick>, round: u8, outcome: u8) -> Result<()> {
        let mut b = ctx.accounts.battle.load_mut()?;
        logic::submit_pick(&mut b, &mut ctx.accounts.entry, round, outcome, now()?)?;
        emit!(PickSubmitted {
            battle: ctx.accounts.battle.key(),
            player: ctx.accounts.player.key(),
            round,
            outcome,
        });
        Ok(())
    }

    pub fn resolve_round(
        ctx: Context<KeeperAction>,
        round: u8,
        winner: u8,
        event_ts: i64,
        answer_half: u8,
    ) -> Result<()> {
        let key = ctx.accounts.battle.key();
        let mut b = ctx.accounts.battle.load_mut()?;
        let a = logic::resolve_round(&mut b, round, winner, event_ts, answer_half, now()?, |t| {
            tie_rand(&key, round, t)
        })?;
        emit!(RoundApplied {
            battle: key,
            round,
            winner: a.winner,
            majority: a.majority,
            reason: a.reason as u8,
            knocked_out: a.knocked_out,
            alive: b.alive,
            alive_wallets: b.alive_wallets,
            fee: a.fee,
            pot: b.pot,
            bonus: a.bonus,
        });
        Ok(())
    }

    pub fn halftime(ctx: Context<KeeperAction>) -> Result<()> {
        let mut b = ctx.accounts.battle.load_mut()?;
        logic::halftime(&mut b)?;
        emit!(HalftimeApplied {
            battle: ctx.accounts.battle.key(),
            alive: b.alive,
        });
        Ok(())
    }

    pub fn end_match(ctx: Context<KeeperAction>) -> Result<()> {
        let mut b = ctx.accounts.battle.load_mut()?;
        logic::end_match(&mut b, now()?)?;
        emit!(MatchEnded {
            battle: ctx.accounts.battle.key(),
            alive: b.alive,
            pot: b.pot,
        });
        Ok(())
    }

    pub fn finalize(ctx: Context<Permissionless>) -> Result<()> {
        let mut b = ctx.accounts.battle.load_mut()?;
        let (prize, dust) = logic::finalize(&mut b)?;
        emit!(BattleFinalized {
            battle: ctx.accounts.battle.key(),
            survivors: b.alive,
            prize,
            dust,
            fee_total: b.fee_total,
        });
        Ok(())
    }

    pub fn claim_prize(ctx: Context<Payout>) -> Result<()> {
        let (amount, id, bump) = {
            let mut b = ctx.accounts.battle.load_mut()?;
            let amount = logic::claim_prize(&mut b, &mut ctx.accounts.entry)?;
            (amount, b.battle_id, b.bump)
        };
        let a = &ctx.accounts;
        vault_transfer(
            &a.token_program,
            &a.vault,
            &a.mint,
            &a.player_token,
            &a.battle,
            (id, bump),
            amount,
        )?;
        emit!(PrizeClaimed {
            battle: a.battle.key(),
            player: a.player.key(),
            amount,
        });
        Ok(())
    }

    pub fn cancel(ctx: Context<Cancel>, reason: u8) -> Result<()> {
        let by_keeper = ctx.accounts.signer.key() == ctx.accounts.config.keeper;
        let mut b = ctx.accounts.battle.load_mut()?;
        logic::cancel(&mut b, by_keeper, reason, now()?)?;
        emit!(BattleCancelled {
            battle: ctx.accounts.battle.key(),
            reason: b.cancel_reason,
        });
        Ok(())
    }

    pub fn refund(ctx: Context<Payout>) -> Result<()> {
        let (amount, id, bump) = {
            let mut b = ctx.accounts.battle.load_mut()?;
            let amount = logic::refund(&mut b, &mut ctx.accounts.entry)?;
            (amount, b.battle_id, b.bump)
        };
        let a = &ctx.accounts;
        vault_transfer(
            &a.token_program,
            &a.vault,
            &a.mint,
            &a.player_token,
            &a.battle,
            (id, bump),
            amount,
        )?;
        emit!(Refunded {
            battle: a.battle.key(),
            player: a.player.key(),
            amount,
        });
        Ok(())
    }

    /// The admin moves fees and dust to the Config treasury, once, after finalization.
    pub fn withdraw_fee(ctx: Context<WithdrawFee>) -> Result<()> {
        let (amount, id, bump) = {
            let mut b = ctx.accounts.battle.load_mut()?;
            let amount = logic::take_fee(&mut b)?;
            (amount, b.battle_id, b.bump)
        };
        let a = &ctx.accounts;
        if amount > 0 {
            vault_transfer(
                &a.token_program,
                &a.vault,
                &a.mint,
                &a.treasury,
                &a.battle,
                (id, bump),
                amount,
            )?;
        }
        emit!(FeeWithdrawn {
            battle: a.battle.key(),
            amount,
        });
        Ok(())
    }
}

#[derive(Accounts)]
pub struct InitConfig<'info> {
    #[account(init, payer = payer, seeds = [seeds::CONFIG], bump, space = 8 + Config::INIT_SPACE)]
    pub config: Account<'info, Config>,
    #[account(mut)]
    pub payer: Signer<'info>,
    pub upgrade_authority: Signer<'info>,
    #[account(
        constraint = program_data.key() == Pubkey::find_program_address(
            &[crate::ID.as_ref()],
            &anchor_lang::solana_program::bpf_loader_upgradeable::ID
        ).0 @ BattleError::ForeignProgramData,
        constraint = program_data.upgrade_authority_address == Some(upgrade_authority.key())
            @ BattleError::WrongUpgradeAuthority
    )]
    pub program_data: Account<'info, ProgramData>,
    pub mint: Account<'info, Mint>,
    #[account(constraint = treasury.mint == mint.key() @ BattleError::InvalidMint)]
    pub treasury: Account<'info, TokenAccount>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct SetConfig<'info> {
    #[account(mut, seeds = [seeds::CONFIG], bump = config.bump,
        constraint = config.admin == admin.key() @ BattleError::NotAdmin)]
    pub config: Account<'info, Config>,
    pub admin: Signer<'info>,
    /// The admin after this call, equal to the `admin` argument.
    pub new_admin: Signer<'info>,
    #[account(constraint = treasury.mint == config.mint @ BattleError::InvalidMint)]
    pub treasury: Account<'info, TokenAccount>,
}

#[derive(Accounts)]
#[instruction(args: CreateBattleArgs)]
pub struct CreateBattle<'info> {
    #[account(seeds = [seeds::CONFIG], bump = config.bump)]
    pub config: Account<'info, Config>,
    #[account(mut, constraint = keeper.key() == config.keeper @ BattleError::NotKeeper)]
    pub keeper: Signer<'info>,
    #[account(
        init,
        payer = keeper,
        space = 8 + core::mem::size_of::<Battle>(),
        seeds = [seeds::BATTLE, &args.battle_id.to_le_bytes()],
        bump
    )]
    pub battle: AccountLoader<'info, Battle>,
    #[account(
        init,
        payer = keeper,
        seeds = [seeds::VAULT, battle.key().as_ref()],
        bump,
        space = TokenAccount::LEN,
        owner = token_program.key()
    )]
    /// CHECK: Created as an SPL Token account and initialized by the Token CPI in the handler.
    pub vault: UncheckedAccount<'info>,
    #[account(address = config.mint @ BattleError::InvalidMint)]
    pub mint: Account<'info, Mint>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct Join<'info> {
    #[account(mut)]
    pub battle: AccountLoader<'info, Battle>,
    #[account(
        init,
        payer = player,
        space = 8 + Entry::INIT_SPACE,
        seeds = [seeds::ENTRY, battle.key().as_ref(), player.key().as_ref()],
        bump
    )]
    pub entry: Account<'info, Entry>,
    #[account(mut)]
    pub player: Signer<'info>,
    #[account(mut, constraint = player_token.mint == mint.key() @ BattleError::InvalidMint)]
    pub player_token: Account<'info, TokenAccount>,
    #[account(mut, address = battle.load()?.vault @ BattleError::InvalidVault)]
    pub vault: Account<'info, TokenAccount>,
    #[account(address = battle.load()?.mint @ BattleError::InvalidMint)]
    pub mint: Account<'info, Mint>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct AddTickets<'info> {
    #[account(mut)]
    pub battle: AccountLoader<'info, Battle>,
    #[account(
        mut,
        seeds = [seeds::ENTRY, battle.key().as_ref(), player.key().as_ref()],
        bump = entry.bump
    )]
    pub entry: Account<'info, Entry>,
    pub player: Signer<'info>,
    #[account(mut, constraint = player_token.mint == mint.key() @ BattleError::InvalidMint)]
    pub player_token: Account<'info, TokenAccount>,
    #[account(mut, address = battle.load()?.vault @ BattleError::InvalidVault)]
    pub vault: Account<'info, TokenAccount>,
    #[account(address = battle.load()?.mint @ BattleError::InvalidMint)]
    pub mint: Account<'info, Mint>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
pub struct Permissionless<'info> {
    #[account(mut)]
    pub battle: AccountLoader<'info, Battle>,
}

#[derive(Accounts)]
pub struct KeeperAction<'info> {
    #[account(seeds = [seeds::CONFIG], bump = config.bump)]
    pub config: Account<'info, Config>,
    #[account(constraint = keeper.key() == config.keeper @ BattleError::NotKeeper)]
    pub keeper: Signer<'info>,
    #[account(mut)]
    pub battle: AccountLoader<'info, Battle>,
}

#[derive(Accounts)]
pub struct SubmitPick<'info> {
    #[account(mut)]
    pub battle: AccountLoader<'info, Battle>,
    #[account(
        mut,
        seeds = [seeds::ENTRY, battle.key().as_ref(), player.key().as_ref()],
        bump = entry.bump
    )]
    pub entry: Account<'info, Entry>,
    pub player: Signer<'info>,
}

#[derive(Accounts)]
pub struct Payout<'info> {
    #[account(mut)]
    pub battle: AccountLoader<'info, Battle>,
    #[account(
        mut,
        seeds = [seeds::ENTRY, battle.key().as_ref(), player.key().as_ref()],
        bump = entry.bump
    )]
    pub entry: Account<'info, Entry>,
    pub player: Signer<'info>,
    #[account(
        mut,
        constraint = player_token.mint == mint.key() @ BattleError::InvalidMint,
        constraint = player_token.owner == player.key() @ BattleError::NotOwnWallet
    )]
    pub player_token: Account<'info, TokenAccount>,
    #[account(mut, address = battle.load()?.vault @ BattleError::InvalidVault)]
    pub vault: Account<'info, TokenAccount>,
    #[account(address = battle.load()?.mint @ BattleError::InvalidMint)]
    pub mint: Account<'info, Mint>,
    pub token_program: Program<'info, Token>,
}

#[derive(Accounts)]
pub struct Cancel<'info> {
    #[account(seeds = [seeds::CONFIG], bump = config.bump)]
    pub config: Account<'info, Config>,
    pub signer: Signer<'info>,
    #[account(mut)]
    pub battle: AccountLoader<'info, Battle>,
}

#[derive(Accounts)]
pub struct WithdrawFee<'info> {
    #[account(seeds = [seeds::CONFIG], bump = config.bump,
        constraint = config.admin == admin.key() @ BattleError::NotAdmin)]
    pub config: Account<'info, Config>,
    pub admin: Signer<'info>,
    #[account(mut)]
    pub battle: AccountLoader<'info, Battle>,
    #[account(mut, address = battle.load()?.vault @ BattleError::InvalidVault)]
    pub vault: Account<'info, TokenAccount>,
    #[account(address = battle.load()?.mint @ BattleError::InvalidMint)]
    pub mint: Account<'info, Mint>,
    #[account(mut, address = config.treasury @ BattleError::InvalidTreasury)]
    pub treasury: Account<'info, TokenAccount>,
    pub token_program: Program<'info, Token>,
}

#[event]
pub struct BattleCreated {
    pub battle: Pubkey,
    pub battle_id: u64,
    pub match_id: [u8; 32],
    pub entry_amount: u64,
    pub min_players: u32,
    pub join_deadline: i64,
    pub window_secs: i64,
}

#[event]
pub struct Joined {
    pub battle: Pubkey,
    pub player: Pubkey,
    pub tickets: u32,
}

#[event]
pub struct TicketsAdded {
    pub battle: Pubkey,
    pub player: Pubkey,
    pub added: u32,
    /// Tickets the entry holds now.
    pub tickets: u32,
}

#[event]
pub struct BattleStarted {
    pub battle: Pubkey,
    pub started: bool,
    pub players: u32,
    pub tickets: u32,
    pub pot: u64,
}

#[event]
pub struct RoundOpened {
    pub battle: Pubkey,
    pub round: u8,
    pub kind: u8,
    pub team: u8,
    pub outcomes: u8,
    pub cause_seq: u16,
    pub open_ts: i64,
    pub window_end: i64,
    /// Half the window opened in; 2 means a right pick, in a counted round, of an answer with under a
    /// third of the round's tally (picks weighted by tickets) gives a life (at most two).
    pub open_half: u8,
}

#[event]
pub struct WindowClosed {
    pub battle: Pubkey,
    pub round: u8,
}

#[event]
pub struct PickSubmitted {
    pub battle: Pubkey,
    pub player: Pubkey,
    pub round: u8,
    pub outcome: u8,
}

#[event]
pub struct RoundApplied {
    pub battle: Pubkey,
    pub round: u8,
    pub winner: u8,
    pub majority: u8,
    pub reason: u8,
    /// Tickets knocked out and alive; `alive_wallets` counts players.
    pub knocked_out: u32,
    pub alive: u32,
    pub alive_wallets: u32,
    pub fee: u64,
    pub pot: u64,
    /// The pickers of the answer got a life (s1_h2: a counted round opened in the second half, answer
    /// under a third of the ticket tally; a picker at two lives stays at two).
    pub bonus: bool,
}

#[event]
pub struct HalftimeApplied {
    pub battle: Pubkey,
    pub alive: u32,
}

#[event]
pub struct MatchEnded {
    pub battle: Pubkey,
    pub alive: u32,
    pub pot: u64,
}

#[event]
pub struct BattleFinalized {
    pub battle: Pubkey,
    /// Surviving tickets; `prize` is per ticket.
    pub survivors: u32,
    pub prize: u64,
    pub dust: u64,
    pub fee_total: u64,
}

#[event]
pub struct PrizeClaimed {
    pub battle: Pubkey,
    pub player: Pubkey,
    pub amount: u64,
}

#[event]
pub struct BattleCancelled {
    pub battle: Pubkey,
    pub reason: u8,
}

#[event]
pub struct Refunded {
    pub battle: Pubkey,
    pub player: Pubkey,
    pub amount: u64,
}

#[event]
pub struct FeeWithdrawn {
    pub battle: Pubkey,
    pub amount: u64,
}

#[error_code]
pub enum BattleError {
    #[msg("ProgramData does not belong to this program")]
    ForeignProgramData,
    #[msg("Signer is not the upgrade authority")]
    WrongUpgradeAuthority,
    #[msg("Mint must be the configured six-decimal mint")]
    InvalidMint,
    #[msg("Only the admin may change Config")]
    NotAdmin,
    #[msg("Only the keeper may do this")]
    NotKeeper,
    #[msg("Vault does not belong to this battle")]
    InvalidVault,
    #[msg("Treasury differs from Config")]
    InvalidTreasury,
    #[msg("Payouts go only to the player's own token account")]
    NotOwnWallet,
    #[msg("Entry amount must be positive")]
    InvalidEntryAmount,
    #[msg("Minimum players out of range")]
    InvalidMinPlayers,
    #[msg("Join deadline must be in the future")]
    InvalidDeadline,
    #[msg("Window or delta out of range")]
    InvalidWindow,
    #[msg("Battle is not taking entries")]
    NotJoining,
    #[msg("Join deadline has passed")]
    JoinClosed,
    #[msg("Join deadline has not passed yet")]
    JoinStillOpen,
    #[msg("Battle is full")]
    BattleFull,
    #[msg("Battle is not live")]
    NotLive,
    #[msg("A round has two or three outcomes")]
    InvalidOutcomes,
    #[msg("No more rounds in this battle")]
    TooManyRounds,
    #[msg("Too many rounds open at once")]
    TooManyOpenRounds,
    #[msg("Round is not open")]
    RoundNotOpen,
    #[msg("Pick window is closed")]
    WindowClosed,
    #[msg("Pick window is still open")]
    WindowOpen,
    #[msg("Outcome out of range")]
    InvalidOutcome,
    #[msg("Player is out")]
    PlayerOut,
    #[msg("Player already picked in this round")]
    AlreadyPicked,
    #[msg("Answer half differs from the current half")]
    WrongHalf,
    #[msg("Event time is in the future, or (event time, round) does not follow the last applied round")]
    EventTimeOutOfOrder,
    #[msg("A first-half round is still open")]
    FirstHalfRoundOpen,
    #[msg("Rounds are still open")]
    RoundsStillOpen,
    #[msg("Full time is not recorded")]
    NotEnded,
    #[msg("No survivors")]
    NoSurvivors,
    #[msg("Payouts and fees do not add up to the entries")]
    MoneyNotConserved,
    #[msg("Battle is not finalized")]
    NotFinal,
    #[msg("Prize already claimed")]
    AlreadyClaimed,
    #[msg("Battle cannot be cancelled now")]
    CannotCancel,
    #[msg("Keeper must cancel with a match reason")]
    InvalidCancelReason,
    #[msg("Battle is not cancelled")]
    NotCancelled,
    #[msg("Entry already refunded")]
    AlreadyRefunded,
    #[msg("Fee already withdrawn")]
    FeeAlreadyWithdrawn,
    #[msg("Arithmetic overflow")]
    Overflow,
    #[msg("The admin after set_config must sign it")]
    NewAdminSignatureRequired,
    #[msg("Buy at least one ticket")]
    InvalidTickets,
}

const _: () = assert!(bs::JOINING != 0);

/// Compute-unit limits for clients (host only, so a change does not move the ELF pin).
#[cfg(not(target_os = "solana"))]
pub mod cu;
