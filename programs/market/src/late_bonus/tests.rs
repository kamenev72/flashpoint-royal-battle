use super::*;
use crate::lifecycle;
use anchor_lang::AnchorSerialize;

const T0: i64 = 1_800_000_000;

fn code<T: core::fmt::Debug>(result: Result<T>) -> u32 {
    match result {
        Err(Error::AnchorError(error)) => error.error_code_number,
        other => panic!("expected an Anchor error, got {other:?}"),
    }
}

fn number(error: MarketError) -> u32 {
    error.into()
}

fn open_market() -> Market {
    Market {
        version: ACCOUNT_VERSION,
        status: status::OPEN,
        k: 2,
        event_seq: 1,
        ..Market::default()
    }
}

/// A rule-1 market that opened at `now`: enabled while paused, resumed at once.
fn bonus_market(now: i64) -> Market {
    let mut market = open_market();
    market.status = status::PAUSED;
    enable_state(&mut market, now).unwrap();
    note_resume(&mut market, now).unwrap();
    market.status = status::OPEN;
    market
}

fn read(market: &Market) -> MarketBonus {
    MarketBonus::decode(&market._reserved).unwrap()
}

/// Applies a buy's chain update the way `buy` does and returns its record.
fn buy(
    market: &mut Market,
    position: &mut Position,
    outcome: u8,
    shares: u128,
    gross: u64,
    now: i64,
) -> BuyRecord {
    let since =
        bonus::open_secs_at(read(market).open_secs, read(market).last_resume_ts, now).unwrap();
    let (market_bytes, position_bytes) = buy_chains(market, position, outcome, shares, gross, now)
        .unwrap()
        .expect("rule 1 writes chains");
    market._reserved = market_bytes;
    position._reserved = position_bytes;
    market.buy_count += 1;
    market.outcomes[usize::from(outcome)].s += shares;
    position.buy_count += 1;
    position.shares[usize::from(outcome)] += shares;
    position.gross_paid += gross;
    BuyRecord {
        outcome,
        since,
        shares,
        gross,
    }
}

#[test]
fn borsh_encoding_of_a_record_is_its_chain_preimage() {
    let record = BuyRecord {
        outcome: 1,
        since: 77,
        shares: (1 << 100) + 5,
        gross: 123_456_789,
    };
    let mut bytes = Vec::new();
    record.serialize(&mut bytes).unwrap();
    assert_eq!(bytes, record.to_bytes());
}

// inventory: negative
#[test]
fn enable_only_on_a_paused_market_before_its_first_buy() {
    // An open market is refused even without buys: a buy quoted under rule 0
    // must not land under rule 1.
    let mut open = open_market();
    assert_eq!(
        code(enable_state(&mut open, T0)),
        number(MarketError::InvalidStatus)
    );
    assert_eq!(open._reserved, [0; 128]);
    let mut market = open_market();
    market.status = status::PAUSED;
    enable_state(&mut market, T0).unwrap();
    assert_eq!(
        read(&market),
        MarketBonus {
            rule: RULE_LATE_BONUS,
            last_resume_ts: T0,
            ..MarketBonus::default()
        }
    );
    assert_eq!(market.event_seq, 2);
    assert_eq!(
        code(enable_state(&mut market, T0)),
        number(MarketError::BonusAlreadyEnabled)
    );

    let mut traded = open_market();
    traded.status = status::PAUSED;
    traded.buy_count = 1;
    assert_eq!(
        code(enable_state(&mut traded, T0)),
        number(MarketError::BonusHasBuys)
    );
    assert_eq!(traded._reserved, [0; 128]);
    for terminal in [status::RESOLVED, status::VOID] {
        let mut market = open_market();
        market.status = terminal;
        assert_eq!(
            code(enable_state(&mut market, T0)),
            number(MarketError::InvalidStatus)
        );
    }
    let mut dirty = open_market();
    dirty.status = status::PAUSED;
    dirty._reserved[100] = 1;
    assert_eq!(
        code(enable_state(&mut dirty, T0)),
        number(MarketError::BonusInvalidLayout)
    );
}

