//! Compute-unit limits of the Battle instructions for clients and the keeper, from the forced
//! worst cases measured in LiteSVM with fixed keys (`crates/local-harness/tests/battle_cycle.rs`,
//! `cu_profile_covers_every_instruction`; numbers in `reports/battle/cu_profile.json` and
//! `docs/battle/CU.md`), plus the cost of their SPL Token calls on a real validator, which
//! LiteSVM's token program does not show. Each limit is at least
//! 1.25 x (LiteSVM worst + `real_token_cu(shape)`), rounded up to 1,000; the associated-token
//! create's is at least 1.25 x max(LiteSVM worst, `REAL_ATA_CREATE_CU`). An instruction that
//! searches a PDA bump on chain with seeds that vary in use (the player's entry, the battle id,
//! the program id, an associated token account) also gets at least that real base (LiteSVM worst
//! plus `real_token_cu`; for the associated-token create, the larger of its LiteSVM worst and
//! `REAL_ATA_CREATE_CU`) plus 16 more tries per searched PDA (about 1,500 CU each), whichever is
//! larger, so a key with a deep bump is not refused every time on a real validator. `Profile::finish` checks these rules, and
//! `crates/local-harness/tests/battle_localhost.rs` checks every real total against its limit.
//! Host only: a change here does not move the ELF pin. Measured with the deployed program id
//! (`declare_id!`, FP-065 step 4b); a program-id change moves every searched bump: re-measure.

/// Measured 23,844; two searched PDAs (Config and ProgramData, both keyed by the program id): with
/// the deployed id their bump searches take six more tries than with the placeholder id
/// (14,844), and the bump rule (23,844 + 2 x 16 tries) needs 71,844.
pub const INIT_CONFIG: u32 = 72_000;
/// Measured 5,336 handing the admin over (the next admin co-signs), 5,116 with the admin
/// unchanged.
pub const SET_CONFIG: u32 = 7_000;
/// Measured 26,829 (worst of the profile's battles: ids 1-5, 65 and 7); two searched PDAs (battle
/// and vault); the vault's token-account init costs 4,214 on a real validator; the bump rule on
/// the real base (26,829 + 4,300 + 2 x 16 tries) needs 79,129.
pub const CREATE_BATTLE: u32 = 86_000;
/// Measured 30,729 at entry bump 244 (worst of 1,862 entries); 14,260 at bump 255; the ticket
/// transfer costs 6,174 on a real validator (the entry bump search varies per wallet); the bump
/// rule on the real base (30,729 + 6,200 + 16 tries) needs 60,929.
pub const JOIN: u32 = 63_000;
/// Measured 11,080; the entry bump is stored, not searched. The ticket transfer costs 6,174 on a
/// real validator (16,835 in all): 14,000 refused every top-up there.
pub const ADD_TICKETS: u32 = 22_000;
pub const START_BATTLE: u32 = 3_000;
pub const OPEN_ROUND: u32 = 6_000;
pub const CLOSE_WINDOW: u32 = 6_000;
/// Measured 6,603 with the entry 24 steps behind (lazy replay, rule s1_h2 bonus check per step).
pub const SUBMIT_PICK: u32 = 9_000;
/// Measured 42,425 for a counted second-half bonus round whose right picks sit only in the top
/// cells: four open rounds, 448 occupied cells (the lives-2 band filled by earlier bonuses),
/// `engine::reason` scans up to cell 448, then the counted pass, in its two groups (no pick in
/// the slot first), moves the ticket and the player count of all of them, and a two-way tie
/// runs the tie hash. The pass costs the same for every slot. The two rival states measure lower
/// (`resolve_round_candidates` in the profile): all 512 cells occupied with the first right cell
/// at 192 scans less, though it moves more (41,465); EveryoneWrong over 384 cells scans all 512 and
/// moves 256 (30,572).
pub const RESOLVE_ROUND: u32 = 54_000;
/// Measured 4,134 with four crossing rounds open; halftime changes no lives (rule s1_h2).
pub const HALFTIME: u32 = 6_000;
pub const END_MATCH: u32 = 6_000;
pub const FINALIZE: u32 = 3_000;
/// Measured 11,780 with the entry 25 steps behind (24 rounds and halftime); the prize transfer
/// from the vault costs 6,174 on a real validator (16,766 in all with the entry 8 steps behind).
pub const CLAIM_PRIZE: u32 = 23_000;
pub const CANCEL: u32 = 6_000;
/// Measured 10,881 after a keeper cancel; the refund transfer costs 6,174 on a real validator
/// (16,650 in all).
pub const REFUND: u32 = 22_000;
/// Measured 9,792 (fees of 24 counted rounds and dust); the transfer to the treasury costs 6,174
/// on a real validator (15,560 in all).
pub const WITHDRAW_FEE: u32 = 20_000;
/// The associated-token `CreateIdempotent` that clients prepend to claim and refund: measured
/// 15,224 creating the account in LiteSVM, `REAL_ATA_CREATE_CU` on a real validator (4,338 when
/// the account exists, at bump 255); one searched PDA (owner and mint): the bump rule on the
/// real base (`REAL_ATA_CREATE_CU` + 16 tries) needs 44,300.
pub const CREATE_ATA_IDEMPOTENT: u32 = 45_000;

