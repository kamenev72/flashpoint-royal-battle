# Battle rules

The rules of Battle as the program on devnet runs them: `programs/battle`, ELF sha256
`e0814208f4e0ac325f5913fd3ba26ed52aebdb76c5fb53d412530c876d51e6cf`, program
`CjRZ9JiX4wp7MtTFnSdHszFJSV7kZpC1Kyapxp1xpfsk`. Every rule names the code that enforces it, as
`file:lines` under `programs/battle/src/` unless the path is written in full. Line numbers refer to
the repository at commit `3ef0da1` (30 November 2026); the program does not change until
15 December 2026, other files may. Where a rule is the keeper's and the program does not check
it, the rule says so. The short version is in the [README](../../README.md#rules-in-ten-lines);
the trust model is in [trust-model.md](trust-model.md).

Words in **bold** are terms; values in `code` are the program's constants.

## 1. Terms

- **Battle**: one football match (regular time only) with one pool. `lib.rs:1-6`
- **Ticket**: a share of the entry at the battle's fixed price. `logic.rs:64-79`
- **Entry**: one wallet's place in a battle, with one or more tickets. Every pick and every life
  of an entry belongs to all its tickets. `state.rs:162-177`
- **Round**: one question of the match with 2 or 3 outcomes and a pick window. `logic.rs:130-181`
- **Pick**: the outcome an entry chooses in a round. `logic.rs:234-266`
- **Pot**: the price of all tickets bought, minus the fees taken so far. `state.rs:108-109`
- **Counted round**: an applied round that takes a fee and costs each wrong entry a life (section 6).
  `engine.rs:34-53`
- **Survivor**: an entry still alive at full time; all its tickets survive. `logic.rs:428-455`
- **Keeper**: the key that publishes the facts of the match. **Admin**: the key that manages keys
  and fees. Both are set in the program's Config. `state.rs:53-63`

## 2. Battle parameters

Set by the keeper when it creates the battle; they never change afterwards. `logic.rs:26-52`,
`lib.rs:26-36`

| Parameter | Allowed | Devnet battles of 20 Nov 2026 |
|---|---|---|
| Ticket price | more than 0 | 1 token (6 decimals) |
| Minimum players (wallets) | `MIN_PLAYERS` 2 to `MAX_PLAYERS` 100,000 | 2 |
| Join deadline | later than the creation time | 600 s after the run started |
| Pick window | `MIN_WINDOW_SECS` 5 to `MAX_WINDOW_SECS` 600 seconds | 30 s |
| Margin δ for void rounds | 0 to `MAX_DELTA_SECS` 300 seconds | 5 s |
| Match id | 32 bytes; the demo uses sha256 of the match journal | sha256 of `fp065-localhost.json` |
| Rules hash | 32 bytes | sha256 of the label `fp065-localhost-rules-v1` |

Sources for the devnet column: `reports/battle/devnet-runs.md:3-5,23`,
`tools/battle/journals/fp065-localhost.births.json` (`params`), which the keeper runner binds into
the battle (`clients/ts/src/battle/chain/runner/match.ts:73`). Constants: `state.rs:22-27`.

The match id and the rules hash bind a battle, before anyone joins, to a match journal and to a
rules text (for the battles of 20 November 2026, a label; table above). Which rules text a battle
is bound to is written in its run report, not in this file. The program stores both values and
checks neither. `logic.rs:41-43`

The design target for the pick window is about one minute; the program takes it as
a parameter, and the devnet battles used 30 seconds.

## 3. Joining

1. Anyone can join before the join deadline, by the chain clock, with one or more tickets, and pays
   price × tickets into the battle's vault. `logic.rs:54-62,81-96`, `lib.rs:188-213`
2. One entry per wallet: the entry account is derived from the battle and the wallet. A wallet that
   is out cannot join again. `lib.rs:513-535`
3. A joined wallet can buy more tickets until the deadline. `logic.rs:98-106`, `lib.rs:215-237`
4. At most `MAX_PLAYERS` 100,000 wallets can join a battle. There is no cap on tickets except that
   all tickets of the battle and their price must fit the program's counters. `logic.rs:64-88`,
   `state.rs:20-22`
5. Joining creates the player's entry account, whose rent the player pays; there is no instruction
   to close it. `lib.rs:513-535`

## 4. Start or cancel

1. After the deadline anyone can start the battle. `logic.rs:108-128`, `lib.rs:239-250`
2. If fewer wallets than the minimum joined, the start cancels the battle instead, and every entry
   can be refunded (section 9). One wallet with many tickets cannot start a battle alone.
   `logic.rs:116-120`, `state.rs:23-24`
3. At the start the pot is the price of all tickets bought, and the first half begins.
   `logic.rs:121-127`

## 5. Rounds and picks

1. The keeper opens each round, with 2 or 3 outcomes. At most `MAX_OPEN` 4 rounds are open at once
   and at most `MAX_ROUNDS` 24 are opened per battle. `logic.rs:130-181`, `engine.rs:18-19`,
   `state.rs:15`
2. The window runs from the opening for the window parameter, by the chain clock. The keeper may
   close it early at any time; the intended reasons (a VAR check, a penalty, a gap in the feed)
   are the keeper's word, not checked by the program. Picks already sent stay.
   `logic.rs:155-158,191-202`
3. An entry that is still alive may pick once per round, inside the window. A pick cannot be
   changed. `logic.rs:234-253`
4. A pick counts for all the entry's tickets: the round's tally for that outcome grows by the
   entry's tickets. `logic.rs:254-264`
5. Picks are public at once: the tally is on chain and every pick emits an event. `lib.rs:288-297`
6. Which questions open and when is the keeper's rule, not checked by the program; the program
   accepts any round with 2 or 3 outcomes. The demo keeper opens "next goal" (home / away /
   nobody) at each kick-off and after each goal; "will they equalise?" (yes / no) for a team that
   falls behind, once per team per half; and after a red card, "will the team with more players
   score before full time?" (yes / no), which may stay open across halftime. Goals answer them; the
   half-time whistle answers the rounds that do not cross halftime ("nobody" or "no"), and full
   time answers the rest. `clients/ts/src/battle/journal/births.ts`: `nextGoal`, `equaliser`,
   `redCard`, `deriveBirths`, `goalAnswers`, `whistleAnswers`, `outcomeLabels`

## 6. Applying a round

The keeper applies a round by posting its answer, the time of the answering event (unix time,
compared with the chain clock) and the half. The program does not check that the answer or the
event time is true, nor why the keeper posts no answer: those are the keeper's word (see
[trust-model.md](trust-model.md)). Given them, the program checks and decides:

1. The window must be closed by the chain clock, the half must be the current half, and the event
   time must not be in the future. `logic.rs:296-312`
2. Rounds apply in a fixed order: by event time, then by round number, strictly increasing. For
   the event times the keeper posts, the order of its calls cannot change the result.
   `engine.rs:278-288`, `logic.rs:307-309`
3. **Void.** The round is void when the posted event time is before the opening plus the window
   length plus δ (an early close does not move this line), or when the keeper posts no answer.
   The keeper's rule is to post no answer when the round's premise was cancelled, for example by
   VAR; the program cannot check the reason. `logic.rs:282-283,316-317`
4. **Majority.** The outcome with the most tickets in the tally. An entry that did not pick counts
   as having picked the majority. Equal leaders are ordered by outcome number and one is chosen by
   sha256 of the battle address, the round number and the tallies. `engine.rs:110-139`,
   `lib.rs:54-63`
5. **Does it count?** A round does not count when it is void, when nobody picked, when no entry
   alive at that moment got the answer right (itself or through the majority), or when only one
   wallet is alive. `engine.rs:34-47,141-169`
6. **Lives.** In a counted round every entry whose pick (or majority stand-in) is wrong loses a
   life; with no life left it is out. A counted round always leaves at least one entry alive.
   `engine.rs:187-254`
