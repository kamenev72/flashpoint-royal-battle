# fp-battle-journal-v1

The match facts behind one Battle (`programs/battle`) and the flash rounds they give birth to. Plan
FP-066 owns this contract. Three consumers must agree on it:

- the Battle screen labels chain rounds and shows score and minute;
- the MODEL source plays a match without a chain;
- FP-065's round driver (`tools/battle`) opens and answers rounds on chain, and must reproduce the
  golden births in this directory.

Import it as `@flashpoint/client/battle/journal`. The journal holds facts only. Births are derived
from the facts by `deriveBirths`, so they are never stored in the journal.

| File | Contents |
|---|---|
| `types.ts` | Journal, event, birth and plan types; defaults |
| `parse.ts` | `parseJournal(text)`, `validateJournal(value)`, `canonicalJournalText`, `journalSha256` |
| `schedule.ts` | `schedule`, `matchTimeline`, `compressGap` |
| `births.ts` | `deriveBirths`, `birthsFile`, `birthsFileText`, `outcomeLabels` |
| `journals/<id>.json` | Match journals that may ship to the site, each with a golden `<id>.births.json` |
| `vectors/<id>.json` | Synthetic MODEL journals for rule paths the matches do not reach, with golden births. These are not shipped |

## 1. Format

```json
{"schema":"fp-battle-journal-v1","journal_id":"fp039","evidence":"model",
 "source":{"ref":"apps/web/e2e/fixtures/fp039-match-script.ts","sha256":"…"},
 "teams":["England","Argentina"],
 "clock":{"unit":"s","precision":"minute","convention":"H1 from 0; H2 kickoff at 2700; minute label m+k ends at (m+k)*60"},
 "events":[{"seq":1,"half":1,"clock_s":0,"label":"0","kind":"kickoff"}, …]}
```

| Field | Rule |
|---|---|
| `schema` | `fp-battle-journal-v1` |
| `journal_id` | lowercase `a-z0-9` words joined by single `-`, at most 64 characters |
| `evidence` | `model` or `public-reconstruction` |
| `source.ref` | Repository path or URL the facts came from (printable ASCII, no spaces) |
| `source.sha256` | sha256 of that source when the facts were taken. This is provenance, not a gate. It is `null` only for a synthetic MODEL journal, whose `ref` starts with `synthetic:` |
| `teams` | `[home, away]`, two different printable-ASCII names. Index 1/2 is the program's team code |
| `clock.unit` / `precision` | `s`, and `minute` (every event on a whole minute) or `second` |
| `clock.convention` | The constant string above |
| `events` | At most 1024 events, in feed order |

Every event has `seq, half, clock_s, label, kind`, in this order. Some kinds add fields:

| `kind` | Extra fields | Meaning |
|---|---|---|
| `kickoff` | none | Start of a half. Half 1 is at `clock_s` 0, half 2 at 2700 |
| `half_time` | none | First-half whistle (half 1), at 2700 or later (stoppage) |
| `full_time` | none | End of normal time (half 2), at 5400 or later. Extra time and penalties are not played |
| `goal` | `team` | The credited team, so an own goal is already resolved |
| `red_card` | `team` | The carded team |
| `var_start` | `ref` | VAR check of goal or red card `ref` |
| `var_end` | `ref`, `decision` | `stands` or `overturned` |
| `penalty_awarded` | `team` | The team awarded the penalty |
| `feed_gap` | `until_clock_s` | The feed is out until this clock (same half) |

**Clock.** `clock_s` is the feed clock, the same convention as the keeper's `minute_ms`. The first
half counts from 0 and the second half restarts at 2700. A minute label `m` or `m+k` (`45+2`,
`90+3`) ends at `(m+k)*60`:

- At `minute` precision, `clock_s == (m+k)*60`.
- At `second` precision, `(m+k-1)*60 < clock_s <= (m+k)*60` (label `0` only at 0).
- First-half labels are 0..45, with `+k` only on 45. Second-half labels are 45..90, with `+k` only
  on 90.

## 2. Validation

`parseJournal` refuses with the first broken rule, as `{ok:false, error:{code, path, message}}`. It
never returns a partial journal. `validateJournal` applies the same rules to a parsed value, except
`json`, `canonical` and the byte limit. Both return a frozen copy built from the checked fields.

