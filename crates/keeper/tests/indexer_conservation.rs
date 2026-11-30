use flashpoint_keeper::indexer::census::CensusSnapshot;
use flashpoint_keeper::indexer::reconcile::{vault_keys, ConservationError};
#[test]
fn forged_empty_census_refused() {
    let census = CensusSnapshot {
        context_slot: 10,
        usdc_mint: [7; 32],
        targets: vec![],
        accounts: vec![],
    };
    assert_eq!(vault_keys(&census), Err(ConservationError::Census));
}
use anchor_lang::{prelude::Pubkey, AccountSerialize};
use anchor_spl::token::{
    self,
    spl_token::state::{Account, AccountState},
};
use flashpoint_keeper::{
    indexer::{accounting::*, census::validate_census, reconcile::prove_conservation},
    rpc::{AccountSnapshot, ProgramAccount, ProgramAccountSnapshot, RpcAccount},
};
use market_client::state::{self, Config, Market, Position, ReferralAccrual, ReferrerLedger};
use std::collections::BTreeMap;
fn pda(seeds: &[&[u8]]) -> (Pubkey, u8) {
    Pubkey::find_program_address(seeds, &market_client::ID)
}
fn row<T: AccountSerialize>(key: Pubkey, a: &T) -> ProgramAccount {
    let mut data = vec![];
    a.try_serialize(&mut data).unwrap();
    ProgramAccount {
        pubkey: key.to_bytes(),
        account: RpcAccount {
            owner: market_client::ID.to_bytes(),
            space: Some(data.len() as u64),
            data,
            executable: false,
            lamports: 1,
            rent_epoch: 0,
        },
    }
}
fn token_row(authority: Pubkey, balance: u64) -> RpcAccount {
    let a = Account {
        mint: Pubkey::new_from_array([7; 32]),
        owner: authority,
        amount: balance,
        state: AccountState::Initialized,
        ..Account::default()
    };
    let mut data = vec![0; Account::LEN];
    Account::pack(a, &mut data).unwrap();
    RpcAccount {
        owner: token::ID.to_bytes(),
        space: Some(data.len() as u64),
        data,
        executable: false,
        lamports: 1,
        rent_epoch: 0,
    }
}
// Small independent resolved model: gross100=reserve90+fee10,
// cashback2+referral3+treasury5; winning shares10, no delivery yet.
fn fixture() -> (AccountingProjection, CensusSnapshot, AccountSnapshot) {
    let (ck, cb) = pda(&[state::seeds::CONFIG]);
    let (rv, rb) = pda(&[state::seeds::REFERRAL_VAULT]);
    let c = Config {
        version: 1,
        bump: cb,
        seq: 1,
        usdc_mint: Pubkey::new_from_array([7; 32]),
        referral_vault: rv,
        referral_vault_bump: rb,
        ..Config::default()
    };
    let id = market_client::market_id(1, 9, 1, 1, &[8; 32], &[9; 32]);
    let (mk, mb) = pda(&[state::seeds::MARKET, &id]);
    let (vk, vb) = pda(&[state::seeds::VAULT, mk.as_ref()]);
    let mut m = Market {
        version: 1,
        bump: mb,
        vault_bump: vb,
        market_id: id,
        status: state::status::RESOLVED,
        epoch: 0,
        lifecycle_seq: 1,
        event_seq: 4,
        k: 2,
        alpha_q64: state::ALPHA_Q64,
        reserve_r: 90,
        fee_locked: 10,
        total_gross: 100,
        cashback_accrued: 2,
        referral_accrued: 3,
        referral_swept: 3,
        buy_count: 1,
        r_final: 90,
        s_winner: 10,
        source_id: 1,
        fixture_id: 9,
        template_id: 1,
        template_version: 1,
        question_key: [8; 32],
        birth_ref: [9; 32],
        ..Market::default()
    };
    for o in &mut m.outcomes {
        o.p = state::P0_Q64;
    }
    m.outcomes[0].r = 90;
    m.outcomes[0].s = 10;
    let wallet = Pubkey::new_from_array([11; 32]);
    let referrer = Pubkey::new_from_array([12; 32]);
    let (pk, pb) = pda(&[state::seeds::POSITION, mk.as_ref(), wallet.as_ref()]);
    let (ak, ab) = pda(&[
        state::seeds::REFERRAL_ACCRUAL,
        mk.as_ref(),
        referrer.as_ref(),
    ]);
    let (lk, lb) = pda(&[state::seeds::REFERRER_LEDGER, referrer.as_ref()]);
    let mut shares = [0; 8];
    shares[0] = 10;
    let p = Position {
        version: 1,
        bump: pb,
        market: mk,
        authority: wallet,
        rent_refund_to: wallet,
        shares,
        gross_paid: 100,
        cashback_accrued: 2,
        buy_count: 1,
        ..Position::default()
    };
    let a = ReferralAccrual {
        version: 1,
        bump: ab,
        market: mk,
        referrer,
        amount: 3,
        swept: true,
        ..ReferralAccrual::default()
    };
    let l = ReferrerLedger {
        version: 1,
        bump: lb,
        referrer,
        balance: 3,
        seq: 0,
        ..ReferrerLedger::default()
    };
    let snap = ProgramAccountSnapshot {
        context_slot: 10,
        accounts: vec![
            row(ck, &c),
            row(mk, &m),
            row(pk, &p),
            row(ak, &a),
            row(lk, &l),
        ],
    };
    let census = validate_census(&snap, &[7; 32], 10, 10000).unwrap();
    let mut outcomes = [OutcomeAccounting::default(); 8];
    outcomes[0].r = 90;
    outcomes[0].s = 10;
    let ma = MarketAccounting {
        market_id: id,
        source_id: 1,
        fixture_id: 9,
        k: 2,
        template_id: 1,
        template_version: 1,
        question_key: [8; 32],
        birth_ref: [9; 32],
        terms_hash: [0; 32],
        admission_deadline_slot: 0,
        status: state::status::RESOLVED,
        epoch: 0,
        event_seq: 4,
        lifecycle_seq: 1,
        outcomes,
        reserve_r: 90,
        fee_locked: 10,
        total_gross: 100,
        buy_count: 1,
        cashback_accrued: 2,
        referral_accrued: 3,
        referral_swept: 3,
        treasury_withdrawn: 0,
        paid_winnings: 0,
        paid_cashback: 0,
        paid_refunds: 0,
        r_final: 90,
        s_winner: 10,
        winning_outcome: 0,
        void_reason: 0,
        resolution_ref: [0; 32],
        terminal: Some(TerminalTransaction {
            slot: 10,
            signature: vec![1; 64],
            block_time: Some(1),
        }),
        accruals: BTreeMap::from([(
            referrer.to_bytes(),
            AccrualAccounting {
                amount: 3,
                swept: true,
            },
        )]),
        availability: Availability::Available,
    };
    let projection = AccountingProjection {
        as_of: 10,
        availability: Availability::Available,
        markets: BTreeMap::from([(mk.to_bytes(), ma)]),
        positions: BTreeMap::from([(
            (mk.to_bytes(), wallet.to_bytes()),
            PositionAccounting {
                shares,
                gross: 100,
                buy_count: 1,
                cashback_accrued: 2,
                winnings: 90,
                entitlement: 92,
                profit: Some(SignedAmount::difference(92, 100)),
                claimable: 92,
                ..PositionAccounting::default()
            },
        )]),
        referrers: BTreeMap::from([(
            referrer.to_bytes(),
            ReferrerAccounting {
                subject: lk.to_bytes(),
                accrued: 3,
                swept: 3,
                claimable: 3,
                ..ReferrerAccounting::default()
            },
        )]),
        subjects: BTreeMap::from([(ck.to_bytes(), 1), (lk.to_bytes(), 0)]),
        missing_prefix: BTreeMap::new(),
        analytics: Default::default(),
    };
    let accounts = vault_keys(&census)
        .unwrap()
        .iter()
        .map(|k| {
            Some(if *k == vk.to_bytes() {
                token_row(mk, 97)
            } else {
                token_row(ck, 3)
            })
        })
        .collect();
    (
        projection,
        census,
        AccountSnapshot {
            context_slot: 10,
            accounts,
        },
    )
}
#[test]
fn sweep_without_subject_seq_reconciled() {
    let (p, c, v) = fixture();
    assert!(prove_conservation(&p, &c, &v)
        .unwrap()
        .donation_surplus
        .values()
        .all(|x| *x == 0));
}
#[test]
fn donation_not_profit() {
    let (p, c, mut v) = fixture();
    let original = p.clone();
    for row in &mut v.accounts {
        let r = row.as_mut().unwrap();
        let mut a = Account::unpack(&r.data).unwrap();
        a.amount += 7;
        Account::pack(a, &mut r.data).unwrap();
    }
    let proof = prove_conservation(&p, &c, &v).unwrap();
    assert!(proof.donation_surplus.values().all(|s| *s == 7));
    assert_eq!(p, original);
}
#[test]
fn forged_maxseq_gap_unavailable() {
    let (mut p, c, v) = fixture();
    p.missing_prefix.insert(
        "gap".into(),
        vec![UnavailableReason::MissingPrefix {
            expected: 2,
            found: 3,
        }],
    );
    assert_eq!(
        prove_conservation(&p, &c, &v),
        Err(ConservationError::Unavailable)
    );
}
#[test]
fn mixed_contexts_refused() {
    let (p, c, mut v) = fixture();
    v.context_slot += 1;
    assert_eq!(
        prove_conservation(&p, &c, &v),
        Err(ConservationError::Context)
    );
}
#[test]
fn missing_market_position_accrual_ledger() {
    let (p, c, v) = fixture();
    for mode in 0..4 {
        let mut p = p.clone();
        match mode {
            0 => p.markets.clear(),
            1 => p.positions.clear(),
            2 => p.markets.values_mut().next().unwrap().accruals.clear(),
            _ => p.referrers.clear(),
        };
        assert!(prove_conservation(&p, &c, &v).is_err());
    }
    for i in 0..c.accounts.len() {
        let mut c = c.clone();
        c.accounts.remove(i);
        assert!(prove_conservation(&p, &c, &v).is_err());
    }
    let mut v = v;
    v.accounts[0] = None;
    assert_eq!(
        prove_conservation(&p, &c, &v),
        Err(ConservationError::Unavailable)
    );
}
#[test]
fn wrong_token_owner_mint_authority_state_space() {
    let (p, c, v) = fixture();
    for mode in 0..6 {
        let mut v = v.clone();
        let r = v.accounts[0].as_mut().unwrap();
        let mut a = Account::unpack(&r.data).unwrap();
        match mode {
            0 => r.owner = [0; 32],
            1 => a.mint = Pubkey::default(),
            2 => a.owner = Pubkey::default(),
            3 => a.state = AccountState::Frozen,
            4 => r.space = Some(1),
            _ => r.executable = true,
        };
        Account::pack(a, &mut r.data).unwrap();
        assert!(prove_conservation(&p, &c, &v).is_err());
    }
}
#[test]
fn wrong_census_owner_bump_space() {
    let (p, c, v) = fixture();
    for mode in 0..3 {
        let mut c = c.clone();
        let r = &mut c.accounts[0];
        match mode {
            0 => r.account.owner = [0; 32],
            1 => r.pubkey = [0; 32],
            _ => r.account.space = Some(1),
        };
        assert!(prove_conservation(&p, &c, &v).is_err());
    }
}
#[test]
fn counter_underflow_and_independent_sums() {
    let (p, c, v) = fixture();
    for mode in 0..4 {
        let mut p = p.clone();
        match mode {
            0 => p.markets.values_mut().next().unwrap().paid_winnings = 91,
            1 => p.positions.values_mut().next().unwrap().gross = 99,
            2 => p.referrers.values_mut().next().unwrap().claimed_total = 1,
            _ => p.markets.values_mut().next().unwrap().outcomes[0].s = 11,
        };
        assert!(prove_conservation(&p, &c, &v).is_err());
    }
}

