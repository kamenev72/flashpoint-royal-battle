//! FP-064 step 4: the keeper indexer decodes the rule-1 events, admits the new
//! instructions in strict classification and replays rule-1 money exactly.
use anchor_lang::{
    prelude::Pubkey, AccountDeserialize, AccountSerialize, AnchorSerialize, Discriminator,
    InstructionData,
};
use flashpoint_keeper::bonus::cli::market_rows;
use flashpoint_keeper::indexer::{
    accounting::*,
    codec::{decode_event, EventKind},
    outcome::{classify_receipt, TransactionOutcome, ValidationMode},
    store::{CanonicalReceipt, IndexSnapshot, StoredReceipt},
};
use flashpoint_keeper::store::digest_bytes;
use market_client::{
    bonus::{self, BuyRecord, ClaimProgress, Frozen, PassProgress, Scalars},
    events::*,
    instruction, state,
};
use serde_json::{json, Value};

const T0: i64 = 1_800_000_000;

fn key(n: u8) -> Pubkey {
    Pubkey::new_from_array([n; 32])
}

fn wallet(index: u8) -> Pubkey {
    key(20 + index)
}

fn frame<T: AnchorSerialize + Discriminator>(event: &T) -> Vec<u8> {
    let mut wire = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
    wire.extend(T::DISCRIMINATOR);
    event.serialize(&mut wire).unwrap();
    wire
}

/// One finalized receipt whose single outer program instruction carries
/// `outer` and whose self-CPI emits `event`.
fn push<T: AnchorSerialize + Discriminator>(
    s: &mut IndexSnapshot,
    event: T,
    outer: &[u8],
    slot: u64,
) {
    let program = market_client::ID;
    let auth = Pubkey::find_program_address(&[b"__event_authority"], &program).0;
    let wire = frame(&event);
    let sig = [(s.canonical_receipts.len() + 1) as u8; 64];
    let enc = |b: &[u8]| bs58::encode(b).into_string();
    let raw = json!({"version":"legacy","slot":slot,"blockTime":slot as i64,"transaction":{"signatures":[enc(&sig)],"message":{"header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":2},"accountKeys":[enc(key(3).as_ref()),enc(program.as_ref()),enc(auth.as_ref())],"recentBlockhash":enc(&[4;32]),"instructions":[{"programIdIndex":1,"accounts":[2],"data":enc(outer)}]}},"meta":{"err":null,"innerInstructions":[{"index":0,"instructions":[{"programIdIndex":1,"accounts":[2],"data":enc(&wire),"stackHeight":2}]}]}});
    let digest = digest_bytes(&serde_json::to_vec(&raw).unwrap());
    s.canonical_receipts.push(CanonicalReceipt {
        context: StoredReceipt {
            genesis: [8; 32],
            program: program.to_bytes(),
            signature: sig.to_vec(),
            slot,
            block_hash: [9; 32],
            context_slot: slot,
            finalized: true,
            raw,
            raw_digest: digest,
            block_ordinal: s.canonical_receipts.len() as u32,
        },
    });
    s.watermark = s.watermark.max(slot);
}

fn account<T: AccountSerialize>(key: Pubkey, a: &T) -> Value {
    let mut b = Vec::new();
    a.try_serialize(&mut b).unwrap();
    json!({"pubkey":key.to_bytes(),"owner":market_client::ID.to_bytes(),"data":b,"executable":false,"lamports":"1","rent_epoch":"0","space":b.len().to_string()})
}

/// Census and coverage for the replayed state, so only market reasons remain.
fn complete(s: &mut IndexSnapshot) {
    s.census.clear();
    s.coverage.clear();
    let p = project_accounting(s).unwrap();
    let (config, bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID);
    let (vault, vb) =
        Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &market_client::ID);
    let mut rows = vec![account(
        config,
        &state::Config {
            version: 1,
            bump,
            seq: 1,
            usdc_mint: key(7),
            referral_vault: vault,
            referral_vault_bump: vb,
            ..Default::default()
        },
    )];
    for (mk, a) in &p.markets {
        let mk = Pubkey::new_from_array(*mk);
        let bump =
            Pubkey::find_program_address(&[state::seeds::MARKET, &a.market_id], &market_client::ID)
                .1;
        let vb =
            Pubkey::find_program_address(&[state::seeds::VAULT, mk.as_ref()], &market_client::ID).1;
        let mut market = state::Market {
            version: 1,
            bump,
            vault_bump: vb,
            market_id: a.market_id,
            status: a.status,
            epoch: a.epoch,
            lifecycle_seq: a.lifecycle_seq,
            event_seq: a.event_seq,
            k: a.k,
            alpha_q64: state::ALPHA_Q64,
            source_id: a.source_id,
            fixture_id: a.fixture_id,
            template_id: a.template_id,
            template_version: a.template_version,
            question_key: a.question_key,
            birth_ref: a.birth_ref,
            terms_hash: a.terms_hash,
            ..Default::default()
        };
        for (o, b) in market.outcomes.iter_mut().zip(a.outcomes) {
            o.r = b.r.try_into().unwrap();
            o.s = b.s;
            o.p = b.p;
        }
        rows.push(account(mk, &market));
    }
    s.census = serde_json::to_vec(&json!({"context_slot":s.watermark.to_string(),"usdc_mint":key(7).to_bytes(),"accounts":rows})).unwrap();
    s.coverage = serde_json::to_vec(
        &json!({"complete":true,"origin_admitted":true,"as_of":s.watermark.to_string()}),
    )
    .unwrap();
}

/// A market built event by event with exact curve math and controlled clocks.
struct Script {
    s: IndexSnapshot,
    market: Pubkey,
    seq: u64,
    slot: u64,
    epoch: u32,
    reserve: u64,
    own: [u64; 2],
    supply: [u128; 2],
    price: [u128; 2],
    /// (authority, record) per buy, with `since` taken from the script clock.
    buys: Vec<(Pubkey, BuyRecord)>,
    /// Referral cashback accrued per wallet index.
    cashback: [u64; 16],
    /// Buys (by order) made with a referrer.
    referred: Vec<usize>,
}