#[test]
fn open_time_counts_open_segments_only() {
    let mut market = bonus_market(T0);
    let mut position = Position::default();
    let first = buy(&mut market, &mut position, 0, 10, 10, T0 + 30);
    assert_eq!(first.since, 30);
    market.status = status::PAUSED;
    note_pause(&mut market, T0 + 60);
    assert_eq!(read(&market).open_secs, 60);
    // A VAR pause of 10 minutes does not count.
    note_resume(&mut market, T0 + 660).unwrap();
    // A fence: resume and pause at one timestamp add nothing.
    note_pause(&mut market, T0 + 660);
    assert_eq!(read(&market).open_secs, 60);
    note_resume(&mut market, T0 + 700).unwrap();
    let second = buy(&mut market, &mut position, 1, 10, 10, T0 + 800);
    assert_eq!(second.since, 160);
    note_pause(&mut market, T0 + 900);
    assert_eq!(read(&market).open_secs, 260);
    // A clock that steps back neither fails nor moves open time.
    note_resume(&mut market, T0 + 1_000).unwrap();
    note_pause(&mut market, T0 + 990);
    assert_eq!(read(&market).open_secs, 260);
    let chain = bonus::chain_step(&bonus::chain_step(&bonus::EMPTY_CHAIN, &first), &second);
    assert_eq!(read(&market).buy_chain, chain);
    assert_eq!(bonus::decode_position_chain(&position._reserved), Ok(chain));
}

#[test]
fn status_quo_markets_keep_their_bytes() {
    let mut market = open_market();
    let mut position = Position::default();
    assert_eq!(buy_chains(&market, &position, 0, 5, 5, T0).unwrap(), None);
    note_pause(&mut market, T0);
    note_resume(&mut market, T0).unwrap();
    note_resolve(&mut market, T0).unwrap();
    assert_eq!(market._reserved, [0; 128]);
    position.shares[0] = 9;
    market.status = status::RESOLVED;
    assert!(check_status_quo_claim(&market, 9).is_ok());
    assert_eq!(
        code(bonus_winnings(&market, &position, None, &[])),
        number(MarketError::BonusNotEnabled)
    );
}

// inventory: negative
#[test]
fn a_dirty_position_refuses_the_buy() {
    let market = bonus_market(T0);
    let mut position = Position::default();
    position._reserved[40] = 1;
    assert_eq!(
        code(buy_chains(&market, &position, 0, 5, 5, T0)),
        number(MarketError::BonusInvalidLayout)
    );
}

struct Scenario {
    market: Market,
    positions: Vec<Position>,
    records: Vec<BuyRecord>,
    own: Vec<Vec<BuyRecord>>,
}

/// Three wallets, buys on both outcomes over 20 open minutes with a VAR pause,
/// resolved for outcome 1 at the pause.
fn scenario() -> Scenario {
    let mut market = bonus_market(T0);
    let mut positions = vec![
        Position::default(),
        Position::default(),
        Position::default(),
    ];
    let mut own = vec![Vec::new(), Vec::new(), Vec::new()];
    let mut records = Vec::new();
    let plan: [(usize, u8, u128, u64, i64); 9] = [
        (0, 1, 3_000_000, 1_000_000, 10),
        (1, 0, 2_000_000, 1_500_000, 60),
        (2, 1, 1_500_000, 1_000_000, 200),
        (0, 0, 1_000_000, 900_000, 300),
        (1, 1, 1_000_000, 1_000_000, 800),
        (2, 0, 2_500_000, 2_000_000, 1_000),
        (1, 1, 600_000, 900_000, 1_300),
        (0, 1, 500_000, 1_000_000, 1_450),
        (2, 1, 400_000, 1_200_000, 1_490),
    ];
    let mut reserve = 0_u64;
    for (index, &(wallet, outcome, shares, gross, at)) in plan.iter().enumerate() {
        if index == 4 {
            // VAR: 5 minutes paused between the 4th and 5th buys.
            market.status = status::PAUSED;
            note_pause(&mut market, T0 + 400);
            note_resume(&mut market, T0 + 700).unwrap();
            market.status = status::OPEN;
        }
        let record = buy(
            &mut market,
            &mut positions[wallet],
            outcome,
            shares,
            gross,
            T0 + at,
        );
        records.push(record);
        own[wallet].push(record);
        reserve += gross - gross.div_ceil(50);
    }
    market.status = status::PAUSED;
    note_pause(&mut market, T0 + 1_500);
    market.status = status::RESOLVED;
    market.winning_outcome = 1;
    market.r_final = reserve;
    market.s_winner = market.outcomes[1].s;
    note_resolve(&mut market, T0 + 1_600).unwrap();
    for (position, list) in positions.iter_mut().zip(&own) {
        position.cashback_accrued = u64::try_from(list.len()).unwrap();
        market.cashback_accrued += position.cashback_accrued;
    }
    Scenario {
        market,
        positions,
        records,
        own,
    }
}

