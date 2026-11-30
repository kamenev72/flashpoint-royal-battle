//! Pure Battle rules: the lives histogram, majority with a hash tie-break, fee and prize math.
//!
//! The program never walks over players. Every alive player sits in one histogram cell keyed
//! by (lives, pick in each open round slot); applying a round is one pass over the cells, and
//! an entry catches up lazily by replaying the same steps (`replay_round`).
//! Host tests check both views against a direct per-player model of the rules.
//!
//! Lives follow rule s1_h2 (operator, 2026-11-18): one life for the whole match, halftime
//! changes nothing; in a round whose window opened in the second half, a right pick of an
//! outcome that fewer than a third of the round's submitted picks chose gives a second life,
//! never more than two.
//!
//! Tickets (operator, 2026-11-19): a player holds one or more tickets, and every pick and life
//! of the player is every ticket's. The histogram counts tickets: picks, the majority, the third
//! of the bonus and the money weigh tickets. A second histogram counts players in the same
//! cells, moved the same way, so the lone survivor is one player, not one ticket.

/// Rounds that may be open at the same time (spec: one "next goal", one "equaliser", two "red").
pub const MAX_OPEN: usize = 4;
/// Lives of a new entry.
pub const START_LIVES: u8 = 1;
/// A bonus never raises lives above this.
pub const MAX_LIVES: u8 = 2;
/// Bits per slot: 0 = no pick, 1..=3 = outcome.
const SLOT_BITS: usize = 2;
const LIVES_SHIFT: usize = SLOT_BITS * MAX_OPEN;
/// Cells: lives (1 or 2) times a pick (none or 1..=3) in each open slot.
pub const CELLS: usize = 1 << (LIVES_SHIFT + 1);
pub const MAX_OUTCOMES: u8 = 3;
/// Fee per counted round, basis points of the pot (rules 16.11: 2%).
pub const FEE_BPS: u64 = 200;
pub const BPS_DENOMINATOR: u64 = 10_000;

/// Why an applied round did or did not count. Stored on chain, so values are stable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Reason {
    Counted = 1,
    /// Answer inside the first window (by event time) or the round's premise was cancelled.
    Void = 2,
    /// Nobody picked, so there is no majority to stand in for skipped picks.
    NobodyPicked = 3,
    /// No player alive at application picked the answer, directly or through the majority.
    EveryoneWrong = 4,
    /// Only one player is alive: later rounds do not count (spec question 6, option A).
    LoneSurvivor = 5,
}

impl Reason {
    pub fn counted(self) -> bool {
        self == Reason::Counted
    }
}

/// Histogram cell for an alive player. `lives` is 1 or 2; `picks[s]` is the pick in slot `s`.
pub fn cell(lives: u8, picks: &[u8; MAX_OPEN]) -> usize {
    debug_assert!(lives == 1 || lives == 2);
    let mut c = usize::from(lives - 1) << LIVES_SHIFT;
    for (s, &p) in picks.iter().enumerate() {
        debug_assert!(p <= MAX_OUTCOMES);
        c |= usize::from(p) << (SLOT_BITS * s);
    }
    c
}

pub fn cell_lives(c: usize) -> u8 {
    if c >> LIVES_SHIFT == 1 {
        2
    } else {
        1
    }
}

pub fn cell_pick(c: usize, slot: usize) -> u8 {
    // The mask keeps two bits, so the value always fits.
    u8::try_from((c >> (SLOT_BITS * slot)) & 0b11).unwrap_or(0)
}

fn clear_slot(c: usize, slot: usize) -> usize {
    c & !(0b11 << (SLOT_BITS * slot))
}

fn with_lives_one(c: usize) -> usize {
    c & !(1 << LIVES_SHIFT)
}

fn with_lives_two(c: usize) -> usize {
    c | (1 << LIVES_SHIFT)
}

/// The cell whose pick in `slot` is `pick` and whose other bits (lives and the other slots,
/// packed low to high) are `rest`. For a fixed pick it rises with `rest`.
fn cell_with_pick(rest: usize, slot: usize, pick: usize) -> usize {
    let shift = SLOT_BITS * slot;
    let low = rest & ((1 << shift) - 1);
    ((rest >> shift) << (shift + SLOT_BITS)) | (pick << shift) | low
}

/// Whether a counted round answered `winner` gives its pickers of `winner` a life: fewer than
/// a third of the round's tally (picks weighted by tickets) chose it. The caller checks that the
/// round opened in the second half. `winner` is 1-based.
pub fn bonus_eligible(tally: &[u32; 3], winner: u8) -> bool {
    let Some(i) = usize::from(winner).checked_sub(1) else {
        return false;
    };
    let total: u64 = tally.iter().map(|&t| u64::from(t)).sum();
    tally.get(i).is_some_and(|&t| 3 * u64::from(t) < total)
}