/// The CU of a shape's SPL Token calls on a real validator: the largest sum of the Token
/// program's `consumed` log lines nested in one instruction of the shape, rounded up to 100, as
/// `crates/local-harness/tests/battle_localhost.rs` measures it on Agave 3.1.10's
/// solana-test-validator with the SPL Token program of its genesis (simulated, two cycles, every
/// instruction a cycle executes; the token sums were equal in both). LiteSVM 0.12's token program costs far less, so the LiteSVM
/// worst case alone underestimates these shapes. 0 for shapes without token calls.
pub fn real_token_cu(shape: &str) -> u32 {
    match shape {
        "battle_create_battle" => 4_300,
        "battle_join" => 6_200,
        "battle_add_tickets" => 6_200,
        "battle_claim_prize" => 6_200,
        "battle_refund" => 6_200,
        "battle_withdraw_fee" => 6_200,
        "battle_create_ata_idempotent" => 7_300,
        _ => 0,
    }
}

/// The whole associated-token `CreateIdempotent` on a real validator when it creates the account
/// (its System and Token calls included), rounded up to 100, measured as `real_token_cu` with
/// owners whose ATA bump is 255 (20,283 since step 4c, 20,280 before: one try of the bump search;
/// each deeper try adds 1,500).
/// It is the base of the create's 25% margin and of its bump rule.
pub const REAL_ATA_CREATE_CU: u32 = 20_300;

/// The limit for a Battle shape (`battle_<instruction>`, or the ATA create clients prepend);
/// `None` when unmeasured.
pub fn requested_limit(shape: &str) -> Option<u32> {
    Some(match shape {
        "battle_init_config" => INIT_CONFIG,
        "battle_set_config" => SET_CONFIG,
        "battle_create_battle" => CREATE_BATTLE,
        "battle_join" => JOIN,
        "battle_add_tickets" => ADD_TICKETS,
        "battle_start_battle" => START_BATTLE,
        "battle_open_round" => OPEN_ROUND,
        "battle_close_window" => CLOSE_WINDOW,
        "battle_submit_pick" => SUBMIT_PICK,
        "battle_resolve_round" => RESOLVE_ROUND,
        "battle_halftime" => HALFTIME,
        "battle_end_match" => END_MATCH,
        "battle_finalize" => FINALIZE,
        "battle_claim_prize" => CLAIM_PRIZE,
        "battle_cancel" => CANCEL,
        "battle_refund" => REFUND,
        "battle_withdraw_fee" => WITHDRAW_FEE,
        "battle_create_ata_idempotent" => CREATE_ATA_IDEMPOTENT,
        _ => return None,
    })
}