fn store_pass(market: &mut Market, scalars: Scalars) {
    let mut value = read(market);
    value.final_state = FINAL_PASS;
    value.scalars = scalars;
    market._reserved = value.encode();
}

fn as_pass(progress: &PassProgress) -> BonusPass {
    BonusPass {
        version: ACCOUNT_VERSION,
        lam: progress.lam,
        chain: progress.chain,
        count: progress.count,
        profit: progress.sums.profit,
        need: progress.sums.need,
        give: progress.sums.give,
        give_hi: progress.sums.give_hi,
        give_max: progress.sums.give_max,
        ..BonusPass::default()
    }
}

fn frozen_of(market: &Market) -> Frozen {
    frozen(market, &read(market))
}

/// A crank pass in batches of `batch` records, the way `bonus_batch` stores it.
fn crank(
    market: &Market,
    records: &[BuyRecord],
    lam: u128,
    batch: usize,
) -> Result<Option<Scalars>> {
    let mut pass: Option<BonusPass> = None;
    let mut found = None;
    for chunk in records.chunks(batch) {
        let expected = pass.as_ref().map_or(0, |pass| pass.count);
        let (progress, scalars) = batch_state(market, pass.as_ref(), lam, expected, chunk)?;
        pass = Some(as_pass(&progress));
        found = scalars;
    }
    Ok(found)
}

#[test]
fn records_in_the_scenario_match_the_open_time_clock() {
    let s = scenario();
    let since: Vec<u32> = s.records.iter().map(|record| record.since).collect();
    // 300 s of VAR pause are not open time; the last two buys sit inside the hold.
    assert_eq!(since, [10, 60, 200, 300, 500, 700, 1_000, 1_150, 1_190]);
    let value = read(&s.market);
    assert_eq!((value.open_secs, value.resolved_ts), (1_200, T0 + 1_600));
}

#[test]
fn full_cycle_conserves_the_reserve_and_pays_late_buyers() {
    let mut s = scenario();
    let frozen = frozen_of(&s.market);
    let lam = bonus::find_lam(&s.records, &frozen).unwrap();
    let scalars = crank(&s.market, &s.records, lam, 4)
        .unwrap()
        .expect("pass completes");
    assert!(scalars.tau > 0 && scalars.lam > 0);
    store_pass(&mut s.market, scalars);

    let mut paid = 0_u64;
    let mut cashback = 0_u64;
    let mut winnings = Vec::new();
    for (position, own) in s.positions.iter_mut().zip(&s.own) {
        let amount = bonus_winnings(&s.market, position, None, own).unwrap();
        let prepared = lifecycle::prepare_claim(&s.market, position, amount).unwrap();
        cashback += prepared.cashback;
        lifecycle::complete_resolved_claim(&mut s.market, position, prepared);
        assert!(position.settled);
        assert_eq!(
            code(bonus_winnings(&s.market, position, None, own)),
            number(MarketError::AlreadySettled)
        );
        paid += amount;
        winnings.push(amount);
    }
    assert_eq!(s.market.paid_winnings, paid);
    assert_eq!(s.market.paid_cashback, cashback);
    assert!(
        paid <= s.market.r_final,
        "paid {paid} of {}",
        s.market.r_final
    );
    // Only rounding stays locked: under one micro per winning buy, per winner, plus one.
    let winning_buys = s
        .records
        .iter()
        .filter(|record| record.outcome == 1)
        .count();
    let dust = s.market.r_final - paid;
    assert!(
        dust <= u64::try_from(winning_buys + s.positions.len() + 1).unwrap(),
        "dust {dust}"
    );

    // The same claims through the reference math, and against the status quo.
    let status_quo: Vec<u64> = s
        .positions
        .iter()
        .map(|position| {
            curve_math::claim_floor(s.market.r_final, position.shares[1], s.market.s_winner)
                .unwrap()
        })
        .collect();
    let expected: Vec<u64> = s
        .own
        .iter()
        .zip(&s.positions)
        .map(|(own, position)| {
            let adjustment: i128 = own
                .iter()
                .map(|record| bonus::adjustment(record, &frozen, &scalars).unwrap())
                .sum();
            bonus::claim_winnings(position.shares[1], &frozen, adjustment).unwrap()
        })
        .collect();
    assert_eq!(winnings, expected);
    // Buys inside the hold before the last pause get at most their 1x floor, never a bonus.
    let mut held = 0;
    for record in &s.records {
        if record.outcome == 1 && u64::from(record.since) + u64::from(bonus::HOLD_SECS) >= 1_200 {
            let base = curve_math::claim_floor(s.market.r_final, record.shares, s.market.s_winner)
                .unwrap();
            let need = i128::from(record.gross.saturating_sub(base));
            assert!(
                bonus::adjustment(record, &frozen, &scalars).unwrap() <= need,
                "{record:?}"
            );
            held += 1;
        }
    }
    assert_eq!(held, 2);
    // Wallet 0 bought first and pays tax; wallet 2's 200 s buy earns a bonus.
    assert!(winnings[0] < status_quo[0]);
    assert_ne!(winnings, status_quo);
}

