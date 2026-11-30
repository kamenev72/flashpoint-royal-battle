use super::*;
use crate::engine::{self, cell};
use crate::state::battle_state as bs;
use anchor_lang::prelude::Pubkey;
use bytemuck::Zeroable;

const T0: i64 = 1_000_000;
const ENTRY: u64 = 5_000_000; // 5 USDC
const W: i64 = 60;

fn params() -> Params {
    Params {
        battle_id: 7,
        match_id: [1; 32],
        rules_hash: [2; 32],
        entry_amount: ENTRY,
        min_players: 2,
        join_deadline: T0 + 100,
        window_secs: W,
        delta_secs: 10,
    }
}

fn battle() -> Box<Battle> {
    let mut b: Box<Battle> = Box::new(Battle::zeroed());
    create(&mut b, &params(), T0).unwrap();
    b
}

/// A fresh entry account, as `init` leaves it; `join` fills it.
fn entry() -> Entry {
    Entry {
        battle: Pubkey::default(),
        player: Pubkey::default(),
        lives: 0,
        cursor: 0,
        claimed: false,
        refunded: false,
        bump: 0,
        picks: [0; MAX_ROUNDS],
        tickets: 0,
    }
}

/// A player joined with `tickets` tickets at T0 + 1.
fn joined(b: &mut Battle, tickets: u32) -> Entry {
    let mut e = entry();
    assert_eq!(
        join(b, &mut e, tickets, T0 + 1).unwrap(),
        u64::from(tickets) * ENTRY
    );
    e
}

/// Battle with one player per element, holding that many tickets, started at T0 + 100.
fn live_tickets(tickets: &[u32]) -> (Box<Battle>, Vec<Entry>) {
    let mut b = battle();
    let es = tickets.iter().map(|&t| joined(&mut b, t)).collect();
    assert!(start(&mut b, T0 + 100).unwrap());
    (b, es)
}

/// Battle with `n` players of one ticket each, started at T0 + 100.
fn live(n: usize) -> (Box<Battle>, Vec<Entry>) {
    live_tickets(&vec![1; n])
}

fn no_tie(_: &[u32; 3]) -> u64 {
    panic!("unexpected tie")
}

macro_rules! assert_err {
    ($e:expr, $v:ident) => {
        match $e {
            Err(E::$v) => {}
            other => panic!("expected {}, got {:?}", stringify!($v), other.map(|_| ())),
        }
    };
}

#[test]
fn create_rejects_bad_params() {
    let mut b: Box<Battle> = Box::new(Battle::zeroed());
    let mut p = params();
    p.entry_amount = 0;
    assert_err!(create(&mut b, &p, T0), InvalidEntryAmount);
    let mut p = params();
    p.min_players = 1;
    assert_err!(create(&mut b, &p, T0), InvalidMinPlayers);
    let mut p = params();
    p.join_deadline = T0;
    assert_err!(create(&mut b, &p, T0), InvalidDeadline);
    let mut p = params();
    p.window_secs = 4;
    assert_err!(create(&mut b, &p, T0), InvalidWindow);
    let mut p = params();
    p.delta_secs = -1;
    assert_err!(create(&mut b, &p, T0), InvalidWindow);
}

#[test]
fn join_only_before_deadline_and_start_needs_minimum() {
    let mut b = battle();
    let mut e = entry();
    join(&mut b, &mut e, 1, T0 + 99).unwrap();
    assert_err!(join(&mut b, &mut entry(), 1, T0 + 100), JoinClosed);
    assert_err!(start(&mut b, T0 + 99), JoinStillOpen);
    // One player, minimum two: start cancels, and every entry is refundable once.
    assert!(!start(&mut b, T0 + 100).unwrap());
    assert_eq!(b.state, bs::CANCELLED);
    assert_eq!(b.cancel_reason, cr::TOO_FEW_PLAYERS);
    assert_eq!(refund(&mut b, &mut e).unwrap(), ENTRY);
    assert_err!(refund(&mut b, &mut e), AlreadyRefunded);
    assert_err!(join(&mut b, &mut entry(), 1, T0 + 1), NotJoining);
}

#[test]
fn picks_only_inside_window_once_and_in_range() {
    let (mut b, mut es) = live(3);
    let k = open_round(&mut b, 0, 0, 0, 3, false, T0 + 200).unwrap();
    assert_err!(
        submit_pick(&mut b, &mut es[0], k, 0, T0 + 200),
        InvalidOutcome
    );
    assert_err!(
        submit_pick(&mut b, &mut es[0], k, 4, T0 + 200),
        InvalidOutcome
    );
    submit_pick(&mut b, &mut es[0], k, 1, T0 + 200 + W - 1).unwrap();
    assert_err!(
        submit_pick(&mut b, &mut es[0], k, 2, T0 + 201),
        AlreadyPicked
    );
    assert_err!(
        submit_pick(&mut b, &mut es[1], k, 2, T0 + 200 + W),
        WindowClosed
    );
    assert_err!(
        submit_pick(&mut b, &mut es[1], 5, 1, T0 + 201),
        RoundNotOpen
    );
    assert_eq!(b.rounds[0].tally, [1, 0, 0]);
}