/// Most picked outcome (1-based). `None` when nobody picked. Equal leaders are ordered by
/// outcome number and one is chosen as `tie_rand() % leaders`; `tie_rand` runs only on a tie.
pub fn majority(tally: &[u32; 3], outcomes: u8, tie_rand: impl FnOnce() -> u64) -> Option<u8> {
    let n = usize::from(outcomes.min(MAX_OUTCOMES));
    let best = tally[..n].iter().copied().max().unwrap_or(0);
    if best == 0 {
        return None;
    }
    let mut leaders = [0u8; 3];
    let mut count = 0usize;
    for (i, &t) in tally[..n].iter().enumerate() {
        if t == best {
            leaders[count] = u8::try_from(i + 1).unwrap_or(0);
            count += 1;
        }
    }
    if count == 1 {
        return Some(leaders[0]);
    }
    // count is 2 or 3, so both conversions are exact.
    let pick = tie_rand() % u64::try_from(count).unwrap_or(1);
    Some(leaders[usize::try_from(pick).unwrap_or(0)])
}

fn effective(c: usize, slot: usize, majority: u8) -> u8 {
    match cell_pick(c, slot) {
        0 => majority,
        p => p,
    }
}

/// Decide whether a round counts, given the histogram before application.
/// `winner` is `None` for a void round; `majority` is `None` when nobody picked.
pub fn reason(
    hist: &[u32; CELLS],
    alive_wallets: u32,
    slot: usize,
    majority: Option<u8>,
    winner: Option<u8>,
) -> Reason {
    let (Some(w), Some(m)) = (winner, majority) else {
        return if winner.is_none() {
            Reason::Void
        } else {
            Reason::NobodyPicked
        };
    };
    if alive_wallets <= 1 {
        return Reason::LoneSurvivor;
    }
    let anyone_right = hist
        .iter()
        .enumerate()
        .any(|(c, &n)| n > 0 && effective(c, slot, m) == w);
    if anyone_right {
        Reason::Counted
    } else {
        Reason::EveryoneWrong
    }
}

/// The alive crowd of a battle: tickets and players per cell, and their totals. Every move of
/// a round is the same in both histograms.
pub struct Crowd<'a> {
    pub tickets: &'a mut [u32; CELLS],
    pub wallets: &'a mut [u32; CELLS],
    pub alive: &'a mut u32,
    pub alive_wallets: &'a mut u32,
}

/// Tickets and players a round knocked out.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct KnockedOut {
    pub tickets: u32,
    pub wallets: u32,
}

/// Apply one round to the histograms in place and free its slot. Returns the reason and the
/// tickets and players knocked out. A counted round keeps at least one player alive, because
/// it counts only when somebody alive picked the answer. With `bonus` (the caller checked
/// `bonus_eligible` and the second half), a counted round also gives the players who picked
/// the answer themselves a second life; a player who already has two keeps two.
///
/// In place is safe because every count moves at most once and lands on a cell that was
/// already visited: every target has no pick in `slot` (the slot is freed), and the cells
/// without a pick there are visited first, in ascending order. Among them, the only move is a
/// lost life, to the lives-1 cell with the same picks, which has a lower index. A bonus moves
/// a count up (lives 1 to 2), which is why one ascending pass over all cells would visit it a
/// second time and apply the round to it again.
pub fn apply_round(
    crowd: Crowd<'_>,
    slot: usize,
    majority: Option<u8>,
    winner: Option<u8>,
    bonus: bool,
) -> (Reason, KnockedOut) {
    let Crowd {
        tickets,
        wallets,
        alive,
        alive_wallets,
    } = crowd;
    let why = reason(tickets, *alive_wallets, slot, majority, winner);
    let counted = why.counted();
    let bonus = counted && bonus;
    let (m, w) = (majority.unwrap_or(0), winner.unwrap_or(0));
    let mut out = KnockedOut::default();
    for pick in 0..=usize::from(MAX_OUTCOMES) {
        for rest in 0..CELLS >> SLOT_BITS {
            let c = cell_with_pick(rest, slot, pick);
            let n = tickets[c];
            if n == 0 {
                continue;
            }
            let p = wallets[c];
            let freed = clear_slot(c, slot);
            let target = if !counted {
                freed
            } else if effective(c, slot, m) == w {
                if bonus && usize::from(w) == pick {
                    with_lives_two(freed)
                } else {
                    freed
                }
            } else if cell_lives(c) == 1 {
                tickets[c] = 0;
                wallets[c] = 0;
                out.tickets += n;
                out.wallets += p;
                continue;
            } else {
                with_lives_one(freed)
            };
            if target != c {
                tickets[c] = 0;
                wallets[c] = 0;
                tickets[target] += n;
                wallets[target] += p;
            }
        }
    }
    *alive -= out.tickets;
    *alive_wallets -= out.wallets;
    (why, out)
}