// inventory: negative
#[test]
fn status_quo_claim_is_refused_for_a_winner_until_the_fallback() {
    let mut s = scenario();
    let winner = s.positions[0].clone();
    assert_eq!(
        code(check_status_quo_claim(&s.market, winner.shares[1])),
        number(MarketError::BonusNotFinal)
    );
    assert!(
        check_status_quo_claim(&s.market, 0).is_ok(),
        "cashback-only claims need no records"
    );
    let mut passed = s.market.clone();
    store_pass(&mut passed, Scalars::default());
    assert_eq!(
        code(check_status_quo_claim(&passed, winner.shares[1])),
        number(MarketError::BonusRecordsRequired)
    );

    assert_eq!(
        code(fallback_state(
            &mut s.market,
            T0 + 1_600 + bonus::FALLBACK_SECS - 1
        )),
        number(MarketError::BonusTooEarly)
    );
    fallback_state(&mut s.market, T0 + 1_600 + bonus::FALLBACK_SECS).unwrap();
    assert_eq!(read(&s.market).final_state, FINAL_FALLBACK);
    assert!(check_status_quo_claim(&s.market, winner.shares[1]).is_ok());
    // Records under the fallback pay exactly the status quo.
    let records_claim = bonus_winnings(&s.market, &winner, None, &s.own[0]).unwrap();
    assert_eq!(
        records_claim,
        curve_math::claim_floor(s.market.r_final, winner.shares[1], s.market.s_winner).unwrap()
    );
    assert_eq!(
        code(fallback_state(&mut s.market, i64::MAX)),
        number(MarketError::BonusAlreadyFinal)
    );
    assert_eq!(
        code(crank(&s.market, &s.records, 0, 27)),
        number(MarketError::BonusAlreadyFinal)
    );
}

// inventory: negative
#[test]
fn pass_refuses_wrong_state_level_count_and_records() {
    let s = scenario();
    let frozen = frozen_of(&s.market);
    let lam = bonus::find_lam(&s.records, &frozen).unwrap();

    let mut paused = s.market.clone();
    paused.status = status::PAUSED;
    assert_eq!(
        code(batch_state(&paused, None, lam, 0, &s.records)),
        number(MarketError::NotResolved)
    );
    assert_eq!(
        code(batch_state(&s.market, None, lam, 3, &s.records[..3])),
        number(MarketError::BonusPassMismatch)
    );
    let (progress, done) = batch_state(&s.market, None, lam, 0, &s.records[..3]).unwrap();
    assert!(done.is_none());
    let pass = as_pass(&progress);
    assert_eq!(
        code(batch_state(&s.market, Some(&pass), lam, 2, &s.records[3..])),
        number(MarketError::BonusPassMismatch)
    );
    assert_eq!(
        code(batch_state(
            &s.market,
            Some(&pass),
            lam + 1,
            3,
            &s.records[3..]
        )),
        number(MarketError::BonusPassMismatch)
    );
    let mut forged = s.records.clone();
    forged[5].gross += 1;
    assert_eq!(
        code(batch_state(&s.market, Some(&pass), lam, 3, &forged[3..])),
        number(MarketError::BonusChainMismatch)
    );
    let mut extra = s.records.clone();
    extra.push(s.records[0]);
    assert_eq!(
        code(batch_state(&s.market, Some(&pass), lam, 3, &extra[3..])),
        number(MarketError::BonusTooManyRecords)
    );
    assert_eq!(
        code(crank(&s.market, &s.records, lam + 1, 27)),
        number(MarketError::BonusLamTooHigh)
    );
    assert_eq!(
        code(crank(&s.market, &s.records, lam / 2, 27)),
        number(MarketError::BonusLamNotTight)
    );
    assert!(crank(&s.market, &s.records, lam, 1).unwrap().is_some());
}