#[test]
fn early_close_ends_the_window() {
    let (mut b, mut es) = live(2);
    let k = open_round(&mut b, 0, 0, 0, 3, false, T0 + 200).unwrap();
    close_window(&mut b, k, T0 + 210).unwrap();
    assert_err!(
        submit_pick(&mut b, &mut es[0], k, 1, T0 + 210),
        WindowClosed
    );
    assert_err!(close_window(&mut b, k, T0 + 211), WindowClosed);
}

#[test]
fn resolve_checks_window_order_and_half() {
    let (mut b, mut es) = live(2);
    let k = open_round(&mut b, 0, 0, 0, 3, false, T0 + 200).unwrap();
    submit_pick(&mut b, &mut es[0], k, 1, T0 + 201).unwrap();
    let end = T0 + 200 + W;
    assert_err!(
        resolve_round(&mut b, k, 1, end - 1, 1, end - 1, no_tie),
        WindowOpen
    );
    assert_err!(
        resolve_round(&mut b, k, 1, end + 1, 1, end, no_tie),
        EventTimeOutOfOrder
    );
    assert_err!(
        resolve_round(&mut b, k, 1, end + 20, 2, end + 20, no_tie),
        WrongHalf
    );
    assert_err!(
        resolve_round(&mut b, k, 4, end + 20, 1, end + 20, no_tie),
        InvalidOutcome
    );
    resolve_round(&mut b, k, 1, end + 20, 1, end + 20, no_tie).unwrap();
    assert_err!(
        resolve_round(&mut b, k, 1, end + 20, 1, end + 20, no_tie),
        RoundNotOpen
    );
    // Answers must not go back in match time.
    let k2 = open_round(&mut b, 0, 0, 0, 3, false, end + 20).unwrap();
    submit_pick(&mut b, &mut es[0], k2, 1, end + 21).unwrap();
    let t = end + 20 + W + 30;
    assert_err!(
        resolve_round(&mut b, k2, 1, end + 19, 1, t, no_tie),
        EventTimeOutOfOrder
    );
}

#[test]
fn same_event_rounds_apply_in_canonical_order() {
    // X (player 0) and Y (player 1) have one life each. Rounds A and B are answered by one
    // event: in A X is wrong and Y right, in B the reverse. A then B: X is out and B no longer
    // counts (lone survivor), so Y wins; B then A would make X the winner. Only the canonical
    // order (event time, round index) is accepted.
    for reversed in [false, true] {
        let (mut b, mut es) = live(2);
        halftime(&mut b).unwrap();
        let t = T0 + 200;
        let a = open_round(&mut b, 0, 0, 0, 2, false, t).unwrap();
        let bb = open_round(&mut b, 0, 0, 0, 2, false, t).unwrap();
        for (p, k, o) in [(0, a, 2), (1, a, 1), (0, bb, 1), (1, bb, 2)] {
            submit_pick(&mut b, &mut es[p], k, o, t + 1).unwrap();
        }
        let ev = t + 300;
        if reversed {
            resolve_round(&mut b, bb, 1, ev, 2, ev, |_| 0).unwrap();
            assert_err!(
                resolve_round(&mut b, a, 1, ev, 2, ev, |_| 0),
                EventTimeOutOfOrder
            );
            assert_eq!(b.rounds[usize::from(a)].status, rs::OPEN);
        } else {
            let first = resolve_round(&mut b, a, 1, ev, 2, ev, |_| 0).unwrap();
            let second = resolve_round(&mut b, bb, 1, ev, 2, ev, |_| 0).unwrap();
            assert_eq!(
                (first.reason, second.reason, b.alive),
                (Reason::Counted, Reason::LoneSurvivor, 1)
            );
            end_match(&mut b, ev).unwrap();
            finalize(&mut b).unwrap();
            assert_err!(claim_prize(&mut b, &mut es[0]), PlayerOut);
            assert_eq!(
                claim_prize(&mut b, &mut es[1]).unwrap(),
                2 * ENTRY - 2 * ENTRY / 50
            );
        }
    }
}

#[test]
fn round_keeps_its_cause_seq() {
    let (mut b, _) = live(2);
    let k = open_round(&mut b, 4321, 0, 0, 3, false, T0 + 200).unwrap();
    assert_eq!(b.rounds[usize::from(k)].cause_seq, 4321);
}

#[test]
fn answer_in_first_window_is_void_and_free() {
    let (mut b, mut es) = live(2);
    let k = open_round(&mut b, 0, 0, 0, 3, false, T0 + 200).unwrap();
    submit_pick(&mut b, &mut es[0], k, 1, T0 + 201).unwrap();
    submit_pick(&mut b, &mut es[1], k, 2, T0 + 201).unwrap();
    // Event at open + W + delta - 1: void, nobody loses a life, no fee.
    let ev = T0 + 200 + W + 10 - 1;
    let a = resolve_round(&mut b, k, 1, ev, 1, ev, |_| 0).unwrap();
    assert_eq!(a.reason, Reason::Void);
    assert_eq!((a.fee, b.pot, b.alive), (0, 2 * ENTRY, 2));
}