impl Script {
    fn new() -> Self {
        let mut s = IndexSnapshot::default();
        let subject = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID).0;
        push(
            &mut s,
            ConfigChanged {
                envelope: GlobalEnvelope {
                    schema_version: 1,
                    subject,
                    subject_seq: 1,
                    slot: 1,
                    unix_ts: 0,
                },
            },
            &instruction::InitConfig::DISCRIMINATOR,
            1,
        );
        let market_id = market_client::market_id(1, 64, 1, 1, &[5; 32], &[6; 32]);
        let market =
            Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &market_client::ID).0;
        let mut script = Self {
            s,
            market,
            seq: 0,
            slot: 1,
            epoch: 0,
            reserve: 0,
            own: [0; 2],
            supply: [0; 2],
            price: [state::P0_Q64; 2],
            buys: Vec::new(),
            cashback: [0; 16],
            referred: Vec::new(),
        };
        let envelope = script.envelope(T0 - 60);
        script.emit(
            MarketCreated {
                envelope,
                market_id,
                source_id: 1,
                fixture_id: 64,
                k: 2,
                template_id: 1,
                template_version: 1,
                question_key: [5; 32],
                birth_ref: [6; 32],
                terms_hash: [8; 32],
                admission_deadline_slot: 0,
            },
            &instruction::CreateMarket::DISCRIMINATOR,
        );
        script
    }

    fn envelope(&mut self, unix_ts: i64) -> MarketEnvelope {
        self.seq += 1;
        self.slot += 1;
        MarketEnvelope {
            schema_version: 1,
            market: self.market,
            event_seq: self.seq,
            slot: self.slot,
            unix_ts,
        }
    }

    fn emit<T: AnchorSerialize + Discriminator>(&mut self, event: T, outer: &[u8]) {
        let slot = self.slot;
        push(&mut self.s, event, outer, slot);
    }

    fn enable(&mut self, at: i64) {
        let envelope = self.envelope(at);
        self.emit(
            LateBonusEnabled {
                envelope,
                rule: bonus::RULE_LATE_BONUS,
            },
            &instruction::EnableLateBonus::DISCRIMINATOR,
        );
    }

    fn buy(&mut self, who: u8, outcome: u8, gross: u64, at: i64, since: u32) {
        let o = usize::from(outcome);
        let (fee, net) = curve_math::fee_ceil(gross);
        let q = curve_math::quote(curve_math::QuoteInput {
            total_micro: self.reserve,
            own_micro: self.own[o],
            supply_q64: self.supply[o],
            price_q64: self.price[o],
            net_micro: net,
            alpha_q64: state::ALPHA_Q64,
        })
        .unwrap();
        self.reserve += net;
        self.own[o] += net;
        self.supply[o] += q.quantity_q64;
        self.price[o] = q.price_q64;
        let referred = self.referred.contains(&self.buys.len());
        let part = if referred {
            curve_math::referral_part(gross)
        } else {
            0
        };
        self.cashback[usize::from(who)] += part;
        let envelope = self.envelope(at);
        self.emit(
            Bought {
                envelope,
                authority: wallet(who),
                outcome,
                gross,
                fee,
                net,
                shares: q.quantity_q64,
                cashback: part,
                referrer: referred.then_some(key(60)),
                referral_amount: part,
                epoch: self.epoch,
                client_intent_id: [0; 16],
                post_r: self.reserve,
                post_s: self.supply[o],
                post_p: q.price_q64,
            },
            &instruction::Buy::DISCRIMINATOR,
        );
        self.buys.push((
            wallet(who),
            BuyRecord {
                outcome,
                since,
                shares: q.quantity_q64,
                gross,
            },
        ));
    }

    fn pause(&mut self, at: i64) {
        let envelope = self.envelope(at);
        self.emit(Paused { envelope }, &instruction::Pause::DISCRIMINATOR);
    }

    fn resume(&mut self, at: i64) {
        self.epoch += 1;
        let envelope = self.envelope(at);
        let new_epoch = self.epoch;
        self.emit(
            Resumed {
                envelope,
                new_epoch,
            },
            &instruction::Resume::DISCRIMINATOR,
        );
    }

    fn resolve(&mut self, outcome: u8, at: i64) {
        let envelope = self.envelope(at);
        let (r_final, s_winner) = (self.reserve, self.supply[usize::from(outcome)]);
        self.emit(
            Resolved {
                envelope,
                outcome,
                r_final,
                s_winner,
                resolution_ref: [1; 32],
            },
            &instruction::Resolve::DISCRIMINATOR,
        );
    }

    fn void(&mut self, at: i64) {
        let envelope = self.envelope(at);
        self.emit(
            Voided {
                envelope,
                reason: 2,
                resolution_ref: [1; 32],
            },
            &instruction::Void::DISCRIMINATOR,
        );
    }

    fn batch(&mut self, lam: u128, count: u64, scalars: Option<Scalars>, at: i64) {
        let envelope = self.envelope(at);
        let stored = scalars.unwrap_or_default();
        self.emit(
            BonusBatchApplied {
                envelope,
                pass: key(40),
                cranker: key(41),
                lam,
                count,
                finalized: scalars.is_some(),
                tau: stored.tau,
                k: stored.k,
            },
            &instruction::BonusBatch::DISCRIMINATOR,
        );
    }

    fn fallback(&mut self, at: i64) {
        let envelope = self.envelope(at);
        self.emit(
            BonusFallback { envelope },
            &instruction::BonusFallback::DISCRIMINATOR,
        );
    }

    fn settle(&mut self, who: u8, winnings: u64, at: i64) {
        let envelope = self.envelope(at);
        self.emit(
            Settled {
                envelope,
                kind: if winnings > 0 {
                    SettlementKind::Win
                } else {
                    SettlementKind::CashbackOnly
                },
                authority: wallet(who),
                destination: key(50 + who),
                winnings,
                cashback: self.cashback[usize::from(who)],
                refund: 0,
            },
            &instruction::SettleBonus::DISCRIMINATOR,
        );
    }

    fn feed_cursor(&mut self, who: u8, count: u32, at: i64) {
        let envelope = self.envelope(at);
        self.emit(
            ClaimCursorFed {
                envelope,
                cursor: key(70 + who),
                authority: wallet(who),
                count,
            },
            &instruction::FeedClaimCursor::DISCRIMINATOR,
        );
    }

    fn close_cursor(&mut self, who: u8, at: i64) {
        let envelope = self.envelope(at);
        self.emit(
            ClaimCursorClosed {
                envelope,
                cursor: key(70 + who),
                authority: wallet(who),
            },
            &instruction::CloseClaimCursor::DISCRIMINATOR,
        );
    }

    fn close_pass(&mut self, at: i64) {
        let envelope = self.envelope(at);
        self.emit(
            BonusPassClosed {
                envelope,
                pass: key(40),
                cranker: key(41),
            },
            &instruction::CloseBonusPass::DISCRIMINATOR,
        );
    }

    fn records(&self) -> Vec<BuyRecord> {
        self.buys.iter().map(|(_, record)| *record).collect()
    }

    fn own(&self, who: u8) -> Vec<BuyRecord> {
        self.buys
            .iter()
            .filter(|(authority, _)| *authority == wallet(who))
            .map(|(_, record)| *record)
            .collect()
    }

    fn frozen(&self, outcome: u8) -> Frozen {
        Frozen {
            winning_outcome: outcome,
            r_final: self.reserve,
            s_winner: self.supply[usize::from(outcome)],
            answer_since: OPEN_AT_LAST_PAUSE,
        }
    }

    fn project(&self) -> Result<AccountingProjection, AccountingError> {
        project_accounting(&self.s)
    }
}

// The program's late_bonus scenario: (wallet, outcome, gross, seconds after
// enable, expected open seconds). A VAR pause runs 400..700 before buy 4.
const PLAN: [(u8, u8, u64, i64, u32); 9] = [
    (0, 1, 1_000_000, 10, 10),
    (1, 0, 1_500_000, 60, 60),
    (2, 1, 1_000_000, 200, 200),
    (0, 0, 900_000, 300, 300),
    (1, 1, 1_000_000, 800, 500),
    (2, 0, 2_000_000, 1_000, 700),
    (1, 1, 900_000, 1_300, 1_000),
    (0, 1, 1_000_000, 1_450, 1_150),
    (2, 1, 1_200_000, 1_490, 1_190),
];
/// Open seconds at the final pause: 400 before the VAR pause, 800 after it.
const OPEN_AT_LAST_PAUSE: u32 = 1_200;
const RESOLVED_AT: i64 = T0 + 1_600;

/// Enabled, nine buys, final pause and resolved for outcome 1.
fn resolved() -> Script {
    scenario(&[], false)
}

/// `resolved`, with the given PLAN buys referred and, if `loser`, a fourth
/// wallet buying only the losing outcome before the final pause.
fn scenario(referred: &[usize], loser: bool) -> Script {
    let mut script = Script::new();
    script.referred = referred.to_vec();
    // The program enables only a paused market; the resume opens it at T0.
    script.pause(T0);
    script.enable(T0);
    script.resume(T0);
    for (index, &(who, outcome, gross, at, since)) in PLAN.iter().enumerate() {
        if index == 4 {
            script.pause(T0 + 400);
            script.resume(T0 + 700);
        }
        script.buy(who, outcome, gross, T0 + at, since);
    }
    if loser {
        script.buy(3, 0, 700_000, T0 + 1_495, 1_195);
    }
    script.pause(T0 + 1_500);
    script.resolve(1, RESOLVED_AT);
    script
}

/// The pass the keeper would crank: its level and the stored scalars.
fn pass(script: &Script) -> (u128, Scalars) {
    let records = script.records();
    let frozen = script.frozen(1);
    let lam = bonus::find_lam(&records, &frozen).unwrap();
    let count = records.len() as u64;
    let mut progress = PassProgress::new(lam);
    progress.feed(&records, &frozen, count).unwrap();
    let chain = records.iter().fold(bonus::EMPTY_CHAIN, |chain, record| {
        bonus::chain_step(&chain, record)
    });
    (lam, progress.finish(&chain, count).unwrap())
}

fn records_claim(script: &Script, who: u8, scalars: &Scalars) -> u64 {
    let own = script.own(who);
    let frozen = script.frozen(1);
    let count = u32::try_from(own.len()).unwrap();
    let mut progress = ClaimProgress::default();
    progress.feed(&own, &frozen, scalars, count).unwrap();
    let chain = own.iter().fold(bonus::EMPTY_CHAIN, |chain, record| {
        bonus::chain_step(&chain, record)
    });
    let shares = own
        .iter()
        .filter(|r| r.outcome == 1)
        .map(|r| r.shares)
        .sum();
    progress.finish(&chain, count, shares, &frozen).unwrap()
}

fn status_quo(script: &Script, who: u8) -> u64 {
    let shares = script
        .own(who)
        .iter()
        .filter(|r| r.outcome == 1)
        .map(|r| r.shares)
        .sum();
    curve_math::claim_floor(script.reserve, shares, script.supply[1]).unwrap()
}

fn position(p: &AccountingProjection, script: &Script, who: u8) -> PositionAccounting {
    p.positions[&(script.market.to_bytes(), wallet(who).to_bytes())].clone()
}

fn refused(script: &Script, reason: &'static str) {
    assert_eq!(
        script.project().err(),
        Some(AccountingError::Inconsistent(reason))
    );
}

