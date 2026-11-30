//! State transitions on plain `Battle` and `Entry` data, with every rule check. Handlers in
//! `lib.rs` add account constraints and token transfers; host tests drive these directly.

use crate::engine::{self, Reason, MAX_OPEN, MAX_OUTCOMES};
use crate::state::{
    battle_state as bs, cancel_reason as cr, round_status as rs, Battle, Entry, Round, FREE_SLOT,
    HALFTIME_STEP, MATCH_TIMEOUT_SECS, MAX_DELTA_SECS, MAX_PLAYERS, MAX_ROUNDS, MAX_STEPS,
    MAX_WINDOW_SECS, MIN_PLAYERS, MIN_WINDOW_SECS, START_TIMEOUT_SECS,
};
use crate::BattleError as E;

pub type Res<T> = core::result::Result<T, E>;

#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub battle_id: u64,
    pub match_id: [u8; 32],
    pub rules_hash: [u8; 32],
    pub entry_amount: u64,
    pub min_players: u32,
    pub join_deadline: i64,
    pub window_secs: i64,
    pub delta_secs: i64,
}

pub fn create(b: &mut Battle, p: &Params, now: i64) -> Res<()> {
    if p.entry_amount == 0 {
        return Err(E::InvalidEntryAmount);
    }
    if !(MIN_PLAYERS..=MAX_PLAYERS).contains(&p.min_players) {
        return Err(E::InvalidMinPlayers);
    }
    if p.join_deadline <= now {
        return Err(E::InvalidDeadline);
    }
    if !(MIN_WINDOW_SECS..=MAX_WINDOW_SECS).contains(&p.window_secs)
        || !(0..=MAX_DELTA_SECS).contains(&p.delta_secs)
    {
        return Err(E::InvalidWindow);
    }
    b.battle_id = p.battle_id;
    b.match_id = p.match_id;
    b.rules_hash = p.rules_hash;
    b.entry_amount = p.entry_amount;
    b.min_players = p.min_players;
    b.join_deadline = p.join_deadline;
    b.window_secs = p.window_secs;
    b.delta_secs = p.delta_secs;
    b.state = bs::JOINING;
    b.slots = [FREE_SLOT; MAX_OPEN];
    Ok(())
}

fn check_joining(b: &Battle, now: i64) -> Res<()> {
    if b.state != bs::JOINING {
        return Err(E::NotJoining);
    }
    if now >= b.join_deadline {
        return Err(E::JoinClosed);
    }
    Ok(())
}

/// Count `tickets` more tickets of a new or joined entry in the "no picks" cell and return
/// their price. All tickets of the battle and their price must fit, so `start` cannot overflow.
fn buy_tickets(b: &mut Battle, tickets: u32) -> Res<u64> {
    if tickets == 0 {
        return Err(E::InvalidTickets);
    }
    let total = b.tickets.checked_add(tickets).ok_or(E::BattleFull)?;
    u64::from(total)
        .checked_mul(b.entry_amount)
        .ok_or(E::BattleFull)?;
    b.tickets = total;
    b.alive += tickets;
    b.hist[engine::cell(engine::START_LIVES, &[0; MAX_OPEN])] += tickets;
    // total * entry_amount fits, so this smaller product does too.
    Ok(u64::from(tickets) * b.entry_amount)
}

/// A new entry with `tickets` tickets and one life (rule s1_h2) in the "no picks" cell; returns
/// the price to pay. Rounds open only after the deadline, so a joining player never has an
/// open round to catch up with.
pub fn join(b: &mut Battle, e: &mut Entry, tickets: u32, now: i64) -> Res<u64> {
    check_joining(b, now)?;
    if b.players >= MAX_PLAYERS {
        return Err(E::BattleFull);
    }
    let amount = buy_tickets(b, tickets)?;
    b.players += 1;
    b.alive_wallets += 1;
    b.hist_wallets[engine::cell(engine::START_LIVES, &[0; MAX_OPEN])] += 1;
    e.lives = engine::START_LIVES;
    e.tickets = tickets;
    Ok(amount)
}

/// More tickets for a joined entry, until the join deadline (operator, 2026-11-19); returns the
/// price to pay. Before the deadline no round is open, so the entry is in the "no picks" cell.
pub fn add_tickets(b: &mut Battle, e: &mut Entry, tickets: u32, now: i64) -> Res<u64> {
    check_joining(b, now)?;
    let held = e.tickets.checked_add(tickets).ok_or(E::BattleFull)?;
    let amount = buy_tickets(b, tickets)?;
    e.tickets = held;
    Ok(amount)
}