#[test]
fn counted_round_takes_two_percent_and_the_only_life_of_the_wrong() {
    let (mut b, mut es) = live(3);
    let k = open_round(&mut b, 0, 0, 0, 3, false, T0 + 200).unwrap();
    submit_pick(&mut b, &mut es[0], k, 1, T0 + 201).unwrap();
    submit_pick(&mut b, &mut es[1], k, 2, T0 + 201).unwrap();
    submit_pick(&mut b, &mut es[2], k, 2, T0 + 201).unwrap();
    let ev = T0 + 200 + W + 10;
    let a = resolve_round(&mut b, k, 1, ev, 1, ev, no_tie).unwrap();
    assert_eq!(
        (a.reason, a.knocked_out, a.bonus),
        (Reason::Counted, 2, false)
    );
    assert_eq!(a.fee, 3 * ENTRY / 50);
    assert_eq!(b.pot + b.fee_total, 3 * ENTRY);
    sync(&mut es[1], &b);
    sync(&mut es[0], &b);
    assert_eq!((es[0].lives, es[1].lives), (1, 0));
    assert_eq!((b.hist[cell(1, &[0; 4])], b.alive), (1, 1));
}

#[test]
fn halftime_needs_first_half_rounds_closed_and_keeps_lives() {
    let (mut b, _) = live(2);
    let k = open_round(&mut b, 0, 0, 0, 3, false, T0 + 200).unwrap();
    open_round(&mut b, 0, 2, 1, 2, true, T0 + 200).unwrap();
    assert_err!(halftime(&mut b), FirstHalfRoundOpen);
    let ev = T0 + 400;
    resolve_round(&mut b, k, 3, ev, 1, ev, no_tie).unwrap();
    let before = b.hist;
    halftime(&mut b).unwrap();
    assert_eq!(b.hist, before, "halftime changes no lives (rule s1_h2)");
    assert_eq!(b.hist[cell(1, &[0; 4])], 2);
    assert_err!(halftime(&mut b), WrongHalf);
    // The red-card round crossed halftime and is answered in the second half.
    assert_err!(end_match(&mut b, ev), RoundsStillOpen);
    resolve_round(&mut b, 1, 2, ev + 1, 2, ev + 1, no_tie).unwrap();
    end_match(&mut b, ev + 2).unwrap();
}

/// Four players; one picks outcome 1, three pick 2; the answer is 1 (1 of 4 picks, fewer than a
/// third). Returns the battle after the round and the four entries, synced.
fn minority_round(open_in_second_half: bool) -> (Box<Battle>, Vec<Entry>, Applied) {
    let (mut b, mut es) = live(4);
    let t = T0 + 200;
    if open_in_second_half {
        halftime(&mut b).unwrap();
    }
    let k = open_round(&mut b, 0, 2, 1, 2, true, t).unwrap();
    assert_eq!(
        b.rounds[usize::from(k)].open_half,
        if open_in_second_half { 2 } else { 1 }
    );
    for (p, o) in [(0, 1), (1, 2), (2, 2), (3, 2)] {
        submit_pick(&mut b, &mut es[p], k, o, t + 1).unwrap();
    }
    if !open_in_second_half {
        halftime(&mut b).unwrap();
    }
    let ev = t + 300;
    let a = resolve_round(&mut b, k, 1, ev, 2, ev, no_tie).unwrap();
    for e in es.iter_mut() {
        sync(e, &b);
    }
    (b, es, a)
}

#[test]
fn second_half_minority_pick_gives_a_second_life() {
    let (mut b, mut es, a) = minority_round(true);
    assert_eq!(
        (a.reason, a.knocked_out, a.bonus),
        (Reason::Counted, 3, true)
    );
    assert_eq!(b.rounds[0].bonus, 1);
    assert_eq!(es.iter().map(|e| e.lives).collect::<Vec<_>>(), [2, 0, 0, 0]);
    assert_eq!((b.alive, b.hist[cell(2, &[0; 4])]), (1, 1));
    // The bonus life is on the histogram too: the next pick moves the entry out of its cell.
    let t = T0 + 600;
    let k = open_round(&mut b, 0, 0, 0, 3, false, t).unwrap();
    submit_pick(&mut b, &mut es[0], k, 3, t).unwrap();
    assert_eq!(b.rounds[usize::from(k)].slot, 0, "the freed slot");
    assert_eq!(b.hist[cell(2, &[3, 0, 0, 0])], 1);
}

#[test]
fn round_opened_in_the_first_half_gives_no_bonus() {
    // Same picks and answer, but the red-card round opened before halftime and crossed it.
    let (b, es, a) = minority_round(false);
    assert_eq!(
        (a.reason, a.knocked_out, a.bonus),
        (Reason::Counted, 3, false)
    );
    assert_eq!(b.rounds[0].bonus, 0);
    assert_eq!(es.iter().map(|e| e.lives).collect::<Vec<_>>(), [1, 0, 0, 0]);
    assert_eq!(b.hist[cell(1, &[0; 4])], 1);
}