#[test]
fn rule_one_events_decode_with_their_kind() {
    let envelope = MarketEnvelope {
        schema_version: 1,
        market: key(2),
        event_seq: 9,
        slot: 10,
        unix_ts: T0,
    };
    let frames = [
        (
            frame(&LateBonusEnabled { envelope, rule: 1 }),
            EventKind::LateBonusEnabled,
        ),
        (
            frame(&BonusBatchApplied {
                envelope,
                pass: key(3),
                cranker: key(4),
                lam: u128::MAX,
                count: u64::MAX,
                finalized: true,
                tau: 7,
                k: 8,
            }),
            EventKind::BonusBatchApplied,
        ),
        (
            frame(&BonusPassClosed {
                envelope,
                pass: key(3),
                cranker: key(4),
            }),
            EventKind::BonusPassClosed,
        ),
        (frame(&BonusFallback { envelope }), EventKind::BonusFallback),
        (
            frame(&ClaimCursorFed {
                envelope,
                cursor: key(5),
                authority: key(6),
                count: u32::MAX,
            }),
            EventKind::ClaimCursorFed,
        ),
        (
            frame(&ClaimCursorClosed {
                envelope,
                cursor: key(5),
                authority: key(6),
            }),
            EventKind::ClaimCursorClosed,
        ),
    ];
    for (wire, kind) in frames {
        let decoded = decode_event(&wire).unwrap();
        assert_eq!(decoded.kind, kind);
        assert_eq!(
            decoded.envelope,
            flashpoint_keeper::indexer::codec::EventEnvelope::Market {
                market: key(2).to_bytes(),
                event_seq: 9,
                slot: 10,
                unix_ts: T0,
            }
        );
        let mut trailing = wire.clone();
        trailing.push(0);
        assert!(decode_event(&trailing).is_err());
    }
}

/// Each new instruction is canonical in strict classification with exactly
/// its own event; a foreign event under it is incomplete evidence.
#[test]
fn strict_classification_maps_each_rule_one_instruction_to_its_event() {
    let envelope = MarketEnvelope {
        schema_version: 1,
        market: key(2),
        event_seq: 2,
        slot: 5,
        unix_ts: T0,
    };
    let settled = move || Settled {
        envelope,
        kind: SettlementKind::Win,
        authority: key(6),
        destination: key(7),
        winnings: 1,
        cashback: 0,
        refund: 0,
    };
    let record = BuyRecord {
        outcome: 1,
        since: 10,
        shares: 1,
        gross: 1,
    };
    let cases: Vec<(Vec<u8>, Box<dyn Fn(&mut IndexSnapshot, &[u8])>)> = vec![
        (
            instruction::EnableLateBonus {}.data(),
            Box::new(move |s, outer| push(s, LateBonusEnabled { envelope, rule: 1 }, outer, 5)),
        ),
        (
            instruction::BonusBatch {
                lam: 3,
                expected_count: 0,
                records: vec![record],
            }
            .data(),
            Box::new(move |s, outer| {
                push(
                    s,
                    BonusBatchApplied {
                        envelope,
                        pass: key(3),
                        cranker: key(4),
                        lam: 3,
                        count: 1,
                        finalized: false,
                        tau: 0,
                        k: 0,
                    },
                    outer,
                    5,
                )
            }),
        ),
        (
            instruction::CloseBonusPass {}.data(),
            Box::new(move |s, outer| {
                push(
                    s,
                    BonusPassClosed {
                        envelope,
                        pass: key(3),
                        cranker: key(4),
                    },
                    outer,
                    5,
                )
            }),
        ),
        (
            instruction::BonusFallback {}.data(),
            Box::new(move |s, outer| push(s, BonusFallback { envelope }, outer, 5)),
        ),
        (
            instruction::FeedClaimCursor {
                expected_count: 0,
                records: vec![record],
            }
            .data(),
            Box::new(move |s, outer| {
                push(
                    s,
                    ClaimCursorFed {
                        envelope,
                        cursor: key(5),
                        authority: key(6),
                        count: 1,
                    },
                    outer,
                    5,
                )
            }),
        ),
        (
            instruction::CloseClaimCursor {}.data(),
            Box::new(move |s, outer| {
                push(
                    s,
                    ClaimCursorClosed {
                        envelope,
                        cursor: key(5),
                        authority: key(6),
                    },
                    outer,
                    5,
                )
            }),
        ),
        (
            instruction::SettleBonus {
                records: vec![record],
            }
            .data(),
            Box::new(move |s, outer| push(s, settled(), outer, 5)),
        ),
        (
            instruction::SettleBonusValve {}.data(),
            Box::new(move |s, outer| push(s, settled(), outer, 5)),
        ),
    ];
    let outcome = |s: &IndexSnapshot| {
        let input = s
            .canonical_receipts
            .last()
            .unwrap()
            .context
            .input()
            .unwrap();
        classify_receipt(&input.raw, &input.context, ValidationMode::StrictFlashpoint)
            .unwrap()
            .outcome
    };
    for (outer, emit) in &cases {
        let mut s = IndexSnapshot::default();
        emit(&mut s, outer);
        assert!(
            matches!(
                outcome(&s),
                TransactionOutcome::SucceededEvents { event_count: 1, .. }
            ),
            "{:?}",
            outcome(&s)
        );
        // inventory: negative
        let mut wrong = IndexSnapshot::default();
        push(&mut wrong, Paused { envelope }, outer, 5);
        assert!(matches!(outcome(&wrong), TransactionOutcome::Incomplete(_)));
    }
}

#[test]
fn rule_one_cycle_replays_the_clock_and_pays_the_records_claims() {
    let mut script = resolved();
    // Before a pass the claims are open: the market alone says so.
    complete(&mut script.s);
    let pending = script.project().unwrap();
    assert!(
        pending.availability.is_available(),
        "{:?}",
        pending.availability
    );
    assert_eq!(
        pending.markets[&script.market.to_bytes()].availability,
        Availability::Unavailable(vec![UnavailableReason::BonusPending])
    );
    assert_eq!(position(&pending, &script, 0).profit, None);

    let (lam, scalars) = pass(&script);
    // Taxed, and the 1x floor is paid in full.
    assert!(scalars.tau > 0 && scalars.k == bonus::ONE, "{scalars:?}");
    script.batch(lam, 4, None, RESOLVED_AT + 10);
    script.batch(lam, 9, Some(scalars), RESOLVED_AT + 11);
    complete(&mut script.s);
    let p = script.project().unwrap();
    assert!(p.markets[&script.market.to_bytes()]
        .availability
        .is_available());
    let claims: Vec<u64> = (0..3)
        .map(|who| records_claim(&script, who, &scalars))
        .collect();
    // The transfer exists: some wallet is paid other than the status quo.
    assert!((0..3).any(|who| claims[usize::from(who)] != status_quo(&script, who)));
    assert!(claims.iter().sum::<u64>() <= script.reserve);
    for who in 0..3 {
        let pos = position(&p, &script, who);
        assert_eq!(pos.winnings, u128::from(claims[usize::from(who)]));
        assert_eq!(pos.claimable, pos.winnings);
        assert!(pos.profit.is_some());
    }

    for who in 0..3 {
        script.settle(who, claims[usize::from(who)], RESOLVED_AT + 20);
    }
    complete(&mut script.s);
    let p = script.project().unwrap();
    let market = &p.markets[&script.market.to_bytes()];
    assert_eq!(market.paid_winnings, u128::from(claims.iter().sum::<u64>()));
    for who in 0..3 {
        let pos = position(&p, &script, who);
        assert!(pos.delivered);
        assert_eq!(pos.winnings, u128::from(claims[usize::from(who)]));
        assert_eq!(pos.claimable, 0);
    }
}

/// The crank reads its records from this same replay, buyer by buyer.
#[test]
fn the_crank_reads_the_replayed_records_with_their_buyers() {
    let script = resolved();
    let rows = late_bonus_records(&script.s, script.market.to_bytes()).unwrap();
    let expected: Vec<([u8; 32], BuyRecord)> = script
        .buys
        .iter()
        .map(|(authority, record)| (authority.to_bytes(), *record))
        .collect();
    assert_eq!(rows, expected);
    // inventory: negative
    assert!(late_bonus_records(&script.s, key(99).to_bytes()).is_err());
    let mut plain = Script::new();
    plain.buy(0, 1, 1_000_000, T0 + 10, 0);
    assert!(late_bonus_records(&plain.s, plain.market.to_bytes()).is_err());
    // The crank command looks the rows up by market id, through the market
    // account the program derives from it.
    let market_id = market_client::market_id(1, 64, 1, 1, &[5; 32], &[6; 32]);
    assert_eq!(market_rows(&script.s, &market_id).unwrap(), expected);
    assert!(market_rows(&script.s, &script.market.to_bytes()).is_err());
}

/// The records claim, so wrong `since` values would change it: a clock that
/// counted the VAR pause would move wallet 1's 500 s buy to 800 s.
#[test]
fn the_replayed_clock_is_the_one_the_claims_use() {
    let script = resolved();
    let since: Vec<u32> = script.buys.iter().map(|(_, r)| r.since).collect();
    assert_eq!(since, [10, 60, 200, 300, 500, 700, 1_000, 1_150, 1_190]);
    let (lam, scalars) = pass(&script);
    let mut shifted = resolved();
    shifted.buys[4].1.since = 800;
    // A pass computed from the wrong clock is refused by the replay.
    let (wrong_lam, wrong) = pass(&shifted);
    assert_ne!((wrong_lam, wrong), (lam, scalars));
    let mut script = script;
    script.batch(wrong_lam, 9, Some(wrong), RESOLVED_AT + 10);
    assert!(script.project().is_err());
}