/// After the deadline anyone starts the battle, or cancels it when too few players joined.
pub fn start(b: &mut Battle, now: i64) -> Res<bool> {
    if b.state != bs::JOINING {
        return Err(E::NotJoining);
    }
    if now < b.join_deadline {
        return Err(E::JoinStillOpen);
    }
    if b.players < b.min_players {
        b.state = bs::CANCELLED;
        b.cancel_reason = cr::TOO_FEW_PLAYERS;
        return Ok(false);
    }
    b.pot = u64::from(b.tickets)
        .checked_mul(b.entry_amount)
        .ok_or(E::Overflow)?;
    b.state = bs::LIVE;
    b.phase = 1;
    b.started_at = now;
    Ok(true)
}

pub fn open_round(
    b: &mut Battle,
    cause_seq: u16,
    kind: u8,
    team: u8,
    outcomes: u8,
    crosses_half: bool,
    now: i64,
) -> Res<u8> {
    if b.state != bs::LIVE {
        return Err(E::NotLive);
    }
    if !(2..=MAX_OUTCOMES).contains(&outcomes) {
        return Err(E::InvalidOutcomes);
    }
    let k = usize::from(b.rounds_len);
    if k >= MAX_ROUNDS {
        return Err(E::TooManyRounds);
    }
    let slot = b
        .slots
        .iter()
        .position(|&s| s == FREE_SLOT)
        .ok_or(E::TooManyOpenRounds)?;
    let k8 = u8::try_from(k).map_err(|_| E::Overflow)?;
    b.rounds[k] = Round {
        open_ts: now,
        window_end: now + b.window_secs,
        event_ts: 0,
        fee: 0,
        tally: [0; 3],
        kind,
        team,
        outcomes,
        crosses_half: u8::from(crosses_half),
        slot: u8::try_from(slot).map_err(|_| E::Overflow)?,
        status: rs::OPEN,
        majority: 0,
        winner: 0,
        reason: 0,
        answer_half: 0,
        _pad: [0; 2],
        cause_seq,
        open_half: b.phase,
        bonus: 0,
        _reserved: [0; 4],
    };
    b.slots[slot] = k8;
    b.rounds_len += 1;
    b.open_count += 1;
    Ok(k8)
}

fn open_round_mut(b: &mut Battle, k: u8) -> Res<&mut Round> {
    let k = usize::from(k);
    if k >= usize::from(b.rounds_len) || b.rounds[k].status != rs::OPEN {
        return Err(E::RoundNotOpen);
    }
    Ok(&mut b.rounds[k])
}

/// Keeper closes the window early (VAR check, penalty, feed outage). Picks sent stay.
pub fn close_window(b: &mut Battle, k: u8, now: i64) -> Res<()> {
    if b.state != bs::LIVE {
        return Err(E::NotLive);
    }
    let r = open_round_mut(b, k)?;
    if now >= r.window_end {
        return Err(E::WindowClosed);
    }
    r.window_end = now;
    Ok(())
}

/// Replay applied steps the entry has not seen yet; the result matches the histogram.
pub fn sync(e: &mut Entry, b: &Battle) {
    while e.cursor < b.steps_len {
        let step = b.steps[usize::from(e.cursor)];
        // Halftime is a step of the log but changes no lives (rule s1_h2).
        if step != HALFTIME_STEP {
            let r = &b.rounds[usize::from(step)];
            e.lives = engine::replay_round(
                e.lives,
                e.picks[usize::from(step)],
                r.majority,
                r.winner,
                r.reason == Reason::Counted as u8,
                r.bonus != 0,
            );
        }
        e.cursor += 1;
    }
}

fn entry_cell(e: &Entry, b: &Battle) -> usize {
    let mut picks = [0u8; MAX_OPEN];
    for (s, &k) in b.slots.iter().enumerate() {
        if k != FREE_SLOT {
            picks[s] = e.picks[usize::from(k)];
        }
    }
    engine::cell(e.lives, &picks)
}

