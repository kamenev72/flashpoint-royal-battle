//! Bounded synthetic characterization; no provider, signer, or transaction sender.

use serde::Serialize;
use sha2::{Digest, Sha256};

const WALLETS: usize = 3;
const MAX_WALLET_BUDGET_MICRO: u64 = 1_000_000_000;
const REFERRER_MIN_CLAIM_MICRO: u64 = 10_000_000;
const BUDGETS_MICRO: [u64; 3] = [1_000_000, 100_000_000, 1_000_000_000];

#[derive(Debug, Clone, Serialize)]
pub struct BuySpec {
    pub wallet: u8,
    pub outcome: u8,
    pub gross_micro: u64,
    pub valid_referrer: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryInput {
    pub k: u8,
    pub wallet_budget_micro: u64,
    pub schedule_seed: u64,
    pub buys: Vec<BuySpec>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WalletPosition {
    pub wallet: u8,
    pub funded_micro: u64,
    pub gross_paid_micro: u64,
    pub cashback_accrued_micro: u64,
    #[serde(serialize_with = "serialize_shares")]
    pub shares_q64: Vec<u128>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OutcomePosition {
    pub outcome: u8,
    pub reserve_micro: u64,
    #[serde(serialize_with = "serialize_q64")]
    pub supply_q64: u128,
    #[serde(serialize_with = "serialize_q64")]
    pub price_q64: u128,
}

#[derive(Debug, Clone, Serialize)]
pub struct Fill {
    pub buy_index: u32,
    pub wallet: u8,
    pub outcome: u8,
    pub gross_micro: u64,
    pub fee_micro: u64,
    pub net_micro: u64,
    pub cashback_micro: u64,
    pub referral_micro: u64,
    #[serde(serialize_with = "serialize_q64")]
    pub quantity_q64: u128,
    #[serde(serialize_with = "serialize_q64")]
    pub post_price_q64: u128,
    pub branch: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WalletSettlement {
    pub wallet: u8,
    pub winnings_micro: u64,
    pub cashback_micro: u64,
    pub gross_refund_micro: u64,
    pub total_received_micro: u64,
    pub net_of_gross_micro: i64,
    pub per_fill_floor_loss_micro: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SettlementScenario {
    pub winning_outcome: u8,
    pub status: String,
    pub void_reason: Option<String>,
    #[serde(serialize_with = "serialize_q64")]
    pub winning_supply_q64: u128,
    pub wallets: Vec<WalletSettlement>,
    pub paid_winnings_micro: u64,
    pub paid_cashback_micro: u64,
    pub paid_refunds_micro: u64,
    pub referral_swept_micro: u64,
    pub referral_manual_withdrawable_micro: u64,
    pub remaining_referral_vault_liability_micro: u64,
    pub treasury_available_micro: u64,
    pub rounding_dust_micro: u64,
    pub remaining_market_vault_micro: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HistoryReport {
    pub input: HistoryInput,
    pub input_sha256: String,
    pub fills: Vec<Fill>,
    pub wallet_positions: Vec<WalletPosition>,
    pub outcome_positions: Vec<OutcomePosition>,
    pub total_gross_micro: u64,
    pub fee_locked_micro: u64,
    pub reserve_micro: u64,
    pub cashback_accrued_micro: u64,
    pub referral_accrued_micro: u64,
    pub scenarios: Vec<SettlementScenario>,
    pub failures: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub fills: usize,
    pub settlement_scenarios: usize,
    pub resolved_scenarios: usize,
    pub zero_winner_void_scenarios: usize,
    pub max_rounding_dust_micro: u64,
    pub max_per_fill_floor_loss_micro: u64,
    pub min_wallet_net_of_gross_micro: i64,
    pub max_wallet_net_of_gross_micro: i64,
    pub failures: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Characterization {
    pub schema_version: u16,
    pub evidence_class: String,
    pub history_count: usize,
    pub wallets_per_history: usize,
    pub budgets_per_wallet_micro: Vec<u64>,
    pub schedule_seeds: Vec<u64>,
    pub input_corpus_sha256: String,
    pub output_corpus_sha256: String,
    pub histories: Vec<HistoryReport>,
    pub summary: Summary,
    pub limitations: Vec<String>,
}

fn serialize_q64<S: serde::Serializer>(value: &u128, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&value.to_string())
}

fn serialize_shares<S: serde::Serializer>(
    values: &[u128],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    values
        .iter()
        .map(u128::to_string)
        .collect::<Vec<_>>()
        .serialize(serializer)
}

fn add_micro(a: u64, b: u64) -> Result<u64, String> {
    a.checked_add(b)
        .ok_or_else(|| "micro-unit overflow".to_owned())
}

fn add_shares(a: u128, b: u128) -> Result<u128, String> {
    a.checked_add(b).ok_or_else(|| "share overflow".to_owned())
}

fn digest<T: Serialize + ?Sized>(value: &T) -> Result<String, String> {
    let bytes = serde_json::to_vec(value).map_err(|error| error.to_string())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

/// Aggregate one owner's fills before applying the frozen proportional floor.
pub fn claim_aggregated_fills(reserve: u64, fills: &[u128], supply: u128) -> Result<u64, String> {
    let shares = fills
        .iter()
        .try_fold(0, |sum, shares| add_shares(sum, *shares))?;
    curve_math::claim_floor(reserve, shares, supply).map_err(|error| format!("claim: {error:?}"))
}

/// Replay only the bounded synthetic inputs; every quote uses the unchanged kernel.
pub fn simulate_history(input: &HistoryInput) -> Result<HistoryReport, String> {
    if !matches!(input.k, 2 | 3)
        || input.wallet_budget_micro == 0
        || input.wallet_budget_micro > MAX_WALLET_BUDGET_MICRO
        || input.buys.is_empty()
        || input.buys.len() > 12
    {
        return Err("outside the bounded K2/K3 characterization domain".to_owned());
    }
    let mut spent = [0; WALLETS];
    for buy in &input.buys {
        if usize::from(buy.wallet) >= WALLETS || buy.outcome >= input.k {
            return Err("invalid wallet or outcome".to_owned());
        }
        if curve_math::fee_ceil(buy.gross_micro).1 == 0 {
            return Err("zero-net buy".to_owned());
        }
        let wallet = usize::from(buy.wallet);
        spent[wallet] = add_micro(spent[wallet], buy.gross_micro)?;
        if spent[wallet] > input.wallet_budget_micro {
            return Err("wallet gross budget exceeded".to_owned());
        }
    }
    let mut history = HistoryReport {
        input: input.clone(),
        input_sha256: digest(input)?,
        fills: Vec::new(),
        wallet_positions: (0..3)
            .map(|wallet| WalletPosition {
                wallet,
                funded_micro: input.wallet_budget_micro,
                gross_paid_micro: 0,
                cashback_accrued_micro: 0,
                shares_q64: vec![0; usize::from(input.k)],
            })
            .collect(),
        outcome_positions: (0..input.k)
            .map(|outcome| OutcomePosition {
                outcome,
                reserve_micro: 0,
                supply_q64: 0,
                price_q64: curve_math::Q / 2,
            })
            .collect(),
        total_gross_micro: 0,
        fee_locked_micro: 0,
        reserve_micro: 0,
        cashback_accrued_micro: 0,
        referral_accrued_micro: 0,
        scenarios: Vec::new(),
        failures: Vec::new(),
    };
    for (buy_index, buy) in input.buys.iter().enumerate() {
        let (fee, net) = curve_math::fee_ceil(buy.gross_micro);
        let index = usize::from(buy.outcome);
        let old = &history.outcome_positions[index];
        let quote = curve_math::quote(curve_math::QuoteInput {
            total_micro: history.reserve_micro,
            own_micro: old.reserve_micro,
            supply_q64: old.supply_q64,
            price_q64: old.price_q64,
            net_micro: net,
            alpha_q64: 2 * curve_math::Q,
        })
        .map_err(|error| format!("quote at buy {buy_index}: {error:?}"))?;
        let part = if buy.valid_referrer {
            curve_math::referral_part(buy.gross_micro)
        } else {
            0
        };
        history.total_gross_micro = add_micro(history.total_gross_micro, buy.gross_micro)?;
        history.fee_locked_micro = add_micro(history.fee_locked_micro, fee)?;
        history.reserve_micro = add_micro(history.reserve_micro, net)?;
        history.cashback_accrued_micro = add_micro(history.cashback_accrued_micro, part)?;
        history.referral_accrued_micro = add_micro(history.referral_accrued_micro, part)?;
        let outcome = &mut history.outcome_positions[index];
        outcome.reserve_micro = add_micro(outcome.reserve_micro, net)?;
        outcome.supply_q64 = add_shares(outcome.supply_q64, quote.quantity_q64)?;
        outcome.price_q64 = quote.price_q64;
        let wallet = &mut history.wallet_positions[usize::from(buy.wallet)];
        wallet.gross_paid_micro = add_micro(wallet.gross_paid_micro, buy.gross_micro)?;
        wallet.cashback_accrued_micro = add_micro(wallet.cashback_accrued_micro, part)?;
        wallet.shares_q64[index] = add_shares(wallet.shares_q64[index], quote.quantity_q64)?;
        history.fills.push(Fill {
            buy_index: u32::try_from(buy_index).map_err(|_| "buy index overflow")?,
            wallet: buy.wallet,
            outcome: buy.outcome,
            gross_micro: buy.gross_micro,
            fee_micro: fee,
            net_micro: net,
            cashback_micro: part,
            referral_micro: part,
            quantity_q64: quote.quantity_q64,
            post_price_q64: quote.price_q64,
            branch: quote.branch,
        });
    }
    if add_micro(history.reserve_micro, history.fee_locked_micro)? != history.total_gross_micro {
        return Err("gross conservation failure".to_owned());
    }
    for winning_outcome in 0..input.k {
        history.scenarios.push(settle(&history, winning_outcome)?);
    }
    Ok(history)
}

fn settle(history: &HistoryReport, winning_outcome: u8) -> Result<SettlementScenario, String> {
    settle_with_void(history, winning_outcome, None)
}

fn settle_with_void(
    history: &HistoryReport,
    winning_outcome: u8,
    force_void: Option<&str>,
) -> Result<SettlementScenario, String> {
    let supply = history.outcome_positions[usize::from(winning_outcome)].supply_q64;
    let resolved = supply != 0 && force_void.is_none();
    let mut scenario = SettlementScenario {
        winning_outcome,
        status: if resolved { "RESOLVED" } else { "VOID" }.to_owned(),
        void_reason: (!resolved).then(|| force_void.unwrap_or("WINNER_NO_SHARES").to_owned()),
        winning_supply_q64: supply,
        wallets: Vec::new(),
        paid_winnings_micro: 0,
        paid_cashback_micro: 0,
        paid_refunds_micro: 0,
        referral_swept_micro: if resolved {
            history.referral_accrued_micro
        } else {
            0
        },
        referral_manual_withdrawable_micro: 0,
        remaining_referral_vault_liability_micro: 0,
        treasury_available_micro: 0,
        rounding_dust_micro: 0,
        remaining_market_vault_micro: 0,
    };
    for wallet in &history.wallet_positions {
        let (winnings, cashback, refund, per_fill_floor_loss) = if resolved {
            let owner_fills = history
                .fills
                .iter()
                .filter(|fill| fill.wallet == wallet.wallet && fill.outcome == winning_outcome)
                .map(|fill| fill.quantity_q64)
                .collect::<Vec<_>>();
            let winnings = claim_aggregated_fills(history.reserve_micro, &owner_fills, supply)?;
            let per_fill = owner_fills.iter().try_fold(0, |sum, shares| {
                let claim = curve_math::claim_floor(history.reserve_micro, *shares, supply)
                    .map_err(|error| format!("per-fill diagnostic: {error:?}"))?;
                add_micro(sum, claim)
            })?;
            (
                winnings,
                wallet.cashback_accrued_micro,
                0,
                winnings
                    .checked_sub(per_fill)
                    .ok_or("per-fill diagnostic exceeded aggregate")?,
            )
        } else {
            (0, 0, wallet.gross_paid_micro, 0)
        };
        scenario.paid_winnings_micro = add_micro(scenario.paid_winnings_micro, winnings)?;
        scenario.paid_cashback_micro = add_micro(scenario.paid_cashback_micro, cashback)?;
        scenario.paid_refunds_micro = add_micro(scenario.paid_refunds_micro, refund)?;
        let received = add_micro(add_micro(winnings, cashback)?, refund)?;
        let net = i64::try_from(received)
            .map_err(|_| "receipt exceeds i64")?
            .checked_sub(i64::try_from(wallet.gross_paid_micro).map_err(|_| "gross exceeds i64")?)
            .ok_or("wallet net overflow")?;
        scenario.wallets.push(WalletSettlement {
            wallet: wallet.wallet,
            winnings_micro: winnings,
            cashback_micro: cashback,
            gross_refund_micro: refund,
            total_received_micro: received,
            net_of_gross_micro: net,
            per_fill_floor_loss_micro: per_fill_floor_loss,
        });
    }
    if resolved {
        scenario.rounding_dust_micro = history
            .reserve_micro
            .checked_sub(scenario.paid_winnings_micro)
            .ok_or("claims exceed reserve")?;
        if scenario.rounding_dust_micro
            >= u64::try_from(WALLETS).map_err(|_| "wallet count overflow")?
        {
            return Err("aggregate floor dust exceeds bounded wallet count".to_owned());
        }
        scenario.treasury_available_micro = history
            .fee_locked_micro
            .checked_sub(history.cashback_accrued_micro)
            .and_then(|fee| fee.checked_sub(history.referral_accrued_micro))
            .ok_or("fee allocations exceed fee")?;
        // One distinct external referrer and a fresh global ledger per scenario.
        // Sweep is not a claim. The accepted minimum governs the hypothetical claim.
        scenario.referral_manual_withdrawable_micro =
            if scenario.referral_swept_micro >= REFERRER_MIN_CLAIM_MICRO {
                scenario.referral_swept_micro
            } else {
                0
            };
        scenario.remaining_referral_vault_liability_micro = scenario
            .referral_swept_micro
            .checked_sub(scenario.referral_manual_withdrawable_micro)
            .ok_or("referral accounting underflow")?;
        scenario.remaining_market_vault_micro = scenario.rounding_dust_micro;
    }
    let receipts = scenario
        .wallets
        .iter()
        .try_fold(0, |sum, wallet| add_micro(sum, wallet.total_received_micro))?;
    let accounted = [
        scenario.treasury_available_micro,
        scenario.referral_manual_withdrawable_micro,
        scenario.remaining_referral_vault_liability_micro,
        scenario.remaining_market_vault_micro,
    ]
    .iter()
    .try_fold(receipts, |sum, amount| add_micro(sum, *amount))?;
    if accounted != history.total_gross_micro {
        return Err("settlement conservation failure".to_owned());
    }
    Ok(scenario)
}

/// Exact xorshift64 stream: the seed is mixed with a nonzero fixed constant.
/// Gross sizes, order, and referral flags never depend on K.
struct ScheduleRng(u64);

impl ScheduleRng {
    fn next(&mut self) -> u64 {
        let mut value = self.0;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.0 = value;
        value
    }
}

fn bounded_input(k: u8, budget: u64, seed: u64) -> HistoryInput {
    let mut rng = ScheduleRng(0x243f_6a88_85a3_08d3 ^ seed);
    let mut buys = Vec::new();
    for wallet in 0..3 {
        let weights = [
            rng.next() % 100 + 1,
            rng.next() % 100 + 1,
            rng.next() % 100 + 1,
            rng.next() % 100 + 1,
        ];
        let sum = weights.iter().sum::<u64>();
        let mut remaining = budget;
        for (round, weight) in weights.iter().enumerate() {
            let gross = if round == 3 {
                remaining
            } else {
                budget * weight / sum
            };
            remaining -= gross;
            let draw = rng.next();
            let referral_draw = rng.next();
            buys.push(BuySpec {
                wallet,
                outcome: if seed == 0 {
                    0
                } else {
                    u8::try_from(draw % u64::from(k)).expect("bounded outcome")
                },
                gross_micro: gross,
                valid_referrer: seed <= 1 || referral_draw & 1 == 1,
            });
        }
    }
    for last in (1..buys.len()).rev() {
        let index = usize::try_from(rng.next() % u64::try_from(last + 1).expect("twelve buys"))
            .expect("bounded shuffle index");
        buys.swap(last, index);
    }
    HistoryInput {
        k,
        wallet_budget_micro: budget,
        schedule_seed: seed,
        buys,
    }
}

pub fn characterize() -> Result<Characterization, String> {
    let mut inputs = Vec::new();
    for budget in BUDGETS_MICRO {
        for seed in 0..8 {
            for k in [2, 3] {
                inputs.push(bounded_input(k, budget, seed));
            }
        }
    }
    let input_corpus_sha256 = digest(&inputs)?;
    let histories = inputs
        .iter()
        .map(simulate_history)
        .collect::<Result<Vec<_>, _>>()?;
    let mut summary = Summary {
        fills: 0,
        settlement_scenarios: 0,
        resolved_scenarios: 0,
        zero_winner_void_scenarios: 0,
        max_rounding_dust_micro: 0,
        max_per_fill_floor_loss_micro: 0,
        min_wallet_net_of_gross_micro: i64::MAX,
        max_wallet_net_of_gross_micro: i64::MIN,
        failures: 0,
    };
    for history in &histories {
        summary.fills += history.fills.len();
        summary.failures += history.failures.len();
        for scenario in &history.scenarios {
            summary.settlement_scenarios += 1;
            if scenario.status == "RESOLVED" {
                summary.resolved_scenarios += 1;
            } else {
                summary.zero_winner_void_scenarios += 1;
            }
            summary.max_rounding_dust_micro = summary
                .max_rounding_dust_micro
                .max(scenario.rounding_dust_micro);
            for wallet in &scenario.wallets {
                summary.max_per_fill_floor_loss_micro = summary
                    .max_per_fill_floor_loss_micro
                    .max(wallet.per_fill_floor_loss_micro);
                summary.min_wallet_net_of_gross_micro = summary
                    .min_wallet_net_of_gross_micro
                    .min(wallet.net_of_gross_micro);
                summary.max_wallet_net_of_gross_micro = summary
                    .max_wallet_net_of_gross_micro
                    .max(wallet.net_of_gross_micro);
            }
        }
    }
    Ok(Characterization {
        schema_version: 1,
        evidence_class: "model".to_owned(),
        history_count: histories.len(),
        wallets_per_history: WALLETS,
        budgets_per_wallet_micro: BUDGETS_MICRO.to_vec(),
        schedule_seeds: (0..8).collect(),
        input_corpus_sha256,
        output_corpus_sha256: digest(&histories)?,
        histories,
        summary,
        limitations: vec![
            "48 synthetic histories only; K2/K3, alpha=2, three wallets, four buys per wallet, fixed seeds and paired gross budgets.".to_owned(),
            "Buy quote, fee, referral allocation and wallet claim reuse the unchanged curve-math kernel; no universal numerical accuracy claim.".to_owned(),
            "Every candidate winning outcome is a separate hypothetical terminal, not multiple settlements of one market.".to_owned(),
            "Amounts are micro-USDC; Q64 shares/prices are exact decimal strings. Whole-wallet shares are aggregated before the payout floor.".to_owned(),
            "RESOLVED accounting assumes all wallet claims, allowed treasury withdrawal, referral sweep and a threshold-admitted manual referral claim.".to_owned(),
            "One distinct external referrer and a fresh global ledger per scenario; referral sweep below 10 USDC remains a liability, not a claimed payout.".to_owned(),
            "WINNER_NO_SHARES is VOID: gross refunds include fees; cashback/referral/treasury are cancelled. Reserve dust is not treasury withdrawal capacity.".to_owned(),
            "Payoff ranges are conditional synthetic shapes, not probabilities, demand, liquidity, profit advantage, realized fees or target-network measurements.".to_owned(),
            "This model does not execute SPL transfers or prove signer/claim-once behavior; those are separate SBF checkpoint tests.".to_owned(),
        ],
    })
}

pub fn report_json() -> Result<String, String> {
    let mut report =
        serde_json::to_string_pretty(&characterize()?).map_err(|error| error.to_string())?;
    report.push('\n');
    Ok(report)
}

/// Caller-supplied causal timestamps in the schedule's selected units.
/// The caller normalizes the timestamp origin to zero; no source adapter lives here.
#[derive(Debug, Clone, Serialize)]
pub struct SharedMarket {
    pub id: String,
    pub question: String,
    pub observed_at: u64,
    pub deadline: u64,
    pub terminal: Option<ModelTerminal>,
    pub history: HistoryInput,
}

/// A modeled witness, never a timer or an inference from silence.
#[derive(Debug, Clone, Serialize)]
pub struct ModelTerminal {
    pub at: u64,
    pub winning_outcome: u8,
    pub kind: ModelTerminalKind,
}

#[derive(Debug, Clone, Serialize)]
pub enum ModelTerminalKind {
    Outcome,
    FalsePremiseVoid,
}

#[derive(Debug, Clone, Serialize)]
pub struct SharedScheduleInput {
    pub wallet_budget_micro: u64,
    /// All market timestamps and this horizon use the selected units.
    pub horizon: u64,
    /// Only seconds (1) and milliseconds (1000) are supported.
    pub timestamp_units_per_second: u64,
    /// Zero means event-triggered; polling uses the next grid boundary.
    pub trigger_seconds: u64,
    pub ttl_seconds: u64,
    pub markets: Vec<SharedMarket>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SharedWalletReport {
    pub wallet: u8,
    #[serde(serialize_with = "serialize_q64")]
    pub available_micro: u128,
    #[serde(serialize_with = "serialize_q64")]
    pub locked_micro: u128,
    #[serde(serialize_with = "serialize_q64")]
    pub spent_micro: u128,
    #[serde(serialize_with = "serialize_q64")]
    pub received_micro: u128,
    pub payoff_micro: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SharedScheduleReport {
    pub evidence_class: String,
    pub input_sha256: String,
    pub candidates: usize,
    pub admitted: usize,
    pub duplicates: usize,
    pub late_windows: usize,
    pub budget_rejections: usize,
    pub max_concurrent_open: usize,
    pub unsettled: usize,
    #[serde(serialize_with = "serialize_q64")]
    pub max_locked_micro: u128,
    /// Exact integral numerator in micro-USDC times timestamp units.
    /// Divide by timestamp_units_per_second to express micro-USDC seconds.
    #[serde(serialize_with = "serialize_q64")]
    pub idle_micro_timestamp_units: u128,
    pub timestamp_units_per_second: u64,
    /// Treasury, referral liabilities and reserve dust retained outside the wallets.
    #[serde(serialize_with = "serialize_q64")]
    pub external_micro: u128,
    pub wallets: Vec<SharedWalletReport>,
}

/// One shared budget per wallet across all simultaneously active questions.
/// A whole supplied fill sequence is admitted atomically at its trigger. Quotes and
/// settlement use the frozen characterization kernel; no live arrival claim is made.
pub fn shared_wallet_schedule(input: &SharedScheduleInput) -> Result<SharedScheduleReport, String> {
    if input.wallet_budget_micro == 0
        || input.wallet_budget_micro > MAX_WALLET_BUDGET_MICRO
        || input.horizon == 0
        || !matches!(input.timestamp_units_per_second, 1 | 1000)
        || input.markets.len() > 4096
        || !matches!(input.trigger_seconds, 0 | 300 | 900)
        || !matches!(input.ttl_seconds, 60 | 120 | 300)
    {
        return Err("outside shared schedule bounds".into());
    }
    let trigger_units = input
        .trigger_seconds
        .checked_mul(input.timestamp_units_per_second)
        .ok_or("trigger time overflow")?;
    let ttl_units = input
        .ttl_seconds
        .checked_mul(input.timestamp_units_per_second)
        .ok_or("TTL overflow")?;
    let mut ids = std::collections::BTreeSet::new();
    let mut events = Vec::new();
    let mut histories = Vec::new();
    for (index, market) in input.markets.iter().enumerate() {
        if market.id.is_empty()
            || market.question.is_empty()
            || market.id.len() > 256
            || market.question.len() > 256
            || !ids.insert(&market.id)
            || market.observed_at > input.horizon
            || market.deadline <= market.observed_at
            || market.history.wallet_budget_micro != input.wallet_budget_micro
        {
            return Err("invalid identity, event time or wallet budget".into());
        }
        if let Some(terminal) = &market.terminal {
            if terminal.at <= market.observed_at || terminal.winning_outcome >= market.history.k {
                return Err("invalid terminal witness".into());
            }
            if terminal.at <= input.horizon {
                events.push((terminal.at, 0u8, index));
            }
        }
        let trigger = if trigger_units == 0 {
            market.observed_at
        } else {
            market
                .observed_at
                .checked_add(trigger_units - 1)
                .and_then(|at| (at / trigger_units).checked_mul(trigger_units))
                .ok_or("trigger time overflow")?
        };
        let expires = market
            .observed_at
            .checked_add(ttl_units)
            .ok_or("TTL overflow")?;
        events.push((trigger, 1u8, index));
        histories.push((simulate_history(&market.history)?, expires));
    }
    // Terminal releases precede openings at the exact same timestamp; supplied index breaks ties.
    events.sort_unstable();
    let mut report = SharedScheduleReport {
        evidence_class: "model".into(),
        input_sha256: digest(input)?,
        candidates: input.markets.len(),
        admitted: 0,
        duplicates: 0,
        late_windows: 0,
        budget_rejections: 0,
        max_concurrent_open: 0,
        unsettled: 0,
        max_locked_micro: 0,
        idle_micro_timestamp_units: 0,
        timestamp_units_per_second: input.timestamp_units_per_second,
        external_micro: 0,
        wallets: (0..3)
            .map(|wallet| SharedWalletReport {
                wallet,
                available_micro: u128::from(input.wallet_budget_micro),
                locked_micro: 0,
                spent_micro: 0,
                received_micro: 0,
                payoff_micro: 0,
            })
            .collect(),
    };
    let mut active = std::collections::BTreeSet::new();
    let mut questions = std::collections::BTreeSet::new();
    let mut previous_at = 0;
    for (at, kind, index) in events {
        let elapsed = at.min(input.horizon).saturating_sub(previous_at);
        let available: u128 = report
            .wallets
            .iter()
            .map(|wallet| wallet.available_micro)
            .sum();
        report.idle_micro_timestamp_units += available * u128::from(elapsed);
        previous_at = at.min(input.horizon);
        let market = &input.markets[index];
        let (history, expires) = &histories[index];
        if kind == 0 {
            if !active.remove(&index) {
                continue;
            }
            // A terminal releases collateral, not the exact semantic question identity.
            let terminal = market.terminal.as_ref().unwrap();
            let forced_void;
            let scenario = if matches!(terminal.kind, ModelTerminalKind::FalsePremiseVoid) {
                forced_void =
                    settle_with_void(history, terminal.winning_outcome, Some("FALSE_PREMISE"))?;
                &forced_void
            } else {
                &history.scenarios[usize::from(terminal.winning_outcome)]
            };
            for (wallet, payout) in report.wallets.iter_mut().zip(&scenario.wallets) {
                wallet.locked_micro -= u128::from(
                    history.wallet_positions[usize::from(wallet.wallet)].gross_paid_micro,
                );
                wallet.available_micro += u128::from(payout.total_received_micro);
                wallet.received_micro += u128::from(payout.total_received_micro);
            }
            let received: u128 = scenario
                .wallets
                .iter()
                .map(|wallet| u128::from(wallet.total_received_micro))
                .sum();
            report.external_micro += u128::from(history.total_gross_micro) - received;
        } else {
            if at > input.horizon
                || at > *expires
                || at >= market.deadline
                || market
                    .terminal
                    .as_ref()
                    .is_some_and(|terminal| at >= terminal.at)
            {
                report.late_windows += 1;
                continue;
            }
            if questions.contains(&market.question) {
                report.duplicates += 1;
                continue;
            }
            if report
                .wallets
                .iter()
                .zip(&history.wallet_positions)
                .any(|(wallet, position)| {
                    wallet.available_micro < u128::from(position.gross_paid_micro)
                })
            {
                report.budget_rejections += 1;
                continue;
            }
            for (wallet, position) in report.wallets.iter_mut().zip(&history.wallet_positions) {
                let gross = u128::from(position.gross_paid_micro);
                wallet.available_micro -= gross;
                wallet.locked_micro += gross;
                wallet.spent_micro += gross;
            }
            questions.insert(&market.question);
            active.insert(index);
            report.admitted += 1;
            report.max_concurrent_open = report.max_concurrent_open.max(active.len());
            report.max_locked_micro = report.max_locked_micro.max(
                report
                    .wallets
                    .iter()
                    .map(|wallet| wallet.locked_micro)
                    .sum(),
            );
        }
        for wallet in &report.wallets {
            if wallet.available_micro + wallet.spent_micro
                != u128::from(input.wallet_budget_micro) + wallet.received_micro
            {
                return Err("shared wallet conservation failure".into());
            }
        }
    }
    let available: u128 = report
        .wallets
        .iter()
        .map(|wallet| wallet.available_micro)
        .sum();
    report.idle_micro_timestamp_units += available * u128::from(input.horizon - previous_at);
    report.unsettled = active.len();
    for wallet in &mut report.wallets {
        wallet.payoff_micro = i64::try_from(wallet.received_micro)
            .map_err(|_| "receipt overflow")?
            - i64::try_from(wallet.spent_micro - wallet.locked_micro)
                .map_err(|_| "spend overflow")?;
    }
    let accounted: u128 = report
        .wallets
        .iter()
        .map(|wallet| wallet.available_micro + wallet.locked_micro)
        .sum::<u128>()
        + report.external_micro;
    if accounted != u128::from(input.wallet_budget_micro) * 3 {
        return Err("aggregate conservation failure".into());
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn market(id: &str, start: u64, end: Option<u64>) -> SharedMarket {
        SharedMarket {
            id: id.into(),
            question: id.into(),
            observed_at: start,
            deadline: start + 600,
            terminal: end.map(|at| ModelTerminal {
                at,
                winning_outcome: 0,
                kind: ModelTerminalKind::Outcome,
            }),
            history: HistoryInput {
                k: 2,
                wallet_budget_micro: 100,
                schedule_seed: 0,
                buys: vec![BuySpec {
                    wallet: 0,
                    outcome: 0,
                    gross_micro: 100,
                    valid_referrer: false,
                }],
            },
        }
    }
    fn input(markets: Vec<SharedMarket>) -> SharedScheduleInput {
        SharedScheduleInput {
            wallet_budget_micro: 100,
            horizon: 1000,
            timestamp_units_per_second: 1,
            trigger_seconds: 0,
            ttl_seconds: 60,
            markets,
        }
    }
    #[test]
    fn millisecond_event_preserves_same_second_witness_and_exact_integral() {
        let mut value = input(vec![market("a", 1, Some(999))]);
        value.timestamp_units_per_second = 1000;
        value.markets[0].deadline = 2000;
        let report = shared_wallet_schedule(&value).unwrap();
        assert_eq!(report.admitted, 1);
        assert_eq!(report.unsettled, 0);
        assert_eq!(report.wallets[0].received_micro, 98);
        assert_eq!(report.wallets[0].payoff_micro, -2);
        assert_eq!(report.external_micro, 2);
        assert_eq!(report.timestamp_units_per_second, 1000);
        // 300*1 before birth, 200*998 while locked, 298*1 after payout.
        assert_eq!(report.idle_micro_timestamp_units, 200_198);
        let json = serde_json::to_value(report).unwrap();
        assert_eq!(json["idle_micro_timestamp_units"], "200198");
        assert_eq!(json["timestamp_units_per_second"], 1000);
        assert!(json.get("idle_micro_seconds").is_none());
    }
    #[test]
    fn millisecond_polling_scales_grid_ttl_and_exact_deadline() {
        for (birth, deadline, expected) in [
            (299_999, 300_001, 1),
            (240_000, 300_001, 1),
            (239_999, 300_001, 0),
            (299_999, 300_000, 0),
        ] {
            let mut value = input(vec![market("a", 0, None)]);
            value.timestamp_units_per_second = 1000;
            value.horizon = 300_000;
            value.trigger_seconds = 300;
            value.markets[0].observed_at = birth;
            value.markets[0].deadline = deadline;
            let report = shared_wallet_schedule(&value).unwrap();
            assert_eq!(
                report.admitted, expected,
                "birth={birth}, deadline={deadline}"
            );
            assert_eq!(report.late_windows, 1 - expected);
            // No collateral is locked before the exact 300000ms polling tick.
            assert_eq!(report.idle_micro_timestamp_units, 90_000_000);
        }
    }
    #[test]
    fn timestamp_scale_is_closed_and_invalid_scale_has_fixed_error() {
        for scale in [0, 2, 999, 1001, u64::MAX] {
            let mut value = input(vec![market("a", 0, None)]);
            value.timestamp_units_per_second = scale;
            assert_eq!(
                shared_wallet_schedule(&value).unwrap_err(),
                "outside shared schedule bounds"
            );
        }
    }
    #[test]
    fn millisecond_checked_timestamp_overflow_has_fixed_errors() {
        let mut value = input(vec![market("a", 0, None)]);
        value.timestamp_units_per_second = 1000;
        value.horizon = u64::MAX;
        value.markets[0].observed_at = u64::MAX - 59_999;
        value.markets[0].deadline = u64::MAX;
        assert_eq!(shared_wallet_schedule(&value).unwrap_err(), "TTL overflow");
        value.trigger_seconds = 300;
        value.markets[0].observed_at = u64::MAX - 1;
        assert_eq!(
            shared_wallet_schedule(&value).unwrap_err(),
            "trigger time overflow"
        );
    }
    #[test]
    fn shared_wallet_budget_is_not_multiplied_by_templates() {
        let report =
            shared_wallet_schedule(&input(vec![market("a", 0, None), market("b", 1, None)]))
                .unwrap();
        assert_eq!(report.admitted, 1);
        assert_eq!(report.budget_rejections, 1);
        assert_eq!(report.unsettled, 1);
        assert_eq!(report.wallets[0].locked_micro, 100);
        assert_eq!(report.wallets[0].available_micro, 0);
    }
    #[test]
    fn only_terminal_witness_releases_collateral_and_payoff_is_exact() {
        let report = shared_wallet_schedule(&input(vec![
            market("a", 0, Some(10)),
            market("b", 10, None),
        ]))
        .unwrap();
        // Fee consumes two micro, so the next full-budget buy cannot be funded.
        assert_eq!(report.admitted, 1);
        assert_eq!(report.wallets[0].available_micro, 98);
        assert_eq!(report.wallets[0].received_micro, 98);
        assert_eq!(report.wallets[0].locked_micro, 0);
        assert_eq!(report.wallets[0].payoff_micro, -2);
        assert_eq!(report.external_micro, 2);
    }
    #[test]
    fn trigger_ttl_duplicates_and_concurrent_markets_are_causal() {
        let mut a = market("a", 1, None);
        a.history.buys[0].gross_micro = 40;
        let mut b = market("b", 2, None);
        b.history.buys[0].wallet = 1;
        let mut duplicate = market("c", 3, None);
        duplicate.question = "a".into();
        let event =
            shared_wallet_schedule(&input(vec![a.clone(), b.clone(), duplicate.clone()])).unwrap();
        assert_eq!(event.duplicates, 1);
        assert_eq!(event.max_concurrent_open, 2);
        let mut timed = input(vec![a, b, duplicate]);
        timed.trigger_seconds = 300;
        assert_eq!(shared_wallet_schedule(&timed).unwrap().late_windows, 3);
        timed.ttl_seconds = 300;
        assert_eq!(shared_wallet_schedule(&timed).unwrap().admitted, 2);
    }
    #[test]
    fn invalid_times_ids_budget_and_policy_are_rejected() {
        let mut value = input(vec![market("a", 0, Some(10))]);
        value.markets.push(value.markets[0].clone());
        assert!(shared_wallet_schedule(&value).is_err());
        value.markets.pop();
        value.markets[0].terminal.as_mut().unwrap().at = 0;
        assert!(shared_wallet_schedule(&value).is_err());
        value.markets[0].terminal.as_mut().unwrap().at = 10;
        value.ttl_seconds = 61;
        assert!(shared_wallet_schedule(&value).is_err());
        value.ttl_seconds = 60;
        value.wallet_budget_micro = 0;
        assert!(shared_wallet_schedule(&value).is_err());
    }
    #[test]
    fn zero_winner_void_refunds_gross_and_reuses_only_returned_money() {
        let mut first = market("a", 0, Some(10));
        first.terminal.as_mut().unwrap().winning_outcome = 1;
        first.history.buys[0].valid_referrer = true;
        let report = shared_wallet_schedule(&input(vec![first, market("b", 10, None)])).unwrap();
        assert_eq!(report.admitted, 2);
        assert_eq!(report.wallets[0].received_micro, 100);
        assert_eq!(report.wallets[0].spent_micro, 200);
        assert_eq!(report.wallets[0].locked_micro, 100);
        assert_eq!(report.wallets[0].payoff_micro, 0);
        assert_eq!(report.external_micro, 0);
    }
    #[test]
    fn terminal_does_not_replenish_the_same_semantic_question() {
        let mut duplicate = market("b", 20, None);
        duplicate.question = "a".into();
        duplicate.history.buys[0].gross_micro = 50;
        let report =
            shared_wallet_schedule(&input(vec![market("a", 0, Some(10)), duplicate])).unwrap();
        assert_eq!(report.admitted, 1);
        assert_eq!(report.duplicates, 1);
    }
    #[test]
    fn explicit_false_premise_witness_voids_funded_winner() {
        let mut first = market("a", 0, Some(10));
        first.terminal.as_mut().unwrap().kind = ModelTerminalKind::FalsePremiseVoid;
        first.history.buys[0].valid_referrer = true;
        let report = shared_wallet_schedule(&input(vec![first, market("b", 10, None)])).unwrap();
        assert_eq!(report.admitted, 2);
        assert_eq!(report.wallets[0].received_micro, 100);
        assert_eq!(report.external_micro, 0);
    }
    #[test]
    fn all_nine_trigger_ttl_policies_use_the_same_causal_inputs() {
        for trigger_seconds in [0, 300, 900] {
            for ttl_seconds in [60, 120, 300] {
                let mut value = input(vec![market("a", 250, None)]);
                value.trigger_seconds = trigger_seconds;
                value.ttl_seconds = ttl_seconds;
                let report = shared_wallet_schedule(&value).unwrap();
                assert_eq!(report.admitted, usize::from(trigger_seconds != 900));
                assert_eq!(report.late_windows, usize::from(trigger_seconds == 900));
                assert_eq!(report.candidates, 1);
            }
        }
    }
    #[test]
    fn invalid_overlap_budget_and_overflow_are_rejected() {
        let mut value = input(vec![market("a", 0, None)]);
        let duplicate = value.markets[0].history.buys[0].clone();
        value.markets[0].history.buys.push(duplicate);
        assert!(shared_wallet_schedule(&value).is_err());
        value.markets[0].history.buys.pop();
        value.markets[0].history.wallet_budget_micro = 101;
        assert!(shared_wallet_schedule(&value).is_err());
        value.markets[0].history.wallet_budget_micro = 100;
        value.horizon = u64::MAX;
        value.markets[0].observed_at = u64::MAX - 1;
        value.markets[0].deadline = u64::MAX;
        assert!(shared_wallet_schedule(&value).is_err());
    }
    #[test]
    fn reports_use_exact_unsigned_decimal_strings_and_are_deterministic() {
        let value = input(vec![market("a", 0, None)]);
        let report = shared_wallet_schedule(&value).unwrap();
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["wallets"][0]["locked_micro"], "100");
        assert_eq!(
            serde_json::to_vec(&report).unwrap(),
            serde_json::to_vec(&shared_wallet_schedule(&value).unwrap()).unwrap()
        );
    }
}