/// One player's lives after an applied round (0 = out). Mirrors `apply_round`.
pub fn replay_round(
    lives: u8,
    pick: u8,
    majority: u8,
    winner: u8,
    counted: bool,
    bonus: bool,
) -> u8 {
    if lives == 0 || !counted {
        return lives;
    }
    let eff = if pick == 0 { majority } else { pick };
    if eff != winner {
        lives - 1
    } else if bonus && pick == winner {
        MAX_LIVES
    } else {
        lives
    }
}

/// Canonical application order: rounds apply by (answer event time, round index), strictly
/// increasing. Two rounds answered by one event therefore apply oldest first, and the order of
/// the keeper's calls cannot pick the winner. `last_round_plus_one` is 0 before the first round.
pub fn in_canonical_order(
    last_event_ts: i64,
    last_round_plus_one: u8,
    event_ts: i64,
    k: u8,
) -> bool {
    (event_ts, u16::from(k) + 1) > (last_event_ts, u16::from(last_round_plus_one))
}

/// Fee of one counted round: floor(pot * 2%).
pub fn round_fee(pot: u64) -> u64 {
    let fee = u128::from(pot) * u128::from(FEE_BPS) / u128::from(BPS_DENOMINATOR);
    // fee <= pot, so it fits in u64.
    u64::try_from(fee).unwrap_or(0)
}

