use super::*;
use market_client::bonus::{layout, CAP_Q};

const T0: i64 = 1_800_000_000;

pub(super) fn wallet(index: u8) -> Pubkey {
    Pubkey::new_from_array([index + 1; 32])
}

// The program's own late_bonus scenario: three wallets, nine buys, a 300 s VAR
// pause, resolved for outcome 1 after the last pause.
const PLAN: [(u8, u8, u128, u64, i64); 9] = [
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

fn timeline() -> Vec<TimelineEvent> {
    // Enabled while paused; the resume opens the market at T0.
    let mut events = vec![
        TimelineEvent::Paused { unix_ts: T0 },
        TimelineEvent::LateBonusEnabled { unix_ts: T0 },
        TimelineEvent::Resumed { unix_ts: T0 },
    ];
    for (index, &(who, outcome, shares, gross, at)) in PLAN.iter().enumerate() {
        if index == 4 {
            events.push(TimelineEvent::Paused { unix_ts: T0 + 400 });
            events.push(TimelineEvent::Resumed { unix_ts: T0 + 700 });
        }
        events.push(TimelineEvent::Bought {
            unix_ts: T0 + at,
            authority: wallet(who),
            outcome,
            shares,
            gross,
        });
    }
    events.push(TimelineEvent::Paused {
        unix_ts: T0 + 1_500,
    });
    events
}

/// The accounts the program would hold after the scenario, resolved or not.
pub(super) fn accounts(resolved: bool) -> (Market, Vec<Position>, Vec<WalletRecord>) {
    let replayed = replay_records(&timeline()).unwrap();
    let records: Vec<BuyRecord> = replayed.iter().map(|row| row.record).collect();
    let mut market = Market {
        k: 2,
        buy_count: 9,
        ..Market::default()
    };
    let mut positions: Vec<Position> = (0..3)
        .map(|who| Position {
            authority: wallet(who),
            ..Position::default()
        })
        .collect();
    let mut reserve = 0_u64;
    for (row, &(who, outcome, ..)) in replayed.iter().zip(&PLAN) {
        let position = &mut positions[usize::from(who)];
        position.shares[usize::from(outcome)] += row.record.shares;
        position.buy_count += 1;
        let own: Vec<BuyRecord> = replayed
            .iter()
            .take_while(|other| !std::ptr::eq(*other, row))
            .chain([row])
            .filter(|other| other.authority == row.authority)
            .map(|other| other.record)
            .collect();
        position._reserved = bonus::encode_position_chain(&chain_of(&own));
        market.outcomes[usize::from(outcome)].s += row.record.shares;
        reserve += row.record.gross - row.record.gross.div_ceil(50);
    }
    let mut value = MarketBonus {
        rule: bonus::RULE_LATE_BONUS,
        open_secs: 1_200,
        last_resume_ts: T0 + 700,
        buy_chain: chain_of(&records),
        ..MarketBonus::default()
    };
    if resolved {
        market.status = status::RESOLVED;
        market.winning_outcome = 1;
        market.r_final = reserve;
        market.s_winner = market.outcomes[1].s;
        value.resolved_ts = T0 + 1_600;
    } else {
        market.status = status::PAUSED;
    }
    market._reserved = value.encode();
    (market, positions, replayed)
}

#[test]
fn replay_matches_the_program_open_time_clock() {
    let replayed = replay_records(&timeline()).unwrap();
    let since: Vec<u32> = replayed.iter().map(|row| row.record.since).collect();
    assert_eq!(since, [10, 60, 200, 300, 500, 700, 1_000, 1_150, 1_190]);
    assert_eq!(replayed[4].authority, wallet(1));
}

// inventory: negative
#[test]
fn replay_refuses_events_before_or_after_a_misplaced_enable() {
    let mut early = timeline();
    early.remove(1);
    assert_eq!(replay_records(&early), Err(BonusKeeperError::Timeline));
    let mut twice = timeline();
    twice.insert(2, TimelineEvent::LateBonusEnabled { unix_ts: T0 });
    assert_eq!(replay_records(&twice), Err(BonusKeeperError::Timeline));
    // The program enables only a paused market.
    let mut open = timeline();
    open.remove(0);
    assert_eq!(replay_records(&open), Err(BonusKeeperError::Timeline));
    let mut late = timeline();
    late.insert(5, TimelineEvent::LateBonusEnabled { unix_ts: T0 + 100 });
    assert_eq!(replay_records(&late), Err(BonusKeeperError::Timeline));
}

#[test]
fn a_pause_on_a_backward_clock_adds_nothing() {
    let events = [
        TimelineEvent::Paused { unix_ts: T0 - 30 },
        TimelineEvent::LateBonusEnabled { unix_ts: T0 - 20 },
        TimelineEvent::Resumed { unix_ts: T0 },
        TimelineEvent::Paused { unix_ts: T0 - 5 },
        TimelineEvent::Resumed { unix_ts: T0 + 10 },
        TimelineEvent::Bought {
            unix_ts: T0 + 15,
            authority: wallet(0),
            outcome: 0,
            shares: 1,
            gross: 1,
        },
    ];
    assert_eq!(replay_records(&events).unwrap()[0].record.since, 5);
}

#[test]
fn records_check_against_market_and_position_chains() {
    let (market, positions, replayed) = accounts(false);
    assert_eq!(market_records(&market, &replayed).unwrap().len(), 9);
    for position in &positions {
        let own = position_records(&market, position, &replayed).unwrap();
        assert_eq!(u32::try_from(own.len()).unwrap(), position.buy_count);
    }
}

// inventory: negative
#[test]
fn a_wrong_timestamp_or_a_missing_buy_is_a_chain_mismatch() {
    let (market, positions, replayed) = accounts(false);
    let mut shifted = timeline();
    if let TimelineEvent::Bought { unix_ts, .. } = &mut shifted[4] {
        *unix_ts += 1;
    }
    let wrong = replay_records(&shifted).unwrap();
    assert_eq!(
        market_records(&market, &wrong),
        Err(BonusKeeperError::ChainMismatch)
    );
    // The shifted buy is wallet 1's first.
    assert_eq!(
        position_records(&market, &positions[1], &wrong),
        Err(BonusKeeperError::ChainMismatch)
    );
    let missing = &replayed[..8];
    assert_eq!(
        market_records(&market, missing),
        Err(BonusKeeperError::ChainMismatch)
    );
    assert_eq!(
        position_records(&market, &positions[2], missing),
        Err(BonusKeeperError::ChainMismatch)
    );
    let status_quo = Market {
        _reserved: [0; layout::MARKET_RESERVED],
        ..market
    };
    assert_eq!(
        market_records(&status_quo, &replayed),
        Err(BonusKeeperError::NotLateBonus)
    );
}

#[test]
fn crank_plan_is_the_keeper_level_in_batches() {
    let (market, _, replayed) = accounts(true);
    let records = market_records(&market, &replayed).unwrap();
    let plan = plan_crank(&market, &records, 4).unwrap();
    assert!(plan.lam > 0 && plan.lam <= CAP_Q);
    assert_eq!(
        plan.lam,
        bonus::find_lam(&records, &frozen(&market).unwrap()).unwrap()
    );
    let sizes: Vec<usize> = plan.batches.iter().map(Vec::len).collect();
    assert_eq!(sizes, [4, 4, 1]);
    assert_eq!(plan.batches.concat(), records);
}

// inventory: negative
#[test]
fn crank_plan_needs_a_resolved_market_and_its_own_records() {
    let (open, _, replayed) = accounts(false);
    let records = market_records(&open, &replayed).unwrap();
    assert_eq!(
        plan_crank(&open, &records, 27),
        Err(BonusKeeperError::NotResolved)
    );
    let (market, _, _) = accounts(true);
    assert_eq!(
        plan_crank(&market, &records[..8], 27),
        Err(BonusKeeperError::Pass)
    );
    assert_eq!(
        plan_crank(&market, &records, 0),
        Err(BonusKeeperError::Pass)
    );
}
