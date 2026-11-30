use flashpoint_keeper::indexer::accounting::{project_accounting, ExactRoi, SignedAmount};
use flashpoint_keeper::indexer::store::{IndexBinding, IndexSnapshot};
#[test]
fn unsignedmax_negativeprofit_roundtrip() {
    let n = SignedAmount::new(true, u128::MAX).unwrap();
    assert_eq!(n.magnitude, u128::MAX);
    assert!(SignedAmount::new(true, 0).is_err());
}
#[test]
fn zero_denominator_null() {
    assert!(ExactRoi::new(SignedAmount::ZERO, 0).is_none());
}
#[test]
fn unknown_history_unavailable() {
    assert!(!project_accounting(&IndexSnapshot::default())
        .unwrap()
        .availability
        .is_available());
}
use anchor_lang::{prelude::Pubkey, AccountSerialize, AnchorSerialize, Discriminator};
use flashpoint_keeper::indexer::accounting::*;
use flashpoint_keeper::indexer::store::{CanonicalReceipt, StoredReceipt};
use flashpoint_keeper::store::digest_bytes;
use market_client::{events::*, state};
use proptest::prelude::*;
use serde_json::{json, Value};
use std::cmp::Ordering;
fn key(n: u8) -> Pubkey {
    Pubkey::new_from_array([n; 32])
}
fn env(m: Pubkey, n: u64, slot: u64) -> MarketEnvelope {
    MarketEnvelope {
        schema_version: 1,
        market: m,
        event_seq: n,
        slot,
        unix_ts: -999,
    }
}
fn push<T: AnchorSerialize + Discriminator>(
    s: &mut IndexSnapshot,
    event: T,
    slot: u64,
    time: Option<i64>,
) {
    let program = market_client::ID;
    let auth = Pubkey::find_program_address(&[b"__event_authority"], &program).0;
    let mut wire = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
    wire.extend(T::DISCRIMINATOR);
    event.serialize(&mut wire).unwrap();
    let sig = [(s.canonical_receipts.len() + 1) as u8; 64];
    let enc = |b: &[u8]| bs58::encode(b).into_string();
    let raw = json!({"version":"legacy","slot":slot,"blockTime":time,"transaction":{"signatures":[enc(&sig)],"message":{"header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":2},"accountKeys":[enc(key(3).as_ref()),enc(program.as_ref()),enc(auth.as_ref())],"recentBlockhash":enc(&[4;32]),"instructions":[{"programIdIndex":1,"accounts":[2],"data":""}]}},"meta":{"err":null,"innerInstructions":[{"index":0,"instructions":[{"programIdIndex":1,"accounts":[2],"data":enc(&wire),"stackHeight":2}]}]}});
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
        let mut m = state::Market {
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
        for (o, b) in m.outcomes.iter_mut().zip(a.outcomes) {
            o.r = b.r.try_into().unwrap();
            o.s = b.s;
            o.p = b.p;
        }
        rows.push(account(mk, &m));
    }
    for (r, l) in &p.referrers {
        let (lk, bump) =
            Pubkey::find_program_address(&[state::seeds::REFERRER_LEDGER, r], &market_client::ID);
        rows.push(account(
            lk,
            &state::ReferrerLedger {
                version: 1,
                bump,
                referrer: Pubkey::new_from_array(*r),
                seq: l.subject_seq,
                balance: l.claimable.try_into().unwrap(),
                claimed_total: l.paid.try_into().unwrap(),
                ..Default::default()
            },
        ));
    }
    s.census=serde_json::to_vec(&json!({"context_slot":s.watermark.to_string(),"usdc_mint":key(7).to_bytes(),"accounts":rows})).unwrap();
    s.coverage = serde_json::to_vec(
        &json!({"complete":true,"origin_admitted":true,"as_of":s.watermark.to_string()}),
    )
    .unwrap();
}

// Public synthetic native bytes, following indexer_origin_artifact's loader-v3
// fixture. The existing verifier owns the genesis/preload/empty-census proof;
// this does not execute the synthetic ELF or admit an actual runtime/source.
fn local_store_fixture(s: &mut IndexSnapshot) -> IndexBinding {
    use flashpoint_keeper::indexer::{
        history::{manifest_digest, OriginManifest, OriginProof, OriginWitness},
        origin_artifact::verify_public_genesis,
        read_api::CoverageOrigin,
    };
    use solana_genesis_config::GenesisConfig;

    let loader: Pubkey = "BPFLoaderUpgradeab1e11111111111111111111111"
        .parse()
        .unwrap();
    let program = market_client::ID;
    let programdata = Pubkey::find_program_address(&[program.as_ref()], &loader).0;
    let mut elf = vec![0; 128];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    elf[127] = 42;
    let mut config = GenesisConfig::default();
    config.creation_time = 1_700_000_000;
    let account = config
        .accounts
        .entry(program.to_string().parse().unwrap())
        .or_default();
    account.lamports = 1;
    account.owner = loader.to_string().parse().unwrap();
    account.executable = true;
    account.data = [2u32.to_le_bytes().as_slice(), programdata.as_ref()].concat();
    let data = config
        .accounts
        .entry(programdata.to_string().parse().unwrap())
        .or_default();
    data.lamports = 1;
    data.owner = loader.to_string().parse().unwrap();
    data.data = vec![0; 45];
    data.data[..4].copy_from_slice(&3u32.to_le_bytes());
    data.data.extend(&elf);
    let bytes = bincode::serialize(&config).unwrap();
    let proof = verify_public_genesis(
        &bytes,
        digest_bytes(&bytes),
        config.hash().to_bytes(),
        program.to_bytes(),
        digest_bytes(&elf),
    )
    .unwrap();
    let manifest = OriginManifest {
        version: 1,
        genesis: proof.genesis(),
        program: proof.program(),
        usdc_mint: key(7).to_bytes(),
        abi_digest: flashpoint_keeper::indexer::run::abi_digest(),
        origin_slot: 0,
        origin_signature: None,
        proof: OriginProof::ControlledLocalGenesis {
            elf_digest: proof.elf_digest(),
            genesis_config_digest: proof.genesis_config_digest(),
            initial_census_digest: proof.initial_census_digest(),
        },
    };
    let binding = IndexBinding {
        genesis: proof.genesis(),
        program: proof.program(),
        abi_digest: manifest.abi_digest,
        manifest_digest: manifest_digest(&manifest),
    };
    // The same proof-to-witness mapping is used by history::probe_local_origin.
    let witness = OriginWitness {
        genesis: proof.genesis(),
        program: proof.program(),
        abi_digest: manifest.abi_digest,
        elf_digest: proof.elf_digest(),
        slot: 0,
        signature: None,
        genesis_config_digest: proof.genesis_config_digest(),
        initial_census_digest: proof.initial_census_digest(),
    };
    for receipt in &mut s.canonical_receipts {
        receipt.context.genesis = binding.genesis;
    }
    let origin = CoverageOrigin::from_local(&witness, &binding, s.watermark, &s.census).unwrap();
    let mut coverage: Value = serde_json::from_slice(&s.coverage).unwrap();
    coverage["census_slot"] = json!(s.watermark.to_string());
    coverage["origin"] = origin.to_value().unwrap();
    s.coverage = serde_json::to_vec(&coverage).unwrap();
    binding
}