#[test]
fn lone_survivor_stops_fees() {
    let (mut b, mut es) = live(2);
    let k = open_round(&mut b, 0, 0, 0, 2, false, T0 + 200).unwrap();
    submit_pick(&mut b, &mut es[0], k, 1, T0 + 201).unwrap();
    submit_pick(&mut b, &mut es[1], k, 2, T0 + 201).unwrap();
    let mut t = T0 + 300;
    // One pick each: a tie, so skipped picks would follow the hash; nobody skipped. Player 1
    // has one life and is out.
    resolve_round(&mut b, k, 1, t, 1, t, |_| 0).unwrap();
    assert_eq!(b.alive, 1);
    halftime(&mut b).unwrap();
    let pot = b.pot;
    let k = open_round(&mut b, 0, 0, 0, 2, false, t).unwrap();
    t += 100;
    let a = resolve_round(&mut b, k, 2, t, 2, t, |_| 0).unwrap();
    assert_eq!(a.reason, Reason::NobodyPicked);
    let k = open_round(&mut b, 0, 0, 0, 2, false, t).unwrap();
    submit_pick(&mut b, &mut es[0], k, 1, t).unwrap();
    assert_err!(submit_pick(&mut b, &mut es[1], k, 1, t), PlayerOut);
    t += 100;
    let a = resolve_round(&mut b, k, 2, t, 2, t, no_tie).unwrap();
    assert_eq!(a.reason, Reason::LoneSurvivor);
    assert_eq!(b.pot, pot);
    // A second-half round whose answer nobody picked qualifies by its tally, but it did not
    // count, so it records and announces no bonus.
    assert!(engine::bonus_eligible(&b.rounds[usize::from(k)].tally, 2));
    assert!(!a.bonus);
    assert_eq!(b.rounds[usize::from(k)].bonus, 0);
}

#[test]
fn everyone_wrong_round_gives_no_bonus_even_when_its_tally_qualifies() {
    // Second half, one life each. Round A: player 0 alone picks 1 (1 of 4 picks). Round B
    // knocks player 0 out first. A is then answered 1: nobody alive picked it, so the round is
    // EveryoneWrong; its tally still holds player 0's pick and qualifies, yet no bonus is given.
    let (mut b, mut es) = live(4);
    halftime(&mut b).unwrap();
    let t = T0 + 200;
    let ka = open_round(&mut b, 0, 0, 0, 2, false, t).unwrap();
    let kb = open_round(&mut b, 0, 0, 0, 2, false, t).unwrap();
    for (p, oa, ob) in [(0, 1, 2), (1, 2, 1), (2, 2, 1), (3, 2, 1)] {
        submit_pick(&mut b, &mut es[p], ka, oa, t + 1).unwrap();
        submit_pick(&mut b, &mut es[p], kb, ob, t + 1).unwrap();
    }
    let ev = t + 300;
    let a = resolve_round(&mut b, kb, 1, ev, 2, ev, no_tie).unwrap();
    assert_eq!((a.reason, a.knocked_out, b.alive), (Reason::Counted, 1, 3));
    let a = resolve_round(&mut b, ka, 1, ev + 1, 2, ev + 1, no_tie).unwrap();
    assert_eq!(
        (a.reason, a.bonus, b.alive),
        (Reason::EveryoneWrong, false, 3)
    );
    assert!(engine::bonus_eligible(&b.rounds[usize::from(ka)].tally, 1));
    assert_eq!(b.rounds[usize::from(ka)].bonus, 0);
    for e in es.iter_mut() {
        sync(e, &b);
    }
    assert_eq!(es.iter().map(|e| e.lives).collect::<Vec<_>>(), [0, 1, 1, 1]);
}

