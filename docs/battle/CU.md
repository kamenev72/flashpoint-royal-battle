# Battle compute units

Limits for clients and the keeper live in `programs/battle/src/cu.rs` (Rust owns them; the TS
client mirrors them in `clients/ts/src/battle/chain/cu.ts`, and
`tests/battle-chain-operations.test.ts` compares the mirror with the report). They come from
`cu_profile_covers_every_instruction` in `crates/local-harness/tests/battle_cycle.rs`, which
runs each instruction in its forced worst case in LiteSVM with fixed keys and compares the
result with `reports/battle/cu_profile.json` (rewrite it with `FP065_WRITE_CU_PROFILE=1`), and
from the SPL Token cost on a real validator (`real_token_cu`, below).

Evidence: simulated (LiteSVM 0.12.0), n=1 per scenario, deterministic: fixed keys give the same
CU on every run. Battle ELF `e0814208…` (Linux pin, rule s1_h2 and tickets), deployed program id
`CjRZ9JiX4wp7MtTFnSdHszFJSV7kZpC1Kyapxp1xpfsk` (FP-065 step 4b).
The real token term: simulated (Agave 3.1.10 solana-test-validator on localhost), two cycles of
`battle_localhost` (50 transactions each; equal token sums).

## Margin

Every limit is at least 1.25 × (the measured CU + `real_token_cu` of its shape), rounded up to
1,000; the associated-token create's is at least 1.25 × max(the measured CU,
`REAL_ATA_CREATE_CU`). An instruction that searches a PDA bump on chain with seeds that vary in
use also gets at least its real base (the measured CU + `real_token_cu`; for the
associated-token create, the larger of the measured CU and `REAL_ATA_CREATE_CU`) plus 16 more bump
tries per searched PDA (about 1,500 CU each, measured on `join`), whichever is larger. `Profile::finish` checks these rules, and
`battle_localhost` checks on the validator that every limit is at least 1.25 × the real total:

- `join` searches the player's entry PDA. Over 1,862 fixed entries the bump ranged from
  244 to 255: 30,729 CU at bump 244 (11 extra tries) against
  14,260 at bump 255. A wallet whose entry needs a deeper search would fail `join` on every
  attempt with a tight limit, so the limit covers 16 tries more than the worst sample.
- `create_battle` (battle and vault, keyed by the battle id), `init_config` (Config and
  ProgramData, keyed by the program id) and the associated-token create that claim and refund
  prepend (keyed by owner and mint) get the same room per searched PDA.

Instructions that use stored bumps (every keeper action, picks, payouts, the ticket top-up
`add_tickets`) depend only on the battle state; the number of tickets an entry holds changes
no loop. The scenarios take the states that cost most. For picks and claims, that is an
entry that lags the whole step log (24 rounds and halftime) and replays it. `halftime` changes
no lives (rule s1_h2) and walks no cells, but it scans the four slots
(`programs/battle/src/logic.rs:374-378`): its cost depends a little on which rounds are open; the
worst case is four crossing rounds.

For `resolve_round` (no loop over rounds or players), the cost is two passes over the
histograms. Since step 2c there are two in the same 512 cells: tickets and players (wallets),
and every move of the pass moves both counts. `engine::reason` reads only the ticket histogram
and stops at the first occupied cell where someone alive is right. The second pass then visits
all 512 cells in two groups, the cells without a pick in the round's
slot first, at the same cost per cell for every slot (a bonus moves a count up, from lives 1 to
lives 2, so one ascending pass would apply the round to it twice). A counted round visits every
occupied cell; in this worst case each one moves or is cleared. The costliest counted round therefore puts every right pick above every wrong
one in cell order. The answer is 3 in slot 3 (cell bits 6-7, the highest slot) and the majority
is not 3, so skipped picks are wrong. The lives-1 cells with a 3 in slot 3 (192..=255) must
stay empty. That leaves at most 448 occupied cells: all 256 of lives 2 and the 192 of lives 1
without a 3 there. `reason` passes 448 cells before the first right one, and the counted pass
visits all 448. A two-way tie of the majority (1 and 2) also runs the tie hash, and the round
gives its bonus (64 of 320 picks); no cell moves for it here, because there are no lives-1
pickers of 3. This is the profile's worst case (42,425 CU; 35,926 with one histogram before
step 2c). Players or tickets per cell do not change the cost; a three-way tie would add one
comparison.

Under rule s1_h2 a second life comes only from a bonus in the second half, so the scenario
builds the lives-2 cells that way. After halftime, 448 targets pick the answer of a round
against 897 others (448 of 1,345 picks, just under a third): every target gets a second life,
the others are out. In the next round 192 of the targets lose that life again.

Two rival states are measured in the same run (step 2b review; `resolve_round_candidates` in the
report), each on a battle of its own:

- All 512 cells occupied, with the most bonus moves: 258 players with two lives and 256 with one
  pick every digit pattern over the four slots, and answer 3 in slot 3 is the bonus minority
  (tally 129, 129, 128; the 1/2 tie runs the tie hash). `reason` stops at cell 192, the first
  lives-1 cell with a 3 there; the counted pass then moves all 512 cells, the 64 lives-1 cells of
  pickers of 3 up to lives 2 (the most a bonus can move). 41,465 CU.
- EveryoneWrong over the most occupied cells: nobody picked the answer and the majority is
  wrong, so the 128 cells of pickers of the answer are empty and 384 are occupied. `reason`
  passes all 512 cells without a right one (and the 1/2 tie runs the tie hash); the pass then
  frees the slot of every occupied cell, 256 of them move. 30,572 CU.

Both cost less than the 448-cell case (42,425 CU): a counted round costs its scan up to the first
right cell plus its pass over the occupied cells, and 448 + 448 outweighs 192 + 512 with 64 bonus
moves; an EveryoneWrong round counts nothing and moves fewer cells. So the 448-cell case stays the
worst row and `resolve_round` keeps its 54,000 limit. Cheaper rows of the same run (four open
rounds over 256 one-life cells in the first half, the single open rounds of the long battle) are
not in the report, which keeps the worst row per shape.

The program id sets the Config, ProgramData, battle, vault and entry PDAs, so it moves every
searched bump. These numbers are measured with the deployed id; with the placeholder id
(`Cg5yB8xd…`, before step 4b) `init_config` measured 14,844, `create_battle` 32,829 and `join`
32,229 (entry bump 243). A program-id change, or any program change that moves the ELF, redoes
these steps in order (no regeneration script is in the repository):

1. `declare_id!` in `programs/battle/src/lib.rs`; `flashpoint_battle` in `Anchor.toml`'s
   `[programs.localnet]` and `[programs.devnet]`; the program-id literal of the argv test in
   `crates/local-harness/tests/battle_localhost.rs`.
2. `anchor idl build -p flashpoint_battle -o idl/battle.json -- --locked`; `idlSha256` in
   `clients/ts/codama.battle.json` (the sha256 of `idl/battle.json`);
   `node clients/ts/tools/codegen.mjs battle`.
3. `scripts/build-sbf.sh battle` on Linux; its sha256 and size into `battle_pin`
   (`crates/local-harness/src/program_fixture.rs`), the Battle row of `docs/TOOLCHAIN.md` and
   `docs/operations/CHECKS.md` (`sbf-battle`).
4. `FP065_WRITE_TS_VECTORS=1` on `ts_account_vectors_match_the_program_layout` and
   `FP065_WRITE_CU_PROFILE=1` on `cu_profile_covers_every_instruction` (`battle_cycle`); if a
   limit rule fails, raise the limit in `programs/battle/src/cu.rs` and
   `clients/ts/src/battle/chain/cu.ts`; the tables and the numbers quoted in this file and in
   `cu.rs`; `BATTLE_ELF` (`clients/ts/src/battle/chain/program.ts`).
5. Then the checks: `program-sbf`, `program-idl`, `check:generated`, `battle-svm` and
   `battle-localnet-e2e` (`scripts/checks.json`).

## LiteSVM and a real validator

LiteSVM 0.12's token program costs a small fraction of the SPL Token program in the genesis of
Agave 3.1.10's solana-test-validator: `TransferChecked` costs 6,174 CU there. The Battle code
itself costs the same in both: LiteSVM and the validator run the same program-runtime cost
model. The token-free shapes whose cost does not depend on the battle state ran exactly 300 CU
under their LiteSVM rows (the two compute-budget instructions, which LiteSVM counts in each
measured transaction): `init_config`, `start_battle`, `finalize`, `close_window`,
`end_match` and `cancel` (3,965, the keeper's cancel while joining, first measured on a validator
in step 4c). `battle_localhost` pins this for `init_config`, `start_battle` and `finalize`,
reading their rows from `reports/battle/cu_profile.json` at run time. The state-dependent shapes
ran near or below that: `open_round` 303 and `halftime` 323 under their rows, `set_config` 5,035
(the hand-over, 301 under its row; step 4c), `submit_pick` 5,417
against 6,603 and `resolve_round` 15,979 against 42,425, because the cycle's states are lighter
than the forced worst cases. So a token-free shape's real worst case is its LiteSVM worst case
minus the budget instructions, and its limit needs no real term; `resolve_round`'s 54,000 rests
on that, since no localhost cycle reaches its worst state (its run on a validator is step 4d's:
plan Decision 2026-11-19, `docs/plans/FP-065-battle.md`). The LiteSVM worst case alone did
underestimate every shape with a token call: the old `add_tickets` limit of 14,000 refused every
top-up on the validator (it needs 16,835).