fn config(s: &mut IndexSnapshot) {
    let subject = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID).0;
    push(
        s,
        ConfigChanged {
            envelope: GlobalEnvelope {
                schema_version: 1,
                subject,
                subject_seq: 1,
                slot: 1,
                unix_ts: 0,
            },
        },
        1,
        Some(1),
    );
}
fn corpus() -> (IndexSnapshot, Vec<Pubkey>) {
    let mut s = IndexSnapshot::default();
    config(&mut s);
    let mut keys = Vec::new();
    for id in 0..6u64 {
        let market_id = market_client::market_id(1, id, 1, 1, &[5; 32], &[6; 32]);
        let m =
            Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &market_client::ID).0;
        keys.push(m);
        let mut n = 1;
        push(
            &mut s,
            MarketCreated {
                envelope: env(m, n, 2),
                market_id,
                source_id: 1,
                fixture_id: id,
                k: 2,
                template_id: 1,
                template_version: 1,
                question_key: [5; 32],
                birth_ref: [6; 32],
                terms_hash: [8; 32],
                admission_deadline_slot: 0,
            },
            2,
            Some(2),
        );
        let mut r = 0;
        let mut own = [0u64; 2];
        let mut supply = [0u128; 2];
        let mut price = [state::P0_Q64; 2];
        for wallet in 0..3u8 {
            for _ in 0..2 {
                let outcome = if wallet == 0 { 0 } else { 1 };
                let gross = 2_000_000_000;
                let (fee, net) = curve_math::fee_ceil(gross);
                let q = curve_math::quote(curve_math::QuoteInput {
                    total_micro: r,
                    own_micro: own[outcome],
                    supply_q64: supply[outcome],
                    price_q64: price[outcome],
                    net_micro: net,
                    alpha_q64: state::ALPHA_Q64,
                })
                .unwrap();
                r += net;
                own[outcome] += net;
                supply[outcome] += q.quantity_q64;
                price[outcome] = q.price_q64;
                n += 1;
                push(
                    &mut s,
                    Bought {
                        envelope: env(m, n, 3),
                        authority: key(20 + wallet),
                        outcome: outcome as u8,
                        gross,
                        fee,
                        net,
                        shares: q.quantity_q64,
                        cashback: curve_math::referral_part(gross),
                        referrer: Some(key(30)),
                        referral_amount: curve_math::referral_part(gross),
                        epoch: 0,
                        client_intent_id: [0; 16],
                        post_r: r,
                        post_s: supply[outcome],
                        post_p: q.price_q64,
                    },
                    3,
                    Some(3),
                );
            }
        }
        n += 1;
        push(
            &mut s,
            Paused {
                envelope: env(m, n, 4),
            },
            4,
            Some(4),
        );
        n += 1;
        if id == 5 {
            push(
                &mut s,
                Voided {
                    envelope: env(m, n, 10),
                    reason: 2,
                    resolution_ref: [1; 32],
                },
                10,
                Some(1_000_000),
            );
        } else {
            push(
                &mut s,
                Resolved {
                    envelope: env(m, n, 10),
                    outcome: 0,
                    r_final: r,
                    s_winner: supply[0],
                    resolution_ref: [1; 32],
                },
                10,
                Some(1_000_000),
            );
        }
    }
    complete(&mut s);
    (s, keys)
}
#[test]
fn six_terminal_markets_three_wallets_full_basis_and_terminal_time() {
    let (s, markets) = corpus();
    let p = project_accounting(&s).unwrap();
    assert!(p.availability.is_available());
    assert_eq!(p.positions.len(), 18);
    for m in markets {
        let a = &p.markets[&m.to_bytes()];
        assert_eq!(a.terminal.as_ref().unwrap().block_time, Some(1_000_000));
        assert_eq!(a.buy_count, 6);
        for w in 20..23 {
            assert_eq!(
                p.positions[&(m.to_bytes(), key(w).to_bytes())].gross,
                4_000_000_000
            );
        }
    }
}
#[test]
fn unclaimed_and_claimed_same_profit_once() {
    let (mut s, markets) = corpus();
    let m = markets[0];
    let before = project_accounting(&s).unwrap();
    let pos = &before.positions[&(m.to_bytes(), key(20).to_bytes())];
    let profit = pos.profit;
    push(
        &mut s,
        Settled {
            envelope: env(m, 10, 11),
            kind: SettlementKind::Win,
            authority: key(20),
            destination: key(99),
            winnings: pos.winnings.try_into().unwrap(),
            cashback: pos.cashback_accrued.try_into().unwrap(),
            refund: 0,
        },
        11,
        Some(1_000_001),
    );
    complete(&mut s);
    let after = project_accounting(&s).unwrap();
    let pos = &after.positions[&(m.to_bytes(), key(20).to_bytes())];
    assert_eq!(pos.profit, profit);
    assert_eq!(pos.claimable, 0);
    assert_eq!(pos.paid, pos.entitlement);
    assert!(!after
        .positions
        .contains_key(&(m.to_bytes(), key(99).to_bytes())));
}
#[test]
fn loser_cashback_included() {
    let (s, ms) = corpus();
    let p = project_accounting(&s).unwrap();
    let v = &p.positions[&(ms[0].to_bytes(), key(21).to_bytes())];
    assert_eq!(v.winnings, 0);
    assert_eq!(v.entitlement, 20_000_000);
    assert_eq!(
        v.profit,
        Some(SignedAmount::difference(20_000_000, 4_000_000_000))
    );
}
#[test]
fn void_excluded_roi() {
    let (s, ms) = corpus();
    let p = project_accounting(&s).unwrap();
    let v = &p.positions[&(ms[5].to_bytes(), key(21).to_bytes())];
    assert_eq!(v.profit, Some(SignedAmount::ZERO));
    assert_eq!(v.roi, None);
    assert_eq!(v.refund, v.gross);
    assert_eq!(p.referrers[&key(30).to_bytes()].accrued, 300_000_000);
}
#[test]
fn split_buys_floor_after_aggregation() {
    let (s, ms) = corpus();
    let p = project_accounting(&s).unwrap();
    let m = &p.markets[&ms[0].to_bytes()];
    let pos = &p.positions[&(ms[0].to_bytes(), key(20).to_bytes())];
    assert_eq!(
        pos.winnings,
        u128::from(curve_math::claim_floor(m.r_final, pos.shares[0], m.s_winner).unwrap())
    );
    assert_eq!(pos.buy_count, 2);
    assert_eq!(curve_math::claim_floor(101, 2, 3).unwrap(), 67);
    assert_eq!(2 * curve_math::claim_floor(101, 1, 3).unwrap(), 66);
}
#[test]
fn maxseq_withgap_incomplete() {
    let (mut s, ms) = corpus();
    s.canonical_receipts.remove(3);
    let p = project_accounting(&s).unwrap();
    assert!(!p.availability.is_available());
    assert!(p
        .missing_prefix
        .keys()
        .any(|v| v.contains(&bs58::encode(ms[0]).into_string())));
}
#[test]
fn missing_created_paused_is_admitted_unavailable() {
    let mut s = IndexSnapshot::default();
    push(
        &mut s,
        Paused {
            envelope: env(key(42), 1, 5),
        },
        5,
        Some(5),
    );
    let p = project_accounting(&s).unwrap();
    assert!(!p.availability.is_available());
    assert!(!p.missing_prefix.is_empty());
}
#[test]
fn missing_terminal_time_unavailable() {
    let (mut s, ms) = corpus();
    let r = &mut s.canonical_receipts[9].context;
    r.raw["blockTime"] = Value::Null;
    r.raw_digest = digest_bytes(&serde_json::to_vec(&r.raw).unwrap());
    let p = project_accounting(&s).unwrap();
    assert_eq!(
        p.positions[&(ms[0].to_bytes(), key(20).to_bytes())].profit,
        None
    );
}
#[test]
fn events_above_watermark_and_pending_excluded() {
    let (mut s, _) = corpus();
    s.watermark = 3;
    let p = project_accounting(&s).unwrap();
    assert!(p.markets.values().all(|m| m.terminal.is_none()));
    s.pending_receipts = s
        .canonical_receipts
        .iter()
        .map(|v| v.context.clone())
        .collect();
    s.canonical_receipts.clear();
    assert!(project_accounting(&s).unwrap().markets.is_empty());
}
#[test]
fn overflow_not_saturated() {
    assert_eq!(
        SignedAmount::new(false, u128::MAX)
            .unwrap()
            .checked_add(SignedAmount::new(false, 1).unwrap()),
        Err(AccountingError::Overflow)
    );
}
#[test]
fn unsigned_blobs_roundtrip() {
    for n in [0, 1, u128::MAX, u64::MAX.into()] {
        assert_eq!(decode_be16(&encode_be16(n)).unwrap(), n);
    }
    assert!(decode_be16(&[0; 15]).is_err());
    assert_eq!(decode_be8(&encode_be8(u64::MAX)).unwrap(), u64::MAX);
}
fn edges() -> impl Strategy<Value = u128> {
    prop_oneof![
        Just(0),
        Just(1),
        Just(u128::MAX),
        Just(u128::MAX - 1),
        any::<u128>()
    ]
}
proptest! {
 #![proptest_config(ProptestConfig::with_cases(1024))]
 #[test]
 fn exact_rational_small_reference(a in 0u64..1_000_000,b in 1u64..1_000_000,c in 0u64..1_000_000,d in 1u64..1_000_000,negative_a in any::<bool>(),negative_c in any::<bool>()) {
  let a=if negative_a{-(a as i128)}else{a as i128};let c=if negative_c{-(c as i128)}else{c as i128};let x=ExactRoi::new(SignedAmount::difference(if a>=0{a as u128}else{0},if a<0{(-a) as u128}else{0}),b.into()).unwrap();let y=ExactRoi::new(SignedAmount::difference(if c>=0{c as u128}else{0},if c<0{(-c) as u128}else{0}),d.into()).unwrap();prop_assert_eq!(x.compare(&y).unwrap(),(a*(d as i128)).cmp(&(c*(b as i128))));
 }
 #[test]
 fn exact_rational_full_edges(a in edges(),b in edges(),c in edges(),d in edges()) {let x=ExactRoi::new(SignedAmount::new(false,a).unwrap(),b.max(1)).unwrap();let y=ExactRoi::new(SignedAmount::new(false,c).unwrap(),d.max(1)).unwrap();prop_assert_eq!(x.compare(&y).unwrap(),y.compare(&x).unwrap().reverse());prop_assert_eq!(x.compare(&x).unwrap(),Ordering::Equal);}
 #[test]
 fn signed_difference_and_blob_edges(a in edges(),b in edges()) {let v=SignedAmount::difference(a,b);prop_assert_eq!(v.negative,a<b);prop_assert_eq!(v.magnitude,if a<b{b-a}else{a-b});prop_assert_eq!(decode_be16(&encode_be16(a)).unwrap(),a);}
}
#[test]
fn terminal_time_marks_projection_unavailable() {
    let (mut s, _) = corpus();
    let r = &mut s.canonical_receipts[9].context;
    r.raw["blockTime"] = Value::Null;
    r.raw_digest = digest_bytes(&serde_json::to_vec(&r.raw).unwrap());
    assert!(!project_accounting(&s).unwrap().availability.is_available());
}
#[test]
fn census_cannot_omit_an_event_stream() {
    let (mut s, _) = corpus();
    let mut c: Value = serde_json::from_slice(&s.census).unwrap();
    c["accounts"].as_array_mut().unwrap().remove(1);
    s.census = serde_json::to_vec(&c).unwrap();
    assert!(!project_accounting(&s).unwrap().availability.is_available());
}
#[test]
fn sweep_without_subject_seq_reconciled_and_recipient_not_owner() {
    let (mut s, ms) = corpus();
    let m = ms[0];
    let subject = Pubkey::find_program_address(
        &[state::seeds::REFERRER_LEDGER, key(30).as_ref()],
        &market_client::ID,
    )
    .0;
    push(
        &mut s,
        ReferralSwept {
            envelope: env(m, 10, 11),
            referrer: key(30),
            amount: 60_000_000,
        },
        11,
        Some(1_000_001),
    );
    push(
        &mut s,
        ReferralClaimed {
            envelope: GlobalEnvelope {
                schema_version: 1,
                subject,
                subject_seq: 1,
                slot: 12,
                unix_ts: 0,
            },
            referrer: key(30),
            recipient: key(99),
            amount: 20_000_000,
        },
        12,
        Some(1_000_002),
    );
    complete(&mut s);
    let p = project_accounting(&s).unwrap();
    let l = &p.referrers[&key(30).to_bytes()];
    assert_eq!(l.subject_seq, 1);
    assert_eq!(
        (l.accrued, l.unswept, l.swept, l.claimable, l.paid),
        (300_000_000, 240_000_000, 60_000_000, 40_000_000, 20_000_000)
    );
    assert_eq!(l.claimable + l.paid, l.swept);
    assert!(!p.referrers.contains_key(&key(99).to_bytes()));
}
#[test]
fn partial_missing_market_sweeps_do_not_reject_admitted_subject() {
    let (mut s, ms) = corpus();
    let m = ms[0];
    let subject = Pubkey::find_program_address(
        &[state::seeds::REFERRER_LEDGER, key(30).as_ref()],
        &market_client::ID,
    )
    .0;
    push(
        &mut s,
        ReferralSwept {
            envelope: env(m, 10, 11),
            referrer: key(30),
            amount: 60_000_000,
        },
        11,
        Some(1_000_001),
    );
    push(
        &mut s,
        ReferralClaimed {
            envelope: GlobalEnvelope {
                schema_version: 1,
                subject,
                subject_seq: 1,
                slot: 12,
                unix_ts: 0,
            },
            referrer: key(30),
            recipient: key(99),
            amount: 20_000_000,
        },
        12,
        Some(1_000_002),
    );
    complete(&mut s);
    s.canonical_receipts.remove(1);
    let p = project_accounting(&s).expect("partial admitted receipts must remain usable");
    assert!(!p.availability.is_available());
}
#[test]
fn resolved_count_and_zero_delivery() {
    let (mut s, ms) = corpus();
    let m = ms[0];
    push(
        &mut s,
        Settled {
            envelope: env(m, 10, 11),
            kind: SettlementKind::CashbackOnly,
            authority: key(80),
            destination: key(99),
            winnings: 0,
            cashback: 0,
            refund: 0,
        },
        11,
        Some(1_000_001),
    );
    complete(&mut s);
    let p = project_accounting(&s).unwrap();
    let pos = &p.positions[&(m.to_bytes(), key(80).to_bytes())];
    assert!(pos.delivered);
    assert_eq!(pos.paid, 0);
    assert_eq!(pos.roi, None);
}
#[test]
fn signed_encoding_rejects_negative_zero_and_roundtrips() {
    let value = SignedAmount::new(true, u128::MAX).unwrap();
    assert_eq!(
        decode_signed(&encode_signed(value).unwrap()).unwrap(),
        value
    );
    let mut bytes = [0u8; 17];
    bytes[0] = 1;
    assert_eq!(decode_signed(&bytes), Err(AccountingError::NegativeZero));
}
fn rewrite<T: AnchorSerialize + Discriminator>(r: &mut StoredReceipt, event: T) {
    let mut bytes = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
    bytes.extend(T::DISCRIMINATOR);
    event.serialize(&mut bytes).unwrap();
    r.raw["meta"]["innerInstructions"][0]["instructions"][0]["data"] =
        json!(bs58::encode(bytes).into_string());
    r.raw_digest = digest_bytes(&serde_json::to_vec(&r.raw).unwrap());
}
#[test]
fn created_identity_is_frozen() {
    let (mut s, _) = corpus();
    let r = &mut s.canonical_receipts[1].context;
    let i = r.input().unwrap();
    let e = flashpoint_keeper::indexer::decode_receipt(&i.raw, &i.context)
        .unwrap()
        .events
        .remove(0);
    if let flashpoint_keeper::indexer::codec::ProgramEvent::MarketCreated(mut v) = e.decoded.event {
        v.market_id = [0; 32];
        rewrite(r, v);
    }
    assert!(project_accounting(&s).is_err());
}
#[test]
fn financial_payload_inconsistency_is_typed() {
    for field in 0..6 {
        let (mut s, _) = corpus();
        let r = &mut s.canonical_receipts[2].context;
        let i = r.input().unwrap();
        let e = flashpoint_keeper::indexer::decode_receipt(&i.raw, &i.context)
            .unwrap()
            .events
            .remove(0);
        if let flashpoint_keeper::indexer::codec::ProgramEvent::Bought(mut v) = e.decoded.event {
            match field {
                0 => v.fee += 1,
                1 => v.net += 1,
                2 => v.post_r += 1,
                3 => v.post_s += 1,
                4 => v.post_p += 1,
                _ => v.referral_amount += 1,
            }
            rewrite(r, v);
        }
        assert!(matches!(
            project_accounting(&s),
            Err(AccountingError::Inconsistent(_))
        ));
    }
}
#[test]
fn resume_extend_treasury_and_refund_lifecycle() {
    let (mut s, ms) = corpus();
    let m = ms[0];
    let before = project_accounting(&s).unwrap();
    let a = &before.markets[&m.to_bytes()];
    let amount = (a.fee_locked - a.cashback_accrued - a.referral_accrued) as u64;
    push(
        &mut s,
        TreasuryWithdrawn {
            envelope: env(m, 10, 11),
            destination: key(99),
            amount,
        },
        11,
        Some(11),
    );
    let void = ms[5];
    push(
        &mut s,
        Settled {
            envelope: env(void, 10, 12),
            kind: SettlementKind::Refund,
            authority: key(21),
            destination: key(99),
            winnings: 0,
            cashback: 0,
            refund: 4_000_000_000,
        },
        12,
        Some(12),
    );
    complete(&mut s);
    let p = project_accounting(&s).unwrap();
    assert_eq!(
        p.markets[&m.to_bytes()].treasury_withdrawn,
        u128::from(amount)
    );
    assert_eq!(
        p.positions[&(void.to_bytes(), key(21).to_bytes())].profit,
        Some(SignedAmount::ZERO)
    );
    let mut open = IndexSnapshot::default();
    let id = market_client::market_id(1, 42, 1, 1, &[5; 32], &[6; 32]);
    let mk = Pubkey::find_program_address(&[state::seeds::MARKET, &id], &market_client::ID).0;
    push(
        &mut open,
        MarketCreated {
            envelope: env(mk, 1, 1),
            market_id: id,
            source_id: 1,
            fixture_id: 42,
            k: 2,
            template_id: 1,
            template_version: 1,
            question_key: [5; 32],
            birth_ref: [6; 32],
            terms_hash: [8; 32],
            admission_deadline_slot: 0,
        },
        1,
        Some(1),
    );
    push(
        &mut open,
        Paused {
            envelope: env(mk, 2, 2),
        },
        2,
        Some(2),
    );
    push(
        &mut open,
        AdmissionExtended {
            envelope: env(mk, 3, 3),
            slot: 100,
        },
        3,
        Some(3),
    );
    push(
        &mut open,
        Resumed {
            envelope: env(mk, 4, 4),
            new_epoch: 1,
        },
        4,
        Some(4),
    );
    let a = project_accounting(&open)
        .unwrap()
        .markets
        .remove(&mk.to_bytes())
        .unwrap();
    assert_eq!(
        (
            a.status,
            a.epoch,
            a.lifecycle_seq,
            a.admission_deadline_slot
        ),
        (0, 1, 2, 100)
    );
}
#[test]
fn donation_not_profit() {
    let (s, _) = corpus();
    let a = project_accounting(&s).unwrap();
    let mut donated = s.clone();
    let mut c: Value = serde_json::from_slice(&donated.census).unwrap();
    for row in c["accounts"].as_array_mut().unwrap() {
        row["lamports"] = json!("999999999");
    }
    donated.census = serde_json::to_vec(&c).unwrap();
    assert_eq!(project_accounting(&donated).unwrap().positions, a.positions);
}
#[test]
fn period_uses_full_cost_basis() {
    let (s, _) = corpus();
    let p = project_accounting(&s).unwrap();
    let wallet = key(20).to_bytes();
    let all = p
        .aggregate_wallet(wallet, AccountingPeriod::AllTime)
        .unwrap();
    let seven = p
        .aggregate_wallet(
            wallet,
            AccountingPeriod::SevenDays {
                as_of_unix: 1_000_001,
            },
        )
        .unwrap();
    assert_eq!(seven.gross, 20_000_000_000);
    assert_eq!(seven.profit, all.profit);
    assert_eq!(seven.resolved_count, 5);
    assert_eq!(seven.void_refunded_volume, 4_000_000_000);
    let one = p
        .aggregate_wallet(
            wallet,
            AccountingPeriod::Match {
                source_id: 1,
                fixture_id: 0,
            },
        )
        .unwrap();
    assert_eq!(one.gross, 4_000_000_000);
    assert_eq!(one.resolved_count, 1);
    let past = p
        .aggregate_wallet(
            wallet,
            AccountingPeriod::SevenDays {
                as_of_unix: 999_999,
            },
        )
        .unwrap();
    assert_eq!(past.resolved_count, 0);
    assert_eq!(past.roi, None);
}
#[test]
fn aggregate_overflow_not_saturated() {
    let (s, ms) = corpus();
    let mut p = project_accounting(&s).unwrap();
    let wallet = key(20).to_bytes();
    p.positions
        .get_mut(&(ms[0].to_bytes(), wallet))
        .unwrap()
        .gross = u128::MAX;
    p.positions
        .get_mut(&(ms[1].to_bytes(), wallet))
        .unwrap()
        .gross = 1;
    assert_eq!(
        p.aggregate_wallet(wallet, AccountingPeriod::AllTime),
        Err(AccountingError::Overflow)
    );
}
#[test]
fn time_filtered_missing_terminal_time_is_unavailable() {
    let (mut s, _) = corpus();
    let r = &mut s.canonical_receipts[9].context;
    r.raw["blockTime"] = Value::Null;
    r.raw_digest = digest_bytes(&serde_json::to_vec(&r.raw).unwrap());
    let p = project_accounting(&s).unwrap();
    let v = p
        .aggregate_wallet(
            key(20).to_bytes(),
            AccountingPeriod::SevenDays {
                as_of_unix: 1_000_001,
            },
        )
        .unwrap();
    assert!(!v.availability.is_available());
    assert_eq!(v.profit, None);
    assert_eq!(v.roi, None);
}

