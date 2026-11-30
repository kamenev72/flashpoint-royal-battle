# Battle: trust model

Draft for the README and the submission description (FP-061 step 1, 2026-11-28). Every sentence
rests on a row of [facts.md](facts.md); the row IDs are in brackets and are removed when the text is
pasted elsewhere.

## Who can do what

Battle has four roles. The program enforces the money and the rules of play; one key, the keeper,
is trusted with the facts of the match.

**Players** join with tickets before the deadline, pick in round windows and claim a prize or a
refund, each only for their own wallet [P1, P3, P7, P17, K4].

**The program checks by itself:**

- the join deadline and every pick window, by the chain clock; one entry per wallet and one pick
  per round, from an entry that is still alive [P2, P3, P7];
- lives, the majority that stands in for skipped picks, the tie-break, and the rounds that do not
  count (void, nobody picked, everyone wrong, one wallet left) [P5, P6, P9, P10, P12];
- that rounds apply in a fixed order by answer time, and only after their window closed, so for
  the answer times the keeper posts, the order of its calls cannot change the outcome [P14];
- that a round answered before its scheduled window end plus a margin is void [P11];
- the money: 2% of the pot per counted round; at finalization prizes, dust and fees must add up to
  the tickets bought, or finalization fails; prizes never exceed the surviving tickets and refunds
  never exceed the tickets bought [P13, P16, P17, P18].

**The keeper** (one key, held by the operator) is trusted to:

- create battles and set their parameters: ticket price, minimum players, deadline, window length,
  margin, match id and rules hash [K1];
- open rounds and post each answer, or void the round, with the match time of the answering event.
  The program checks the outcome range, the half, the order and the window; it cannot check that
  the answer is true, and the match time decides whether a round is void [K1, K2, P11];
- close a window early (a VAR check, a penalty, a gap in the feed) and record halftime and full
  time [K1, P15];
- cancel a battle before full time, giving "match cancelled" or "match abandoned" as the reason,
  which the program cannot check. Every entry can then claim a full refund, fees included [K3, P18].

The keeper cannot move tokens, pick for a player or change anyone's lives directly: every pick is
signed by the player's own wallet, and lives change only by the program's rules [K4, P7, P21].

**Anyone** can start a battle after its deadline (it cancels itself if too few wallets joined),
finalize it after full time, and cancel it with full refunds if it was not started 3 hours after
the deadline or full time was not recorded 7 days after the start [P4, P16, K5].

**The admin** (the operator) rotates the admin, keeper and treasury keys and moves fees and dust to
the treasury once, after finalization [K7, P19].

**The upgrade authority** (one key, the operator's) can replace the program; there is no multisig.
We will not change the program, its IDL or its devnet deployment until 15 December 2026, the end of
judging [K8, K9].

## What the demo is

- The keeper replays a recorded match. Before anyone joins, the battle stores sha256 of the match
  journal as its `match_id`, and the CLI refuses to run a battle bound to another journal. The
  keeper reads no match feed [K10, K11].
- The demo journals are in the repository, so their answers are known in advance. That is fine for
  test tokens and is why no real money is involved [K12, N6].
- On devnet the `rules_hash` is a hash of a label, not of a rules text [K13].
- Tokens come from a test mint controlled by the admin; there is no faucet, and the operator funds
  player wallets [K14].

## What it does not protect against yet

These are known limits of the devnet version. Our analysis is that real money would need hidden
picks, one account per person, windows closed by feed signals, an independent audit and a
multisig; none of this is scheduled [N7].

- The keeper is a single point of trust for match facts and a single point of failure for running
  the match: if it stops mid-match, players get their money back only through its cancel or the 7-day timeout
  [K2, K6].
- Picks are public as soon as they land, so a late picker sees the tally; one wallet with many
  tickets sets the majority that skipped picks follow; nothing stops one person from playing
  several wallets; the tie-break can be computed from the tally [P2, P9, P10, P22].
- No independent security audit has been done; the reviews were made by AI agents [K15].