// inventory: negative
#[test]
fn rule_one_settlements_outside_the_program_rules_are_refused() {
    // Winning shares cannot settle before the pass or the fallback.
    let mut early = resolved();
    early.settle(0, status_quo(&early, 0), RESOLVED_AT + 5);
    refused(&early, "bonus claim before final");

    let (lam, scalars) = pass(&resolved());
    let mut finished = resolved();
    finished.batch(lam, 9, Some(scalars), RESOLVED_AT + 10);
    let claim = records_claim(&finished, 0, &scalars);
    let valve = bonus::valve_winnings(
        finished
            .own(0)
            .iter()
            .filter(|r| r.outcome == 1)
            .map(|r| r.shares)
            .sum(),
        u32::try_from(finished.own(0).len()).unwrap(),
        &finished.frozen(1),
        scalars.tau,
    )
    .unwrap();
    assert!(valve < claim);

    // The status-quo amount is not a rule-1 claim.
    let mut wrong = resolved();
    wrong.batch(lam, 9, Some(scalars), RESOLVED_AT + 10);
    assert_ne!(status_quo(&wrong, 0), claim);
    wrong.settle(0, status_quo(&wrong, 0), RESOLVED_AT + 20);
    refused(&wrong, "bonus claim amount");

    // The valve amount only after VALVE_SECS.
    let mut soon = resolved();
    soon.batch(lam, 9, Some(scalars), RESOLVED_AT + 10);
    soon.settle(0, valve, RESOLVED_AT + bonus::VALVE_SECS - 1);
    refused(&soon, "bonus claim amount");
    let mut late = resolved();
    late.batch(lam, 9, Some(scalars), RESOLVED_AT + 10);
    late.settle(0, valve, RESOLVED_AT + bonus::VALVE_SECS);
    let p = late.project().unwrap();
    let pos = position(&p, &late, 0);
    assert!(pos.delivered);
    assert_eq!(pos.winnings, u128::from(valve));
}

// inventory: negative
#[test]
fn rule_one_pass_and_lifecycle_events_are_checked() {
    let (lam, scalars) = pass(&resolved());
    // A finished batch whose scalars the replay cannot reproduce.
    let mut tau = resolved();
    tau.batch(
        lam,
        9,
        Some(Scalars {
            tau: scalars.tau + 1,
            ..scalars
        }),
        RESOLVED_AT + 10,
    );
    refused(&tau, "bonus scalars");
    let mut k = resolved();
    k.batch(
        lam,
        9,
        Some(Scalars {
            k: scalars.k - 1,
            ..scalars
        }),
        RESOLVED_AT + 10,
    );
    refused(&k, "bonus scalars");
    // A partial batch carries no scalars.
    let mut early = resolved();
    let envelope = early.envelope(RESOLVED_AT + 10);
    early.emit(
        BonusBatchApplied {
            envelope,
            pass: key(40),
            cranker: key(41),
            lam,
            count: 4,
            finalized: false,
            tau: 1,
            k: 0,
        },
        &instruction::BonusBatch::DISCRIMINATOR,
    );
    refused(&early, "bonus batch scalars");
    // A level above the cap, or a finished flag on a partial count.
    let mut cap = resolved();
    cap.batch(bonus::CAP_Q + 1, 4, None, RESOLVED_AT + 10);
    refused(&cap, "bonus batch lifecycle");
    let mut partial = resolved();
    partial.batch(lam, 4, Some(scalars), RESOLVED_AT + 10);
    refused(&partial, "bonus batch lifecycle");
    // A second finish after the pass fixed the scalars.
    let mut twice = resolved();
    twice.batch(lam, 9, Some(scalars), RESOLVED_AT + 10);
    twice.fallback(RESOLVED_AT + bonus::FALLBACK_SECS);
    refused(&twice, "bonus fallback lifecycle");
    let mut again = resolved();
    again.batch(lam, 9, Some(scalars), RESOLVED_AT + 10);
    again.batch(lam, 9, Some(scalars), RESOLVED_AT + 11);
    refused(&again, "bonus batch lifecycle");
    // The fallback waits FALLBACK_SECS.
    let mut soon = resolved();
    soon.fallback(RESOLVED_AT + bonus::FALLBACK_SECS - 1);
    refused(&soon, "bonus fallback lifecycle");
    // A batch on a status-quo market.
    let mut plain = Script::new();
    plain.buy(0, 1, 1_000_000, T0, 0);
    plain.pause(T0 + 10);
    plain.resolve(1, T0 + 20);
    plain.batch(lam, 1, None, T0 + 30);
    refused(&plain, "bonus batch rule");
    // Enabling an open market, even without buys.
    let mut open = Script::new();
    open.enable(T0);
    refused(&open, "bonus enable lifecycle");
    // Enabling after a buy.
    let mut late = Script::new();
    late.buy(0, 1, 1_000_000, T0, 0);
    late.pause(T0 + 1);
    late.enable(T0 + 1);
    refused(&late, "bonus enable lifecycle");
    // Enabling twice.
    let mut double = Script::new();
    double.pause(T0);
    double.enable(T0);
    double.enable(T0 + 1);
    refused(&double, "bonus enable lifecycle");
    // A pass close on a status-quo market.
    let mut close = Script::new();
    close.buy(0, 1, 1_000_000, T0, 0);
    close.pause(T0 + 10);
    close.resolve(1, T0 + 20);
    close.close_pass(T0 + 30);
    refused(&close, "bonus close lifecycle");
}

#[test]
fn rule_one_fallback_pays_the_status_quo_claims() {
    let mut script = resolved();
    script.fallback(RESOLVED_AT + bonus::FALLBACK_SECS);
    complete(&mut script.s);
    let p = script.project().unwrap();
    // The fallback fixes the claims, so the market is no longer pending.
    assert!(p.markets[&script.market.to_bytes()]
        .availability
        .is_available());
    for who in 0..3 {
        assert_eq!(
            position(&p, &script, who).winnings,
            u128::from(status_quo(&script, who))
        );
    }
    script.settle(
        2,
        status_quo(&script, 2),
        RESOLVED_AT + bonus::FALLBACK_SECS + 1,
    );
    complete(&mut script.s);
    assert!(position(&script.project().unwrap(), &script, 2).delivered);
}

// inventory: negative
#[test]
fn a_claim_cursor_is_checked_against_its_position() {
    let (lam, scalars) = pass(&resolved());
    let finished = || {
        let mut script = resolved();
        script.batch(lam, 9, Some(scalars), RESOLVED_AT + 10);
        script
    };
    // An opened position without buys may feed only an empty cursor.
    let mut empty = finished();
    empty.feed_cursor(9, 0, RESOLVED_AT + 20);
    empty.close_cursor(9, RESOLVED_AT + 21);
    empty.close_pass(RESOLVED_AT + 22);
    empty.project().unwrap();
    let mut phantom = finished();
    phantom.feed_cursor(9, 1, RESOLVED_AT + 20);
    refused(&phantom, "claim cursor lifecycle");
    // Wallet 0 has three buys.
    let mut fed = finished();
    fed.feed_cursor(0, 3, RESOLVED_AT + 20);
    fed.settle(0, records_claim(&fed, 0, &scalars), RESOLVED_AT + 21);
    fed.close_cursor(0, RESOLVED_AT + 22);
    assert!(position(&fed.project().unwrap(), &fed, 0).delivered);
    let mut over = finished();
    over.feed_cursor(0, 4, RESOLVED_AT + 20);
    refused(&over, "claim cursor lifecycle");
    let mut settled = finished();
    settled.settle(0, records_claim(&settled, 0, &scalars), RESOLVED_AT + 20);
    settled.feed_cursor(0, 1, RESOLVED_AT + 21);
    refused(&settled, "claim cursor lifecycle");
    // No cursor before the pass or the fallback.
    let mut early = resolved();
    early.feed_cursor(0, 1, RESOLVED_AT + 20);
    refused(&early, "claim cursor lifecycle");
}

/// A delivered rule-1 position keeps its paid winnings; its referral cashback
/// is paid beside them and never counted as winnings.
#[test]
fn delivered_rule_one_winnings_exclude_cashback() {
    let mut script = scenario(&[0, 2], false);
    let (lam, scalars) = pass(&script);
    script.batch(lam, 9, Some(scalars), RESOLVED_AT + 10);
    let claims: Vec<u64> = (0..3)
        .map(|who| records_claim(&script, who, &scalars))
        .collect();
    for who in 0..3 {
        script.settle(who, claims[usize::from(who)], RESOLVED_AT + 20);
    }
    let p = script.project().unwrap();
    for who in 0..3 {
        let pos = position(&p, &script, who);
        let cashback = u128::from(script.cashback[usize::from(who)]);
        assert_eq!(pos.cashback_accrued, cashback);
        assert_eq!(pos.winnings, u128::from(claims[usize::from(who)]));
        assert_eq!(pos.entitlement, pos.winnings + cashback);
        assert_eq!(pos.paid, pos.entitlement);
    }
    assert!(script.cashback[0] > 0 && script.cashback[2] > 0);
}