#[test]
fn full_cycle_conserves_money() {
    let (mut b, mut es) = live(8);
    let mut t = T0 + 200;
    // Round 0 (H1): players 0-6 pick 1, player 7 skips and follows the majority 1; all right.
    let k = open_round(&mut b, 0, 0, 0, 3, false, t).unwrap();
    for e in es.iter_mut().take(7) {
        submit_pick(&mut b, e, k, 1, t + 1).unwrap();
    }
    t += 300;
    let a = resolve_round(&mut b, k, 1, t, 1, t, no_tie).unwrap();
    assert_eq!((a.reason, a.bonus, b.alive), (Reason::Counted, false, 8));
    halftime(&mut b).unwrap();
    // Round 1 (H2, born after halftime): 0 and 1 pick 3, 2-5 pick 1, 6 picks 2, 7 skips. The
    // answer 3 has 2 of 7 picks, fewer than a third: 0 and 1 get a second life; the rest,
    // the skipper with them (majority 1), lose their only life.
    let k = open_round(&mut b, 0, 1, 2, 3, false, t).unwrap();
    for (p, o) in [(0, 3), (1, 3), (2, 1), (3, 1), (4, 1), (5, 1), (6, 2)] {
        submit_pick(&mut b, &mut es[p], k, o, t + 1).unwrap();
    }
    t += 300;
    let a = resolve_round(&mut b, k, 3, t, 2, t, no_tie).unwrap();
    assert_eq!((a.majority, a.reason, a.bonus), (1, Reason::Counted, true));
    assert_eq!((a.knocked_out, b.alive), (6, 2));
    // Round 2 (H2): a 1-1 tie, the hash makes 1 the majority; answer 1. Player 1 is wrong and
    // keeps the bonus life; 1 of 2 picks is not fewer than a third, so no bonus.
    let k = open_round(&mut b, 0, 0, 0, 2, false, t).unwrap();
    submit_pick(&mut b, &mut es[0], k, 1, t + 1).unwrap();
    submit_pick(&mut b, &mut es[1], k, 2, t + 1).unwrap();
    t += 300;
    let a = resolve_round(&mut b, k, 1, t, 2, t, |_| 0).unwrap();
    assert_eq!(
        (a.reason, a.bonus, a.knocked_out, b.alive),
        (Reason::Counted, false, 0, 2)
    );
    sync(&mut es[0], &b);
    sync(&mut es[1], &b);
    assert_eq!((es[0].lives, es[1].lives), (2, 1));
    assert_err!(finalize(&mut b), NotEnded);
    end_match(&mut b, t).unwrap();
    assert_err!(claim_prize(&mut b, &mut es[1]), NotFinal);
    let (prize, dust) = finalize(&mut b).unwrap();
    let mut paid = 0;
    for (p, e) in es.iter_mut().enumerate() {
        match claim_prize(&mut b, e) {
            Ok(x) => {
                assert!(p == 0 || p == 1);
                paid += x;
                assert_err!(claim_prize(&mut b, e), AlreadyClaimed);
            }
            Err(E::PlayerOut) => assert!(p > 1),
            Err(other) => panic!("{other:?}"),
        }
    }
    assert_eq!(paid, 2 * prize);
    let fee = take_fee(&mut b).unwrap();
    assert_eq!(fee, b.fee_total + dust);
    assert_err!(take_fee(&mut b), FeeAlreadyWithdrawn);
    assert_eq!(paid + fee, 8 * ENTRY);
    assert_err!(cancel(&mut b, true, cr::MATCH_CANCELLED, t), CannotCancel);
}

#[test]
fn cancel_rules() {
    // Keeper needs a match reason; strangers only after the timeouts.
    let mut b = battle();
    joined(&mut b, 1);
    assert_err!(
        cancel(&mut b, true, cr::TIMEOUT, T0 + 2),
        InvalidCancelReason
    );
    assert_err!(
        cancel(&mut b, false, 0, T0 + 100 + START_TIMEOUT_SECS - 1),
        CannotCancel
    );
    cancel(&mut b, false, 0, T0 + 100 + START_TIMEOUT_SECS).unwrap();
    assert_eq!(b.cancel_reason, cr::TIMEOUT);

    let (mut b, mut es) = live(2);
    let start_ts = b.started_at;
    assert_err!(
        cancel(&mut b, false, 0, start_ts + MATCH_TIMEOUT_SECS - 1),
        CannotCancel
    );
    cancel(&mut b, true, cr::MATCH_ABANDONED, start_ts + 10).unwrap();
    let total: u64 = es.iter_mut().map(|e| refund(&mut b, e).unwrap()).sum();
    assert_eq!(total, 2 * ENTRY);
    assert_err!(take_fee(&mut b), NotFinal);
    assert_err!(claim_prize(&mut b, &mut es[0]), NotFinal);
}

#[test]
fn cancel_voids_accrued_fees_and_never_overflows() {
    // A counted round accrues 2%; the keeper cancels: no fee, the pot is the entries again.
    let (mut b, mut es) = live(3);
    let t = T0 + 200;
    let k = open_round(&mut b, 0, 0, 0, 2, false, t).unwrap();
    for (p, o) in [(0, 1), (1, 1), (2, 2)] {
        submit_pick(&mut b, &mut es[p], k, o, t + 1).unwrap();
    }
    let t = t + 300;
    let a = resolve_round(&mut b, k, 1, t, 1, t, no_tie).unwrap();
    assert_eq!((a.reason, b.fee_total), (Reason::Counted, 3 * ENTRY / 50));
    cancel(&mut b, true, cr::MATCH_ABANDONED, t + 1).unwrap();
    assert_eq!((b.fee_total, b.pot), (0, 3 * ENTRY));
    let total: u64 = es.iter_mut().map(|e| refund(&mut b, e).unwrap()).sum();
    assert_eq!(total, 3 * ENTRY);

    // A join deadline at i64::MAX: the timeout saturates instead of overflowing, so a
    // stranger is refused (not a panic) and the keeper can still cancel for refunds.
    let mut b: Box<Battle> = Box::new(Battle::zeroed());
    let mut p = params();
    p.join_deadline = i64::MAX;
    create(&mut b, &p, T0).unwrap();
    joined(&mut b, 1);
    assert_err!(cancel(&mut b, false, 0, T0 + 2), CannotCancel);
    cancel(&mut b, true, cr::MATCH_CANCELLED, T0 + 2).unwrap();
    assert_eq!(b.state, bs::CANCELLED);
}