/// Equal split of the pot between surviving tickets: (prize per ticket, dust left over).
pub fn split(pot: u64, survivors: u32) -> Option<(u64, u64)> {
    if survivors == 0 {
        return None;
    }
    let s = u64::from(survivors);
    let prize = pot / s;
    Some((prize, pot - prize * s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Ticket and player histograms with their totals.
    struct Hist {
        t: [u32; CELLS],
        w: [u32; CELLS],
        alive: u32,
        alive_w: u32,
    }

    /// `n` players of one ticket each per cell.
    fn hist_with(cells: &[(u8, [u8; MAX_OPEN], u32)]) -> Hist {
        let weighted: Vec<_> = cells.iter().map(|&(l, p, n)| (l, p, n, n)).collect();
        hist_tickets(&weighted)
    }

    /// `players` players holding `tickets` tickets in all per cell.
    fn hist_tickets(cells: &[(u8, [u8; MAX_OPEN], u32, u32)]) -> Hist {
        let mut h = Hist {
            t: [0; CELLS],
            w: [0; CELLS],
            alive: 0,
            alive_w: 0,
        };
        for &(lives, picks, players, tickets) in cells {
            h.t[cell(lives, &picks)] += tickets;
            h.w[cell(lives, &picks)] += players;
            h.alive += tickets;
            h.alive_w += players;
        }
        h
    }

    /// Apply a round; returns the reason and the tickets knocked out.
    fn apply(
        h: &mut Hist,
        slot: usize,
        majority: Option<u8>,
        winner: Option<u8>,
        bonus: bool,
    ) -> (Reason, u32) {
        let crowd = Crowd {
            tickets: &mut h.t,
            wallets: &mut h.w,
            alive: &mut h.alive,
            alive_wallets: &mut h.alive_w,
        };
        let (why, out) = apply_round(crowd, slot, majority, winner, bonus);
        (why, out.tickets)
    }

    #[test]
    fn cell_round_trips() {
        for lives in 1..=2 {
            for p0 in 0..=3 {
                for p3 in 0..=3 {
                    let c = cell(lives, &[p0, 0, 0, p3]);
                    assert_eq!(cell_lives(c), lives);
                    assert_eq!(cell_pick(c, 0), p0);
                    assert_eq!(cell_pick(c, 3), p3);
                    assert!(c < CELLS);
                }
            }
        }
    }

    #[test]
    fn majority_and_tie() {
        assert_eq!(majority(&[0, 0, 0], 3, || unreachable!()), None);
        assert_eq!(majority(&[1, 4, 2], 3, || unreachable!()), Some(2));
        assert_eq!(majority(&[3, 3, 1], 3, || 0), Some(1));
        assert_eq!(majority(&[3, 3, 1], 3, || 1), Some(2));
        assert_eq!(majority(&[2, 2, 2], 3, || 5), Some(3));
        // A two-outcome round ignores the third counter.
        assert_eq!(majority(&[1, 1, 9], 2, || 1), Some(2));
    }

    #[test]
    fn everyone_wrong_does_not_count_even_with_stale_tally() {
        // Slot 0: one alive player picked 1; outcome 2 wins; the tally may still hold a pick
        // for 2 from a player who was knocked out before application. Nobody alive is right.
        let mut h = hist_with(&[(1, [1, 0, 0, 0], 1), (2, [1, 0, 0, 0], 3)]);
        let (why, out) = apply(&mut h, 0, Some(1), Some(2), true);
        assert_eq!(why, Reason::EveryoneWrong);
        assert_eq!((out, h.alive), (0, 4));
        assert_eq!(h.t[cell(1, &[0; 4])], 1);
        assert_eq!(h.t[cell(2, &[0; 4])], 3);
    }

    #[test]
    fn counted_round_costs_wrong_players_a_life() {
        // Skipper follows the majority (1) and is wrong with it.
        let mut h = hist_with(&[
            (2, [2, 0, 0, 0], 1),
            (2, [1, 0, 0, 0], 2),
            (1, [1, 0, 0, 0], 1),
            (1, [0, 0, 0, 0], 1),
        ]);
        let (why, out) = apply(&mut h, 0, Some(1), Some(2), false);
        assert_eq!(why, Reason::Counted);
        assert_eq!((out, h.alive), (2, 3));
        assert_eq!(h.t[cell(2, &[0; 4])], 1);
        assert_eq!(h.t[cell(1, &[0; 4])], 2);
    }

    #[test]
    fn void_nobody_and_lone_survivor_do_not_count() {
        let mut h = hist_with(&[(1, [1, 0, 0, 0], 1), (1, [2, 0, 0, 0], 1)]);
        assert_eq!(apply(&mut h, 0, Some(1), None, true).0, Reason::Void);
        assert_eq!(h.alive, 2);
        let mut h = hist_with(&[(1, [0; 4], 2)]);
        assert_eq!(
            apply(&mut h, 0, None, Some(1), true).0,
            Reason::NobodyPicked
        );
        let mut h = hist_with(&[(1, [2, 0, 0, 0], 1)]);
        assert_eq!(
            apply(&mut h, 0, Some(2), Some(1), true).0,
            Reason::LoneSurvivor
        );
        assert_eq!(h.alive, 1);
    }

    #[test]
    fn bonus_needs_fewer_than_a_third_of_the_submitted_picks() {
        assert!(bonus_eligible(&[1, 3, 0], 1), "1 of 4");
        assert!(
            !bonus_eligible(&[1, 2, 0], 1),
            "exactly a third is not fewer"
        );
        assert!(!bonus_eligible(&[2, 4, 0], 1), "2 of 6");
        assert!(bonus_eligible(&[0, 2, 1], 1), "an outcome nobody picked");
        assert!(!bonus_eligible(&[0, 0, 0], 1), "nobody picked anything");
        assert!(
            !bonus_eligible(&[3, 1, 1], 1),
            "the majority never qualifies"
        );
        assert!(!bonus_eligible(&[1, 3, 0], 0) && !bonus_eligible(&[1, 3, 0], 4));
    }

    #[test]
    fn bonus_gives_the_minority_pickers_a_second_life_and_caps_at_two() {
        // Slot 2, answer 3, majority 1. Right: lives-1 and lives-2 pickers of 3. Wrong: the
        // pickers of 1 and the skipper (majority 1). A lives-1 picker of 1 is out.
        let mut h = hist_with(&[
            (1, [2, 0, 3, 0], 2),
            (2, [0, 1, 3, 1], 1),
            (1, [0, 0, 1, 0], 1),
            (2, [3, 0, 1, 0], 4),
            (2, [0, 0, 0, 0], 1),
        ]);
        let (why, out) = apply(&mut h, 2, Some(1), Some(3), true);
        assert_eq!((why, out, h.alive), (Reason::Counted, 1, 8));
        assert_eq!(h.t[cell(2, &[2, 0, 0, 0])], 2, "bonus: lives 1 to 2");
        assert_eq!(h.t[cell(2, &[0, 1, 0, 1])], 1, "already two: keeps two");
        assert_eq!(
            h.t[cell(1, &[3, 0, 0, 0])],
            4,
            "wrong with two lives: keeps one"
        );
        assert_eq!(
            h.t[cell(1, &[0; 4])],
            1,
            "the skipper follows the wrong majority"
        );
        assert_eq!(h.t.iter().sum::<u32>(), 8);
        // The same round without the bonus leaves the right lives-1 pickers at one life.
        let mut h2 = hist_with(&[(1, [2, 0, 3, 0], 2), (1, [0, 0, 1, 0], 1)]);
        apply(&mut h2, 2, Some(1), Some(3), false);
        assert_eq!(h2.t[cell(1, &[2, 0, 0, 0])], 2);
    }

    #[test]
    fn a_bonus_moved_up_is_not_applied_twice() {
        // The lives-1 picker of 2 moves up to the lives-2 cell without a pick in slot 0. One
        // ascending pass would reach that cell later, read its empty slot as the wrong majority
        // and take the bonus life back.
        let mut h = hist_with(&[
            (1, [2, 0, 0, 0], 1),
            (1, [1, 0, 0, 0], 1),
            (1, [1, 0, 0, 0], 1),
            (1, [1, 0, 0, 0], 1),
        ]);
        let (why, out) = apply(&mut h, 0, Some(1), Some(2), true);
        assert_eq!((why, out, h.alive), (Reason::Counted, 3, 1));
        assert_eq!(h.t[cell(2, &[0; 4])], 1);
        assert_eq!(replay_round(1, 2, 1, 2, true, true), 2);
    }

    #[test]
    fn replay_gives_the_bonus_only_to_pickers_and_caps_it() {
        assert_eq!(replay_round(1, 3, 1, 3, true, true), 2);
        assert_eq!(replay_round(2, 3, 1, 3, true, true), 2);
        assert_eq!(
            replay_round(1, 0, 3, 3, true, true),
            1,
            "a skipper never gets the bonus"
        );
        assert_eq!(replay_round(1, 3, 1, 3, false, true), 1, "not counted");
        assert_eq!(replay_round(2, 1, 1, 3, true, true), 1);
        assert_eq!(replay_round(1, 1, 1, 3, true, true), 0);
    }

    #[test]
    fn canonical_order_is_event_time_then_round() {
        assert!(
            in_canonical_order(0, 0, 0, 0),
            "the first round at any time"
        );
        assert!(in_canonical_order(100, 3, 100, 3));
        assert!(
            !in_canonical_order(100, 3, 100, 2),
            "same event, same round again"
        );
        assert!(
            !in_canonical_order(100, 3, 100, 1),
            "same event, an older round after a newer"
        );
        assert!(
            in_canonical_order(100, 3, 101, 0),
            "a later event, any round"
        );
        assert!(!in_canonical_order(100, 3, 99, 23), "an earlier event");
    }

    #[test]
    fn fee_and_split() {
        assert_eq!(round_fee(1_000_000), 20_000);
        assert_eq!(round_fee(49), 0);
        assert_eq!(round_fee(u64::MAX), u64::MAX / 50);
        assert_eq!(split(100, 3), Some((33, 1)));
        assert_eq!(split(100, 0), None);
    }

    #[test]
    fn lone_survivor_is_one_player_whatever_its_tickets() {
        // One player with three tickets is alone: the round does not count, no fee.
        let mut h = hist_tickets(&[(1, [1, 0, 0, 0], 1, 3)]);
        assert_eq!(
            apply(&mut h, 0, Some(1), Some(2), false).0,
            Reason::LoneSurvivor
        );
        assert_eq!((h.alive, h.alive_w), (3, 1));
        // Two players of one ticket each are not.
        let mut h = hist_tickets(&[(1, [1, 0, 0, 0], 1, 1), (1, [2, 0, 0, 0], 1, 1)]);
        assert_eq!(apply(&mut h, 0, Some(1), Some(2), false).0, Reason::Counted);
    }

    #[test]
    fn knock_outs_count_tickets_and_players_apart() {
        // Right: one player with five tickets. Wrong with one life: two players, three tickets.
        let mut h = hist_tickets(&[(1, [2, 0, 0, 0], 1, 5), (1, [1, 0, 0, 0], 2, 3)]);
        let crowd = Crowd {
            tickets: &mut h.t,
            wallets: &mut h.w,
            alive: &mut h.alive,
            alive_wallets: &mut h.alive_w,
        };
        let (why, out) = apply_round(crowd, 0, Some(1), Some(2), false);
        assert_eq!(
            (why, out),
            (
                Reason::Counted,
                KnockedOut {
                    tickets: 3,
                    wallets: 2
                }
            )
        );
        assert_eq!((h.alive, h.alive_w), (5, 1));
        assert_eq!((h.t[cell(1, &[0; 4])], h.w[cell(1, &[0; 4])]), (5, 1));
    }

    #[test]
    fn a_bonus_moves_tickets_and_players_together() {
        // Slot 0, answer 2 picked by one player with four tickets; the majority is 1.
        let mut h = hist_tickets(&[(1, [2, 0, 0, 0], 1, 4), (2, [1, 0, 0, 0], 3, 9)]);
        let (why, out) = apply(&mut h, 0, Some(1), Some(2), true);
        assert_eq!((why, out), (Reason::Counted, 0));
        assert_eq!(
            (h.t[cell(2, &[0; 4])], h.w[cell(2, &[0; 4])]),
            (4, 1),
            "bonus: lives 1 to 2"
        );
        assert_eq!(
            (h.t[cell(1, &[0; 4])], h.w[cell(1, &[0; 4])]),
            (9, 3),
            "wrong with two lives"
        );
        assert_eq!((h.alive, h.alive_w), (13, 4));
    }

    // ----- model check: histogram + lazy replay versus a direct per-player model -----

    const MAX_ROUNDS: usize = 24;

    #[derive(Clone, Copy)]
    struct ModelRound {
        slot: usize,
        outcomes: u8,
        tally: [u32; 3],
        open: bool,
        majority: u8,
        winner: u8,
        counted: bool,
        /// Half the window opened in, and whether the applied round gave its bonus.
        open_half: u8,
        bonus: bool,
    }

    #[derive(Clone)]
    enum Step {
        Round(usize),
        Halftime,
    }

    /// Direct model: walks every player, exactly as the rules read.
    struct Model {
        lives: Vec<u8>,
        picks: Vec<[u8; MAX_ROUNDS]>,
        rounds: Vec<ModelRound>,
        slots: [Option<usize>; MAX_OPEN],
        half: u8,
        steps: Vec<Step>,
        /// Event clock and the canonical position of the last applied round.
        clock: i64,
        last_round_plus_one: u8,
    }

    /// Chain view: ticket and player histograms, alive counters, and per-player lazily replayed
    /// entries.
    struct Chain {
        hist: [u32; CELLS],
        wallets: [u32; CELLS],
        alive: u32,
        alive_w: u32,
        entry_lives: Vec<u8>,
        cursor: Vec<usize>,
    }

    impl Chain {
        fn sync(&mut self, p: usize, m: &Model) {
            while self.cursor[p] < m.steps.len() {
                let lives = self.entry_lives[p];
                self.entry_lives[p] = match m.steps[self.cursor[p]] {
                    Step::Halftime => lives,
                    Step::Round(k) => {
                        let r = &m.rounds[k];
                        replay_round(
                            lives,
                            m.picks[p][k],
                            r.majority,
                            r.winner,
                            r.counted,
                            r.bonus,
                        )
                    }
                };
                self.cursor[p] += 1;
            }
        }

        fn entry_cell(&self, p: usize, m: &Model) -> usize {
            let mut picks = [0u8; MAX_OPEN];
            for (s, k) in m.slots.iter().enumerate() {
                if let Some(k) = k {
                    picks[s] = m.picks[p][*k];
                }
            }
            cell(self.entry_lives[p], &picks)
        }
    }

    /// What one run exercised: bonus lives given, a second bonus to a player who had one
    /// before, a bonus to a player who lost a life after an earlier bonus, a bonus capped at two.
    #[derive(Default)]
    struct Seen {
        bonus: usize,
        second: usize,
        regain: usize,
        capped: usize,
    }

    /// Tickets of player `p`: one to four, varying with `seed`.
    fn tickets_of(p: usize, seed: u8) -> u32 {
        1 + u32::try_from((p * 5 + usize::from(seed)) % 4).unwrap()
    }

    fn run(n_players: usize, seed: u8, ops: &[(u8, u8, u8, u8, u8)]) -> Seen {
        let tickets: Vec<u32> = (0..n_players).map(|p| tickets_of(p, seed)).collect();
        let mut seen = Seen::default();
        let mut bonuses = vec![0usize; n_players];
        let mut lost_after_bonus = vec![false; n_players];
        let mut m = Model {
            lives: vec![START_LIVES; n_players],
            picks: vec![[0; MAX_ROUNDS]; n_players],
            rounds: Vec::new(),
            slots: [None; MAX_OPEN],
            half: 1,
            steps: Vec::new(),
            clock: 0,
            last_round_plus_one: 0,
        };
        let mut ch = Chain {
            hist: [0; CELLS],
            wallets: [0; CELLS],
            alive: tickets.iter().sum(),
            alive_w: u32::try_from(n_players).unwrap(),
            entry_lives: vec![START_LIVES; n_players],
            cursor: vec![0; n_players],
        };
        ch.hist[cell(START_LIVES, &[0; MAX_OPEN])] = ch.alive;
        ch.wallets[cell(START_LIVES, &[0; MAX_OPEN])] = ch.alive_w;

        for &(op, a, b, c, d) in ops {
            match op % 5 {
                // open a round in a free slot
                0 => {
                    if m.rounds.len() >= MAX_ROUNDS {
                        continue;
                    }
                    let Some(slot) = m.slots.iter().position(Option::is_none) else {
                        continue;
                    };
                    m.slots[slot] = Some(m.rounds.len());
                    m.rounds.push(ModelRound {
                        slot,
                        outcomes: 2 + a % 2,
                        tally: [0; 3],
                        open: true,
                        majority: 0,
                        winner: 0,
                        counted: false,
                        open_half: m.half,
                        bonus: false,
                    });
                }
                // one player picks in an open round (rejected if out or already picked), or,
                // when a % 4 == 0, every player does as a skewed crowd: five in eight pick 1,
                // one in eight skips, a quarter pick another outcome, so a minority answer
                // with many pickers (a bonus that leaves several players alive) is common
                1 | 2 => {
                    let open: Vec<usize> = m.slots.iter().flatten().copied().collect();
                    if open.is_empty() {
                        continue;
                    }
                    let k = open[usize::from(b) % open.len()];
                    let outcomes = m.rounds[k].outcomes;
                    let crowd = a % 4 == 0;
                    let pickers: Vec<usize> = if crowd {
                        (0..n_players).collect()
                    } else {
                        vec![usize::from(a) % n_players]
                    };
                    for p in pickers {
                        ch.sync(p, &m);
                        assert_eq!(ch.entry_lives[p], m.lives[p], "replay drifted");
                        if m.lives[p] == 0 || m.picks[p][k] != 0 {
                            continue;
                        }
                        let outcome = if crowd {
                            match (p * 7 + usize::from(c)) % 8 {
                                0..=4 => 1,
                                5 => continue,
                                _ => 2 + c % (outcomes - 1),
                            }
                        } else {
                            1 + c % outcomes
                        };
                        let old = ch.entry_cell(p, &m);
                        m.picks[p][k] = outcome;
                        // A pick is every ticket's: the tally and the histogram weigh tickets.
                        m.rounds[k].tally[usize::from(outcome - 1)] += tickets[p];
                        let new = ch.entry_cell(p, &m);
                        ch.hist[old] -= tickets[p];
                        ch.hist[new] += tickets[p];
                        ch.wallets[old] -= 1;
                        ch.wallets[new] += 1;
                    }
                }
                // apply an open round
                3 => {
                    let open: Vec<usize> = m.slots.iter().flatten().copied().collect();
                    if open.is_empty() {
                        continue;
                    }
                    let k = open[usize::from(a) % open.len()];
                    // The answer comes from the same event (d % 3 == 0) or a later one; the
                    // program refuses anything but the canonical (event time, round) order.
                    let ts = m.clock + i64::from(d % 3);
                    let k8 = u8::try_from(k).unwrap();
                    if !in_canonical_order(m.clock, m.last_round_plus_one, ts, k8) {
                        continue;
                    }
                    m.clock = ts;
                    m.last_round_plus_one = k8 + 1;
                    let r = m.rounds[k];
                    let maj = majority(&r.tally, r.outcomes, || u64::from(b));
                    // Void when b % 5 == 0. Otherwise the answer is the majority about half the
                    // time, so most players survive a round and live on to a second bonus, a
                    // bonus regained after a loss, or a bonus capped at two lives.
                    let winner = (b % 5 != 0).then(|| match maj {
                        Some(x) if (b / 5) % 2 == 0 => x,
                        _ => 1 + c % r.outcomes,
                    });

                    // Direct model.
                    let alive: Vec<usize> = (0..n_players).filter(|&p| m.lives[p] > 0).collect();
                    let eff = |p: usize| match m.picks[p][k] {
                        0 => maj.unwrap_or(0),
                        x => x,
                    };
                    let counted = match (winner, maj) {
                        (Some(w), Some(_)) => alive.len() > 1 && alive.iter().any(|&p| eff(p) == w),
                        _ => false,
                    };
                    // Rule s1_h2, read directly: a round born in the second half whose answer
                    // fewer than a third of the submitted picks chose gives its pickers a life.
                    let bonus = counted && r.open_half == 2 && {
                        let w = usize::from(winner.unwrap());
                        let total: u32 = r.tally.iter().sum();
                        3 * r.tally[w - 1] < total
                    };
                    let (mut knocked, mut knocked_w) = (0, 0);
                    if counted {
                        let w = winner.unwrap();
                        for &p in &alive {
                            if eff(p) != w {
                                m.lives[p] -= 1;
                                if bonuses[p] > 0 {
                                    lost_after_bonus[p] = true;
                                }
                                if m.lives[p] == 0 {
                                    knocked += tickets[p];
                                    knocked_w += 1;
                                }
                            } else if bonus && m.picks[p][k] == w {
                                if m.lives[p] == 2 {
                                    seen.capped += 1;
                                } else {
                                    seen.bonus += 1;
                                    if bonuses[p] > 0 {
                                        seen.second += 1;
                                    }
                                    if lost_after_bonus[p] {
                                        seen.regain += 1;
                                    }
                                    bonuses[p] += 1;
                                    m.lives[p] = 2;
                                }
                            }
                        }
                    }

                    // Chain view.
                    let eligible =
                        r.open_half == 2 && winner.is_some_and(|w| bonus_eligible(&r.tally, w));
                    let crowd = Crowd {
                        tickets: &mut ch.hist,
                        wallets: &mut ch.wallets,
                        alive: &mut ch.alive,
                        alive_wallets: &mut ch.alive_w,
                    };
                    let (why, out) = apply_round(crowd, r.slot, maj, winner, eligible);
                    assert_eq!(why.counted(), counted);
                    assert_eq!((out.tickets, out.wallets), (knocked, knocked_w));

                    let rr = &mut m.rounds[k];
                    rr.open = false;
                    rr.majority = maj.unwrap_or(0);
                    rr.winner = winner.unwrap_or(0);
                    rr.counted = counted;
                    rr.bonus = bonus;
                    m.slots[r.slot] = None;
                    m.steps.push(Step::Round(k));
                }
                // halftime once (open rounds simply cross it); lives do not change
                _ => {
                    if m.half != 1 {
                        continue;
                    }
                    m.half = 2;
                    m.steps.push(Step::Halftime);
                }
            }

            // Invariants after every op.
            let alive_model = m.lives.iter().filter(|&&l| l > 0).count();
            let alive_tickets: u32 = (0..n_players)
                .filter(|&p| m.lives[p] > 0)
                .map(|p| tickets[p])
                .sum();
            assert_eq!(
                (ch.alive, ch.alive_w as usize),
                (alive_tickets, alive_model)
            );
            assert!(alive_model >= 1, "a counted round must leave a survivor");
            let mut expect = [0u32; CELLS];
            let mut expect_w = [0u32; CELLS];
            for p in 0..n_players {
                if m.lives[p] > 0 {
                    let mut picks = [0u8; MAX_OPEN];
                    for (s, k) in m.slots.iter().enumerate() {
                        if let Some(k) = k {
                            picks[s] = m.picks[p][*k];
                        }
                    }
                    expect[cell(m.lives[p], &picks)] += tickets[p];
                    expect_w[cell(m.lives[p], &picks)] += 1;
                }
            }
            assert_eq!(
                ch.hist, expect,
                "ticket histogram differs from the per-player model"
            );
            assert_eq!(
                ch.wallets, expect_w,
                "player histogram differs from the per-player model"
            );
        }
        for p in 0..n_players {
            ch.sync(p, &m);
            assert_eq!(ch.entry_lives[p], m.lives[p]);
        }
        seen
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2_000))]
        #[test]
        fn histogram_matches_per_player_model(
            n in 1usize..24,
            seed in any::<u8>(),
            ops in proptest::collection::vec(any::<(u8, u8, u8, u8, u8)>(), 0..160),
        ) {
            run(n, seed, &ops);
        }
    }

    /// The model check above must reach every bonus path, not only the common ones: the same
    /// generator shape, driven by a fixed pseudo-random sequence, gives bonuses, second bonuses,
    /// a bonus regained after losing the earlier one, and bonuses capped at two.
    #[test]
    fn model_check_reaches_every_bonus_path() {
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let mut total = Seen::default();
        for _ in 0..3_000 {
            let n = 1 + usize::try_from(next() % 23).unwrap();
            let len = usize::try_from(next() % 160).unwrap();
            let ops: Vec<(u8, u8, u8, u8, u8)> = (0..len)
                .map(|_| {
                    let v = next().to_le_bytes();
                    (v[0], v[1], v[2], v[3], v[4])
                })
                .collect();
            let s = run(n, u8::try_from(next() % 256).unwrap(), &ops);
            total.bonus += s.bonus;
            total.second += s.second;
            total.regain += s.regain;
            total.capped += s.capped;
        }
        assert!(
            total.bonus > 0 && total.second > 0 && total.regain > 0 && total.capped > 0,
            "bonus {} second {} regain {} capped {}",
            total.bonus,
            total.second,
            total.regain,
            total.capped
        );
    }

    #[test]
    fn money_is_conserved_through_fees_and_split() {
        // pot + fees always equals the entries; prize * survivors + dust equals the pot.
        let entries: u64 = 997 * 1_000_000;
        let mut pot = entries;
        let mut fees = 0u64;
        for _ in 0..30 {
            let f = round_fee(pot);
            pot -= f;
            fees += f;
            assert_eq!(pot + fees, entries);
        }
        for s in [1u32, 2, 3, 7, 997] {
            let (prize, dust) = split(pot, s).unwrap();
            assert_eq!(prize * u64::from(s) + dust, pot);
            assert!(dust < u64::from(s));
        }
    }
}