| Code | Refused when |
|---|---|
| `size` | Over 262 144 bytes, or over 1024 events |
| `json` | Not JSON (a BOM included) |
| `canonical` | The file bytes are not `JSON.stringify(value) + "\n"`. This covers whitespace, number spelling, escapes, duplicate keys and a missing or extra newline |
| `keys` | An object is missing a key, has an extra one, or has its keys in another order than this spec |
| `field` | A value has the wrong type or range, or the object is not a plain data object |
| `schema` | Another schema id |
| `seq` | `seq` does not go 1, 2, 3, … |
| `order` | `(half, clock_s)` decreases |
| `clock` | Not a whole minute at `minute` precision, or a kickoff or whistle at the wrong clock |
| `label` | The label does not match `clock_s` and `half` |
| `boundary` | The first event is not the first-half kickoff; a kickoff, `half_time` or `full_time` is missing, repeated or out of place; or the journal does not end with `full_time` |
| `outside_half` | A goal, card, VAR, penalty or feed-gap event outside a half (between `half_time` and the second kickoff, or with the wrong `half`) |
| `after_full_time` | Any event after `full_time` |
| `var_pair` | Any of these: `var_end` without the open `var_start` for its ref; `var_start` that does not refer to the latest goal or red card of the same half; a second check of one event; any event other than the open check's `var_end` while a check is open |
| `feed_gap` | `until_clock_s <= clock_s`, or a later event of the same half inside the gap |

## 3. Canonical bytes and match_id

A journal file is exactly `JSON.stringify(journal) + "\n"`, with the key order of section 1. Equal
facts therefore have equal bytes. The driver may bind a battle to its journal with
`match_id = sha256(file bytes)` at `create_battle` (`journalSha256`). The screen shows score and
minute only when that digest equals `Battle.match_id`. Births files follow the same rule.

## 4. Births (set В, variant V2)

Kinds and outcomes follow `open_round`: kind 0 is next goal (3 outcomes: 1 home, 2 away,
3 nobody); kind 1 is equaliser and kind 2 is red card (2 outcomes: 1 yes, 2 no). `team` is 0 for
next goal, otherwise the team asked about.

The rules read the match in feed order: a round is open from its birth until the event that answers
it, whatever the driver has already sent (section 5). So whether events share a second changes
only timing: open and answer times, first-window voids and `late` skips. With `late_s` off the
births and their answers are the same as with one event per distinct second (tested).

1. **Next goal** opens at each kickoff and after each goal that takes effect. It is answered by the
   team of the next goal of that half, or by 3 (nobody) at the half's whistle.
2. **Equaliser**: after a goal, the team left trailing gets one if it has not had one in this half
   (once per team per half). It is answered 1 (yes) by a goal in this half that levels the score,
   and 2 (no) at the half's whistle.
3. **46' equaliser**: at the second kickoff with an unequal score, the trailing team gets one. It
   uses that team's second-half slot.
4. **Red card**: after a card, if one team has more players (fewer red cards), that team gets a
   round, unless its red round is still open. It crosses half time (`crosses_half`). It is answered
   1 on that team's next goal in either half, and 2 at full time.
5. **VAR**:
   - A goal or card directly followed by its `var_start` at the same clock is under review from the
     start. It takes effect only at `var_end` with `stands`. Its answers carry the incident's time
     (`answer_seq` is the goal), and its births count from the confirmation (`cause_seq` is the
     `var_end`). With `overturned` it never happened.
   - A later check of an event already in effect: with `overturned`, the score or card count is
     reverted, and its open equaliser and red rounds are resolved with winner 0 (premise void).
     Rounds it already answered stay applied, and next-goal rounds continue.
   - A used equaliser slot is not given back.
6. **Skips**: a birth is skipped and reported when it would open more than `late_s` (60 s) after its
   cause event, would be a 5th open round (`max_open` 4), or would be a 25th round (`max_rounds`
   24). A skipped equaliser still uses its slot. Under these rules at most 1 next goal, 1 equaliser
   and 2 red rounds can be open at once. With the program's MAX_OPEN of 4, `max_open` therefore
   never skips a valid journal; `vectors/four-open` reaches exactly 4.

## 5. Driver model

`deriveBirths(journal, at, params)` simulates the driver with event `i` at wall time `at[i]`, and
returns the births, the skips and the driver's program calls (`plan`). The driver works like this:

- It handles events strictly in `seq` order. Handling starts at `now = max(now, at[i])`, so an
  event whose time has passed is handled late.
- `event_ts` is the answering event's time, which never decreases. The program applies rounds in
  canonical order: `(event_ts, k)` must strictly increase over applied rounds
  (`engine::in_canonical_order`, `Battle.last_round_plus_one`), otherwise `EventTimeOutOfOrder`.
  Once round k is applied at time T, a round with a lower k answered at T can never be applied, so
  the battle could only end by cancellation.
- Set В (FP-065 section 3, "Порядок применения") applies all answers of an event before the
  rounds born by that event open. So an event's answers go out as one **batch** right away: one
  transaction of adjacent `resolve_round` calls in ascending k, sent once every window in it has
  closed (`resolve_round` needs `now >= window_end`). In the plan they share `batch` (0, 1, 2, … in
  plan order), `at`, `event_at` and `answer_half`. Batches follow each other in strictly increasing
  `(event_ts, k)`, so several batches can share one event time, for example two goals in one minute.
- Two events can share one second at minute precision, such as a goal at 45' and the half-time
  whistle at 45'. When a later event at the same second answers an open round older than the
  newest round of the batch (here the whistle's "no" for an equaliser born before the goal's next
  goal round), canonical order needs that answer first. It joins the batch, before the births
  open, with its own `answer_seq` and the shared `event_at`. Answers to newer rounds stay with
  their own event. The look-ahead stops at a whistle or a kickoff.
- Such a round is resolved on chain early, but the birth rules still count it as open until its
  answering event is reached (section 4). A card in between therefore births no second red round
  for that team, and the round still counts toward `max_open`. The chain then has at most as many
  open rounds as the rules count, so the program's MAX_OPEN still holds.
- A goal under VAR review from the start takes effect only at its `var_end`, and nothing else may
  come between. If such a goal at the same second could answer one of those older rounds, the
  driver waits for the decision before it sends the batch: with `stands` the answer joins the
  batch, with `overturned` it does not. The births of the event then open at the decision time,
  and those more than `late_s` behind are skipped as `late`.
- If the order still cannot be kept, `deriveBirths` throws instead of returning a plan the program
  would refuse. This happens when the given times put a second-half answer on the half-time
  whistle's second: before `halftime` the program refuses it as WrongHalf, after it by canonical
  order. `schedule` cannot produce that, because it requires a break of at least 1 s.
- The rounds born by an event open after its batch, in the order next goal, equaliser, red card. A
  round opens at `now` with `window_end = now + window_s`. `open_round` posts the birth's
  `cause_seq`, which the program stores in `Round.cause_seq` and emits in `RoundOpened`.
- `var_start`, `penalty_awarded` and `feed_gap` close every open window early (`close_window`).
  Known gap in this reference driver: while it holds a batch (a VAR check from the start, a
  later event in the same second, or a batch waiting for the windows of the rounds it answers to
  end), it handles these events only after the batch, so a window can stay open for up to
  `window_s` after them. `close_window` has no ordering constraint in
  `logic.rs`, so a live keeper (FP-065 step 3) must send it at once on these events, without
  waiting behind a held batch.
- `half_time` answers every round that does not cross half time, sends the batch, then calls
  `halftime`. `full_time` answers the rest, sends the batch, then calls `end_match`.
- `void_hint` predicts the program: `premise_overturned` when winner 0 is posted, and
  `first_window` when `event_ts < open + window_s + delta_s` (`logic.rs` `resolve_round`). In the
  golden files `winner` is the answer the driver posts, even when the program will void the round.
- A round can open after its answer already happened: two goals inside one window, as in
  `vectors/two-goals-in-window`. The void rule then voids it. A birth more than 60 s behind is
  skipped instead.

Defaults (`DEFAULT_BIRTH_PARAMS`): `window_s` 60, `delta_s` 10, `late_s` 60, `max_open` 4,
`max_rounds` 24.

## 6. Schedule

`schedule(journal, kickoff_unix, params)` gives the wall time of each event. Births do not depend
on the origin. FP-065's keeper executor (`nextKeeperStep` in `@flashpoint/client/battle`) takes a
plan with times in seconds from kickoff and adds `Battle.join_deadline` itself, so its driver builds
the plan from `schedule(journal, 0)`, the origin of the births files.