#[test]
fn positive_winner_shares_with_zero_floor_settle_cashback_only() {
    let mut s = IndexSnapshot::default();
    config(&mut s);
    let market_id = market_client::market_id(1, 77, 1, 1, &[5; 32], &[6; 32]);
    let m = Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &market_client::ID).0;
    push(
        &mut s,
        MarketCreated {
            envelope: env(m, 1, 2),
            market_id,
            source_id: 1,
            fixture_id: 77,
            k: 2,
            template_id: 1,
            template_version: 1,
            question_key: [5; 32],
            birth_ref: [6; 32],
            terms_hash: [8; 32],
            admission_deadline_slot: 0,
        },
        2,
        Some(2),
    );
    let mut reserve = 0;
    let mut supply = 0;
    let mut price = state::P0_Q64;
    for (index, gross) in [2_000_000_000u64, 2].into_iter().enumerate() {
        let (fee, net) = curve_math::fee_ceil(gross);
        let quote = curve_math::quote(curve_math::QuoteInput {
            total_micro: reserve,
            own_micro: reserve,
            supply_q64: supply,
            price_q64: price,
            net_micro: net,
            alpha_q64: state::ALPHA_Q64,
        })
        .unwrap();
        reserve += net;
        supply += quote.quantity_q64;
        price = quote.price_q64;
        push(
            &mut s,
            Bought {
                envelope: env(m, index as u64 + 2, 3),
                authority: key(20 + index as u8),
                outcome: 0,
                gross,
                fee,
                net,
                shares: quote.quantity_q64,
                cashback: 0,
                referrer: None,
                referral_amount: 0,
                epoch: 0,
                client_intent_id: [index as u8; 16],
                post_r: reserve,
                post_s: supply,
                post_p: price,
            },
            3,
            Some(3),
        );
    }
    push(
        &mut s,
        Paused {
            envelope: env(m, 4, 4),
        },
        4,
        Some(4),
    );
    push(
        &mut s,
        Resolved {
            envelope: env(m, 5, 5),
            outcome: 0,
            r_final: reserve,
            s_winner: supply,
            resolution_ref: [1; 32],
        },
        5,
        Some(5),
    );
    complete(&mut s);
    let before = project_accounting(&s).unwrap();
    let tiny = &before.positions[&(m.to_bytes(), key(21).to_bytes())];
    assert!(tiny.shares[0] > 0);
    assert_eq!(tiny.winnings, 0);
    push(
        &mut s,
        Settled {
            envelope: env(m, 6, 6),
            kind: SettlementKind::CashbackOnly,
            authority: key(21),
            destination: key(99),
            winnings: 0,
            cashback: 0,
            refund: 0,
        },
        6,
        Some(6),
    );
    complete(&mut s);
    let after = project_accounting(&s).expect("generated zero-floor delivery must remain admitted");
    let delivered = &after.positions[&(m.to_bytes(), key(21).to_bytes())];
    assert!(delivered.delivered);
    assert_eq!(delivered.paid, 0);
    assert_eq!(delivered.profit, tiny.profit);
}

