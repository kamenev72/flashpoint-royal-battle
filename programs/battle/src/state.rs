use anchor_lang::prelude::*;

use crate::engine::{CELLS, MAX_OPEN};

pub mod seeds {
    pub const CONFIG: &[u8] = b"config";
    pub const BATTLE: &[u8] = b"battle";
    pub const VAULT: &[u8] = b"vault";
    pub const ENTRY: &[u8] = b"entry";
}

pub const USDC_DECIMALS: u8 = 6;
/// Rounds per battle. Set В averages 6.72 rounds per match (REALIZED, n=203); a seven-goal
/// match gives about 15. A 25th round is not born.
pub const MAX_ROUNDS: usize = 24;
/// Step log: every applied round plus one halftime marker.
pub const MAX_STEPS: usize = 32;
pub const HALFTIME_STEP: u8 = 0xFE;
pub const FREE_SLOT: u8 = 0xFF;
/// Players (wallets) per battle. Tickets have no cap of their own: all tickets of a battle and
/// their price fit in the counters, which `logic::join` and `logic::add_tickets` check.
pub const MAX_PLAYERS: u32 = 100_000;
/// Minimum players (wallets) to start: one wallet with many tickets cannot start a battle alone.
pub const MIN_PLAYERS: u32 = 2;
pub const MIN_WINDOW_SECS: i64 = 5;
pub const MAX_WINDOW_SECS: i64 = 600;
pub const MAX_DELTA_SECS: i64 = 300;
/// Anyone may cancel when the battle was not started 3 h after the join deadline.
pub const START_TIMEOUT_SECS: i64 = 3 * 3600;
/// Anyone may cancel when full time was not recorded 7 days after the start.
pub const MATCH_TIMEOUT_SECS: i64 = 7 * 24 * 3600;

pub mod battle_state {
    pub const JOINING: u8 = 1;
    pub const LIVE: u8 = 2;
    pub const ENDED: u8 = 3;
    pub const FINAL: u8 = 4;
    pub const CANCELLED: u8 = 5;
}

pub mod round_status {
    pub const OPEN: u8 = 1;
    pub const APPLIED: u8 = 2;
}

pub mod cancel_reason {
    pub const MATCH_CANCELLED: u8 = 1;
    pub const MATCH_ABANDONED: u8 = 2;
    pub const TOO_FEW_PLAYERS: u8 = 3;
    pub const TIMEOUT: u8 = 4;
}

#[account]
#[derive(InitSpace)]
pub struct Config {
    pub admin: Pubkey,
    /// Opens battles and rounds, posts answers, halftime and full time, may cancel with a reason.
    pub keeper: Pubkey,
    /// Classic SPL token account of `mint` that receives fees and dust.
    pub treasury: Pubkey,
    pub mint: Pubkey,
    pub bump: u8,
}

/// One flash round. `slot` indexes the histogram while the round is open.
#[zero_copy]
#[derive(Debug, PartialEq, Eq)]
pub struct Round {
    pub open_ts: i64,
    /// Starts at open_ts + window; the keeper may move it earlier (early close).
    pub window_end: i64,
    /// Match time of the answering event (unix seconds), as posted by the keeper.
    pub event_ts: i64,
    pub fee: u64,
    /// Tickets per outcome (index outcome - 1): each pick adds its entry's tickets.
    pub tally: [u32; 3],
    pub kind: u8,
    pub team: u8,
    pub outcomes: u8,
    pub crosses_half: u8,
    pub slot: u8,
    pub status: u8,
    /// Effective majority (1-based), 0 when nobody picked.
    pub majority: u8,
    /// Effective answer (1-based), 0 when void.
    pub winner: u8,
    /// `engine::Reason` as u8, 0 while open.
    pub reason: u8,
    pub answer_half: u8,
    pub _pad: [u8; 2],
    /// Journal sequence number of the match event that caused the round, as the keeper posts
    /// it; informational, no rule reads it.
    pub cause_seq: u16,
    /// Half the window opened in (Battle.phase at open_round): only a round opened in the second half
    /// (2) can give a bonus life (s1_h2); one opened in the first gives none, even past halftime.
    pub open_half: u8,
    /// 1 when the applied, counted round gave its answer's pickers a life: opened in the second half,
    /// answer under a third of tally (tickets). A picker at two lives stays at two; entries replay it.
    pub bonus: u8,
    /// Reserved for later per-round fields; zero.
    pub _reserved: [u8; 4],
}

#[account(zero_copy)]
pub struct Battle {
    pub battle_id: u64,
    pub entry_amount: u64,
    /// Entries minus fees taken so far.
    pub pot: u64,
    pub fee_total: u64,
    pub prize: u64,
    pub dust: u64,
    pub join_deadline: i64,
    pub started_at: i64,
    pub ended_at: i64,
    pub last_event_ts: i64,
    pub window_secs: i64,
    pub delta_secs: i64,
    pub mint: Pubkey,
    pub vault: Pubkey,
    pub match_id: [u8; 32],
    pub rules_hash: [u8; 32],
    /// Players (wallets) joined.
    pub players: u32,
    /// Alive tickets.
    pub alive: u32,
    pub min_players: u32,
    /// Tickets paid a prize.
    pub claimed: u32,
    /// Tickets refunded.
    pub refunded: u32,
    /// Alive players (wallets); the lone survivor is one player, whatever its tickets.
    pub alive_wallets: u32,
    /// Tickets bought, at `entry_amount` each.
    pub tickets: u32,
    pub _pad32: u32,
    pub state: u8,
    /// 1 = first half, 2 = second half (0 before the start).
    pub phase: u8,
    pub rounds_len: u8,
    pub steps_len: u8,
    pub open_count: u8,
    pub bump: u8,
    pub vault_bump: u8,
    pub fee_withdrawn: u8,
    /// Applied rounds by index, and `HALFTIME_STEP`, in application order.
    pub steps: [u8; MAX_STEPS],
    /// Round index occupying each histogram slot, or `FREE_SLOT`.
    pub slots: [u8; MAX_OPEN],
    pub cancel_reason: u8,
    /// 1 + index of the last applied round, 0 before the first; with `last_event_ts` it is the
    /// position `engine::in_canonical_order` checks.
    pub last_round_plus_one: u8,
    pub _pad8: [u8; 2],
    pub rounds: [Round; MAX_ROUNDS],
    /// Alive tickets per (lives, pick in each open slot); see `engine`.
    pub hist: [u32; CELLS],
    /// Alive players (wallets) in the same cells, moved with `hist`.
    pub hist_wallets: [u32; CELLS],
}

#[account]
#[derive(InitSpace)]
pub struct Entry {
    pub battle: Pubkey,
    pub player: Pubkey,
    /// Lives as of `cursor` applied steps; 0 = out.
    pub lives: u8,
    pub cursor: u8,
    pub claimed: bool,
    pub refunded: bool,
    pub bump: u8,
    /// Pick per round index (1-based outcome), 0 = no pick.
    pub picks: [u8; MAX_ROUNDS],
    /// Tickets held, at least one; every pick and life of the entry is every ticket's.
    pub tickets: u32,
}

const _: () = assert!(core::mem::size_of::<Round>() == 64);
const _: () = assert!(core::mem::size_of::<Battle>() == 304 + 64 * MAX_ROUNDS + 8 * CELLS);
// The account (discriminator + Battle) is created by CPI, so it must fit the 10240-byte limit.
const _: () = assert!(8 + core::mem::size_of::<Battle>() <= 10240);