1. Match timeline: first-half events at `clock_s`. Second-half events come `halftime_s` (default
   900, MODEL; at least 1, section 5) after the half-time whistle, plus their `clock_s - 2700`.
2. Each gap between consecutive events up to `flat_s` (F, default 90) is kept. A longer gap becomes
   `max(F, ceil(gap / ratio))` (r, default 10). With `ratio` 1 the schedule is real time.

F is at least the window plus δ plus a margin, so a gap that decides a first-window void (under
70 s) is never changed. For both shipped matches the real-time and compressed births are equal
(tested). FP039 runs in 804 s and ENG–ARG in 810 s on the default schedule (MODEL).

## 7. Births file

`<id>.births.json` is `birthsFileText(birthsFile(journal, sha256(journal file), params))`, with the
schedule from kickoff 0:

```json
{"schema":"fp-battle-births-v1","journal_id":"fp039","journal_sha256":"…",
 "params":{"window_s":60,"delta_s":10,"late_s":60,"max_open":4,"max_rounds":24,"flat_s":90,"ratio":10,"halftime_s":900},
 "schedule_s":[0,90,…],
 "births":[{"k":0,"kind":0,"team":0,"outcomes":3,"crosses_half":false,"cause_seq":1,"answer_seq":2,"winner":1,"void_hint":null},…],
 "skipped":[{"kind":0,"team":0,"cause_seq":4,"reason":"late"}]}
```

A file named `<id>.<param>-<value>.births.json` holds the same journal under non-default params.

## 8. Journals and vectors

| Journal | Evidence | Births | Shows |
|---|---|---|---|
| `fp039` | MODEL, the scripted demo match (`FP039_MATCH`; teams, goals 12' ENG, 38' ARG, 68' ARG, 88' ENG under VAR until 89') | 8, the last one void | Non-void rounds (`void_hint` null) in both halves; a goal under review; a first-window void at 90' |
| `eng-arg` | Public reconstruction of the approved manifest (goals 55' ENG, 85' ARG, 90+3' ARG; FA report minutes). HT 45:00 and FT 95:00 are model times (manifest clock policy) | 7, one in the first half | The same rounds as the program host test `three_second_half_goals_replay` |
| `vectors/red-card-crosses-half` | Synthetic MODEL | 5 | A red round open through half time, answered in the second half |
| `vectors/equaliser-46` | Synthetic MODEL | 7 | The 46' equaliser and the slot it uses |
| `vectors/equaliser-once-per-half` | Synthetic MODEL | 7 | A second equaliser for one team in one half is not born; the next half's is |
| `vectors/var-overturn` | Synthetic MODEL, second precision | 7 | A goal overturned after it took effect voids its equaliser; a goal under review from the start that is overturned never counts |
| `vectors/two-goals-in-window` | Synthetic MODEL, second precision | 6 + 1 skipped | First-window voids and a birth more than 60 s late |
| `vectors/four-open` | Synthetic MODEL | 8 | Four open rounds; with `max_open` 3 the 4th is skipped |

Neither match has a red card, and the approved manifest cannot hold one. So red-card rounds exist
only in the synthetic vectors.

## 9. Consumers

- **Screen.** It reveals score and minute as of event
  `R = max(cause_seq of opened rounds, answer_seq of applied rounds, half_time if phase 2, full_time if ended)`.
  Chain round k matches birth k only when `Round.cause_seq`, `kind`, `team` and `outcomes` all
  agree. Any disagreement, including `cause_seq` 0 (no cause posted; seqs start at 1), shows
  "journal does not match chain" and chain-only labels. The full journal file is public, which is
  a spoiler; label it MODEL or replay.
- **Driver.** It must reproduce the golden births and `schedule_s` for the same params, post each
  birth's `cause_seq` at `open_round`, send each `batch` as one transaction, log every skip, and
  post `event_ts` from chain time, never later than chain now.

## 10. Versioning

v1 is frozen once a battle binds a journal digest. Any change to the format, the validation, the
birth rules, the driver model or a default that changes a golden file needs a new schema id
(`…-v2`) and new golden files. To regenerate a golden file, compile the SDK and write
`birthsFileText(birthsFile(journal, sha256(text), params))` next to the journal. The test
`battle_journal_golden_births_files_match_the_reducer` fails until every file matches.