/// Only winning shares wait for the pass: a position on the losing outcome
/// settles its cashback while the market is still pending.
#[test]
fn a_position_without_winning_shares_settles_before_the_pass() {
    let mut script = scenario(&[9], true);
    assert!(script.cashback[3] > 0);
    script.settle(3, 0, RESOLVED_AT + 5);
    complete(&mut script.s);
    let p = script.project().unwrap();
    let pos = position(&p, &script, 3);
    assert!(pos.delivered);
    assert_eq!(pos.winnings, 0);
    assert_eq!(pos.paid, u128::from(script.cashback[3]));
    assert_eq!(
        p.markets[&script.market.to_bytes()].availability,
        Availability::Unavailable(vec![UnavailableReason::BonusPending])
    );
}

/// Enabling while paused starts the open clock at the resume: the only
/// winning buy is 50 s into open time, so a pass at its level replays.
#[test]
fn enabling_a_paused_market_starts_the_clock_at_resume() {
    let mut script = Script::new();
    script.pause(T0 - 30);
    script.enable(T0 - 20);
    script.resume(T0);
    script.buy(0, 1, 1_000_000, T0 + 50, 50);
    script.buy(1, 0, 3_000_000, T0 + 60, 60);
    script.pause(T0 + 300);
    script.resolve(1, T0 + 400);
    let records = script.records();
    let frozen = Frozen {
        answer_since: 300,
        ..script.frozen(1)
    };
    let lam = bonus::find_lam(&records, &frozen).unwrap();
    let mut progress = PassProgress::new(lam);
    progress.feed(&records, &frozen, 2).unwrap();
    let chain = records.iter().fold(bonus::EMPTY_CHAIN, |chain, record| {
        bonus::chain_step(&chain, record)
    });
    let scalars = progress.finish(&chain, 2).unwrap();
    assert!(scalars.lam > 0, "the buy is eligible: {scalars:?}");
    script.batch(lam, 2, Some(scalars), T0 + 410);
    script.project().unwrap();
    // Counting from the enable instead (70 s) refuses the same level.
    let shifted: Vec<BuyRecord> = records
        .iter()
        .map(|r| BuyRecord {
            since: r.since + 20,
            ..*r
        })
        .collect();
    let mut wrong = PassProgress::new(lam);
    wrong.feed(&shifted, &frozen, 2).unwrap();
    let shifted_chain = shifted.iter().fold(bonus::EMPTY_CHAIN, |chain, record| {
        bonus::chain_step(&chain, record)
    });
    assert!(wrong.finish(&shifted_chain, 2).is_err());
}

#[test]
fn a_pending_bonus_counts_in_wallet_periods_only_when_selected() {
    let mut script = resolved();
    complete(&mut script.s);
    let p = script.project().unwrap();
    let terminal = p.markets[&script.market.to_bytes()]
        .terminal
        .as_ref()
        .and_then(|t| t.block_time)
        .unwrap();
    let wallet0 = wallet(0).to_bytes();
    let pending = Availability::Unavailable(vec![UnavailableReason::BonusPending]);
    let all = p
        .aggregate_wallet(wallet0, AccountingPeriod::AllTime)
        .unwrap();
    assert_eq!(all.availability, pending);
    assert_eq!(all.profit, None);
    let inside = p
        .aggregate_wallet(
            wallet0,
            AccountingPeriod::SevenDays {
                as_of_unix: terminal + 10,
            },
        )
        .unwrap();
    assert_eq!(inside.availability, pending);
    let outside = p
        .aggregate_wallet(
            wallet0,
            AccountingPeriod::SevenDays {
                as_of_unix: terminal + 7 * 86_400 + 1,
            },
        )
        .unwrap();
    assert_eq!(outside.availability, Availability::Available);
    assert_eq!(outside.profit, Some(SignedAmount::ZERO));
}

/// Census rows and vault balances matching the replay, as the program would
/// hold them, with the rule-1 fields in the reserved bytes.
fn conserved(script: &mut Script, final_state: u8, scalars: Scalars) {
    use anchor_lang::solana_program::program_pack::Pack;
    use anchor_spl::token::spl_token::state::{Account, AccountState};
    use flashpoint_keeper::rpc::{AccountSnapshot, RpcAccount};
    complete(&mut script.s);
    let p = script.project().unwrap();
    let mut census: Value = serde_json::from_slice(&script.s.census).unwrap();
    let rows = census["accounts"].as_array_mut().unwrap();
    rows.truncate(1);
    let a = &p.markets[&script.market.to_bytes()];
    let mk = script.market;
    let bump =
        Pubkey::find_program_address(&[state::seeds::MARKET, &a.market_id], &market_client::ID).1;
    let (vk, vb) =
        Pubkey::find_program_address(&[state::seeds::VAULT, mk.as_ref()], &market_client::ID);
    let chain = |records: &[BuyRecord]| {
        records.iter().fold(bonus::EMPTY_CHAIN, |chain, record| {
            bonus::chain_step(&chain, record)
        })
    };
    let u = |value: u128| u64::try_from(value).unwrap();
    let mut market = state::Market {
        version: 1,
        bump,
        vault_bump: vb,
        market_id: a.market_id,
        status: a.status,
        epoch: a.epoch,
        lifecycle_seq: a.lifecycle_seq,
        event_seq: a.event_seq,
        k: a.k,
        alpha_q64: state::ALPHA_Q64,
        reserve_r: u(a.reserve_r),
        fee_locked: u(a.fee_locked),
        total_gross: u(a.total_gross),
        cashback_accrued: u(a.cashback_accrued),
        referral_accrued: u(a.referral_accrued),
        referral_swept: u(a.referral_swept),
        treasury_withdrawn: u(a.treasury_withdrawn),
        paid_winnings: u(a.paid_winnings),
        paid_cashback: u(a.paid_cashback),
        paid_refunds: u(a.paid_refunds),
        buy_count: a.buy_count,
        r_final: a.r_final,
        s_winner: a.s_winner,
        winning_outcome: a.winning_outcome,
        void_reason: a.void_reason,
        source_id: a.source_id,
        fixture_id: a.fixture_id,
        template_id: a.template_id,
        template_version: a.template_version,
        question_key: a.question_key,
        birth_ref: a.birth_ref,
        terms_hash: a.terms_hash,
        resolution_ref: a.resolution_ref,
        admission_deadline_slot: a.admission_deadline_slot,
        _reserved: bonus::MarketBonus {
            rule: bonus::RULE_LATE_BONUS,
            final_state,
            open_secs: OPEN_AT_LAST_PAUSE,
            last_resume_ts: T0 + 700,
            // Only a resolve stamps the bonus clock; a void leaves it unset.
            resolved_ts: if a.status == state::status::VOID {
                0
            } else {
                RESOLVED_AT
            },
            buy_chain: chain(&script.records()),
            scalars,
        }
        .encode(),
        ..Default::default()
    };
    for (o, b) in market.outcomes.iter_mut().zip(a.outcomes) {
        o.r = u(b.r);
        o.s = b.s;
        o.p = b.p;
    }
    rows.push(account(mk, &market));
    for ((_, w), pos) in &p.positions {
        let authority = Pubkey::new_from_array(*w);
        let who = (0..16u8).find(|who| wallet(*who) == authority).unwrap();
        let (pk, bump) = Pubkey::find_program_address(
            &[state::seeds::POSITION, mk.as_ref(), w],
            &market_client::ID,
        );
        rows.push(account(
            pk,
            &state::Position {
                version: 1,
                bump,
                market: mk,
                authority,
                rent_refund_to: authority,
                shares: pos.shares,
                gross_paid: u(pos.gross),
                cashback_accrued: u(pos.cashback_accrued),
                buy_count: u32::try_from(pos.buy_count).unwrap(),
                settled: pos.delivered,
                _reserved: bonus::encode_position_chain(&chain(&script.own(who))),
            },
        ));
    }
    script.s.census = serde_json::to_vec(&census).unwrap();
    let (ck, _) = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID);
    let (rv, _) = Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &market_client::ID);
    let vault = if a.status == state::status::VOID {
        a.total_gross - a.paid_refunds
    } else {
        a.r_final as u128 - a.paid_winnings + a.fee_locked
            - a.paid_cashback
            - a.referral_swept
            - a.treasury_withdrawn
    };
    let balances: std::collections::BTreeMap<_, _> =
        [(vk.to_bytes(), (mk, u(vault))), (rv.to_bytes(), (ck, 0))].into();
    let keys: Vec<_> = balances.keys().copied().collect();
    let accounts = balances
        .values()
        .map(|(owner, amount)| {
            let mut data = vec![0; Account::LEN];
            Account::pack(
                Account {
                    mint: key(7),
                    owner: *owner,
                    amount: *amount,
                    state: AccountState::Initialized,
                    ..Default::default()
                },
                &mut data,
            )
            .unwrap();
            Some(RpcAccount {
                owner: anchor_spl::token::ID.to_bytes(),
                space: Some(data.len() as u64),
                data,
                executable: false,
                lamports: 1,
                rent_epoch: 0,
            })
        })
        .collect();
    script.s.vaults = flashpoint_keeper::indexer::reconcile::encode_vault_snapshot(
        &keys,
        &AccountSnapshot {
            context_slot: script.s.watermark,
            accounts,
        },
    )
    .unwrap();
}