#[test]
fn claims_never_exceed_survivors() {
    let (mut b, mut es) = live(2);
    halftime(&mut b).unwrap();
    end_match(&mut b, T0 + 200).unwrap();
    finalize(&mut b).unwrap();
    assert_eq!(b.alive, 2);
    claim_prize(&mut b, &mut es[0]).unwrap();
    // As if a drifted replay had already paid every survivor: the second claim is refused.
    b.claimed = b.alive;
    assert_err!(claim_prize(&mut b, &mut es[1]), MoneyNotConserved);
    assert!(!es[1].claimed);

    // Tickets: survivors hold 2 and 3. With 3 of the 5 surviving tickets already paid, the
    // entry of 3 would exceed them and is refused; the entry of 2 is paid for both tickets.
    let (mut b, mut es) = live_tickets(&[2, 3]);
    halftime(&mut b).unwrap();
    end_match(&mut b, T0 + 200).unwrap();
    let (prize, _) = finalize(&mut b).unwrap();
    b.claimed = 3;
    assert_err!(claim_prize(&mut b, &mut es[1]), MoneyNotConserved);
    assert_eq!(claim_prize(&mut b, &mut es[0]).unwrap(), 2 * prize);
    assert_eq!(b.claimed, 5);
}

#[test]
fn refunds_never_exceed_entries() {
    let mut b = battle();
    let mut es = [joined(&mut b, 1), joined(&mut b, 3)];
    cancel(&mut b, true, cr::MATCH_CANCELLED, T0 + 2).unwrap();
    refund(&mut b, &mut es[0]).unwrap();
    // As if a refund had been counted twice: the next entry's three tickets would exceed the
    // four bought, so it is refused, not overpaid.
    b.refunded = 2;
    assert_err!(refund(&mut b, &mut es[1]), MoneyNotConserved);
    assert!(!es[1].refunded);
    b.refunded = 1;
    assert_eq!(refund(&mut b, &mut es[1]).unwrap(), 3 * ENTRY);
    assert_eq!(b.refunded, b.tickets);

    // The guard counts tickets, not players: after an entry of three tickets, the second
    // player's ticket is still refunded.
    let mut b = battle();
    let mut es = [joined(&mut b, 3), joined(&mut b, 1)];
    cancel(&mut b, true, cr::MATCH_CANCELLED, T0 + 2).unwrap();
    assert_eq!(refund(&mut b, &mut es[0]).unwrap(), 3 * ENTRY);
    assert_eq!(refund(&mut b, &mut es[1]).unwrap(), ENTRY);
    assert_eq!(b.refunded, 4);
}

#[test]
fn refund_only_when_cancelled() {
    let (mut b, mut es) = live(2);
    assert_err!(refund(&mut b, &mut es[0]), NotCancelled);
}