`crates/local-harness/tests/battle_localhost.rs` (group `battle-localnet-e2e`) measures every
instruction its cycle executes: the Rust setup and the CLI's packets (signatures from its state
files; since step 4c every Battle instruction is the CLI's), from the logs of the finalized
receipts. Per shape it keeps the largest total of an instruction (its `consumed` line at depth 1)
and the largest sum of the Token program's `consumed` lines nested in it. `real_token_cu` is that
token sum rounded up to 100; `REAL_ATA_CREATE_CU` is the whole creating path of the ATA create,
measured with owners whose ATA bump is 255 (one try of the bump search; each deeper try adds
1,500 CU, and random owners would make it flaky). The test checks every shape's token sum against
`real_token_cu`, and that every limit is at least 1.25 × the real total plus the two
compute-budget instructions (300 CU). Only receipts with no top-level builtin but the compute
budget are pinned: their `computeUnitsConsumed` is checked to be their programs' totals plus 150
per compute-budget instruction (a top-level System call, for example, logs no `consumed` line).
For the claim and refund packets, the test only reports the largest packet (ATA create, payout
and the budget instructions) against the two limits together: the per-shape rule implies that
bound, because each shape's limit already covers its own total plus the 300 CU of the budget
instructions.

| Shape | Real total | Real token | `real_token_cu` | Old limit | Limit |
|---|---:|---:|---:|---:|---:|
| `battle_add_tickets` | 16,835 | 6,174 | 6,200 | 14,000 | 22,000 |
| `battle_claim_prize` | 16,766 (entry 8 steps behind) | 6,174 | 6,200 | 15,000 | 23,000 |
| `battle_refund` | 16,650 | 6,174 | 6,200 | 14,000 | 22,000 |
| `battle_withdraw_fee` | 15,560 | 6,174 | 6,200 | 13,000 | 20,000 |
| `battle_join` | 24,498 (worst of six; the entry bump varies) | 6,174 | 6,200 | 57,000 | 63,000 |
| `battle_create_battle` | 23,008 (worst of battles 65, 66 and 68) | 4,214 | 4,300 | 81,000 | 86,000 |
| `battle_create_ata_idempotent`, creating (bump 255) | 20,283 (since step 4c, with the admins' accounts in the setup; 20,280 before) | 7,214 | 7,300 | 40,000 | 45,000 |
| `battle_create_ata_idempotent`, account exists (bump 255) | 4,338 | 0 | | | |

`REAL_ATA_CREATE_CU` is 20,300. The bump rule applies to the real base, so it, not the 1.25 ×
margin, sets four limits: `init_config` 71,844 (23,844 + 2 × 16 tries: 72,000, raised from 63,000
for the deployed id), `join` 60,929 (30,729 + 6,200 + 16 tries; 63,000 kept from the placeholder
id's 62,429), `create_battle` 79,129 (26,829 + 4,300 + 2 × 16 tries; 86,000 kept from 85,129), the
associated-token create 44,300 (20,300 + 16 tries). FP-065 step 4 re-measures these on devnet.

## Profile

CU is the LiteSVM worst case; real token is `real_token_cu`; the ratio is limit / CU.

| Shape | Forced worst case | CU | Real token | Limit | Limit / CU |
|---|---|---:|---:|---:|---:|
| `battle_add_tickets` | one more ticket before the deadline | 11,080 | 6,200 | 22,000 | 1.99× |
| `battle_cancel` | keeper, while joining | 4,265 | 0 | 6,000 | 1.41× |
| `battle_claim_prize` | entry 25 steps behind (24 rounds and halftime) | 11,780 | 6,200 | 23,000 | 1.95× |
| `battle_close_window` | early close | 4,260 | 0 | 6,000 | 1.41× |
| `battle_create_ata_idempotent` | creates the player's associated token account | 15,224 | 7,300 | 45,000 | 2.96× |
| `battle_create_battle` | battle and vault | 26,829 | 4,300 | 86,000 | 3.21× |
| `battle_end_match` | after 24 rounds | 4,269 | 0 | 6,000 | 1.41× |
| `battle_finalize` | three survivors (four tickets) after 24 counted rounds | 1,688 | 0 | 3,000 | 1.78× |
| `battle_halftime` | four crossing rounds open, 256 occupied cells | 4,134 | 0 | 6,000 | 1.45× |
| `battle_init_config` | first init | 23,844 | 0 | 72,000 | 3.02× |
| `battle_join` | worst of 1862 entries (fixed keys) | 30,729 | 6,200 | 63,000 | 2.05× |
| `battle_open_round` | up to four open rounds | 4,423 | 0 | 6,000 | 1.36× |
| `battle_refund` | after a keeper cancel | 10,881 | 6,200 | 22,000 | 2.02× |
| `battle_resolve_round` | counted bonus round, right picks only in the top cells: 448 occupied, first right cell 448 | 42,425 | 0 | 54,000 | 1.27× |
| `battle_set_config` | hands the admin over | 5,336 | 0 | 7,000 | 1.31× |
| `battle_start_battle` | after the deadline | 1,738 | 0 | 3,000 | 1.73× |
| `battle_submit_pick` | entry 24 steps behind (23 rounds and halftime) | 6,603 | 0 | 9,000 | 1.36× |
| `battle_withdraw_fee` | fees of 24 counted rounds and dust | 9,792 | 6,200 | 20,000 | 2.04× |