use anchor_lang::solana_program::program_pack::Pack;
#[test]
fn durable_snapshot_roundtrip_and_tamper() {
    use flashpoint_keeper::indexer::reconcile::{decode_vault_snapshot, encode_vault_snapshot};
    let (_, c, v) = fixture();
    let keys = vault_keys(&c).unwrap();
    let bytes = encode_vault_snapshot(&keys, &v).unwrap();
    let (got, s) = decode_vault_snapshot(&bytes).unwrap();
    assert_eq!(got, keys);
    assert_eq!(s.context_slot, v.context_slot);
    assert_eq!(s.accounts, v.accounts);
    let mut bad = bytes;
    bad[10] ^= 1;
    assert!(decode_vault_snapshot(&bad).is_err());
}

// Rehash deliberately malformed public source: tests parser strictness rather than
// stopping at the outer checksum alone.
fn source_body(body: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    serde_json::to_vec(&serde_json::json!({"body": body, "sha256": Sha256::digest(body).to_vec()}))
        .unwrap()
}
fn source_value() -> serde_json::Value {
    use flashpoint_keeper::indexer::reconcile::encode_vault_snapshot;
    let (_, c, v) = fixture();
    let envelope: serde_json::Value =
        serde_json::from_slice(&encode_vault_snapshot(&vault_keys(&c).unwrap(), &v).unwrap())
            .unwrap();
    let body: Vec<u8> = serde_json::from_value(envelope["body"].clone()).unwrap();
    serde_json::from_slice(&body).unwrap()
}
#[test]
fn durable_source_strict_fields_decimals_and_keys() {
    use flashpoint_keeper::indexer::reconcile::decode_vault_snapshot;
    for mode in 0..13 {
        let mut b = source_value();
        match mode {
            0 => b["context_slot"] = "010".into(),
            1 => b["context_slot"] = "+10".into(),
            2 => b["context_slot"] = "18446744073709551616".into(),
            3 => b["accounts"][0]["lamports"] = "01".into(),
            4 => b["accounts"][0]["rent_epoch"] = "-0".into(),
            5 => b["accounts"][0]["space"] = "1.0".into(),
            6 => b["accounts"][0]["unknown"] = true.into(),
            7 => b["unknown"] = true.into(),
            8 => b["keys"][1] = b["keys"][0].clone(),
            9 => b["keys"] = serde_json::json!([]),
            10 => b["accounts"] = serde_json::json!([]),
            11 => b["version"] = 2.into(),
            _ => b["accounts"][0]["lamports"] = 1.into(),
        }
        assert!(
            decode_vault_snapshot(&source_body(&serde_json::to_vec(&b).unwrap())).is_err(),
            "mode {mode}"
        );
    }
    let b = serde_json::to_string(&source_value()).unwrap();
    for extra in [
        "\"context_slot\":\"10\",",
        "\"accounts\":[],",
        "\"keys\":[],",
    ] {
        let duplicate = format!("{{{extra}{}", &b[1..]);
        assert!(decode_vault_snapshot(&source_body(duplicate.as_bytes())).is_err());
    }
    let bytes = source_body(b.as_bytes());
    let envelope = String::from_utf8(bytes).unwrap();
    for extra in ["\"body\":[],", "\"sha256\":[],", "\"unknown\":0,"] {
        let bad = format!("{{{extra}{}", &envelope[1..]);
        assert!(decode_vault_snapshot(bad.as_bytes()).is_err());
    }
}
#[test]
fn durable_source_bounds_and_unsigned_extremes() {
    use flashpoint_keeper::indexer::reconcile::{decode_vault_snapshot, encode_vault_snapshot};
    let (_, c, mut v) = fixture();
    let keys = vault_keys(&c).unwrap();
    v.context_slot = u64::MAX;
    for a in v.accounts.iter_mut().flatten() {
        a.lamports = u64::MAX;
        a.rent_epoch = u64::MAX;
        a.space = Some(u64::MAX);
    }
    let (_, got) = decode_vault_snapshot(&encode_vault_snapshot(&keys, &v).unwrap()).unwrap();
    assert_eq!(got, v);
    let many: Vec<_> = (0..101u8).map(|i| [i; 32]).collect();
    let snapshot = AccountSnapshot {
        context_slot: 1,
        accounts: vec![None; 101],
    };
    assert_eq!(
        encode_vault_snapshot(&many, &snapshot),
        Err(ConservationError::Cap)
    );
    let mut body = source_value();
    body["keys"] = serde_json::to_value(many).unwrap();
    body["accounts"] = serde_json::json!(vec![None::<u8>; 101]);
    assert_eq!(
        decode_vault_snapshot(&source_body(&serde_json::to_vec(&body).unwrap())),
        Err(ConservationError::Cap)
    );
    assert_eq!(
        decode_vault_snapshot(&vec![b' '; 16 * 1024 * 1024 + 1]),
        Err(ConservationError::Cap)
    );
    let mut huge = v;
    huge.accounts[0].as_mut().unwrap().data = vec![0; 16 * 1024 * 1024 + 1];
    assert_eq!(
        encode_vault_snapshot(&keys, &huge),
        Err(ConservationError::Cap)
    );
}
fn change_market(c: &mut CensusSnapshot, f: impl FnOnce(&mut Market)) {
    use anchor_lang::{AccountDeserialize, Discriminator};
    let row = c
        .accounts
        .iter_mut()
        .find(|r| r.account.data.starts_with(Market::DISCRIMINATOR))
        .unwrap();
    let mut m = Market::try_deserialize(&mut row.account.data.as_slice()).unwrap();
    f(&mut m);
    *row = self::row(Pubkey::new_from_array(row.pubkey), &m);
}
#[test]
fn coherent_component_bounds_and_deficit_refused() {
    let (p, c, v) = fixture();
    for mode in 0..4 {
        let mut p = p.clone();
        let mut c = c.clone();
        let m = p.markets.values_mut().next().unwrap();
        match mode {
            0 => m.paid_winnings = 91,
            1 => m.paid_cashback = 3,
            2 => m.treasury_withdrawn = 6,
            _ => m.paid_refunds = 101,
        };
        change_market(&mut c, |a| {
            a.paid_winnings = m.paid_winnings as u64;
            a.paid_cashback = m.paid_cashback as u64;
            a.treasury_withdrawn = m.treasury_withdrawn as u64;
            a.paid_refunds = m.paid_refunds as u64;
        });
        assert_eq!(
            prove_conservation(&p, &c, &v),
            Err(ConservationError::Counters)
        );
    }
    let mut v = v;
    for r in v.accounts.iter_mut().flatten() {
        let mut a = Account::unpack(&r.data).unwrap();
        a.amount -= 1;
        Account::pack(a, &mut r.data).unwrap();
    }
    assert_eq!(
        prove_conservation(&p, &c, &v),
        Err(ConservationError::Counters)
    );
}
#[test]
fn checked_position_share_aggregate_overflow() {
    use anchor_lang::{AccountDeserialize, Discriminator};
    let (mut p, mut c, v) = fixture();
    let market = *p.markets.keys().next().unwrap();
    p.markets.get_mut(&market).unwrap().outcomes[0].s = u128::MAX;
    change_market(&mut c, |m| m.outcomes[0].s = u128::MAX);
    let row = c
        .accounts
        .iter_mut()
        .find(|r| r.account.data.starts_with(Position::DISCRIMINATOR))
        .unwrap();
    let mut a = Position::try_deserialize(&mut row.account.data.as_slice()).unwrap();
    a.shares[0] = u128::MAX;
    *row = self::row(Pubkey::new_from_array(row.pubkey), &a);
    p.positions.values_mut().next().unwrap().shares[0] = u128::MAX;
    let authority = Pubkey::new_from_array([42; 32]);
    let (key, bump) = pda(&[state::seeds::POSITION, &market, authority.as_ref()]);
    a.authority = authority;
    a.rent_refund_to = authority;
    a.bump = bump;
    a.shares[0] = 1;
    a.gross_paid = 0;
    a.cashback_accrued = 0;
    a.buy_count = 0;
    c.accounts.push(self::row(key, &a));
    p.positions.insert(
        (market, authority.to_bytes()),
        PositionAccounting {
            shares: a.shares,
            ..PositionAccounting::default()
        },
    );
    assert_eq!(
        prove_conservation(&p, &c, &v),
        Err(ConservationError::Overflow)
    );
}
#[test]
fn unswept_accrual_without_ledger_is_available() {
    use anchor_lang::{AccountDeserialize, Discriminator};
    let (mut p, mut c, mut v) = fixture();
    let m = p.markets.values_mut().next().unwrap();
    m.referral_swept = 0;
    m.accruals.values_mut().next().unwrap().swept = false;
    change_market(&mut c, |m| m.referral_swept = 0);
    c.accounts
        .retain(|r| !r.account.data.starts_with(ReferrerLedger::DISCRIMINATOR));
    let r = c
        .accounts
        .iter_mut()
        .find(|r| r.account.data.starts_with(ReferralAccrual::DISCRIMINATOR))
        .unwrap();
    let mut a = ReferralAccrual::try_deserialize(&mut r.account.data.as_slice()).unwrap();
    a.swept = false;
    *r = row(Pubkey::new_from_array(r.pubkey), &a);
    let ledger = p.referrers.values().next().unwrap().subject;
    p.subjects.remove(&ledger);
    *p.referrers.values_mut().next().unwrap() = ReferrerAccounting {
        accrued: 3,
        unswept: 3,
        ..ReferrerAccounting::default()
    };
    c.targets.retain(|k|!matches!(k,flashpoint_keeper::indexer::SemanticEventKey::Subject{subject,..} if *subject==ledger));
    let keys = vault_keys(&c).unwrap();
    let market = *p.markets.keys().next().unwrap();
    let vk = pda(&[state::seeds::VAULT, &market]).0.to_bytes();
    for (k, r) in keys.iter().zip(v.accounts.iter_mut()) {
        let r = r.as_mut().unwrap();
        let mut a = Account::unpack(&r.data).unwrap();
        a.amount = if *k == vk { 100 } else { 0 };
        Account::pack(a, &mut r.data).unwrap();
    }
    assert!(prove_conservation(&p, &c, &v)
        .unwrap()
        .donation_surplus
        .values()
        .all(|s| *s == 0));
}
#[test]
fn void_refund_obligation_independent_of_cashback() {
    use anchor_lang::Discriminator;
    let (mut p, mut c, mut v) = fixture();
    let m = p.markets.values_mut().next().unwrap();
    m.status = state::status::VOID;
    m.r_final = 0;
    m.s_winner = 0;
    m.referral_swept = 0;
    m.accruals.values_mut().next().unwrap().swept = false;
    change_market(&mut c, |m| {
        m.status = state::status::VOID;
        m.r_final = 0;
        m.s_winner = 0;
        m.referral_swept = 0;
    });
    // Reuse the independently tested no-ledger unswept shape, with an existing
    // zero ledger here: no market sweep or claim liability exists in VOID.
    use anchor_lang::AccountDeserialize;
    for r in &mut c.accounts {
        if r.account.data.starts_with(ReferralAccrual::DISCRIMINATOR) {
            let mut a = ReferralAccrual::try_deserialize(&mut r.account.data.as_slice()).unwrap();
            a.swept = false;
            *r = row(Pubkey::new_from_array(r.pubkey), &a);
        } else if r.account.data.starts_with(ReferrerLedger::DISCRIMINATOR) {
            let mut a = ReferrerLedger::try_deserialize(&mut r.account.data.as_slice()).unwrap();
            a.balance = 0;
            *r = row(Pubkey::new_from_array(r.pubkey), &a);
        }
    }
    let r = p.referrers.values_mut().next().unwrap();
    r.swept = 0;
    r.claimable = 0;
    r.unswept = 3;
    let keys = vault_keys(&c).unwrap();
    let market = *p.markets.keys().next().unwrap();
    let vk = pda(&[state::seeds::VAULT, &market]).0.to_bytes();
    for (k, r) in keys.iter().zip(v.accounts.iter_mut()) {
        let r = r.as_mut().unwrap();
        let mut a = Account::unpack(&r.data).unwrap();
        a.amount = if *k == vk { 100 } else { 0 };
        Account::pack(a, &mut r.data).unwrap();
    }
    assert!(prove_conservation(&p, &c, &v)
        .unwrap()
        .donation_surplus
        .values()
        .all(|s| *s == 0));
}