#[test]
fn store_persists_real_projection_be16_without_claiming_missing_conservation() {
    use flashpoint_keeper::{indexer::store::IndexBatch, store::Store};
    let path = std::env::temp_dir().join(format!(
        "fp004-accounting-sql-{}.sqlite",
        std::process::id()
    ));
    let mut db = Store::open(&path).unwrap();
    let (mut s, markets) = corpus();
    let binding = local_store_fixture(&mut s);
    db.migrate_index(&binding).unwrap();
    let batch = IndexBatch {
        receipts: s
            .canonical_receipts
            .iter()
            .map(|r| r.context.input().unwrap())
            .collect(),
        watermark: s.watermark,
        coverage: s.coverage.clone(),
        census: s.census.clone(),
        ..Default::default()
    };
    db.commit_index_batch(&binding, &batch).unwrap();
    let p = db.index_accounting().unwrap();
    assert!(!p.availability.is_available());
    let pos = &p.positions[&(markets[0].to_bytes(), key(20).to_bytes())];
    assert!(pos.shares[0] > u64::MAX as u128);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let label = format!(
        "money:position:{}:{}:shares:0",
        bs58::encode(markets[0].to_bytes()).into_string(),
        bs58::encode(key(20).to_bytes()).into_string()
    );
    let (kind, bytes): (String, Vec<u8>) = conn
        .query_row(
            "SELECT typeof(value),value FROM index_state WHERE key=?1",
            [label],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kind, "blob");
    assert_eq!(bytes, pos.shares[0].to_be_bytes());
    drop(conn);
    drop(db);
    let mut db = Store::open(&path).unwrap();
    assert_eq!(db.index_accounting().unwrap(), p);
    db.rebuild_index(&binding).unwrap();
    assert_eq!(db.index_accounting().unwrap(), p);
    drop(db);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("sqlite.writer-lock"));
}