pub fn submit_pick(b: &mut Battle, e: &mut Entry, k: u8, outcome: u8, now: i64) -> Res<()> {
    if b.state != bs::LIVE {
        return Err(E::NotLive);
    }
    {
        let r = open_round_mut(b, k)?;
        if now >= r.window_end {
            return Err(E::WindowClosed);
        }
        if outcome == 0 || outcome > r.outcomes {
            return Err(E::InvalidOutcome);
        }
    }
    sync(e, b);
    if e.lives == 0 {
        return Err(E::PlayerOut);
    }
    if e.picks[usize::from(k)] != 0 {
        return Err(E::AlreadyPicked);
    }
    // The pick is every ticket's: the entry's tickets move in the ticket histogram and count in
    // the tally, the entry moves once in the player histogram.
    let t = e.tickets;
    let old = entry_cell(e, b);
    e.picks[usize::from(k)] = outcome;
    let new = entry_cell(e, b);
    b.hist[old] = b.hist[old].checked_sub(t).ok_or(E::Overflow)?;
    b.hist[new] += t;
    b.hist_wallets[old] = b.hist_wallets[old].checked_sub(1).ok_or(E::Overflow)?;
    b.hist_wallets[new] += 1;
    b.rounds[usize::from(k)].tally[usize::from(outcome - 1)] += t;
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub struct Applied {
    pub reason: Reason,
    /// Tickets knocked out.
    pub knocked_out: u32,
    /// Players (wallets) knocked out.
    pub knocked_out_wallets: u32,
    pub fee: u64,
    pub majority: u8,
    pub winner: u8,
    /// The counted round gave its pickers of the answer a life (rule s1_h2).
    pub bonus: bool,
}

/// Apply a round after its window closed. `winner` 0 voids the round (cancelled premise).
/// A round answered (by match time) before open_ts + window + delta is void too.
pub fn resolve_round(
    b: &mut Battle,
    k: u8,
    winner: u8,
    event_ts: i64,
    answer_half: u8,
    now: i64,
    tie_rand: impl FnOnce(&[u32; 3]) -> u64,
) -> Res<Applied> {
    if b.state != bs::LIVE {
        return Err(E::NotLive);
    }
    if answer_half != b.phase {
        return Err(E::WrongHalf);
    }
    if event_ts > now {
        return Err(E::EventTimeOutOfOrder);
    }
    if usize::from(b.steps_len) >= MAX_STEPS {
        return Err(E::Overflow);
    }
    let (window_secs, delta_secs) = (b.window_secs, b.delta_secs);
    let r = *open_round_mut(b, k)?;
    if !engine::in_canonical_order(b.last_event_ts, b.last_round_plus_one, event_ts, k) {
        return Err(E::EventTimeOutOfOrder);
    }
    if now < r.window_end {
        return Err(E::WindowOpen);
    }
    if winner > r.outcomes {
        return Err(E::InvalidOutcome);
    }
    let in_first_window = event_ts < r.open_ts + window_secs + delta_secs;
    let winner = (winner != 0 && !in_first_window).then_some(winner);
    let tally = r.tally;
    let majority = engine::majority(&r.tally, r.outcomes, || tie_rand(&tally));
    let slot = usize::from(r.slot);
    // Rule s1_h2: only a round whose window opened in the second half can give a life.
    let eligible = r.open_half == 2 && winner.is_some_and(|w| engine::bonus_eligible(&tally, w));
    let crowd = engine::Crowd {
        tickets: &mut b.hist,
        wallets: &mut b.hist_wallets,
        alive: &mut b.alive,
        alive_wallets: &mut b.alive_wallets,
    };
    let (reason, out) = engine::apply_round(crowd, slot, majority, winner, eligible);
    let bonus = reason.counted() && eligible;
    let fee = if reason.counted() {
        engine::round_fee(b.pot)
    } else {
        0
    };
    b.pot -= fee;
    b.fee_total = b.fee_total.checked_add(fee).ok_or(E::Overflow)?;

    let rr = &mut b.rounds[usize::from(k)];
    rr.status = rs::APPLIED;
    rr.event_ts = event_ts;
    rr.answer_half = answer_half;
    rr.majority = majority.unwrap_or(0);
    rr.winner = winner.unwrap_or(0);
    rr.reason = reason as u8;
    rr.fee = fee;
    rr.bonus = u8::from(bonus);
    b.slots[slot] = FREE_SLOT;
    b.open_count -= 1;
    b.steps[usize::from(b.steps_len)] = k;
    b.steps_len += 1;
    b.last_event_ts = event_ts;
    b.last_round_plus_one = k + 1;
    Ok(Applied {
        reason,
        knocked_out: out.tickets,
        knocked_out_wallets: out.wallets,
        fee,
        majority: majority.unwrap_or(0),
        winner: winner.unwrap_or(0),
        bonus,
    })
}

/// Halftime: the second half begins. Lives do not change (rule s1_h2); rounds opened from now
/// on can give a bonus life. Only rounds that may cross halftime (red card) can still be open.
pub fn halftime(b: &mut Battle) -> Res<()> {
    if b.state != bs::LIVE {
        return Err(E::NotLive);
    }
    if b.phase != 1 {
        return Err(E::WrongHalf);
    }
    for &k in b.slots.iter() {
        if k != FREE_SLOT && b.rounds[usize::from(k)].crosses_half == 0 {
            return Err(E::FirstHalfRoundOpen);
        }
    }
    if usize::from(b.steps_len) >= MAX_STEPS {
        return Err(E::Overflow);
    }
    b.phase = 2;
    b.steps[usize::from(b.steps_len)] = HALFTIME_STEP;
    b.steps_len += 1;
    Ok(())
}

/// Full time (end of the second half). Extra time and penalties are not played.
pub fn end_match(b: &mut Battle, now: i64) -> Res<()> {
    if b.state != bs::LIVE {
        return Err(E::NotLive);
    }
    if b.phase != 2 {
        return Err(E::WrongHalf);
    }
    if b.open_count != 0 {
        return Err(E::RoundsStillOpen);
    }
    b.state = bs::ENDED;
    b.ended_at = now;
    Ok(())
}

/// Anyone fixes the prize per surviving ticket after full time. Money check: prize * surviving
/// tickets + dust + fees equals the tickets bought.
pub fn finalize(b: &mut Battle) -> Res<(u64, u64)> {
    if b.state != bs::ENDED {
        return Err(E::NotEnded);
    }
    let (prize, dust) = engine::split(b.pot, b.alive).ok_or(E::NoSurvivors)?;
    let entries = u64::from(b.tickets)
        .checked_mul(b.entry_amount)
        .ok_or(E::Overflow)?;
    let paid = prize
        .checked_mul(u64::from(b.alive))
        .and_then(|x| x.checked_add(dust))
        .and_then(|x| x.checked_add(b.fee_total))
        .ok_or(E::Overflow)?;
    if paid != entries {
        return Err(E::MoneyNotConserved);
    }
    b.prize = prize;
    b.dust = dust;
    b.state = bs::FINAL;
    Ok((prize, dust))
}

pub fn claim_prize(b: &mut Battle, e: &mut Entry) -> Res<u64> {
    if b.state != bs::FINAL {
        return Err(E::NotFinal);
    }
    sync(e, b);
    if e.lives == 0 {
        return Err(E::PlayerOut);
    }
    if e.claimed {
        return Err(E::AlreadyClaimed);
    }
    // Defence in depth: never more prizes than surviving tickets, even if entry replay and the
    // histogram ever disagreed. Every ticket of an alive entry is alive.
    let claimed = b
        .claimed
        .checked_add(e.tickets)
        .ok_or(E::MoneyNotConserved)?;
    if claimed > b.alive {
        return Err(E::MoneyNotConserved);
    }
    let amount = b
        .prize
        .checked_mul(u64::from(e.tickets))
        .ok_or(E::Overflow)?;
    e.claimed = true;
    b.claimed = claimed;
    Ok(amount)
}

/// The keeper cancels before full time with a reason; anyone cancels after a timeout.
/// Accrued fees never left the vault, so a cancelled battle takes none: the pot is the
/// entries again and every entry is refunded in full.
pub fn cancel(b: &mut Battle, by_keeper: bool, reason: u8, now: i64) -> Res<()> {
    // Saturating: a far-future deadline must not make every cancel (the keeper's too) panic.
    let timed_out = match b.state {
        bs::JOINING => now >= b.join_deadline.saturating_add(START_TIMEOUT_SECS),
        bs::LIVE => now >= b.started_at.saturating_add(MATCH_TIMEOUT_SECS),
        _ => return Err(E::CannotCancel),
    };
    let reason = if by_keeper {
        if reason != cr::MATCH_CANCELLED && reason != cr::MATCH_ABANDONED {
            return Err(E::InvalidCancelReason);
        }
        reason
    } else if timed_out {
        cr::TIMEOUT
    } else {
        return Err(E::CannotCancel);
    };
    b.pot = b.pot.checked_add(b.fee_total).ok_or(E::Overflow)?;
    b.fee_total = 0;
    b.state = bs::CANCELLED;
    b.cancel_reason = reason;
    Ok(())
}

pub fn refund(b: &mut Battle, e: &mut Entry) -> Res<u64> {
    if b.state != bs::CANCELLED {
        return Err(E::NotCancelled);
    }
    if e.refunded {
        return Err(E::AlreadyRefunded);
    }
    // Defence in depth: never more tickets refunded than bought.
    let refunded = b
        .refunded
        .checked_add(e.tickets)
        .ok_or(E::MoneyNotConserved)?;
    if refunded > b.tickets {
        return Err(E::MoneyNotConserved);
    }
    let amount = b
        .entry_amount
        .checked_mul(u64::from(e.tickets))
        .ok_or(E::Overflow)?;
    e.refunded = true;
    b.refunded = refunded;
    Ok(amount)
}

/// Fees and dust go to the treasury once, after finalization.
pub fn take_fee(b: &mut Battle) -> Res<u64> {
    if b.state != bs::FINAL {
        return Err(E::NotFinal);
    }
    if b.fee_withdrawn != 0 {
        return Err(E::FeeAlreadyWithdrawn);
    }
    b.fee_withdrawn = 1;
    b.fee_total.checked_add(b.dust).ok_or(E::Overflow)
}

#[cfg(test)]
mod tests;
