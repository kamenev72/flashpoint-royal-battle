# Battle on devnet: the first two runs

FP-065 step 4d, 2026-11-20. Evidence: **realized** on Solana devnet, n = 2 battles. The match
events are **simulated**: both battles ran the synthetic journal `fp065-localhost`
(`tools/battle/journals/fp065-localhost.json`, rules hash = sha256 of `fp065-localhost-rules-v1`).
Every transaction was signed on the operator's Mac with the operator's keys through the Battle
CLI (`tools/battle/battle.mjs`). The four player wallets are the operator's own; runs with
external wallets are still to come (Done when).

## Deployment

| | |
|---|---|
| Program | `CjRZ9JiX4wp7MtTFnSdHszFJSV7kZpC1Kyapxp1xpfsk` (loader v3) |
| ProgramData | `dNxcYtHjwMJ1qKVvaaBp3MxCdsoPtmihYEBbTHDg4JH`, 512,045 B, deploy slot 524383645 |
| ELF | 408,120 B, sha256 `e0814208…6cf` (the pin in `crates/local-harness`, admitted by the CLI on every command) |
| Upgrade authority | `ogCqi29U9824mjoQ2waA3AEwCkf3eQsaFigySwUsmMq` |
| Config | `Dqqf8TnuarwL2gZXPwiN4bSJQE7zodYusxzuEfd3w9gY` |
| Mint | `G7F4b9C8ec4YNU1R821nmChG6HqBUEjBgQwRhSJga3WK` (test mint, 6 decimals, no freeze authority) |

## The two battles

Both: entry 1 token per ticket, minimum 2 wallets, join deadline 600 s after the script started, four
wallets (player-2 with two tickets, so 5 tickets), two of them picking (player-1 rounds 0, 4, 5,
6; player-2 the same rounds with other outcomes), seven rounds, halftime, end, finalize, claims,
fee withdrawal. Source: the CLI's JSON lines (one per command) and its `--progress` events.

| | Battle 1 | Battle 2 |
|---|---|---|
| Battle account | `GGEWjN2BuEb5UkmCZSCFzD41jEwPdpqQWtZnXsrSPU3L` | `EasbkK87oDbYrUkm49FjkvSTKsSRtWCEmKsrgSQDb1yX` |
| RPC | public devnet RPC | the operator's own devnet RPC (`BATTLE_DEVNET_RPC_URL`, step 4d-4); every JSON line says `"rpc":"env"` |
| Keeper `run` | `done`: start 1, open 7, close 3, resolve 5, halftime 1, end 1, finalize 1 | same |
| Keeper lateness, max | 101 s (open 96, close 101) | 6 s (open 5, close 6) |
| RPC waits / resends | 24 / 4 | 0 / 0 |
| Rounds as the journal expects (parity) | 3 of 7; rounds 0, 2, 4, 6 voided by the program as opened late (reason 2; open late 36, 85, 52, 60 s), all 4 explained by lateness, 0 unexplained | 7 of 7 |
| Picks landed | 8 | 5 (player-2's three later picks refused by simulation, 6024 PlayerOut: out after round 0) |
| Payouts | player-1 survived and claimed; players 2-4 refused 6024 PlayerOut | same |
| Fee withdrawn to the treasury | 100,000 (0.1 token) | 100,000 (0.1 token) |
| Chain time, first to last transaction | 927 s | 889 s |
| Transactions / network fees | 34 / 170,000 lamports | 31 / 155,000 lamports |

Every fee was the 5,000-lamport base fee (no priority fee paid). Battle 1 found the defect that
step 4d-4 fixed: on the public RPC, the keeper and two waiting picks shared one per-IP limit, the
keeper got throttled and opened rounds too late. With the operator's RPC the same script ran on
time. One run each, same Mac, same hour: the comparison is n = 1 per arm.

## Compute units

`devnet_cu.json` (next to this file) holds the census in aggregate: every one of the 65
transaction signatures in the JSON lines of both battles (kept on the operator's machine, not
here), read back with `getTransaction` (finalized) from
the public devnet RPC, and the `consumed … of …` line of each program in the transaction logs.
"Devnet CU" is what the Battle program consumed in that instruction (its token CPI included).
The LiteSVM column is the worst case of `reports/battle/cu_profile.json` (transaction total, which
adds 300 CU for the two compute-budget instructions); the limit is `programs/battle/src/cu.rs`.
The last column is (devnet max + 300) / limit.

| Instruction | n (battle 1 + 2) | Devnet CU | LiteSVM worst | Limit | Max / limit |
|---|---|---|---|---|---|
| `create_battle` | 2 (1+1) | 20,527-26,527 | 26,829 | 86,000 | 31% |
| `join` | 8 (4+4) | 13,929-16,929 | 30,729 | 63,000 | 27% |
| `start_battle` | 2 (1+1) | 1,438 | 1,738 | 3,000 | 58% |
| `open_round` | 14 (7+7) | 4,116-4,120 | 4,423 | 6,000 | 74% |
| `submit_pick` | 13 (8+5) | 5,275-5,417 | 6,603 | 9,000 | 64% |
| `resolve_round` | 14 (7+7) | 14,141-16,015 | 42,425 | 54,000 | 30% |
| `close_window` | 6 (3+3) | 3,960 | 4,260 | 6,000 | 71% |
| `halftime` | 2 (1+1) | 3,811 | 4,134 | 6,000 | 69% |
| `end_match` | 2 (1+1) | 3,969 | 4,269 | 6,000 | 71% |
| `finalize` | 2 (1+1) | 1,388 | 1,688 | 3,000 | 56% |
| `claim_prize` | 2 (1+1) | 10,646-10,663 | 11,780 | 23,000 | 48% |
| `withdraw_fee` | 2 (1+1) | 9,491 | 9,792 | 20,000 | 49% |

No transaction failed on chain and none ran out of compute. In each battle two of the keeper's
transactions carried two `resolve_round` instructions (the transaction limit is the sum of both).

Two independent sources agree. Where devnet ran the same state as a LiteSVM scenario, the two
match to the unit: `close_window` 3,960 + 300 = 4,260, `end_match` 4,269, `finalize` 1,688,
`start_battle` 1,738. Where devnet is lower, the LiteSVM scenario is a heavier state on purpose
(more open rounds, an entry that lags 24 steps, a deeper PDA bump search, 448 occupied cells for
`resolve_round`).

The token programs cost far less on devnet than on the local Agave 3.1.10 validator the limits
were sized with: `Tokenkeg…` consumed 105 CU per transfer (12 transfers) and 233 CU for the vault setup
in `create_battle` (2), against the `real_token_cu` term of 6,200 per transfer in
`cu_profile.json`; the associated-token create consumed 4,338 CU (2), against
`REAL_ATA_CREATE_CU` 20,300. The limits therefore keep more room on devnet than the 1.25 margin
they were built with. Why devnet's token program is cheaper was not checked (an assumption: a
newer token implementation on devnet). The limits stay as they are: they must also hold on a
cluster with the older token program.

The worst `resolve_round` state (448 occupied cells) is not run on a real validator: the operator
closed that run on 2026-11-21 («Yes, close it», plan Decisions). The basis: where LiteSVM and
devnet ran the same state they agree to the unit (above), `resolve_round` makes no token call, and
its LiteSVM worst case is 42,425 CU against a limit of 54,000 (devnet saw at most 16,015). This
closes the executor's 2026-11-19 default that put that run into step 4d.

Not covered here: runs with external wallets.