#[test]
fn time_only_unavailable_cannot_bypass_store_conservation_for_alltime() {
    use flashpoint_keeper::{
        indexer::{codec::ProgramEvent, decode_receipt, store::IndexBatch},
        store::Store,
    };
    let path = std::env::temp_dir().join(format!(
        "fp004-accounting-time-sql-{}.sqlite",
        std::process::id()
    ));
    let mut db = Store::open(&path).unwrap();
    let (mut s, _) = corpus();
    for r in &mut s.canonical_receipts {
        let input = r.context.input().unwrap();
        let decoded = decode_receipt(&input.raw, &input.context).unwrap();
        if decoded.events.iter().any(|e| {
            matches!(
                e.decoded.event,
                ProgramEvent::Resolved(_) | ProgramEvent::Voided(_)
            )
        }) {
            r.context.raw["blockTime"] = Value::Null;
            r.context.raw_digest = digest_bytes(&serde_json::to_vec(&r.context.raw).unwrap());
        }
    }
    complete(&mut s);
    let binding = local_store_fixture(&mut s);
    db.migrate_index(&binding).unwrap();
    let batch = IndexBatch {
        receipts: s
            .canonical_receipts
            .iter()
            .map(|r| r.context.input().unwrap())
            .collect(),
        watermark: s.watermark,
        coverage: s.coverage,
        census: s.census,
        ..Default::default()
    };
    db.commit_index_batch(&binding, &batch).unwrap();
    let model = db.index_accounting().unwrap();
    assert!(
        !model
            .aggregate_wallet(key(20).to_bytes(), AccountingPeriod::AllTime)
            .unwrap()
            .availability
            .is_available(),
        "missing UTC must never erase missing account/SPL proof"
    );
    drop(db);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("sqlite.writer-lock"));
}