// inventory: negative
#[test]
fn claims_need_final_scalars_and_their_own_records() {
    let mut s = scenario();
    assert_eq!(
        code(bonus_winnings(&s.market, &s.positions[0], None, &s.own[0])),
        number(MarketError::BonusNotFinal)
    );
    let frozen = frozen_of(&s.market);
    let lam = bonus::find_lam(&s.records, &frozen).unwrap();
    let scalars = crank(&s.market, &s.records, lam, 27).unwrap().unwrap();
    store_pass(&mut s.market, scalars);
    assert_eq!(
        code(bonus_winnings(&s.market, &s.positions[0], None, &s.own[1])),
        number(MarketError::BonusChainMismatch)
    );
    let mut partial = s.own[0].clone();
    partial.pop();
    assert_eq!(
        code(bonus_winnings(&s.market, &s.positions[0], None, &partial)),
        number(MarketError::BonusChainMismatch)
    );
    let mut swapped = s.own[0].clone();
    swapped.swap(0, 1);
    assert_eq!(
        code(bonus_winnings(&s.market, &s.positions[0], None, &swapped)),
        number(MarketError::BonusChainMismatch)
    );
}

#[test]
fn cursor_claim_equals_the_single_transaction_claim() {
    let mut s = scenario();
    let frozen = frozen_of(&s.market);
    let lam = bonus::find_lam(&s.records, &frozen).unwrap();
    let scalars = crank(&s.market, &s.records, lam, 27).unwrap().unwrap();
    store_pass(&mut s.market, scalars);
    let own = &s.own[0];
    let position = &s.positions[0];
    let whole = bonus_winnings(&s.market, position, None, own).unwrap();

    assert_eq!(
        code(feed_cursor_state(&s.market, position, None, 1, &own[..1])),
        number(MarketError::BonusPassMismatch)
    );
    let progress = feed_cursor_state(&s.market, position, None, 0, &own[..2]).unwrap();
    let cursor = ClaimCursor {
        version: ACCOUNT_VERSION,
        chain: progress.chain,
        count: progress.count,
        adjustment: progress.adjustment,
        winning_shares: progress.winning_shares,
        ..ClaimCursor::default()
    };
    assert_eq!(
        code(feed_cursor_state(
            &s.market,
            position,
            Some(&cursor),
            1,
            &own[2..]
        )),
        number(MarketError::BonusPassMismatch)
    );
    assert_eq!(
        bonus_winnings(&s.market, position, Some(&cursor), &own[2..]),
        Ok(whole)
    );
    assert_eq!(
        code(bonus_winnings(&s.market, position, Some(&cursor), own)),
        number(MarketError::BonusTooManyRecords)
    );
}

// inventory: negative
#[test]
fn valve_waits_thirty_days_and_never_beats_the_records_claim() {
    let mut s = scenario();
    let resolved = T0 + 1_600;
    assert_eq!(
        code(valve_winnings(
            &s.market,
            &s.positions[0],
            resolved + bonus::VALVE_SECS
        )),
        number(MarketError::BonusNotFinal)
    );
    let frozen = frozen_of(&s.market);
    let lam = bonus::find_lam(&s.records, &frozen).unwrap();
    let scalars = crank(&s.market, &s.records, lam, 27).unwrap().unwrap();
    store_pass(&mut s.market, scalars);
    assert_eq!(
        code(valve_winnings(
            &s.market,
            &s.positions[0],
            resolved + bonus::VALVE_SECS - 1
        )),
        number(MarketError::BonusTooEarly)
    );
    for (position, own) in s.positions.iter().zip(&s.own) {
        let valve = valve_winnings(&s.market, position, resolved + bonus::VALVE_SECS).unwrap();
        let records = bonus_winnings(&s.market, position, None, own).unwrap();
        assert!(
            valve <= records,
            "valve {valve} above records claim {records}"
        );
    }
    let mut settled = s.positions[0].clone();
    settled.settled = true;
    assert_eq!(
        code(valve_winnings(&s.market, &settled, i64::MAX)),
        number(MarketError::AlreadySettled)
    );
}