7. **Bonus life (rule s1_h2).** Every entry starts with one life and never has more than two. In a
   counted round whose window opened in the second half, if fewer than a third of the round's
   tally (in tickets) chose the answer, the entries that picked the answer themselves get a second
   life; an entry with two keeps two. Entries that skipped never get it. Halftime itself changes no
   lives. `engine.rs:20-23,99-108,229-233,256-276`, `logic.rs:321-322,365-386`
8. **Fee.** A counted round takes 2% of the current pot, rounded down (`FEE_BPS` 200). Other rounds
   take nothing. `engine.rs:30-32,290-295`, `logic.rs:331-337`
9. An applied round is final: no instruction changes an applied round. `logic.rs:183-189`

## 7. Halftime and full time

1. The keeper records halftime once; then the second half begins. Only rounds the keeper opened
   with the `crosses_half` flag (the demo keeper sets it for red-card rounds) can still be open
   then. `logic.rs:365-386`
2. The keeper records full time in the second half, once no round is open. Extra time and
   penalties are not played. `logic.rs:388-402`
3. The moments of halftime and full time are the keeper's word; the program does not check them.
   The halftime moment decides which rounds can give a bonus life: a round records the half in
   which it opened. `logic.rs:173,322,365-402`

## 8. Finalization and prizes

1. After full time anyone can finalize. `logic.rs:404-426`, `lib.rs:349-360`
2. The prize per surviving ticket is the pot divided by the surviving tickets, rounded down; the
   remainder is **dust**. `engine.rs:297-305`
3. Finalization fails unless prize × surviving tickets + dust + all fees equals the price of the
   tickets bought. `logic.rs:411-421`
4. Each survivor claims prize × its tickets once, to its own token account. Claims can never exceed
   the surviving tickets. `logic.rs:428-455`, `lib.rs:586-608`
5. The admin moves the fees and the dust to the treasury once, after finalization.
   `logic.rs:508-518`, `lib.rs:421-445`

## 9. Cancellation and refunds

1. The keeper can cancel a battle that is joining or under way, giving the reason "match
   cancelled" or "match abandoned". The program checks only that one of these two codes is given,
   not that the match was cancelled. `logic.rs:460-471`, `state.rs:46-51`
2. Anyone can cancel a battle that was not started 3 hours after the join deadline
   (`START_TIMEOUT_SECS`), or whose full time was not recorded 7 days after the start
   (`MATCH_TIMEOUT_SECS`). `logic.rs:462-476`, `state.rs:28-31`
3. A cancelled battle takes no fee: the fees counted so far return to the pot. `logic.rs:477-478`
4. Each entry can claim a refund of price × its tickets, once. Refunds can never exceed the
   tickets bought.
   `logic.rs:484-506`
5. Once full time is recorded, a battle can no longer be cancelled. `logic.rs:462-466`

## 10. Who signs what

| Action | Signer | Code |
|---|---|---|
| Create a battle, open rounds, close a window early, apply a round, halftime, full time | the keeper | `lib.rs:483-488,563-571` |
| Cancel with a match reason | the keeper | `lib.rs:386-395` |
| Start, finalize, cancel after a timeout | anyone | `lib.rs:557-561,610-617` |
| Join, buy more tickets, pick, claim, refund | the player, for its own wallet | `lib.rs:513-555,573-608` |
| Rotate the admin, keeper and treasury keys (the new admin co-signs); move fees to the treasury | the admin | `lib.rs:136-149,470-480,619-632` |
| Replace the program | the upgrade authority | `reports/battle/devnet-runs.md:14,17` |

## 11. What these rules leave out

- There is no deadline for claiming a prize or a refund on devnet.
- Nothing links wallets to people, so one person may play several wallets, and one wallet with
  many tickets sets the majority that skipped picks follow. On devnet with test tokens this is
  disclosed, not prevented.
- Our analysis is that real money would need hidden picks, one account per person and windows
  closed by feed signals; none of this is scheduled.