fn prove(script: &Script, model: &AccountingProjection) -> bool {
    use flashpoint_keeper::indexer::{reconcile, run};
    let census = run::decode_census(&script.s.census).unwrap();
    let (_, vaults) = reconcile::decode_vault_snapshot(&script.s.vaults).unwrap();
    reconcile::prove_conservation(model, &census, &vaults).is_ok()
}

/// Money conservation follows the events, so a pending bonus never blocks
/// the proof; the market stays pending on its own.
#[test]
fn a_pending_bonus_does_not_block_the_conservation_proof() {
    let mut script = resolved();
    conserved(&mut script, bonus::FINAL_OPEN, Scalars::default());
    let p = script.project().unwrap();
    assert!(p.availability.is_available());
    assert_eq!(
        p.markets[&script.market.to_bytes()].availability,
        Availability::Unavailable(vec![UnavailableReason::BonusPending])
    );
    let model = p.conservation_model();
    assert!(model.markets[&script.market.to_bytes()]
        .availability
        .is_available());
    assert!(prove(&script, &model));
    // The proof itself refuses an unavailable market; the model is what lets
    // a pending bonus through.
    assert!(!prove(&script, &p));
    // The bootstrap and reconstruction gate admits a pending pass and nothing else.
    {
        let census = flashpoint_keeper::indexer::run::decode_census(&script.s.census).unwrap();
        let gate = |model: &AccountingProjection| {
            model
                .prove_replay(&census, &script.s.vaults)
                .map(|proof| proof.as_of)
        };
        assert_eq!(gate(&p), Ok(p.as_of));
        let mut other = p.clone();
        other
            .markets
            .get_mut(&script.market.to_bytes())
            .unwrap()
            .availability = Availability::Unavailable(vec![
            UnavailableReason::BonusPending,
            UnavailableReason::MissingTerminalTime,
        ]);
        assert_eq!(gate(&other), Err(ReplayGateError::Incomplete));
        let mut gap = p.clone();
        gap.missing_prefix
            .insert("market".into(), vec![UnavailableReason::MissingCreated]);
        assert_eq!(gate(&gap), Err(ReplayGateError::Incomplete));
        let mut whole = p.clone();
        whole.availability = Availability::Unavailable(vec![UnavailableReason::Coverage]);
        assert_eq!(gate(&whole), Err(ReplayGateError::Incomplete));
        // A pending pass is not a pass on money: a wrong reserve still fails.
        let mut money = p.clone();
        money
            .markets
            .get_mut(&script.market.to_bytes())
            .unwrap()
            .r_final += 1;
        assert_eq!(gate(&money), Err(ReplayGateError::Conservation));
        assert_eq!(
            p.prove_replay(&census, b"not a vault snapshot").map(|_| ()),
            Err(ReplayGateError::VaultSource)
        );
    }

    // After the pass and the payouts the market proves as it is.
    let (lam, scalars) = pass(&script);
    script.batch(lam, 9, Some(scalars), RESOLVED_AT + 10);
    for who in 0..3 {
        let claim = records_claim(&script, who, &scalars);
        script.settle(who, claim, RESOLVED_AT + 20);
    }
    conserved(&mut script, bonus::FINAL_PASS, scalars);
    let p = script.project().unwrap();
    assert!(p.markets[&script.market.to_bytes()]
        .availability
        .is_available());
    assert!(prove(&script, &p));
    let census = flashpoint_keeper::indexer::run::decode_census(&script.s.census).unwrap();
    assert_eq!(
        p.prove_replay(&census, &script.s.vaults)
            .map(|proof| proof.as_of),
        Ok(p.as_of)
    );
}

/// A pending pass hides the amounts that depend on it, never the events.
#[test]
fn a_pending_bonus_hides_entitlement_rows_but_not_event_rows() {
    use flashpoint_keeper::indexer::{
        read_api::{
            AnalyticsRowDto, AnalyticsView, FinancialReadModel, MarketResultMetric, ReadPeriod,
        },
        store::IndexBinding,
    };
    let market_id = market_client::market_id(1, 64, 1, 1, &[5; 32], &[6; 32]);
    let pending = vec!["bonus_pending".to_string()];
    let read = |script: &Script| {
        FinancialReadModel::from_projection(script.project().unwrap(), RESOLVED_AT + 60).unwrap()
    };
    let rows = |model: &FinancialReadModel, view| {
        model
            .market_analytics(
                market_id,
                view,
                None,
                (view == AnalyticsView::Results).then_some(MarketResultMetric::Profit),
            )
            .unwrap()
            .rows
    };
    let positions = |model: &FinancialReadModel| {
        rows(model, AnalyticsView::Positions)
            .into_iter()
            .map(|row| match row {
                AnalyticsRowDto::Position(row) => row,
                _ => panic!("unexpected row"),
            })
            .collect::<Vec<_>>()
    };
    let mut script = resolved();
    // The receipts' own binding, so only the bonus can make a row unavailable.
    script.s.binding = Some(IndexBinding {
        genesis: [8; 32],
        program: market_client::ID.to_bytes(),
        abi_digest: [0; 32],
        manifest_digest: [0; 32],
    });
    complete(&mut script.s);
    let model = read(&script);
    let mut bought = 0;
    for row in rows(&model, AnalyticsView::History) {
        let AnalyticsRowDto::History(row) = row else {
            panic!("unexpected row")
        };
        assert_eq!(row.availability, "available", "{:?}", row.unknown_reasons);
        assert!(row.stored_p_q64.is_some());
        bought += usize::from(row.gross_micro.is_some());
    }
    assert_eq!(bought, script.buys.len());
    let activity = rows(&model, AnalyticsView::Activity);
    assert!(!activity.is_empty());
    for row in activity {
        let AnalyticsRowDto::Activity(row) = row else {
            panic!("unexpected row")
        };
        assert_eq!(row.availability, "available", "{:?}", row.unknown_reasons);
    }
    let wallet_rows = model
        .wallet_analytics(
            wallet(0).to_bytes(),
            AnalyticsView::Activity,
            ReadPeriod::AllTime,
        )
        .unwrap()
        .rows;
    assert_eq!(wallet_rows.len(), 3);
    for row in wallet_rows {
        let AnalyticsRowDto::Activity(row) = row else {
            panic!("unexpected row")
        };
        assert_eq!(row.availability, "available", "{:?}", row.unknown_reasons);
        assert!(row.gross_micro.is_some());
    }
    // Position rows carry the entitlement, so they wait for the pass.
    let pending_rows = positions(&model);
    assert_eq!(pending_rows.len(), 3);
    for row in pending_rows {
        assert_eq!(row.unknown_reasons, pending);
        assert!(row.entitlement_micro.is_none() && row.profit_micro.is_none());
    }
    assert!(rows(&model, AnalyticsView::Results).is_empty());
    let summary = model
        .wallet_analytics(
            wallet(0).to_bytes(),
            AnalyticsView::Summary,
            ReadPeriod::AllTime,
        )
        .unwrap()
        .rows;
    let AnalyticsRowDto::Summary(summary) = &summary[0] else {
        panic!("unexpected row")
    };
    assert_eq!(summary.unknown_reasons, pending);
    assert!(summary.profit_micro.is_none());

    let (lam, scalars) = pass(&script);
    script.batch(lam, 9, Some(scalars), RESOLVED_AT + 10);
    complete(&mut script.s);
    let model = read(&script);
    for row in positions(&model) {
        assert_eq!(row.availability, "available", "{:?}", row.unknown_reasons);
        assert!(row.entitlement_micro.is_some());
    }
    assert!(!rows(&model, AnalyticsView::Results).is_empty());
}

// FP-064 step 5: one wallet's rule-1 records, served by the read API only after
// the census chains at the watermark match the replay; anything unproved is a
// 503, never a partial or empty list.

/// `resolved` with census rows matching its replay.
fn verified() -> Script {
    let mut script = resolved();
    conserved(&mut script, bonus::FINAL_OPEN, Scalars::default());
    script
}

fn read_model(script: &Script) -> flashpoint_keeper::indexer::read_api::FinancialReadModel {
    flashpoint_keeper::indexer::read_api::FinancialReadModel::from_snapshot(
        &script.s,
        RESOLVED_AT + 60,
    )
    .unwrap()
}

