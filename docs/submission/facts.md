# Battle submission: facts ledger

Every claim about the product that goes into a submission text (descriptions, README, video
scripts, the site) is a row here, and a claim without a row stays out of the texts. Rows were
checked against the code of 28 November 2026 (commit `132f958`) unless a row says otherwise.

**Columns.**

- **Class** is the evidence class: `code` (what the program source does), `test` (a test in this
  repository; `simulated` when it runs on LiteSVM or a local validator), `realized` (Solana
  devnet), `model` (a count or simulation, not a measurement of players), `git` (repository
  history), `statement` (the founder's own statement or commitment), `analysis` (our reasoning
  from the rows it names), `external` (a public web page, named).
- **n** is the number of independent cases behind the claim.
- **Use**: `yes` — may go into texts as written; `label` — only with the label given.

Every source is a file in this repository, a command to run in it, a commit of its history, or the
founder's own statement. The exceptions: T5, whose logs of our last test run are not published
(T5 gives the commands to repeat it), X1 and X2, public web pages, and R1, whose export tool stays
in the private repository (the public repository's own log shows its result). The full rules, each line
with its code reference, are in [RULES.md](RULES.md); section 1 below summarizes them.

## 1. The game (program rules)

Program: `programs/battle/src`. The tests that pin these rules are in section 4.

| ID | Claim | Source | Class, n | Use |
|---|---|---|---|---|
| P1 | One battle is one football match with one pool. Players buy tickets at one fixed price, as many as they like per wallet, until the join deadline; more tickets can be added until then. | `programs/battle/src/lib.rs:1-6,188-237`; `programs/battle/src/logic.rs:64-106` | code; test `tickets_weigh_picks_and_payouts` | yes |
| P2 | One entry per wallet: the entry account is derived from (battle, wallet), so a second join fails, and a knocked-out wallet cannot re-enter. Nothing links wallets to people: one person may play several wallets. | `programs/battle/src/lib.rs:513-535` | code | yes |
| P3 | The deadline is checked by the chain clock: no join or top-up at or after it. | `programs/battle/src/logic.rs:54-62` | code | yes |
| P4 | After the deadline anyone can start the battle; if fewer wallets than the minimum joined (never less than 2), it is cancelled instead and every entry can be refunded. | `programs/battle/src/logic.rs:30-32,108-128`; `programs/battle/src/state.rs:23-24`; `programs/battle/src/lib.rs:239-250,557-561` | code; test `battle_localhost.rs:13-14` (battle 66) | yes |
| P5 | Every entry starts with one life for the whole match and never holds more than two. Halftime changes no lives. | `programs/battle/src/engine.rs:20-23`; `programs/battle/src/logic.rs:93,204-222,365-386` | code | yes |
| P6 | Bonus life (rule s1_h2): in a round whose window opened in the second half, a right pick of an outcome chosen by fewer than a third of the round's picks (weighted by tickets) gives the pickers of that outcome a second life. Players who skipped never get it. | `programs/battle/src/logic.rs:321-322`; `programs/battle/src/engine.rs:99-108,229-233,268-273`; `programs/battle/src/state.rs:94-99` | code; host tests in `engine.rs` | yes |
| P7 | Each flash question of the match is a round with 2 or 3 outcomes. A pick is signed by the player's own wallet, accepted only inside the round's window by the chain clock, once per round, from an entry that is still alive, and it counts for all the entry's tickets. | `programs/battle/src/logic.rs:142-144,234-266`; `programs/battle/src/lib.rs:573-584` | code | yes |
| P8 | The window length is a battle parameter (5–600 s). The devnet battles used 30 s. | `programs/battle/src/state.rs:25-26`; `programs/battle/src/logic.rs:36-40,157`; `tools/battle/journals/fp065-localhost.births.json` (`params.window_s`) | code; realized, n = 2 | yes |
| P9 | A skipped pick counts as the round's majority pick. The majority is by tickets. | `programs/battle/src/engine.rs:110-139`; `programs/battle/src/logic.rs:254-264` | code | yes |
| P10 | A tie for the majority is broken by sha256 of the battle address, the round number and the tallies; no key chooses it. | `programs/battle/src/lib.rs:54-63`; `programs/battle/src/engine.rs:126-131` | code | yes |
| P11 | A round is void when its answer happened in the match before its scheduled window end (opening + window length) plus a margin δ (a battle parameter, 0–300 s; 5 s on devnet), or when the keeper voids its premise. Closing a window early does not move this line. Picks land only before the window's end (P7), so a pick made after the answering event, by the event time the keeper posts, is always in a void round. | `programs/battle/src/logic.rs:240,282-283,316-317`; `programs/battle/src/state.rs:27`; `tools/battle/journals/fp065-localhost.births.json` (`params.delta_s`) | code | yes |
| P12 | A round does not count when it is void, when nobody picked, when nobody alive picked the answer (directly or through the majority), or when only one wallet is left alive. Only counted rounds cost lives and fees. | `programs/battle/src/engine.rs:34-47,143-169` | code | yes |
| P13 | Fee: 2% of the current pot, rounded down, per counted round; nothing for other rounds. | `programs/battle/src/engine.rs:30-31,290-295`; `programs/battle/src/logic.rs:331-337` | code | yes |
| P14 | Rounds apply in a fixed order by (answer time, round number), strictly increasing, and only after their window closed. For the event times the keeper posts, the order of its calls cannot change the outcome. | `programs/battle/src/engine.rs:278-288`; `programs/battle/src/logic.rs:296-312` | code | yes |
| P15 | Full time: the keeper records it in the second half once no round is open. Extra time and penalties are not played. | `programs/battle/src/logic.rs:388-402` | code | yes |
| P16 | After full time anyone can finalize. The pot is split equally per surviving ticket (rounded down; the remainder, "dust", goes to the treasury). Finalization fails unless prize × surviving tickets + dust + fees equals the tickets bought. | `programs/battle/src/logic.rs:404-426`; `programs/battle/src/engine.rs:297-305` | code; test `full_battle_pays_survivors_and_treasury_exactly` | yes |
| P17 | A survivor claims prize × its tickets once, to its own token account; claims can never exceed the surviving tickets. | `programs/battle/src/logic.rs:428-455`; `programs/battle/src/lib.rs:586-608` | code | yes |
| P18 | Cancellation refunds every entry in full (tickets × price), fees included: fees stay in the vault until finalization. No cancel and no refund after full time is recorded. | `programs/battle/src/logic.rs:457-506` | code; test `cancelled_battle_refunds_every_entry_once` | yes |
| P19 | Fees and dust go to the treasury once, after finalization. | `programs/battle/src/logic.rs:508-518`; `programs/battle/src/lib.rs:421-445,619-632` | code | yes |
| P20 | Limits: up to 24 rounds per battle, up to 4 open at once, up to 100,000 wallets. | `programs/battle/src/state.rs:15,22`; `programs/battle/src/engine.rs:18-19`; `programs/battle/src/logic.rs:145-153` | code | yes |
| P21 | Lives are tracked on chain in a histogram of (lives, pick in each open round); applying a round is one pass over 512 cells, with no loop over players, and each entry catches up lazily. A property test checks the histogram against a per-player model on 2,000 random cases. | `programs/battle/src/engine.rs:1-16,24-28,937-940`; `programs/battle/src/logic.rs:204-222` | code; test, n = 2,000 cases | yes |
| P22 | Picks are public as soon as they land: the tally is on chain and every pick emits an event. There is no commit-reveal. | `programs/battle/src/logic.rs:254-264`; `programs/battle/src/lib.rs:288-297` | code | yes |
| P23 | The demo keeper asks three kinds of questions: "next goal" (home / away / nobody), opened at each kick-off and after each goal; "will they equalise?" (yes / no); and "red card" (yes / no). Which questions open and when is the keeper's rule; the program accepts any round with 2 or 3 outcomes. | `clients/ts/src/battle/journal/births.ts:37-39,223-266,332-335`; `programs/battle/src/logic.rs:142-144` | code | yes |
| P24 | A battle is one account that holds its rounds (up to 24), and no instruction closes a battle or entry account. Checked at commit `3ef0da1`. | `programs/battle/src/state.rs:105,155`; `grep -n close programs/battle/src/lib.rs` finds only `close_window` and its error text (no `close =` constraint) | code | yes |

## 2. Trust model

The text for judges is [trust-model.md](trust-model.md); these are its facts.

| ID | Claim | Source | Class, n | Use |
|---|---|---|---|---|
| K1 | One keeper key (`Config.keeper`) signs creating battles, opening rounds, closing windows early, posting answers, halftime and full time. Early closes are meant for a VAR check, a penalty or a gap in the feed. | `programs/battle/src/lib.rs:252-347,483-488,563-571`; `programs/battle/src/logic.rs:191`; `programs/battle/src/state.rs:57-58` | code | yes |
| K2 | The keeper posts each round's answer (or 0, which voids the round), the match time of the answering event and its half. The program checks the outcome range, the half, the order and the window, not that the answer is true; the match time decides whether a round is void. | `programs/battle/src/lib.rs:300-326`; `programs/battle/src/logic.rs:296-317`; `programs/battle/src/state.rs:72-73` | code | yes |
| K3 | The keeper may cancel a battle before full time with the reason "match cancelled" or "match abandoned"; the program checks only that one of these two codes is given, not that the match was cancelled. | `programs/battle/src/logic.rs:460-471`; `programs/battle/src/state.rs:46-51` | code | yes |
| K4 | The keeper cannot move tokens or pick for a player. The program moves tokens into the vault only from the paying player and out of it only to a player's own account (prize, refund) or to the Config treasury (fees, by the admin); every pick is signed by the player. | `programs/battle/src/lib.rs:65-115,188-237,362-445,573-608,619-632` | code; test: substitution matrix (T2) | yes |
| K5 | Anyone can cancel with full refunds if the battle was not started 3 hours after the deadline, or full time was not recorded 7 days after the start. | `programs/battle/src/state.rs:28-31`; `programs/battle/src/logic.rs:462-476` | code | yes |
| K6 | If the keeper stops mid-match, rounds stay open and full time cannot be recorded; players are refunded through the keeper's cancel or the 7-day timeout. | `programs/battle/src/logic.rs:388-402,457-482` | code | yes |
| K7 | The admin rotates the admin, keeper and treasury keys (the new admin co-signs); the mint is fixed at setup. | `programs/battle/src/lib.rs:121-149` | code | yes |
| K8 | The program is upgradeable (loader v3) by one upgrade-authority key, the operator's, separate from the admin key; there is no multisig. | `reports/battle/devnet-runs.md:14,17`; `docs/battle/RUNBOOK.md:124-133` | realized, n = 1 deploy | yes |
| K9 | We do not change the program, its IDL or its devnet deployment until 15 December 2026, the end of judging. | the founder's commitment | statement | yes |
| K10 | In the demo the keeper replays a recorded match journal. The battle's `match_id` is sha256 of the journal file, written at creation, before anyone joins; the CLI refuses to run a battle bound to another journal. | `clients/ts/src/battle/journal/parse.ts:242-246`; `clients/ts/src/battle/chain/runner/match.ts:73`; `clients/ts/src/battle/chain/driver.ts:307`; test `battle_localhost.rs:2893-2897` | code; test, simulated, n = 1 | yes |
| K11 | The keeper reads no match feed: it derives every round from a complete journal loaded at the start. | `clients/ts/src/battle/chain/runner/match.ts:52-75`; `clients/ts/src/battle/chain/driver.ts:307` | code | yes |
| K12 | The demo journal and its rounds with answers are in the repository, so the demo answers are known in advance. | `tools/battle/journals/fp065-localhost.json`; `tools/battle/journals/fp065-localhost.births.json` (`births[].winner`) | code | yes |
| K13 | On devnet `rules_hash` is sha256 of the label `fp065-localhost-rules-v1`, not of a rules text. | `reports/battle/devnet-runs.md:5` | realized, n = 2 | yes |
| K14 | Tokens are a test mint (6 decimals, no freeze authority) whose mint authority is the admin; there is no faucet, and player funding stays with the operator. | `reports/battle/devnet-runs.md:19`; `docs/battle/RUNBOOK.md:328-333` | realized | yes |
| K15 | No independent security audit; reviews were done by AI agents (Claude and Codex). | `README.md` at `132f958`, line 163 | statement | yes |

## 3. On devnet

Devnet facts are realized on Solana devnet on 2026-11-20 and have not been re-read since. The
match events in both battles are simulated (a synthetic journal), and all four player wallets
were the operator's own.

| ID | Claim | Source | Class, n | Use |
|---|---|---|---|---|
| D1 | The Battle program is on devnet at `CjRZ9JiX4wp7MtTFnSdHszFJSV7kZpC1Kyapxp1xpfsk`; its ELF (408,120 bytes, sha256 `e0814208…6cf`) is the pin in the repository, and the CLI admits it on every devnet command. | `reports/battle/devnet-runs.md:14-16`; `clients/ts/src/battle/chain/program.ts:14`; `crates/local-harness/src/program_fixture.rs:61`; `programs/battle/src/lib.rs:24` | realized, n = 1 deploy | yes |
| D2 | Config `Dqqf8TnuarwL2gZXPwiN4bSJQE7zodYusxzuEfd3w9gY`, test mint `G7F4b9C8ec4YNU1R821nmChG6HqBUEjBgQwRhSJga3WK`. | `reports/battle/devnet-runs.md:18-19` | realized | yes |
| D3 | Two battles were played to the end on 2026-11-20: creation, joins (4 wallets, 5 tickets), 7 rounds, halftime, full time, finalization, the survivor's claim and the fee withdrawal. | `reports/battle/devnet-runs.md:21-40` | realized, n = 2; events simulated | label: "scripted match events, the founder's own wallets" |
| D4 | Battle accounts: `GGEWjN2BuEb5UkmCZSCFzD41jEwPdpqQWtZnXsrSPU3L` and `EasbkK87oDbYrUkm49FjkvSTKsSRtWCEmKsrgSQDb1yX`. | `reports/battle/devnet-runs.md:30` | realized, n = 2 | yes |
| D5 | 65 transactions; none failed and none ran out of compute. The heaviest instruction used 74% of its compute limit (`open_round`, 4,120 + 300 of 6,000). | `reports/battle/devnet-runs.md:49,58-73` | realized, n = 65 | yes |
| D6 | Worst-case `resolve_round` (448 occupied histogram cells) needs 42,425 compute units of a 54,000 limit. | `reports/battle/devnet-runs.md:65`; `reports/battle/cu_profile.json` | simulated (LiteSVM) | label: "local worst case" |
| D7 | In battle 1, on the public RPC, the keeper was up to 101 s late and the program voided 4 of 7 rounds as opened late. In battle 2, on the operator's own RPC, it was at most 6 s late and all 7 rounds ran as the journal expects. | `reports/battle/devnet-runs.md:31-35,42-45` | realized, n = 1 per RPC; conditions not separated | yes, both battles together |
| D8 | Exactly one round counted in each battle: the fee withdrawn was 0.1 token, 2% of a 5-token pot. | `reports/battle/devnet-runs.md:23-24,38`; derived with P13 | realized, n = 2 | yes |
| D9 | A battle took about 15 minutes of chain time (927 s and 889 s), 10 of them the join window. | `reports/battle/devnet-runs.md:23,39` | realized, n = 2 | yes |
| D10 | Network fees were the base fee only: 34 transactions for 170,000 lamports and 31 for 155,000. | `reports/battle/devnet-runs.md:40,42` | realized, n = 2 | yes |
| D11 | Explorer links: `https://explorer.solana.com/address/<address>?cluster=devnet` for D1, D2 and D4. | constructed from D1, D2, D4; the addresses match `reports/battle/devnet-runs.md:14-19,30` | — | yes; opening each link is an item of the operator's checklist (FP-061 step 8) |

## 4. Tests

Counts are test functions in the source, with the command that counts them. A count is not a pass:
the pass is the dated run in T5, and anyone can repeat it with the commands in the README.

| ID | Claim | Source | Class, n | Use |
|---|---|---|---|---|
| T1 | 43 host tests of the program rules (17 in `engine.rs`, 26 in `logic/tests.rs`), including the property test of P21. `cargo test` reports 44: Anchor adds a generated `test_id` test for the program id. | `programs/battle/src/engine.rs:307-1005`; `programs/battle/src/logic/tests.rs`; `grep -c '#\[test\]' programs/battle/src/engine.rs programs/battle/src/logic/tests.rs` | test, n = 43 | yes |
| T2 | 11 LiteSVM tests on the pinned ELF. Money: prizes + fees equal the entries, with one and with many tickets per wallet; refunds equal the entries and the vault ends empty. Accounts: a matrix of 73 substitutions over all 17 instructions, each refused. | `crates/local-harness/tests/battle_cycle.rs:651-753,950,1501-1670,1674-1806,1862-1894`; `grep -c '#\[test\]'` on that file | test, simulated, n = 11 | yes |
| T3 | The full cycle through the real CLI on a local validator: 3 battles, 4 wallets, a too-few-players cancel, a keeper cancel, refunds, a top-up rerun after SIGKILL, keeper restarts after SIGTERM and SIGKILL, claims, fee withdrawal and key rotation. Linux only. | `crates/local-harness/tests/battle_localhost.rs:10-29,322-330` | test, simulated, n = 1 scenario | yes |
| T4 | 189 TypeScript tests over 13 files for the Battle client, CLI and match journal; 9 golden round files are compared byte for byte. | `clients/ts/tests/battle-*.test.ts`; `grep -c '^test(' clients/ts/tests/battle-*.test.ts`; `clients/ts/tests/battle-journal-births.test.ts:129-143` | test, n = 189 | yes |
| T5 | Last green run, 2026-11-28, on Linux x86_64 at commit `132f958`, 551 s in all: a fresh SBF build reproduced the pinned ELF hash `e0814208…6cf`; host tests 44 passed, 0 failed; LiteSVM `battle_cycle` 11 passed, 0 failed (423 s); `battle_localhost` unit tests 4 passed. The CLI cycle on a local validator (T3) was not part of this run; it last passed on 2026-11-20 (376 s). | the maintainers' run logs (not published). Repeat: `cargo test --locked -p flashpoint_battle --lib`; on Linux x86_64 `source scripts/env.sh && scripts/build-sbf.sh battle && cargo test --locked -p local-harness --test battle_cycle --test battle_localhost` | test, n = 1 run each | label: "last run on <date>" |
| T6 | The LiteSVM tests and the localhost cycle run only on Linux x86_64 with the pinned toolchain. | `crates/local-harness/tests/battle_localhost.rs:322-327`; `docs/TOOLCHAIN.md:77` | code | yes |
| T7 | The CLI has an offline check with no key and no network: on the demo journal it prints one JSON line with `"outcome":"ok"`, `"births":7` and `"plan":17`. | `docs/battle/RUNBOOK.md:421-426`; test `clients/ts/tests/battle-chain-runner.test.ts:94-98` (plan of 17); `tools/battle/journals/fp065-localhost.births.json` (7 births) | test | yes |

## 5. Not done, not claimed

| ID | Claim | Source | Class, n | Use |
|---|---|---|---|---|
| N1 | There is no wallet in the browser: on devnet Battle is played through the CLI. The Battle page (since 2026-11-30, H11) watches devnet battles read-only, every action there is refused with `NoWallet`, and its demo is a simulation off chain. | `apps/web/src/battle/devnet-view.tsx:20-27`; `apps/web/src/battle/battle-app.tsx:1-12`; `tools/battle/battle.mjs` | code | yes; update when wallet play lands |
| N2 | No match feed (K11). The word "live" stays out of the texts. | K11 | code | yes |
| N3 | No outside player yet: every devnet wallet was the operator's. | `reports/battle/devnet-runs.md:6-8,97` | realized, n = 2 | yes; update after any external run |
| N4 | The run report of the two devnet battles records no ticket top-up, no cancel with refund and no bonus life; these paths are covered by tests (T1–T3). | `reports/battle/devnet-runs.md:21-40` | realized, n = 2 | label: "per the devnet run report" |
| N5 | There is no bot SDK. What exists: the CLI and a generated TypeScript client. An SDK for bots is a plan. | `tools/battle/battle.mjs`; `clients/ts/src/battle/chain/generated/`; `clients/ts/src/battle/chain/operations.ts:45-89` | code | yes, as a plan |
| N6 | Devnet and test tokens only; no mainnet and no real money. | D1, K14 | realized | yes |
| N7 | Our analysis of what real money would need: hidden picks (commit-reveal), one account per person, windows closed by feed signals, an independent audit, a multisig for the admin and upgrade keys. It follows from P2, P22, K1, K8 and K15; it is not a scheduled commitment. | P2, P22, K1, K8, K15 | analysis | label: "our analysis" |
| N8 | There are no real players, so no money figure for a full crowd is measured. | N3 | realized | yes |

## 6. History

Dates are UTC dates when the work landed in the main branch (squash merges, so a date is the
landing, not the start of the work). The public repository holds snapshots, not this history (R1):
[timeline.md](timeline.md) carries these dates for judges. In the full repository each row is reproduced with
`TZ=UTC git log -1 --format='%h %ad %s' --date=format-local:%Y-%m-%d <hash>`.

| ID | Claim | Source | Class, n | Use |
|---|---|---|---|---|
| H1 | Work started at the Superteam Ukraine ideathon, 21–22 September 2026; the curve specification v13 and its Python reference are dated 23 September. | `README.md` at `132f958`, lines 284 and 288 | statement | yes |
| H2 | First commit: 2026-09-24. | `f2f4c04` | git | yes |
| H3 | The earlier engine, curve markets: program from 2026-09-30, web app from 2026-10-01; it runs only on a local chain. | `62990ef`; `d5634cb`; `README.md` at `132f958`, line 38 | git | yes |
| H4 | Battle was chosen for this hackathon on 2026-11-17; the first Battle program landed the same day. | `adbdbba`; `a466224` | git | yes |
| H5 | The lives rule s1_h2 and tickets landed on 2026-11-18. | `00c79c7`; `5fc5200` | git | yes |
| H6 | The keeper runner, the CLI and the local-validator cycle through the CLI landed on 2026-11-19; the same day the program got its devnet address, and its ELF was pinned (`e0814208…`). | `24473f5`; `8d68f32`; `b8bd74a`; `c756cf3` | git | yes |
| H7 | On 2026-11-20 the program was deployed to devnet and two battles ran there; that day's change to the program source touched doc comments only, so the deployed ELF is the pin of 2026-11-19. | `fe835c5` (`git show fe835c5 -- programs/battle`); `7f0c050`; D1 | git; realized | yes |
| H8 | A fallback RPC for the CLI landed on 2026-11-25. | `eb1d9df` | git | yes |
| H9 | The main branch had 152 commits on 2026-11-28; 20 of them touch the Battle program, client, CLI or its tests, from 2026-11-17 to 2026-11-25. | `git rev-list --count 132f958`; `git log --oneline 132f958 -- programs/battle clients/ts/src/battle tools/battle 'crates/local-harness/tests/battle_*' \| wc -l` | git | yes |
| H10 | The earlier engine: short markets opened by match events, a price curve that starts low and rises as people buy, a shared pool and one resolver key; its full money lifecycle runs on a local chain with test USDC, and only there. | `programs/market`; `README.md` at `132f958`, lines 36, 38 and 156 | statement | yes |
| H11 | The Battle page landed on 2026-11-30: the screen with the current rules, a MODEL demo (a scripted match with simulated players, off chain) and a read-only viewer of the devnet battles; the same day it was published as `site/battle` at `/battle/`. | `0b9d4db`; `31c3bf4` | git | yes |
| W1 | On 2026-12-01, after the hackathon opened (13:30 UTC), the submission texts were checked against the rules published at the start. | `68acf25`; `351c205`; `1366d05`; `f2e7775` | git | yes |
| W2 | On 2026-12-02 the landing page was rewritten for Battle. | `0e92900` | git | yes |
| W3 | On 2026-12-07 the landing's demo buttons were pointed at the Battle page (`/battle/?model`, `/battle/`), with a link to the public code. | `eb3e176` | git | yes |
| W4 | From the hackathon's start to 2026-12-07 no commit of the main branch touched `programs/`, `clients/`, `tools/battle`, `idl/` or `crates/`; the web app changed only in the demo (W5). | `git log --oneline de371e2..3347b59 -- programs clients tools/battle idl crates` returns nothing | git | yes; update at each export |
| W5 | On 2026-12-07 the demo (`/battle/?model`) got the piggy bank, a comeback rule in the model only: a tenth of every ticket goes to the match piggy bank; every player answers every round, out players for points only; a right answer scores per ticket min(10, tickets that answered / tickets right); at full time the bank is split by points, at most one ticket price per ticket, into a boost on the next ticket at the same table, paid only through a win. The program does not have it. | `3347b59`; `apps/web/src/battle/model/kop.ts:1-15` (`KOP_DEFAULTS` lam 0.1, cap 10); `apps/web/tests/battle-kop.test.ts`; `apps/web/src/battle/copy.ts` (`kop`) | code; git | yes, as a model: never "on chain" |
| W6 | On 2026-12-08 the demo at `/battle/?model` became a self-playing arena (Play, then a scripted match runs on a virtual clock with live questions, a ring of simulated players, the multiplier = pot / alive tickets / ticket price, the claim or split at full time), and the landing was restyled to match. A simulation; the program did not change. | `092dbab` (`apps/web/src/battle/arena/**`, `apps/web/e2e/battle-arena.spec.ts`); `73f8d96` | code; git | yes, as a simulation: never "on chain" |
| R1 | The public repository is built from snapshots of the main branch by an allowlist of paths: the first commit is the snapshot of `de371e2` (the last main commit before the start, 2026-11-30 21:31 UTC) with that date and the tag `pre-hackathon`; each later commit is a snapshot made during the hackathon, so `pre-hackathon...main` there shows the work of the hackathon. | private tool `tools/publish/export.py` and its policy `tools/publish/allowlist.json` (FP-078, not in the snapshot); the public repository's own log | git | yes |

## 7. Counts behind the game design

| ID | Claim | Source | Class, n | Use |
|---|---|---|---|---|
| M1 | The question set averages 6.72 rounds per match on 203 real matches. | `programs/battle/src/state.rs:13-14` | model on realized match events, n = 203 | label: "our count on 203 matches" |

## 8. The hackathon and Solana's requests

| ID | Claim | Source | Class, n | Use |
|---|---|---|---|---|
| X1 | Battle is our entry for the Solana Foundation's Perps and Prediction Markets hackathon, which opened on 1 December 2026 at 13:30 UTC. | `https://hackathons.solana.com/hackathons/perps-and-prediction-markets`, read 2026-11-28 and, after the start, 2026-12-01 | external, n = 2 reads | yes |
| X2 | Solana's Request for Startups lists "Game-day mode for prediction markets" (a request by Kyle Samani): one view of a fan's open positions across several football games, built on existing onchain trading and resolution layers. | `https://solana.com/request-for-startups#prediction-markets`, read 2026-11-30 | external, n = 1 read | yes, only as a contrast: Battle is one match, runs its own program and keeper, and organizes no positions |

## 9. Past results and founder

| ID | Claim | Source | Class, n | Use |
|---|---|---|---|---|
| F1 | "Built for the Colosseum Crypto World's Fair hackathon. Also entered Superteam Ukraine's regional track and pitched at its Demo Day (10 Oct 2026); not a Colosseum prize track." | `README.md` at `132f958`, line 40 | statement | yes, word for word |
| F2 | Founder background (launches, Polymarket, an earlier hackathon result, audience growth). | `README.md` at `132f958`, lines 298-309 | statement, self-reported | label: "the founder's own figures, not independently verified" |
| F3 | Disclosed prior work, all the founder's own and Apache-2.0: the workspace seed (`Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`) and an SPL-token test helper (now `crates/local-harness/src/token_fixture.rs`, used by the Battle tests) started from Veritas-Match; the curve core `crates/curve-math/src/core.rs` started as a copy from the v13 study. Touchline-MM and Roar-Markets supplied patterns and fixtures. No TxODDS code is included. Code, tests and reviews were produced by AI agents (Claude and Codex) under the founder's direction. | `docs/SOURCE_MANIFEST.md` at `132f958`, lines 8-42 and 43-72; `README.md` at `132f958`, lines 288-290; `crates/local-harness/tests/battle_cycle.rs:24` | statement; git | yes |
| F4 | The founder, Roman Kamenev, builds Flashpoint alone and full time, from Kyiv. | `README.md` at `3ef0da1`, line 225 | statement | yes |