fn eventless_accounts(c: &mut CensusSnapshot, position: Position, accrual: ReferralAccrual) {
    let mk = Pubkey::new_from_array(fixture().0.markets.keys().next().copied().unwrap());
    let who = Pubkey::new_from_array([44; 32]);
    let (pk, pb) = pda(&[state::seeds::POSITION, mk.as_ref(), who.as_ref()]);
    let (ak, ab) = pda(&[state::seeds::REFERRAL_ACCRUAL, mk.as_ref(), who.as_ref()]);
    c.accounts.push(row(
        pk,
        &Position {
            version: 1,
            bump: pb,
            market: mk,
            authority: who,
            rent_refund_to: who,
            ..position
        },
    ));
    c.accounts.push(row(
        ak,
        &ReferralAccrual {
            version: 1,
            bump: ab,
            market: mk,
            referrer: who,
            ..accrual
        },
    ));
    *c = validate_census(
        &ProgramAccountSnapshot {
            context_slot: 10,
            accounts: c.accounts.clone(),
        },
        &[7; 32],
        10,
        10000,
    )
    .unwrap();
}
#[test]
fn eventless_zero_accounts_do_not_create_activity() {
    let (p, mut c, v) = fixture();
    eventless_accounts(&mut c, Position::default(), ReferralAccrual::default());
    assert!(prove_conservation(&p, &c, &v).is_ok());
    assert_eq!(p.positions.len(), 1);
    assert_eq!(p.markets.values().next().unwrap().buy_count, 1);
}
#[test]
fn eventless_nonzero_or_executed_accounts_refused() {
    let mut share = Position::default();
    share.shares[0] = 1;
    for position in [
        share,
        Position {
            gross_paid: 1,
            ..Default::default()
        },
        Position {
            cashback_accrued: 1,
            ..Default::default()
        },
        Position {
            buy_count: 1,
            ..Default::default()
        },
        Position {
            settled: true,
            ..Default::default()
        },
    ] {
        let (p, mut c, v) = fixture();
        eventless_accounts(&mut c, position, ReferralAccrual::default());
        assert_eq!(
            prove_conservation(&p, &c, &v),
            Err(ConservationError::Unavailable)
        );
    }
    for accrual in [ReferralAccrual {
        amount: 1,
        ..Default::default()
    }] {
        let (p, mut c, v) = fixture();
        eventless_accounts(&mut c, Position::default(), accrual);
        assert_eq!(
            prove_conservation(&p, &c, &v),
            Err(ConservationError::Unavailable)
        );
    }
}