/// Rewrite the one census account of type `T` that `edit` changes.
fn edit_census<T: AccountSerialize + AccountDeserialize + Discriminator>(
    script: &mut Script,
    edit: impl Fn(&mut T) -> bool,
) {
    let mut census: Value = serde_json::from_slice(&script.s.census).unwrap();
    let mut edited = 0;
    for row in census["accounts"].as_array_mut().unwrap() {
        let data: Vec<u8> = serde_json::from_value(row["data"].clone()).unwrap();
        if !data.starts_with(T::DISCRIMINATOR) {
            continue;
        }
        let mut value = T::try_deserialize(&mut data.as_slice()).unwrap();
        if edit(&mut value) {
            let pubkey: [u8; 32] = serde_json::from_value(row["pubkey"].clone()).unwrap();
            *row = account(Pubkey::new_from_array(pubkey), &value);
            edited += 1;
        }
    }
    assert_eq!(edited, 1);
    script.s.census = serde_json::to_vec(&census).unwrap();
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The exact body the route must serve for one wallet of `verified`.
fn expected_records(script: &Script, who: u8) -> Value {
    let own = script.own(who);
    let chain = own.iter().fold(bonus::EMPTY_CHAIN, |chain, record| {
        bonus::chain_step(&chain, record)
    });
    let records: Vec<Value> = own
        .iter()
        .map(|r| {
            json!({"outcome":r.outcome.to_string(),"since":r.since.to_string(),
                "shares":r.shares.to_string(),"gross":r.gross.to_string()})
        })
        .collect();
    json!({
        "version": "1",
        "commitment": "finalized",
        "as_of": script.s.watermark.to_string(),
        "market": script.market.to_string(),
        "market_id": hex(&market_client::market_id(1, 64, 1, 1, &[5; 32], &[6; 32])),
        "wallet": wallet(who).to_string(),
        "buy_count": own.len().to_string(),
        "position_chain": hex(&chain),
        "records": records,
    })
}

fn records_path(who: Pubkey, market: Pubkey) -> String {
    format!("/v1/wallets/{who}/bonus-records/{market}")
}

/// Status, content type and JSON body of one request.
fn call(api: &flashpoint_keeper::api::LocalApi, method: &str, path: &str) -> (u16, String, Value) {
    let length = if method == "GET" {
        ""
    } else {
        "Content-Length: 0\r\n"
    };
    let request = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n{length}\r\n");
    let wire = String::from_utf8(api.response(request.as_bytes())).unwrap();
    let (head, body) = wire.split_once("\r\n\r\n").unwrap();
    let status = head[9..12].parse().unwrap();
    let content_type = head
        .lines()
        .find_map(|line| line.strip_prefix("Content-Type: "))
        .unwrap_or_default()
        .to_owned();
    (status, content_type, serde_json::from_str(body).unwrap())
}

fn problem(api: &flashpoint_keeper::api::LocalApi, path: &str, status: u16) {
    let title = match status {
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Service Unavailable",
    };
    assert_eq!(
        call(api, "GET", path),
        (
            status,
            "application/problem+json".to_owned(),
            json!({"type":"about:blank","title":title,"status":status})
        ),
        "{path}"
    );
}

/// The body against its closed OpenAPI schema: closed objects with every key
/// required, strings within their enum, pattern, length and atomic maximum.
fn conforms(spec: &Value, schema: &Value, value: &Value) -> Result<(), String> {
    if let Some(reference) = schema["$ref"].as_str() {
        let name = reference
            .strip_prefix("#/components/schemas/")
            .ok_or("non-local schema")?;
        return conforms(spec, &spec["components"]["schemas"][name], value);
    }
    match schema["type"].as_str().ok_or("untyped schema")? {
        "object" => {
            let object = value.as_object().ok_or("not an object")?;
            let properties = schema["properties"].as_object().ok_or("no properties")?;
            let required = schema["required"].as_array().ok_or("no required")?;
            if schema["additionalProperties"] != false
                || required.len() != properties.len()
                || object.len() != properties.len()
            {
                return Err(format!("open or partial object {value}"));
            }
            for (name, property) in properties {
                if !required.iter().any(|field| field == name) {
                    return Err(format!("optional {name}"));
                }
                let field = object.get(name).ok_or(format!("missing {name}"))?;
                conforms(spec, property, field)?;
            }
        }
        "array" => {
            let items = value.as_array().ok_or("not an array")?;
            if schema["maxItems"]
                .as_u64()
                .is_some_and(|max| items.len() as u64 > max)
            {
                return Err("too many items".into());
            }
            for item in items {
                conforms(spec, &schema["items"], item)?;
            }
        }
        "string" => {
            let text = value.as_str().ok_or(format!("not a string {value}"))?;
            if schema["enum"]
                .as_array()
                .is_some_and(|options| !options.contains(value))
                || schema["minLength"]
                    .as_u64()
                    .is_some_and(|min| (text.len() as u64) < min)
                || schema["maxLength"]
                    .as_u64()
                    .is_some_and(|max| text.len() as u64 > max)
            {
                return Err(format!("string out of shape {text}"));
            }
            if let Some(max) = schema["x-atomic-max"].as_str() {
                let number: u128 = text.parse().map_err(|_| format!("not decimal {text}"))?;
                if number.to_string() != text || number > max.parse::<u128>().unwrap() {
                    return Err(format!("not an exact decimal {text}"));
                }
            }
            let digits =
                |range: std::ops::RangeInclusive<u8>| text.bytes().all(|b| range.contains(&b));
            let matched = match schema["pattern"].as_str() {
                None => true,
                Some("^[0-9a-f]{64}$") => {
                    text.len() == 64
                        && text
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                }
                Some("^[1-9A-HJ-NP-Za-km-z]{32,44}$") => {
                    (32..=44).contains(&text.len()) && bs58::decode(text).into_vec().is_ok()
                }
                Some("^[0-7]$") => text.len() == 1 && digits(b'0'..=b'7'),
                Some(other) => return Err(format!("unchecked pattern {other}")),
            };
            if !matched {
                return Err(format!("pattern refused {text}"));
            }
        }
        other => return Err(format!("unexpected type {other}")),
    }
    Ok(())
}

#[test]
fn the_wallet_records_route_serves_exact_verified_records() {
    use flashpoint_keeper::api::LocalApi;
    let spec: Value =
        serde_json::from_slice(include_bytes!("../../../docs/api/openapi.json")).unwrap();
    let route = &spec["paths"]["/v1/wallets/{wallet}/bonus-records/{market}"]["get"];
    let schema = &route["responses"]["200"]["content"]["application/json"]["schema"];
    // The contract advertises the keeper's bound, the most the SDK's bounded
    // wire scanner reads.
    assert_eq!(
        spec["components"]["schemas"]["WalletBonusRecords"]["properties"]["records"]["maxItems"],
        json!(flashpoint_keeper::indexer::read_api::MAX_BONUS_RECORDS)
    );
    for status in ["400", "503"] {
        assert_eq!(
            route["responses"][status]["content"]["application/problem+json"]["schema"],
            json!({"$ref":"#/components/schemas/Problem"})
        );
    }
    let script = verified();
    let api = LocalApi::bind_indexer("127.0.0.1:0", &json!({}))
        .unwrap()
        .with_financial_model(read_model(&script));
    // Shares are Q64: far above 2^53, so a float on the wire would round them.
    assert!(script.buys.iter().any(|(_, r)| r.shares > 1 << 53));
    for who in 0..3 {
        let (status, content_type, body) =
            call(&api, "GET", &records_path(wallet(who), script.market));
        assert_eq!((status, content_type.as_str()), (200, "application/json"));
        assert_eq!(body, expected_records(&script, who));
        assert_eq!(conforms(&spec, schema, &body), Ok(()));
        let mut extra = body.clone();
        extra["unexpected"] = json!("1");
        assert!(conforms(&spec, schema, &extra).is_err());
        let mut missing = body.clone();
        missing.as_object_mut().unwrap().remove("position_chain");
        assert!(conforms(&spec, schema, &missing).is_err());
        let mut float = body.clone();
        float["records"][0]["shares"] = json!(1.5);
        assert!(conforms(&spec, schema, &float).is_err());
    }
    // The census at the watermark proves a wallet without a position has no
    // records: an exact empty answer, not an unknown one.
    let (status, _, body) = call(&api, "GET", &records_path(wallet(9), script.market));
    assert_eq!(status, 200);
    assert_eq!(body["buy_count"], "0");
    assert_eq!(body["records"], json!([]));
    assert_eq!(body["position_chain"], "0".repeat(64));
    assert_eq!(conforms(&spec, schema, &body), Ok(()));
}

// inventory: negative
#[test]
fn the_wallet_records_route_refuses_bad_requests_and_unproved_records() {
    use flashpoint_keeper::api::LocalApi;
    let script = verified();
    let api = LocalApi::bind_indexer("127.0.0.1:0", &json!({}))
        .unwrap()
        .with_financial_model(read_model(&script));
    let good = records_path(wallet(0), script.market);
    for path in [
        format!("{good}?"),
        format!("{good}?commitment=finalized"),
        records_path(wallet(0), key(99)),
        format!(
            "/v1/wallets/{}/bonus-records/{}",
            "0".repeat(32),
            script.market
        ),
        format!("/v1/wallets/1{}/bonus-records/{}", wallet(0), script.market),
        format!("/v1/wallets/{}/bonus-records/1{}", wallet(0), script.market),
        format!(
            "/v1/wallets/{}/bonus-records/{}",
            wallet(0),
            &script.market.to_string()[1..]
        ),
        format!("/v1/wallets/{}/bonus-records/", wallet(0)),
    ] {
        problem(&api, &path, 400);
    }
    for path in [
        format!("{good}/extra"),
        format!("{good}/"),
        format!("/v1/wallets/{}/bonus-records", wallet(0)),
    ] {
        problem(&api, &path, 404);
    }
    assert_eq!(call(&api, "POST", &good).0, 405);
    // A rule-0 market has no records to serve.
    let plain = plain();
    let rule0 = LocalApi::bind_indexer("127.0.0.1:0", &json!({}))
        .unwrap()
        .with_financial_model(read_model(&plain));
    problem(&rule0, &records_path(wallet(0), plain.market), 400);
    // No model at all.
    let empty = LocalApi::bind_indexer("127.0.0.1:0", &json!({})).unwrap();
    problem(&empty, &good, 503);
    // A census Position chain that disagrees makes the whole market unavailable,
    // and only it: the rest of the financial model is still served.
    let mut tampered = verified();
    edit_census::<state::Position>(&mut tampered, |p| {
        p.authority == wallet(1) && {
            p._reserved[0] ^= 1;
            true
        }
    });
    let api = LocalApi::bind_indexer("127.0.0.1:0", &json!({}))
        .unwrap()
        .with_financial_model(read_model(&tampered));
    for who in [0, 1, 2, 9] {
        problem(&api, &records_path(wallet(who), tampered.market), 503);
    }
    assert_eq!(call(&api, "GET", "/v1/history?period=all-time").0, 200);
    problem(&api, &records_path(wallet(0), tampered.market), 503);
}

/// The public edge serves no financial read until its proved view exists.
#[test]
fn the_public_edge_answers_503_for_wallet_records() {
    use flashpoint_keeper::api::{LocalApi, PublicBehindEdge};
    use flashpoint_keeper::store::Store;
    struct Scratch(std::path::PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let scratch = Scratch(
        std::env::temp_dir().join(format!("fp064-bonus-edge-{}-{nanos}", std::process::id())),
    );
    std::fs::create_dir_all(&scratch.0).unwrap();
    let mut store = Store::open(scratch.0.join("edge.sqlite")).unwrap();
    store
        .bind_chain([8; 32], market_client::ID.to_bytes())
        .unwrap();
    let edge = PublicBehindEdge::new(
        "127.0.0.1:0",
        "https://demo.flashpoint.example",
        "demo.flashpoint.example",
        wallet_auth::PUBLIC_WALLET_AUTH_AUDIENCE,
        "https://api.flashpoint.example",
        &store,
    )
    .unwrap();
    let script = verified();
    let api = LocalApi::bind_indexer_public_behind_edge(edge, &json!({}))
        .unwrap()
        .with_financial_model(read_model(&script));
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: api.flashpoint.example\r\n\r\n",
        records_path(wallet(0), script.market)
    );
    for wire in [
        api.response_with_store(request.as_bytes(), &mut store),
        api.response(request.as_bytes()),
    ] {
        let wire = String::from_utf8(wire).unwrap();
        assert!(wire.starts_with("HTTP/1.1 503 "), "{wire}");
        assert!(
            wire.contains("Content-Type: application/problem+json"),
            "{wire}"
        );
    }
}

/// The records index is built once per model, from the same replay as the
/// money, and keeps each wallet's records in chain order with exact amounts.
#[test]
fn the_read_model_keeps_each_wallets_verified_records_in_chain_order() {
    use flashpoint_keeper::indexer::read_api::{FinancialReadModel, ReadApiError};
    let script = verified();
    let model = read_model(&script);
    let market = script.market.to_bytes();
    for who in 0..3 {
        let records = model
            .wallet_bonus_records(market, wallet(who).to_bytes())
            .unwrap();
        assert_eq!(
            serde_json::to_value(&records).unwrap(),
            expected_records(&script, who)
        );
    }
    let none = model
        .wallet_bonus_records(market, wallet(9).to_bytes())
        .unwrap();
    assert_eq!(none.buy_count, "0");
    assert!(none.records.is_empty());
    assert_eq!(none.position_chain, "0".repeat(64));
    // inventory: negative
    // A market the census does not hold, and a model without a census.
    assert_eq!(
        model
            .wallet_bonus_records(key(99).to_bytes(), wallet(0).to_bytes())
            .err(),
        Some(ReadApiError::InvalidQuery)
    );
    let projected =
        FinancialReadModel::from_projection(script.project().unwrap(), RESOLVED_AT).unwrap();
    assert_eq!(
        projected
            .wallet_bonus_records(market, wallet(0).to_bytes())
            .err(),
        Some(ReadApiError::Accounting)
    );
    // Every market status is served: the records are event facts.
    let mut paid = verified();
    let (lam, scalars) = pass(&paid);
    paid.batch(lam, 9, Some(scalars), RESOLVED_AT + 10);
    for who in 0..3 {
        let claim = records_claim(&paid, who, &scalars);
        paid.settle(who, claim, RESOLVED_AT + 20);
    }
    conserved(&mut paid, bonus::FINAL_PASS, scalars);
    let model = read_model(&paid);
    for who in 0..3 {
        assert_eq!(
            serde_json::to_value(
                model
                    .wallet_bonus_records(market, wallet(who).to_bytes())
                    .unwrap()
            )
            .unwrap(),
            expected_records(&paid, who)
        );
    }
    // A void rule-1 market keeps its records too: the same buys, voided after
    // the final pause instead of resolved.
    let mut void = Script::new();
    void.pause(T0);
    void.enable(T0);
    void.resume(T0);
    for (index, &(who, outcome, gross, at, since)) in PLAN.iter().enumerate() {
        if index == 4 {
            void.pause(T0 + 400);
            void.resume(T0 + 700);
        }
        void.buy(who, outcome, gross, T0 + at, since);
    }
    void.pause(T0 + 1_500);
    void.void(RESOLVED_AT);
    conserved(&mut void, bonus::FINAL_OPEN, Scalars::default());
    let model = read_model(&void);
    assert_eq!(
        void.project().unwrap().markets[&market].status,
        state::status::VOID
    );
    for who in 0..3 {
        assert_eq!(
            serde_json::to_value(
                model
                    .wallet_bonus_records(market, wallet(who).to_bytes())
                    .unwrap()
            )
            .unwrap(),
            expected_records(&void, who)
        );
    }
}

// inventory: negative
#[test]
fn records_that_the_census_does_not_prove_are_never_served() {
    use flashpoint_keeper::indexer::read_api::ReadApiError;
    let unavailable = |script: &Script| {
        let model = read_model(script);
        for who in [0, 1, 2, 9] {
            assert_eq!(
                model
                    .wallet_bonus_records(script.market.to_bytes(), wallet(who).to_bytes())
                    .err(),
                Some(ReadApiError::Accounting)
            );
        }
    };
    // One position's chain disagrees: the market's records are all withheld.
    let mut position = verified();
    edit_census::<state::Position>(&mut position, |p| {
        p.authority == wallet(1) && {
            p._reserved[31] ^= 1;
            true
        }
    });
    unavailable(&position);
    // The market's chain disagrees.
    let mut market = verified();
    edit_census::<state::Market>(&mut market, |m| {
        let mut value = bonus::MarketBonus::decode(&m._reserved).unwrap();
        value.buy_chain[0] ^= 1;
        m._reserved = value.encode();
        true
    });
    unavailable(&market);
    // A buyer the census holds no position for: not "no records".
    let mut orphan = verified();
    let mut census: Value = serde_json::from_slice(&orphan.s.census).unwrap();
    let rows = census["accounts"].as_array_mut().unwrap();
    let before = rows.len();
    rows.retain(|row| {
        let data: Vec<u8> = serde_json::from_value(row["data"].clone()).unwrap();
        !data.starts_with(state::Position::DISCRIMINATOR)
            || state::Position::try_deserialize(&mut data.as_slice())
                .unwrap()
                .authority
                != wallet(2)
    });
    assert_eq!(rows.len(), before - 1);
    orphan.s.census = serde_json::to_vec(&census).unwrap();
    unavailable(&orphan);
    // The census has more market events than the replay: a missing prefix.
    let mut gap = verified();
    edit_census::<state::Market>(&mut gap, |m| {
        m.event_seq += 1;
        true
    });
    assert!(project_accounting(&gap.s)
        .unwrap()
        .missing_prefix
        .contains_key(&format!("market:{}", gap.market)));
    unavailable(&gap);
    // A census taken at another slot than the watermark proves nothing.
    let mut stale = verified();
    let mut census: Value = serde_json::from_slice(&stale.s.census).unwrap();
    census["context_slot"] = json!((stale.s.watermark - 1).to_string());
    stale.s.census = serde_json::to_vec(&census).unwrap();
    unavailable(&stale);
}

/// A resolved rule-0 market with a census at the watermark (an open one would
/// need its ActiveSlot row).
fn plain() -> Script {
    let mut plain = Script::new();
    plain.buy(0, 1, 1_000_000, T0 + 10, 0);
    plain.pause(T0 + 20);
    plain.resolve(1, T0 + 30);
    complete(&mut plain.s);
    assert!(flashpoint_keeper::indexer::run::decode_census(&plain.s.census).is_ok());
    plain
}

// inventory: negative
#[test]
fn rule_zero_markets_have_no_records_to_serve() {
    use flashpoint_keeper::indexer::read_api::ReadApiError;
    let plain = plain();
    assert_eq!(
        read_model(&plain)
            .wallet_bonus_records(plain.market.to_bytes(), wallet(0).to_bytes())
            .err(),
        Some(ReadApiError::InvalidQuery)
    );
}