// Simulated integration source: full protocol fields, not an independent formula oracle.
fn full_source(s: &mut IndexSnapshot, donation: u64) {
    use anchor_lang::solana_program::program_pack::Pack;
    use anchor_spl::token::spl_token::state::{Account, AccountState};
    use flashpoint_keeper::rpc::{AccountSnapshot, RpcAccount};
    let p = project_accounting(s).unwrap();
    complete(s);
    let mut census: Value = serde_json::from_slice(&s.census).unwrap();
    let rows = census["accounts"].as_array_mut().unwrap();
    rows.truncate(1);
    let mut balances = std::collections::BTreeMap::new();
    for (mk, a) in &p.markets {
        let mk = Pubkey::new_from_array(*mk);
        let bump =
            Pubkey::find_program_address(&[state::seeds::MARKET, &a.market_id], &market_client::ID)
                .1;
        let (vk, vb) =
            Pubkey::find_program_address(&[state::seeds::VAULT, mk.as_ref()], &market_client::ID);
        let mut m = state::Market {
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
            admission_deadline_slot: a.admission_deadline_slot,
            reserve_r: 11_760_000_000,
            fee_locked: 240_000_000,
            total_gross: 12_000_000_000,
            buy_count: 6,
            cashback_accrued: 60_000_000,
            referral_accrued: 60_000_000,
            referral_swept: a.referral_swept.try_into().unwrap(),
            treasury_withdrawn: a.treasury_withdrawn.try_into().unwrap(),
            paid_winnings: a.paid_winnings.try_into().unwrap(),
            paid_cashback: a.paid_cashback.try_into().unwrap(),
            paid_refunds: a.paid_refunds.try_into().unwrap(),
            r_final: a.r_final,
            s_winner: a.s_winner,
            winning_outcome: a.winning_outcome,
            void_reason: a.void_reason,
            resolution_ref: a.resolution_ref,
            ..Default::default()
        };
        for (o, b) in m.outcomes.iter_mut().zip(a.outcomes) {
            o.r = b.r.try_into().unwrap();
            o.s = b.s;
            o.p = b.p;
        }
        rows.push(account(mk, &m));
        balances.insert(vk.to_bytes(), (mk, m.total_gross + donation));
        for (r, a) in &a.accruals {
            let (rk, bump) = Pubkey::find_program_address(
                &[state::seeds::REFERRAL_ACCRUAL, mk.as_ref(), r],
                &market_client::ID,
            );
            rows.push(account(
                rk,
                &state::ReferralAccrual {
                    version: 1,
                    bump,
                    market: mk,
                    referrer: Pubkey::new_from_array(*r),
                    amount: a.amount.try_into().unwrap(),
                    swept: a.swept,
                    rent_refund_to: key(3),
                    ..Default::default()
                },
            ));
        }
    }
    for ((mk, w), a) in &p.positions {
        let mk = Pubkey::new_from_array(*mk);
        let w = Pubkey::new_from_array(*w);
        let (pk, bump) = Pubkey::find_program_address(
            &[state::seeds::POSITION, mk.as_ref(), w.as_ref()],
            &market_client::ID,
        );
        rows.push(account(
            pk,
            &state::Position {
                version: 1,
                bump,
                market: mk,
                authority: w,
                rent_refund_to: w,
                shares: a.shares,
                gross_paid: 4_000_000_000,
                cashback_accrued: 20_000_000,
                buy_count: 2,
                settled: a.delivered,
                ..Default::default()
            },
        ));
    }
    for (r, a) in &p.referrers {
        let (lk, bump) =
            Pubkey::find_program_address(&[state::seeds::REFERRER_LEDGER, r], &market_client::ID);
        rows.push(account(
            lk,
            &state::ReferrerLedger {
                version: 1,
                bump,
                referrer: Pubkey::new_from_array(*r),
                seq: a.subject_seq,
                balance: a.claimable.try_into().unwrap(),
                claimed_total: a.claimed_total.try_into().unwrap(),
                rent_refund_to: key(3),
                ..Default::default()
            },
        ));
    }
    s.census = serde_json::to_vec(&census).unwrap();
    let (ck, _) = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID);
    let (rv, _) = Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &market_client::ID);
    balances.insert(rv.to_bytes(), (ck, donation));
    let keys: Vec<_> = balances.keys().copied().collect();
    let accounts = balances
        .values()
        .map(|(authority, amount)| {
            let a = Account {
                mint: key(7),
                owner: *authority,
                amount: *amount,
                state: AccountState::Initialized,
                ..Default::default()
            };
            let mut data = vec![0; Account::LEN];
            Account::pack(a, &mut data).unwrap();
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
    s.vaults = flashpoint_keeper::indexer::reconcile::encode_vault_snapshot(
        &keys,
        &AccountSnapshot {
            context_slot: s.watermark,
            accounts,
        },
    )
    .unwrap();
}

#[test]
fn coupled_receipts_full_accounts_spl_store_available() {
    use flashpoint_keeper::{indexer::store::IndexBatch, store::Store};
    let (mut s, _) = corpus();
    let before = project_accounting(&s).unwrap();
    full_source(&mut s, 0);
    let path = std::env::temp_dir().join(format!("fp004-coupled-{}.sqlite", std::process::id()));
    let mut db = Store::open(&path).unwrap();
    let binding = local_store_fixture(&mut s);
    db.migrate_index(&binding).unwrap();
    let batch = IndexBatch {
        receipts: s
            .canonical_receipts
            .iter()
            .map(|r| r.context.input().unwrap())
            .collect(),
        watermark: s.watermark,
        coverage: s.coverage,
        census: s.census,
        vaults: s.vaults,
        ..Default::default()
    };
    db.commit_index_batch(&binding, &batch).unwrap();
    let actual = db.index_accounting().unwrap();
    assert!(
        actual.availability.is_available(),
        "full monetary census and SPL sources: {:?}",
        actual.availability
    );
    for period in [
        AccountingPeriod::AllTime,
        AccountingPeriod::SevenDays {
            as_of_unix: 1_000_001,
        },
    ] {
        assert_eq!(
            actual.aggregate_wallet(key(20).to_bytes(), period).unwrap(),
            before.aggregate_wallet(key(20).to_bytes(), period).unwrap()
        );
    }
    let conn = rusqlite::Connection::open(&path).unwrap();
    let mut stmt = conn
        .prepare("SELECT key,typeof(value),value FROM index_state WHERE key GLOB 'money:*'")
        .unwrap();
    let values = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Vec<u8>>(2)?,
            ))
        })
        .unwrap();
    let mut quantities = 0;
    let mut flags = 0;
    for row in values {
        let (k, kind, value) = row.unwrap();
        assert_eq!(kind, "blob");
        if k.ends_with("profit:negative") {
            assert_eq!(value.len(), 1);
            let expected = actual
                .positions
                .iter()
                .find_map(|((market, wallet), position)| {
                    let label = format!(
                        "money:position:{}:{}:profit:negative",
                        bs58::encode(market).into_string(),
                        bs58::encode(wallet).into_string()
                    );
                    (k == label).then(|| u8::from(position.profit.unwrap().negative))
                })
                .expect("persisted sign must belong to a real Position");
            assert_eq!(value[0], expected);
            flags += 1;
        } else if k == "money:version" || k == "money:as_of" {
            assert_eq!(value.len(), 8);
        } else if k == "money:availability" {
            assert_eq!(value, b"Available");
        } else {
            assert_eq!(value.len(), 16, "{k}");
            quantities += 1;
        }
    }
    assert!(quantities > 500);
    assert_eq!(flags, 18);
    drop(stmt);
    drop(conn);
    drop(db);
    let mut db = Store::open(&path).unwrap();
    assert_eq!(db.index_accounting().unwrap(), actual);
    db.rebuild_index(&binding).unwrap();
    assert_eq!(db.index_accounting().unwrap(), actual);
    let (mut donated, _) = corpus();
    full_source(&mut donated, 17);
    assert_eq!(local_store_fixture(&mut donated), binding);
    db.commit_index_batch(
        &binding,
        &IndexBatch {
            watermark: donated.watermark,
            coverage: donated.coverage,
            census: donated.census,
            vaults: donated.vaults,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        db.index_accounting().unwrap(),
        actual,
        "donation must only affect surplus"
    );
    let conn = rusqlite::Connection::open(&path).unwrap();
    let surplus: Vec<Vec<u8>> = conn
        .prepare("SELECT value FROM index_state WHERE key GLOB 'money:donation:*'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(surplus.len(), 7);
    assert!(surplus.iter().all(|v| v == &17u128.to_be_bytes()));
    drop(conn);
    drop(db);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(path.with_extension("sqlite.writer-lock"));
}

#[test]
fn coupled_missing_mixed_null_and_forged_sources_refuse_false_zero() {
    use flashpoint_keeper::{
        indexer::{
            reconcile::{decode_vault_snapshot, encode_vault_snapshot},
            store::IndexBatch,
        },
        store::Store,
    };
    for case in [
        "missing-source",
        "null-token",
        "mixed-slot",
        "missing-position",
        "forged-owner",
        "forged-source",
    ] {
        let (mut s, _) = corpus();
        full_source(&mut s, 0);
        match case {
            "missing-source" => s.vaults.clear(),
            "missing-position" => {
                let mut census: Value = serde_json::from_slice(&s.census).unwrap();
                let rows = census["accounts"].as_array_mut().unwrap();
                let i = rows
                    .iter()
                    .position(|r| {
                        r["data"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .take(8)
                            .map(|v| v.as_u64().unwrap() as u8)
                            .collect::<Vec<_>>()
                            == state::Position::DISCRIMINATOR
                    })
                    .unwrap();
                rows.remove(i);
                s.census = serde_json::to_vec(&census).unwrap();
            }
            "forged-source" => s.vaults = vec![1, 2, 3],
            _ => {
                let (keys, mut source) = decode_vault_snapshot(&s.vaults).unwrap();
                match case {
                    "null-token" => source.accounts[0] = None,
                    "mixed-slot" => source.context_slot += 1,
                    "forged-owner" => {
                        source.accounts[0].as_mut().unwrap().owner = key(91).to_bytes()
                    }
                    _ => unreachable!(),
                };
                s.vaults = encode_vault_snapshot(&keys, &source).unwrap();
            }
        }
        let binding = local_store_fixture(&mut s);
        let path = std::env::temp_dir().join(format!(
            "fp004-coupled-{case}-{}.sqlite",
            std::process::id()
        ));
        let mut db = Store::open(&path).unwrap();
        db.migrate_index(&binding).unwrap();
        let result = db.commit_index_batch(
            &binding,
            &IndexBatch {
                receipts: s
                    .canonical_receipts
                    .iter()
                    .map(|r| r.context.input().unwrap())
                    .collect(),
                watermark: s.watermark,
                coverage: s.coverage,
                census: s.census,
                vaults: s.vaults,
                ..Default::default()
            },
        );
        if case == "forged-source" || case == "forged-owner" {
            assert!(result.is_err(), "{case} must be incident");
        } else {
            result.unwrap();
            let p = db.index_accounting().unwrap();
            let wallet = p
                .aggregate_wallet(key(20).to_bytes(), AccountingPeriod::AllTime)
                .unwrap();
            assert!(!wallet.availability.is_available(), "{case}");
            assert_eq!(wallet.profit, None, "{case}");
            assert_eq!(wallet.roi, None, "{case}");
            assert_eq!(p.positions.len(), 18);
        }
        drop(db);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("sqlite.writer-lock"));
    }
}

#[test]
fn zero_sweep_without_prior_referral_is_event_derived() {
    let (mut s, ms) = corpus();
    push(
        &mut s,
        ReferralSwept {
            envelope: env(ms[0], 10, 11),
            referrer: key(44),
            amount: 0,
        },
        11,
        Some(1_000_001),
    );
    complete(&mut s);
    let p = project_accounting(&s).unwrap();
    let a = &p.markets[&ms[0].to_bytes()].accruals[&key(44).to_bytes()];
    assert_eq!(a.amount, 0);
    assert!(a.swept);
    let l = &p.referrers[&key(44).to_bytes()];
    assert_eq!((l.subject_seq, l.claimable, l.swept), (0, 0, 0));
    assert_eq!(p.markets[&ms[0].to_bytes()].event_seq, 10);
}

#[test]
fn missing_positive_sweep_and_duplicate_zero_sweep_refused() {
    let (mut s, ms) = corpus();
    push(
        &mut s,
        ReferralSwept {
            envelope: env(ms[0], 10, 11),
            referrer: key(44),
            amount: 1,
        },
        11,
        Some(1_000_001),
    );
    s.census.clear();
    assert_eq!(
        project_accounting(&s),
        Err(AccountingError::Inconsistent("sweep amount"))
    );
    let (mut s, ms) = corpus();
    for (seq, slot) in [(10, 11), (11, 12)] {
        push(
            &mut s,
            ReferralSwept {
                envelope: env(ms[0], seq, slot),
                referrer: key(44),
                amount: 0,
            },
            slot,
            Some(1_000_001),
        );
    }
    s.census.clear();
    assert_eq!(
        project_accounting(&s),
        Err(AccountingError::Inconsistent("sweep amount"))
    );
}

// FP-029 independent exact vectors, computed with Python arbitrary precision.
#[test]
fn indicative_curve_value_q64_micro_scale() {
    let one = 1u128 << 64;
    assert_eq!(indicative_curve_value_micro(one, one).unwrap(), 1_000_000);
    assert_eq!(
        indicative_curve_value_micro(2 * one, one / 2).unwrap(),
        1_000_000
    );
    assert_eq!(
        indicative_curve_value_micro(one / 2, one / 2).unwrap(),
        250_000
    );
    assert_eq!(
        indicative_curve_value_micro(one, 3 * one).unwrap(),
        3_000_000
    );
    assert_eq!(indicative_curve_value_micro(0, u128::MAX).unwrap(), 0);
}

#[test]
fn indicative_full_product_checked_overflow() {
    assert!(indicative_curve_value_micro(u128::MAX, u128::MAX).is_err());
    assert!(indicative_curve_value_micro(u128::MAX, 1u128 << 64).is_err());
    assert_eq!(indicative_curve_value_micro(u128::MAX, 1).unwrap(), 999_999);
    assert_eq!(
        indicative_curve_value_micro((1u128 << 64) - 1, (1u128 << 64) + 1).unwrap(),
        999_999
    );
    assert_eq!(
        indicative_curve_value_micro(1u128 << 64, (1u128 << 64) + 1).unwrap(),
        1_000_000
    );
}

#[test]
fn indicative_floor_sum_and_tiny_sign() {
    let q = (1u128 << 64) * 3 / 4;
    let p = (1u128 << 64) / 1_000_000;
    assert_eq!(indicative_curve_value_micro(q, p).unwrap(), 0);
    assert_eq!(
        indicative_curve_value_micro(q, p).unwrap() + indicative_curve_value_micro(q, p).unwrap(),
        0
    );
    assert_eq!(indicative_curve_value_micro(2 * q, p).unwrap(), 1);
    let positive = indicative_change(1_000_001, 1_000_000).unwrap();
    assert_eq!(positive.numerator, SignedAmount::new(false, 1).unwrap());
    assert_eq!(positive.denominator, 1_000_000);
    assert_eq!(
        indicative_change(999_999, 1_000_000).unwrap().numerator,
        SignedAmount::new(true, 1).unwrap()
    );
    assert_eq!(
        indicative_change(1_000_000, 1_000_000).unwrap().numerator,
        SignedAmount::ZERO
    );
    assert!(indicative_change(0, 0).is_none());
    assert!(indicative_change(0, u128::from(u64::MAX) + 1).is_none());
}

#[test]
fn indicative_per_outcome_gross_and_mixed_buys() {
    use flashpoint_keeper::indexer::{codec::ProgramEvent, decode_receipt};
    let (mut mixed, markets) = corpus();
    for receipt in &mut mixed.canonical_receipts {
        let input = receipt.context.input().unwrap();
        for decoded in decode_receipt(&input.raw, &input.context).unwrap().events {
            if let ProgramEvent::Bought(mut fill) = decoded.decoded.event {
                if fill.envelope.market == markets[0] && fill.authority == key(21) {
                    fill.authority = key(20);
                    rewrite(&mut receipt.context, fill);
                }
            }
        }
    }
    complete(&mut mixed);
    let mixed = project_accounting(&mixed).unwrap();
    let position = &mixed.positions[&(markets[0].to_bytes(), key(20).to_bytes())];
    assert_eq!(position.gross, 8_000_000_000);
    assert_eq!(
        &position.gross_by_outcome[..2],
        &[4_000_000_000, 4_000_000_000]
    );
    assert_eq!(
        position.gross_by_outcome.iter().sum::<u128>(),
        position.gross
    );

    let p = project_accounting(&corpus().0).unwrap();
    for position in p.positions.values() {
        assert_eq!(
            position
                .gross_by_outcome
                .iter()
                .try_fold(0u128, |sum, n| sum.checked_add(*n))
                .unwrap(),
            position.gross
        );
    }
    let fills = p
        .analytics
        .events
        .iter()
        .filter(|row| row.kind == AnalyticsEventKind::Bought)
        .collect::<Vec<_>>();
    assert!(!fills.is_empty());
    for fill in fills {
        assert!(fill.authority.is_some());
        assert!(fill.gross_micro.is_some());
        assert!(fill.shares_q64.is_some());
        assert!(fill.stored_prices_q64[usize::from(fill.outcome.unwrap())].is_some());
    }
}

#[test]
fn analytics_rejects_unbound_or_incomplete_history() {
    let (mut snapshot, _) = corpus();
    snapshot.binding = Some(flashpoint_keeper::indexer::store::IndexBinding {
        genesis: [7; 32],
        program: market_client::ID.to_bytes(),
        abi_digest: [1; 32],
        manifest_digest: [2; 32],
    });
    assert!(project_accounting(&snapshot).is_err());
    let (mut snapshot, _) = corpus();
    snapshot.canonical_receipts.remove(2);
    let projection = project_accounting(&snapshot).unwrap();
    assert!(!projection.availability.is_available());
    assert!(projection
        .analytics
        .events
        .iter()
        .all(|event| projection.markets.contains_key(&event.market)));
}
// B-outcomes-admission-boundary: original .is_err() and the proposed causal-sequence
// error both failed (retained OLD-RED). A missing archive prefix proves unavailable
// coverage, not corruption. Appending a distinct failed receipt is tested separately.
#[test]
fn analytics_failed_transaction_has_no_fill() {
    let (mut snapshot, markets) = corpus();
    let before = project_accounting(&snapshot).unwrap();
    let affected = markets[0].to_bytes();
    let receipt = &mut snapshot.canonical_receipts[2].context;
    receipt.raw["meta"]["err"] = json!({"InstructionError":[0,"Custom"]});
    receipt.raw_digest = digest_bytes(&serde_json::to_vec(&receipt.raw).unwrap());
    let projection = project_accounting(&snapshot).unwrap();
    let stream = format!("market:{}", bs58::encode(affected).into_string());
    assert!(
        projection.missing_prefix[&stream].contains(&UnavailableReason::MissingPrefix {
            expected: 2,
            found: 3
        })
    );
    assert_eq!(
        projection.availability,
        Availability::Unavailable(vec![UnavailableReason::Coverage])
    );
    assert!(!projection.markets.contains_key(&affected));
    assert!(projection
        .positions
        .keys()
        .all(|(market, _)| *market != affected));
    assert!(projection
        .analytics
        .events
        .iter()
        .all(|event| event.market != affected));
    assert!(projection
        .analytics
        .prices
        .keys()
        .all(|(market, _)| *market != affected));
    for market in &markets[1..] {
        let key = market.to_bytes();
        assert_eq!(projection.markets[&key], before.markets[&key]);
        for (position, value) in before.positions.iter().filter(|((m, _), _)| *m == key) {
            assert_eq!(&projection.positions[position], value);
        }
    }
}
#[test]
fn analytics_attributes_authority_not_payer() {
    let projection = project_accounting(&corpus().0).unwrap();
    let fills = projection
        .analytics
        .events
        .iter()
        .filter(|event| event.kind == AnalyticsEventKind::Bought)
        .collect::<Vec<_>>();
    assert!(!fills.is_empty());
    for event in fills {
        assert_ne!(event.authority, Some(key(3).to_bytes()));
        assert!([20, 21, 22]
            .iter()
            .any(|n| event.authority == Some(key(*n).to_bytes())));
    }
}
#[test]
fn analytics_stored_p_is_not_execution_price() {
    use flashpoint_keeper::indexer::{codec::ProgramEvent, decode_receipt};
    let snapshot = corpus().0;
    // Independently decode the accepted receipts; projection is not its oracle.
    let mut bought = std::collections::BTreeMap::new();
    for receipt in &snapshot.canonical_receipts {
        let input = receipt.context.input().unwrap();
        for decoded in decode_receipt(&input.raw, &input.context).unwrap().events {
            if let ProgramEvent::Bought(fill) = decoded.decoded.event {
                let id = CausalEventId {
                    slot: receipt.context.slot,
                    block_ordinal: receipt.context.block_ordinal,
                    outer_index: u32::from(decoded.physical.outer_index),
                    inner_ordinal: u32::from(decoded.physical.inner_ordinal),
                };
                assert!(bought.insert(id, fill).is_none());
            }
        }
    }
    let projection = project_accounting(&snapshot).unwrap();
    let mut observed = 0;
    for event in projection
        .analytics
        .events
        .iter()
        .filter(|event| event.kind == AnalyticsEventKind::Bought)
    {
        let outcome = event.outcome.unwrap();
        let decoded = &bought[&event.id];
        assert_eq!(decoded.outcome, outcome);
        assert_eq!(decoded.authority.to_bytes(), event.authority.unwrap());
        assert_eq!(
            event.stored_prices_q64[usize::from(outcome)],
            Some(decoded.post_p)
        );
        for (index, cell) in event.stored_prices_q64.iter().enumerate() {
            if index != usize::from(outcome) {
                assert_eq!(*cell, None, "another outcome inherited a stored price");
            }
        }
        observed += 1;
        let price = event.stored_prices_q64[usize::from(outcome)].unwrap();
        assert!(price >= state::P0_Q64);
        let execution_num = u128::from(event.gross_micro.unwrap()) << 64;
        let execution_den = event.shares_q64.unwrap().checked_mul(1_000_000).unwrap();
        assert_ne!(
            compare_unsigned_ratios(price, 1u128 << 64, execution_num, execution_den).unwrap(),
            Ordering::Equal
        );
        assert!(event.shares_q64.unwrap() > 0);
    }
    assert_eq!(observed, bought.len());
    assert!(observed >= 4);
    assert!(projection
        .analytics
        .events
        .windows(2)
        .all(|events| events[0].id < events[1].id));
}
#[test]
fn analytics_unsigned_ratios_compare_full_width_and_reject_zero() {
    assert_eq!(
        compare_unsigned_ratios(u128::MAX, u128::MAX, u128::MAX - 1, u128::MAX).unwrap(),
        Ordering::Greater
    );
    assert_eq!(
        compare_unsigned_ratios(u128::MAX - 1, u128::MAX, u128::MAX - 2, u128::MAX - 1).unwrap(),
        Ordering::Greater
    );
    assert_eq!(
        compare_unsigned_ratios(u128::MAX, u128::MAX, u128::MAX, u128::MAX).unwrap(),
        Ordering::Equal
    );
    assert!(compare_unsigned_ratios(1, 0, 1, 1).is_err());
}

#[test]
fn failed_attempt_preserves_history_without_market_effects() {
    let (mut snapshot, _) = corpus();
    let before = project_accounting(&snapshot).unwrap();
    let n = snapshot.canonical_receipts.len();
    let mut failed = snapshot.canonical_receipts[2].clone();
    let r = &mut failed.context;
    r.signature = vec![250; 64];
    r.block_ordinal = 250;
    r.raw["transaction"]["signatures"] = json!([bs58::encode(&r.signature).into_string()]);
    r.raw["meta"]["err"] = json!({"InstructionError":[0,{"Custom":7}]});
    r.raw["meta"]["fee"] = json!(u64::MAX);
    r.raw_digest = digest_bytes(&serde_json::to_vec(&r.raw).unwrap());
    let input = r.input().unwrap();
    let classified = flashpoint_keeper::indexer::outcome::classify_receipt(
        &input.raw,
        &input.context,
        flashpoint_keeper::indexer::outcome::ValidationMode::GenericConfigured,
    )
    .unwrap();
    assert!(matches!(
        classified.outcome,
        flashpoint_keeper::indexer::outcome::TransactionOutcome::FailedAttempt { .. }
    ));
    snapshot.canonical_receipts.push(failed);
    assert_eq!(snapshot.canonical_receipts.len(), n + 1);
    assert_eq!(project_accounting(&snapshot).unwrap(), before);
}

#[test]
fn analytics_weighted_entry_uses_all_verified_fills() {
    use flashpoint_keeper::indexer::read_api::{AnalyticsView, FinancialReadModel};
    use flashpoint_keeper::indexer::{codec::ProgramEvent, decode_receipt};
    let (mut snapshot, markets) = corpus();
    let market = markets[0];
    // Four fills across two outcomes belong to the authority, not sponsor 3.
    for receipt in &mut snapshot.canonical_receipts {
        let input = receipt.context.input().unwrap();
        for decoded in decode_receipt(&input.raw, &input.context).unwrap().events {
            if let ProgramEvent::Bought(mut fill) = decoded.decoded.event {
                if fill.envelope.market == market && fill.authority == key(21) {
                    fill.authority = key(20);
                    rewrite(&mut receipt.context, fill);
                }
            }
        }
    }
    // Independent basis comes from verified raw receipts, before projection.
    let mut gross = [0u128; 2];
    let mut shares = [0u128; 2];
    let mut fills = Vec::new();
    for receipt in &snapshot.canonical_receipts {
        let input = receipt.context.input().unwrap();
        for decoded in decode_receipt(&input.raw, &input.context).unwrap().events {
            if let ProgramEvent::Bought(fill) = decoded.decoded.event {
                if fill.envelope.market == market && fill.authority == key(20) {
                    let outcome = usize::from(fill.outcome);
                    gross[outcome] += u128::from(fill.gross);
                    shares[outcome] += fill.shares;
                    fills.push(fill);
                }
            }
        }
    }
    assert_eq!(fills.len(), 4);
    assert_eq!(gross, [4_000_000_000, 4_000_000_000]);
    complete(&mut snapshot);
    let mut projected = project_accounting(&snapshot).unwrap();
    let position = projected
        .positions
        .get(&(market.to_bytes(), key(20).to_bytes()));
    assert_eq!(
        position.map(|p| p.buy_count),
        Some(4),
        "all verified authority fills must be retained"
    );
    let position = position.unwrap();
    assert_eq!(position.gross, 8_000_000_000);
    assert_eq!(position.gross_by_outcome[..2], gross);
    assert_eq!(position.shares[..2], shares);
    assert!(!projected
        .positions
        .contains_key(&(market.to_bytes(), key(3).to_bytes())));
    let market_id = projected.markets[&market.to_bytes()].market_id;
    projected.analytics.genesis = Some([8; 32]);
    projected.analytics.program = Some(market_client::ID.to_bytes());
    let page = serde_json::to_value(
        FinancialReadModel::from_projection(projected, 1_000_001)
            .unwrap()
            .market_analytics(market_id, AnalyticsView::Positions, None, None)
            .unwrap(),
    )
    .unwrap();
    let wallet = key(20).to_string();
    let row = page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["wallet"] == wallet)
        .unwrap();
    let mut unequal_outcomes = 0;
    for outcome in 0..2 {
        let entry = &row["outcomes"][outcome]["average_entry"];
        assert_eq!(entry["gross_micro"], gross[outcome].to_string());
        assert_eq!(entry["shares_q64"], shares[outcome].to_string());
        let selected = fills
            .iter()
            .filter(|fill| usize::from(fill.outcome) == outcome)
            .collect::<Vec<_>>();
        assert_eq!(selected.len(), 2);
        // The bootstrap outcome is capped at a constant ratio. The subsequent
        // outcome has unequal verified execution ratios and proves weighting.
        if u128::from(selected[0].gross) * selected[1].shares
            != u128::from(selected[1].gross) * selected[0].shares
        {
            unequal_outcomes += 1;
            for fill in selected {
                assert_ne!(
                    gross[outcome] * fill.shares,
                    u128::from(fill.gross) * shares[outcome]
                );
                assert_ne!(
                    u128::from(indicative_curve_value_micro(shares[outcome], fill.post_p).unwrap()),
                    gross[outcome]
                );
            }
        }
    }
    assert!(
        unequal_outcomes > 0,
        "fixture must contain at least two unequal verified fill ratios"
    );
}