#[test]
fn zero_sweep_requires_event_flag_ledger_and_sequence() {
    let (mut p, mut c, v) = fixture();
    let mk = *p.markets.keys().next().unwrap();
    let who = Pubkey::new_from_array([44; 32]);
    let (lk, lb) = pda(&[state::seeds::REFERRER_LEDGER, who.as_ref()]);
    c.accounts.push(row(
        lk,
        &ReferrerLedger {
            version: 1,
            bump: lb,
            referrer: who,
            ..Default::default()
        },
    ));
    eventless_accounts(
        &mut c,
        Position::default(),
        ReferralAccrual {
            swept: true,
            ..Default::default()
        },
    );
    c = validate_census(
        &ProgramAccountSnapshot {
            context_slot: 10,
            accounts: c.accounts.clone(),
        },
        &[7; 32],
        10,
        10000,
    )
    .unwrap();
    p.subjects.insert(lk.to_bytes(), 0);
    p.referrers.insert(
        who.to_bytes(),
        ReferrerAccounting {
            subject: lk.to_bytes(),
            ..Default::default()
        },
    );
    p.markets.get_mut(&mk).unwrap().accruals.insert(
        who.to_bytes(),
        AccrualAccounting {
            amount: 0,
            swept: true,
        },
    );
    assert!(prove_conservation(&p, &c, &v).is_ok());
    let original = p.clone();
    p.markets
        .get_mut(&mk)
        .unwrap()
        .accruals
        .get_mut(&who.to_bytes())
        .unwrap()
        .swept = false;
    assert_eq!(
        prove_conservation(&p, &c, &v),
        Err(ConservationError::Mismatch)
    );
    p = original.clone();
    p.referrers.remove(&who.to_bytes());
    assert_eq!(
        prove_conservation(&p, &c, &v),
        Err(ConservationError::Unavailable)
    );
    p = original;
    p.markets.get_mut(&mk).unwrap().event_seq += 1;
    assert_eq!(
        prove_conservation(&p, &c, &v),
        Err(ConservationError::Unavailable)
    );
}
#[test]
fn eventless_zero_accounts_still_require_strict_census() {
    let (p, mut c, v) = fixture();
    eventless_accounts(&mut c, Position::default(), ReferralAccrual::default());
    let original = c.clone();
    c.accounts.last_mut().unwrap().account.owner = [99; 32];
    assert_eq!(
        prove_conservation(&p, &c, &v),
        Err(ConservationError::Census)
    );
    c = original;
    c.accounts.last_mut().unwrap().pubkey = [99; 32];
    assert_eq!(
        prove_conservation(&p, &c, &v),
        Err(ConservationError::Census)
    );
}