/// Shape of the public replay used by the FP-059 devnet lane: goals 55', 85', 90+3', all in
/// the second half, minute precision. Teams are illustrative: home scores at 55', away at 85'
/// and 90+3'. Set В births: next goal at 0' and 46' and after each goal; an equaliser round
/// for a team that falls behind, once per team per half. Seven rounds, one in the first half.
/// Player 0 is always right; player 1 always says "nobody".
#[test]
fn three_second_half_goals_replay() {
    let (mut b, mut es) = live(2);
    let kick = T0 + 100;
    let at = |min: i64| kick + min * 60;
    // H1: next goal 0' -> nobody (3) at the halftime whistle. Both right: counted, fee taken.
    let k = open_round(&mut b, 0, 0, 0, 3, false, at(0)).unwrap();
    submit_pick(&mut b, &mut es[0], k, 3, at(0)).unwrap();
    submit_pick(&mut b, &mut es[1], k, 3, at(0)).unwrap();
    resolve_round(&mut b, k, 3, at(45), 1, at(45), no_tie).unwrap();
    halftime(&mut b).unwrap();
    // H2: next goal 46' -> home (1) at 55'. Player 1 has one life: out. 1 of 2 picks is not
    // fewer than a third, so no bonus.
    let k = open_round(&mut b, 0, 0, 0, 3, false, at(46)).unwrap();
    submit_pick(&mut b, &mut es[0], k, 1, at(46)).unwrap();
    submit_pick(&mut b, &mut es[1], k, 3, at(46)).unwrap();
    resolve_round(&mut b, k, 1, at(55), 2, at(55), |_| 0).unwrap();
    assert_eq!(b.alive, 1);
    // 55': next goal, and an equaliser round for away (1 = yes, 2 = no).
    let ng = open_round(&mut b, 0, 0, 0, 3, false, at(55)).unwrap();
    let eq_away = open_round(&mut b, 0, 1, 2, 2, false, at(55)).unwrap();
    submit_pick(&mut b, &mut es[0], ng, 2, at(55)).unwrap();
    submit_pick(&mut b, &mut es[0], eq_away, 1, at(55)).unwrap();
    assert_err!(submit_pick(&mut b, &mut es[1], ng, 2, at(55)), PlayerOut);
    // 85': away equalises.
    resolve_round(&mut b, ng, 2, at(85), 2, at(85), no_tie).unwrap();
    resolve_round(&mut b, eq_away, 1, at(85), 2, at(85), no_tie).unwrap();
    let ng = open_round(&mut b, 0, 0, 0, 3, false, at(85)).unwrap();
    submit_pick(&mut b, &mut es[0], ng, 2, at(85)).unwrap();
    // 90+3': away leads; home gets its first equaliser round of this half.
    resolve_round(&mut b, ng, 2, at(93), 2, at(93), no_tie).unwrap();
    let ng = open_round(&mut b, 0, 0, 0, 3, false, at(93)).unwrap();
    let eq_home = open_round(&mut b, 0, 1, 1, 2, false, at(93)).unwrap();
    submit_pick(&mut b, &mut es[0], ng, 3, at(93)).unwrap();
    submit_pick(&mut b, &mut es[0], eq_home, 2, at(93)).unwrap();
    // Full-time whistle: "nobody" and "no".
    resolve_round(&mut b, ng, 3, at(95), 2, at(95), no_tie).unwrap();
    resolve_round(&mut b, eq_home, 2, at(95), 2, at(95), no_tie).unwrap();
    assert_eq!(b.rounds_len, 7);
    end_match(&mut b, at(96)).unwrap();
    let (prize, dust) = finalize(&mut b).unwrap();
    // Counted: 0' and 46'. Later rounds have one survivor and do not count.
    let f1 = crate::engine::round_fee(2 * ENTRY);
    let f2 = crate::engine::round_fee(2 * ENTRY - f1);
    assert_eq!(b.fee_total, f1 + f2);
    let reasons: Vec<u8> = (0..7).map(|k| b.rounds[k].reason).collect();
    assert_eq!(reasons, [1, 1, 5, 5, 5, 5, 5]);
    assert_eq!((b.alive, dust), (1, 0));
    assert_eq!(claim_prize(&mut b, &mut es[0]).unwrap(), prize);
    assert_eq!(prize + b.fee_total, 2 * ENTRY);
}

#[test]
fn join_buys_tickets_and_tops_up_until_the_deadline() {
    let mut b = battle();
    assert_err!(join(&mut b, &mut entry(), 0, T0 + 1), InvalidTickets);
    let mut e = entry();
    assert_eq!(join(&mut b, &mut e, 3, T0 + 1).unwrap(), 3 * ENTRY);
    assert_eq!((e.tickets, e.lives), (3, engine::START_LIVES));
    assert_err!(add_tickets(&mut b, &mut e, 0, T0 + 2), InvalidTickets);
    assert_eq!(add_tickets(&mut b, &mut e, 2, T0 + 99).unwrap(), 2 * ENTRY);
    assert_err!(add_tickets(&mut b, &mut e, 1, T0 + 100), JoinClosed);
    let other = joined(&mut b, 1);
    let start_cell = cell(engine::START_LIVES, &[0; 4]);
    assert_eq!(
        (
            e.tickets,
            other.tickets,
            b.players,
            b.tickets,
            b.alive,
            b.alive_wallets
        ),
        (5, 1, 2, 6, 6, 2)
    );
    assert_eq!((b.hist[start_cell], b.hist_wallets[start_cell]), (6, 2));
    // All tickets of the battle and their price must fit the counters.
    assert_err!(
        add_tickets(&mut b, &mut e, u32::MAX - 5, T0 + 2),
        BattleFull
    );
    assert_err!(join(&mut b, &mut entry(), u32::MAX, T0 + 2), BattleFull);
    assert_eq!((b.tickets, b.players, e.tickets), (6, 2, 5));
    assert!(start(&mut b, T0 + 100).unwrap());
    assert_eq!(b.pot, 6 * ENTRY);
    assert_err!(add_tickets(&mut b, &mut e, 1, T0 + 1), NotJoining);

    // The price of every ticket of the battle must fit in u64.
    let mut b: Box<Battle> = Box::new(Battle::zeroed());
    let mut p = params();
    p.entry_amount = u64::MAX / 4;
    create(&mut b, &p, T0).unwrap();
    let mut e = entry();
    join(&mut b, &mut e, 3, T0 + 1).unwrap();
    assert_err!(add_tickets(&mut b, &mut e, 2, T0 + 1), BattleFull);
    assert_err!(join(&mut b, &mut entry(), 2, T0 + 1), BattleFull);
    assert_eq!((b.tickets, e.tickets), (3, 3));
}

#[test]
fn minimum_players_counts_wallets_not_tickets() {
    let mut b = battle();
    let mut e = joined(&mut b, 5);
    assert!(!start(&mut b, T0 + 100).unwrap());
    assert_eq!(b.cancel_reason, cr::TOO_FEW_PLAYERS);
    assert_eq!(refund(&mut b, &mut e).unwrap(), 5 * ENTRY);
}

