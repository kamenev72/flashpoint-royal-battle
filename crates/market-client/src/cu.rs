//! CP6/CP7 local transaction limits, selected from LiteSVM SBF measurements.
//!
//! The 17-market pause packet observed 230,327 CU. A reachable alpha=2 Buy
//! converging at the allowed L=24 is profiled in four purchase forms. Limits
//! include headroom for the measured feature set and token ELF; they are local
//! demo defaults and require fresh measurement on a changed runtime or ELF.

pub const CREATE_MARKET: u32 = 105_000;
pub const FIRST_BUY_COMPOSITE_REFERRER: u32 = 1_330_000;
pub const FORCED_WORST_FIRST_BUY_COMPOSITE_REFERRER: u32 = 1_330_000;
pub const REPEAT_BUY_REFERRER: u32 = 1_280_000;
pub const REPEAT_BUY_NO_REFERRER: u32 = 1_270_000;
pub const TINY_BUY: u32 = 60_000;
pub const PAUSE: u32 = 30_000;
pub const RESUME: u32 = 30_000;
pub const EXTEND_ADMISSION: u32 = 30_000;
pub const RESOLVE_RESOLVED: u32 = 35_000;
pub const RESOLVE_VOID1: u32 = 35_000;
pub const VOID: u32 = 35_000;
pub const PAUSE_RESOLVE: u32 = 50_000;
pub const PAUSE_BATCH_CAPACITY: u32 = 300_000;
pub const SETTLE_WIN: u32 = 50_000;
pub const SETTLE_CASHBACK: u32 = 45_000;
pub const SETTLE_REFUND: u32 = 45_000;
pub const TINY_SETTLE: u32 = 45_000;
pub const TREASURY: u32 = 40_000;
pub const FIRST_BUY_SPLIT_OPEN: u32 = 100_000;
pub const FIRST_BUY_SPLIT_BUY: u32 = 1_280_000;
pub const OPEN_REFERRER_LEDGER: u32 = 50_000;
pub const SWEEP_REFERRAL: u32 = 80_000;
pub const CLAIM_REFERRAL: u32 = 50_000;

/// Provisional composite requests, not measured SBF or target-network limits.
pub const CREATE_THEN_PAUSE: u32 = CREATE_MARKET + PAUSE;
pub const EXTEND_THEN_RESUME: u32 = EXTEND_ADMISSION + RESUME;

/// FP-064 rule-1 requests, measured in `cu_profile` on the rule-1 ELF. The
/// batch and claim limits cover the costliest record kind (a profitable winning
/// buy inside the hold) at `BONUS_BATCH_RECORDS` and `BONUS_CLAIM_RECORDS`, in
/// small and whale markets (wide claim-floor division). Rule-1 buys, pauses,
/// resumes and resolves keep the limits above.
pub const ENABLE_LATE_BONUS: u32 = 30_000;
pub const BONUS_BATCH: u32 = 180_000;
pub const CLOSE_BONUS_PASS: u32 = 30_000;
pub const BONUS_FALLBACK: u32 = 30_000;
pub const FEED_CLAIM_CURSOR: u32 = 150_000;
pub const CLOSE_CLAIM_CURSOR: u32 = 30_000;
pub const SETTLE_BONUS: u32 = 160_000;
pub const SETTLE_BONUS_VALVE: u32 = 50_000;

pub fn requested_limit(shape: &str) -> Option<u32> {
    Some(match shape {
        "create_market" => CREATE_MARKET,
        "create_then_pause" => CREATE_THEN_PAUSE,
        "extend_then_resume" => EXTEND_THEN_RESUME,
        "first_buy_composite_referrer" => FIRST_BUY_COMPOSITE_REFERRER,
        "forced_worst_first_buy_composite_referrer" => FORCED_WORST_FIRST_BUY_COMPOSITE_REFERRER,
        "forced_k8_first_buy_composite_referrer" => FORCED_WORST_FIRST_BUY_COMPOSITE_REFERRER,
        "forced_worst_repeat_buy_referrer" => REPEAT_BUY_REFERRER,
        "forced_worst_repeat_buy_no_referrer" => REPEAT_BUY_NO_REFERRER,
        "forced_worst_first_buy_split_buy" => FIRST_BUY_SPLIT_BUY,
        "repeat_buy_referrer" => REPEAT_BUY_REFERRER,
        "repeat_buy_no_referrer" => REPEAT_BUY_NO_REFERRER,
        "tiny_buy" => TINY_BUY,
        "pause" => PAUSE,
        "resume" => RESUME,
        "extend_admission" => EXTEND_ADMISSION,
        "resolve_resolved" => RESOLVE_RESOLVED,
        "resolve_void1" => RESOLVE_VOID1,
        "void" => VOID,
        "pause_resolve" => PAUSE_RESOLVE,
        "pause_batch_capacity" => PAUSE_BATCH_CAPACITY,
        "settle_win" => SETTLE_WIN,
        "settle_cashback" => SETTLE_CASHBACK,
        "settle_refund" => SETTLE_REFUND,
        "tiny_settle" => TINY_SETTLE,
        "treasury" => TREASURY,
        "first_buy_split_open" => FIRST_BUY_SPLIT_OPEN,
        "first_buy_split_buy" => FIRST_BUY_SPLIT_BUY,
        "open_referrer_ledger" => OPEN_REFERRER_LEDGER,
        "sweep_referral" => SWEEP_REFERRAL,
        "claim_referral" => CLAIM_REFERRAL,
        "rule1_first_buy_composite_referrer" => FIRST_BUY_COMPOSITE_REFERRER,
        "rule1_repeat_buy_referrer" => REPEAT_BUY_REFERRER,
        "rule1_repeat_buy_no_referrer" => REPEAT_BUY_NO_REFERRER,
        "rule1_tiny_buy" => TINY_BUY,
        "rule1_forced_worst_first_buy_composite_referrer" => {
            FORCED_WORST_FIRST_BUY_COMPOSITE_REFERRER
        }
        "rule1_forced_worst_repeat_buy_referrer" => REPEAT_BUY_REFERRER,
        "rule1_forced_worst_repeat_buy_no_referrer" => REPEAT_BUY_NO_REFERRER,
        "rule1_forced_worst_first_buy_split_buy" => FIRST_BUY_SPLIT_BUY,
        "rule1_forced_k8_first_buy_composite_referrer" => FORCED_WORST_FIRST_BUY_COMPOSITE_REFERRER,
        "enable_late_bonus" => ENABLE_LATE_BONUS,
        "bonus_batch_open_27" | "bonus_batch_final_27" | "bonus_batch_open_final_27" => BONUS_BATCH,
        "rule1_pause" => PAUSE,
        "rule1_resume" => RESUME,
        "rule1_resolve_resolved" => RESOLVE_RESOLVED,
        "rule1_pause_batch_capacity" => PAUSE_BATCH_CAPACITY,
        "close_bonus_pass" => CLOSE_BONUS_PASS,
        "bonus_fallback" => BONUS_FALLBACK,
        "feed_claim_cursor_21" => FEED_CLAIM_CURSOR,
        "close_claim_cursor" => CLOSE_CLAIM_CURSOR,
        "settle_bonus_21" | "settle_bonus_cursor_21" => SETTLE_BONUS,
        "settle_bonus_valve" => SETTLE_BONUS_VALVE,
        _ => return None,
    })
}