#[test]
fn tickets_weigh_the_majority_the_bonus_and_the_prize() {
    // Players hold 3, 1, 1, 1 and 4 tickets.
    let (mut b, mut es) = live_tickets(&[3, 1, 1, 1, 4]);
    let mut t = T0 + 200;
    // H1: player 0 picks 1 (3 tickets), players 1 and 2 pick 2 (2 tickets), player 3 skips,
    // player 4 picks 1. By tickets the majority is 1 (7 to 2), so the skipper follows 1.
    let k = open_round(&mut b, 0, 0, 0, 2, false, t).unwrap();
    for (p, o) in [(0, 1), (1, 2), (2, 2), (4, 1)] {
        submit_pick(&mut b, &mut es[p], k, o, t + 1).unwrap();
    }
    assert_eq!(b.rounds[usize::from(k)].tally, [7, 2, 0]);
    t += 300;
    let a = resolve_round(&mut b, k, 1, t, 1, t, no_tie).unwrap();
    assert_eq!(
        (a.majority, a.reason, a.knocked_out, a.knocked_out_wallets),
        (1, Reason::Counted, 2, 2)
    );
    assert_eq!((b.alive, b.alive_wallets), (8, 3));
    halftime(&mut b).unwrap();
    // H2: player 3 (1 ticket) picks 1, players 0 and 4 (7 tickets) pick 2; the answer is 1.
    // By players 1 of 3 picks is not fewer than a third; by tickets 1 of 8 is: a bonus.
    let k = open_round(&mut b, 0, 0, 0, 2, false, t).unwrap();
    for (p, o) in [(3, 1), (0, 2), (4, 2)] {
        submit_pick(&mut b, &mut es[p], k, o, t + 1).unwrap();
    }
    t += 300;
    let a = resolve_round(&mut b, k, 1, t, 2, t, no_tie).unwrap();
    assert_eq!(
        (a.reason, a.bonus, a.knocked_out, a.knocked_out_wallets),
        (Reason::Counted, true, 7, 2)
    );
    assert_eq!((b.alive, b.alive_wallets), (1, 1));
    sync(&mut es[3], &b);
    assert_eq!(es[3].lives, 2);
    end_match(&mut b, t).unwrap();
    let (prize, dust) = finalize(&mut b).unwrap();
    assert_eq!(claim_prize(&mut b, &mut es[3]).unwrap(), prize);
    assert_eq!(prize + dust + b.fee_total, 10 * ENTRY);
}

#[test]
fn lone_survivor_is_one_wallet_whatever_its_tickets() {
    // Player 0 holds 3 tickets, player 1 one; player 1 is knocked out. Player 0 alone then
    // plays on with 3 alive tickets: later rounds do not count and take no fee.
    let (mut b, mut es) = live_tickets(&[3, 1]);
    let mut t = T0 + 200;
    let k = open_round(&mut b, 0, 0, 0, 2, false, t).unwrap();
    submit_pick(&mut b, &mut es[0], k, 1, t + 1).unwrap();
    submit_pick(&mut b, &mut es[1], k, 2, t + 1).unwrap();
    t += 300;
    let a = resolve_round(&mut b, k, 1, t, 1, t, no_tie).unwrap();
    assert_eq!(
        (a.reason, b.alive, b.alive_wallets),
        (Reason::Counted, 3, 1)
    );
    let pot = b.pot;
    let k = open_round(&mut b, 0, 0, 0, 2, false, t).unwrap();
    submit_pick(&mut b, &mut es[0], k, 2, t + 1).unwrap();
    t += 300;
    let a = resolve_round(&mut b, k, 2, t, 1, t, no_tie).unwrap();
    assert_eq!((a.reason, a.fee, b.pot), (Reason::LoneSurvivor, 0, pot));
    halftime(&mut b).unwrap();
    end_match(&mut b, t).unwrap();
    let (prize, dust) = finalize(&mut b).unwrap();
    let paid = claim_prize(&mut b, &mut es[0]).unwrap();
    assert_eq!((paid, prize), (pot - dust, pot / 3));
    assert_eq!(paid + dust + b.fee_total, 4 * ENTRY);
}

#[test]
fn a_picked_entry_moves_all_its_tickets() {
    let (mut b, mut es) = live_tickets(&[4, 1]);
    let k = open_round(&mut b, 0, 0, 0, 3, false, T0 + 200).unwrap();
    submit_pick(&mut b, &mut es[0], k, 3, T0 + 201).unwrap();
    let slot = usize::from(b.rounds[usize::from(k)].slot);
    let mut picks = [0u8; 4];
    picks[slot] = 3;
    let (none, three) = (cell(1, &[0; 4]), cell(1, &picks));
    assert_eq!((b.hist[none], b.hist[three]), (1, 4));
    assert_eq!((b.hist_wallets[none], b.hist_wallets[three]), (1, 1));
    assert_eq!(b.rounds[usize::from(k)].tally, [0, 0, 4]);
}
