<p align="center"><img src="site/assets/mark.png" width="88" alt="Flashpoint mark"></p>

<h1 align="center">Flashpoint: Royal Battle</h1>

<p align="center"><b>A last-one-standing game inside one football match. On Solana devnet.</b></p>

<p align="center">
<img src="https://img.shields.io/badge/status-devnet-FF4500" alt="status: devnet">
<img src="https://img.shields.io/badge/network-Solana%20devnet-354044" alt="Solana devnet">
<img src="https://img.shields.io/badge/Anchor-1.1.2-354044" alt="Anchor 1.1.2">
<img src="https://img.shields.io/badge/license-Apache--2.0-5B6669" alt="Apache 2.0 license">
</p>

---

> **Status, 8 December 2026.** The Battle program is on Solana devnet and two battles were played there
> on 20 November 2026, with the founder's own wallets and scripted match events. On devnet it is
> played through a command-line tool. In the browser, [the Battle page](https://ffflash.trade/battle/)
> shows the devnet battles read-only, and [its demo](https://ffflash.trade/battle/?model) is a
> self-playing arena: a scripted match with simulated players, off chain; the demo also models a comeback rule the
> program does not have yet ([the piggy bank](#in-the-demo-only-the-piggy-bank)). Not there yet: wallet play in the browser, a
> match-data feed and any outside player. What was built before the hackathon and what during it:
> [see below](#built-before-the-hackathon-and-during-the-week). Everything here is tied to code,
> tests or a recorded run in [docs/submission/facts.md](docs/submission/facts.md).

## What it is

One football match, one pool. Before kickoff, players buy tickets at one price. Each flash
question of the match ("who scores next?", "will they equalise?") is a round with a short pick
window. A wrong pick costs a life. At full time the surviving tickets split the pot.

The program on chain enforces the rules and the money: it checks every window by the chain clock,
keeps every player's lives, decides which rounds count, takes the fee and holds the pot until each
survivor claims. One key, the keeper, publishes the facts of the match and opens the rounds.

## Rules in ten lines

1. A battle is one match. Tickets cost the same for everyone; a wallet can hold any number and can
   add more until the join deadline. One entry per wallet.
2. The battle starts after the deadline if at least the minimum number of wallets joined (never
   fewer than two); otherwise it is cancelled and every entry can claim a refund.
3. Every entry has one life for the whole match.
4. Each round has two or three outcomes and a window measured by the chain clock (30 s in the
   devnet battles). A pick counts for all of the entry's tickets; one pick per round.
5. A skipped pick counts as the round's majority pick, by tickets. A tie is broken by a hash of the
   battle, the round and the tallies.
6. A wrong pick in a counted round costs a life; an entry with no life left is out.
7. Bonus life: in a round opened in the second half, a right pick of an outcome that fewer than a
   third of the round's picks chose, by tickets, gives a second life. Never more than two.
8. A round does not count when its answer came before the window's scheduled end plus a margin,
   when the keeper declares its premise cancelled, when nobody picked, when nobody alive was
   right, or when only one wallet is left.
9. The platform takes 2% of the pot per counted round.
10. At full time the pot is split equally per surviving ticket. If the battle is cancelled, every
    entry can claim its full price back.

The full rules, each with its code reference: [docs/submission/RULES.md](docs/submission/RULES.md).

## In the demo only: the piggy bank

A comeback rule for players who are knocked out early, added to the demo during the hackathon
(7 December 2026). It is a model: the program does not have it, and nothing of it is on chain.

- A tenth of every ticket goes to the match piggy bank; the rest is the battle seat.
- Out players keep answering every round, for points only: their answers no longer change the
  battle. A right answer scores per ticket `min(10, tickets that answered / tickets right)`, so a
  rare right answer scores more; a wrong answer or none scores nothing.
- At full time the piggy bank is split by points into a boost on the player's next ticket at the
  same table, at most one ticket price per ticket. The boost is paid only through a win.

Code and tests: `apps/web/src/battle/model/kop.ts`, `apps/web/tests/battle-kop.test.ts`; try it at
[ffflash.trade/battle/?model](https://ffflash.trade/battle/?model).

## On devnet

| | |
|---|---|
| Program | [`CjRZ9JiX4wp7MtTFnSdHszFJSV7kZpC1Kyapxp1xpfsk`](https://explorer.solana.com/address/CjRZ9JiX4wp7MtTFnSdHszFJSV7kZpC1Kyapxp1xpfsk?cluster=devnet) |
| Config | [`Dqqf8TnuarwL2gZXPwiN4bSJQE7zodYusxzuEfd3w9gY`](https://explorer.solana.com/address/Dqqf8TnuarwL2gZXPwiN4bSJQE7zodYusxzuEfd3w9gY?cluster=devnet) |
| Test mint (6 decimals) | [`G7F4b9C8ec4YNU1R821nmChG6HqBUEjBgQwRhSJga3WK`](https://explorer.solana.com/address/G7F4b9C8ec4YNU1R821nmChG6HqBUEjBgQwRhSJga3WK?cluster=devnet) |
| Battle 1, 20 Nov 2026 | [`GGEWjN2BuEb5UkmCZSCFzD41jEwPdpqQWtZnXsrSPU3L`](https://explorer.solana.com/address/GGEWjN2BuEb5UkmCZSCFzD41jEwPdpqQWtZnXsrSPU3L?cluster=devnet) |
| Battle 2, 20 Nov 2026 | [`EasbkK87oDbYrUkm49FjkvSTKsSRtWCEmKsrgSQDb1yX`](https://explorer.solana.com/address/EasbkK87oDbYrUkm49FjkvSTKsSRtWCEmKsrgSQDb1yX?cluster=devnet) |

The deployed ELF (408,120 bytes, sha256 `e0814208…6cf`) is the one pinned in this repository, and the
command-line tool checks it before every devnet command.

Both battles ran from creation to the fee withdrawal: four wallets with five tickets, seven rounds,
halftime, full time, finalization and the survivor's claim. 65 transactions, none failed; the
heaviest instruction used 74% of its compute limit. In battle 1, on the public RPC, the keeper
was up to 101 s late and the program voided four of the seven rounds as opened late; in battle 2,
on the operator's own RPC, it was at most 6 s late and all seven rounds ran as planned.

What these runs do not show: play by anyone but the founder, a real match (the events were
scripted), the bonus life, adding tickets after joining, or a cancel with refunds. The last three
are covered by the tests below. Full report: [reports/battle/devnet-runs.md](reports/battle/devnet-runs.md).

## How to check it

Host tests of the rules (43, including a property test of 2,000 random cases that checks the
on-chain histogram against a per-player model), with the pinned Rust 1.89.0. `cargo test` reports
44: Anchor adds a generated test of the program id. Last green run of every command below: 7 December 2026, inside this public snapshot.

```bash
cargo test --locked -p flashpoint_battle --lib
```

TypeScript client, CLI and match-journal tests (Node 24.21.0, npm 11.6.2):

```bash
npm ci --no-audit --fund=false --no-update-notifier
```

```bash
npm --workspace clients/ts test
```

The command-line tool, offline, with no key and no network: it must print one JSON line with
`"outcome":"ok"`, `"births":7` and `"plan":17`:

```bash
npm --workspace clients/ts exec -- tsc -p tsconfig.test.json
```

```bash
node tools/battle/battle.mjs check --journal tools/battle/journals/fp065-localhost.json --births tools/battle/journals/fp065-localhost.births.json
```

On Linux x86_64 with the pinned toolchain ([docs/TOOLCHAIN.md](docs/TOOLCHAIN.md): Rust 1.89.0,
Solana platform tools v1.52 in `FP_SBF_TOOLS` or `~/.cache/solana/v1.52/platform-tools`, at least 15 GiB of free
disk, which `scripts/env.sh` checks): build the program, which must print the sha256
`e0814208f4e0ac325f5913fd3ba26ed52aebdb76c5fb53d412530c876d51e6cf`, then run the 11 LiteSVM tests
(money conservation, refunds, 73 account substitutions) against it:

```bash
source scripts/env.sh && scripts/build-sbf.sh battle && cargo test --locked -p local-harness --test battle_cycle
```

Playing on devnet needs test tokens and SOL from the operator: [docs/battle/RUNBOOK.md](docs/battle/RUNBOOK.md).

## Trust model

The program enforces the money and the rules of play; one key, the keeper, is trusted with the
facts of the match.

- **The program checks** the deadline and every window by the chain clock, one entry per wallet and
  one pick per round, lives, the majority and the tie-break, which rounds count, the fixed order in
  which rounds apply, and the money: at finalization prizes, dust and fees must add up to the
  tickets bought, or it fails.
- **The keeper** (the operator's key) creates battles, opens rounds, posts each answer, or voids
  the round, with the match time of the answering event (that time decides whether the round is
  void), can close a window early, and records halftime and full time. It can cancel a battle
  before full time, giving "match cancelled" or "match abandoned" as the reason, which the program
  cannot check; every entry can then claim a full refund. The program cannot check that an answer
  is true. The keeper cannot move tokens or pick for anyone.
- **Anyone** can start a battle after its deadline, finalize it after full time, and cancel it with
  refunds if it was not started 3 hours after the deadline or not finished 7 days after the start.
- **The admin** (the operator) rotates keys and moves fees to the treasury after finalization. **The
  upgrade authority**, one key held by the operator, can replace the program; there is no multisig.
  We will not change the program, its IDL or its devnet deployment until 15 December 2026.
- **The demo** replays a recorded match: the battle stores sha256 of the match journal before anyone
  joins, and the tool refuses any other journal. The keeper reads no match feed, and the demo
  journals are in this repository, so their answers are known: test tokens only.
- **Known limits:** picks are public at once, so a late picker sees the tally; one wallet with many
  tickets sets the majority that skipped picks follow; nothing stops one person from playing
  several wallets; the keeper is a single point of trust and of failure. There is no independent
  security audit; reviews were made by AI agents.

The full text: [docs/submission/trust-model.md](docs/submission/trust-model.md).

## What is not done

- No wallet in the browser yet: on devnet, Battle is played through the command-line tool. The
  Battle page watches devnet battles read-only, and its demo is a simulation, off chain.
- No match-data feed: the keeper replays a recorded match.
- No outside player yet: every devnet wallet so far is the founder's.
- No bot SDK. What exists is the command-line tool and a TypeScript client generated from the
  program interface; an SDK for bots is a plan.
- Devnet and a test mint only; no mainnet, no real money. Test tokens come from the operator; there
  is no faucet.
- Our analysis is that real money would need hidden picks, one account per person, windows closed
  by feed signals, an independent audit and a multisig for the admin and upgrade keys; none of
  this is scheduled.

## Built before the hackathon and during the week

The Battle program, its devnet deployment, its command-line tool and the Battle page were built
before the Solana Foundation's Perps and Prediction Markets hackathon, which opened on 1 December
2026 at 13:30 UTC.

This public repository is built from snapshots of our private main branch, not from its history.
Its first commit, tagged `pre-hackathon`, is the code as of 30 November 2026 and carries that date;
each later commit is a snapshot made during the hackathon. So
[`pre-hackathon...main`](https://github.com/kamenev72/flashpoint-royal-battle/compare/pre-hackathon...main)
shows exactly what changed during the hackathon. The dates below are UTC days when the work
landed in our main branch.

Before the hackathon:

| Date | What |
|---|---|
| 21–22 Sep 2026 | Work on Flashpoint starts at the Superteam Ukraine ideathon |
| 24 Sep 2026 | First commit |
| 30 Sep – Oct 2026 | The earlier engine, curve markets (below) |
| 17 Nov 2026 | Battle chosen for this hackathon; the first Battle program |
| 18 Nov 2026 | The lives rule with the second-half bonus life; tickets |
| 19 Nov 2026 | The keeper runner, the command-line tool, a full local-validator cycle through it; the program's devnet address and the pinned build that runs on devnet |
| 20 Nov 2026 | Deployed to devnet; two battles played there |
| 25 Nov 2026 | A fallback RPC for the command-line tool |
| 30 Nov 2026 | The Battle page: the screen with the current rules, a demo that plays a scripted match with simulated players, and a read-only viewer of the devnet battles (`apps/web/src/battle`, published as `site/battle`) |

During the hackathon (1–8 December 2026):

| Date | What |
|---|---|
| 1 Dec 2026 | Submission texts checked against the hackathon rules published at the start |
| 2 Dec 2026 | The landing page [ffflash.trade](https://ffflash.trade) rewritten for Battle |
| 7 Dec 2026 | The landing's demo buttons open the Battle page; a link to this code; this public repository |
| 7 Dec 2026 | The demo's piggy bank: knocked-out players keep answering for points, and a tenth of every ticket becomes a boost on the next ticket at the same table, split by points ([above](#in-the-demo-only-the-piggy-bank); a model, not on chain) |
| 8 Dec 2026 | The demo became a self-playing arena: press Play and the match runs with live questions, a ring of players, your multiplier (the pot over the tickets still alive) and the claim at full time; a simulation, not on chain. The landing restyled to match |

The program, its client and the command-line tool did not change during the hackathon: we do not
change the program or its devnet deployment until 15 December 2026. The same list with its
sources: [docs/submission/timeline.md](docs/submission/timeline.md).

## Repository layout

| Path | What it holds |
|---|---|
| `programs/battle` | The Battle program (Anchor); interface in `idl/battle.json` |
| `clients/ts/src/battle` | TypeScript client for Battle: generated instructions, keeper runner, match journal |
| `tools/battle` | The command-line tool (keeper and player commands) and the demo match journals |
| `apps/web/src/battle`, `site/battle` | The Battle page: its source and the published build served at `/battle/` |
| `crates/local-harness` | LiteSVM harness that loads the built program; Battle tests in `tests/battle_*.rs` |
| `docs/battle`, `reports/battle` | Runbook, compute-unit notes, the devnet run report |
| `docs/submission` | Facts ledger, trust model and timeline of this submission |
| `programs/market`, `crates/`, `apps/web`, `idl/market.json` | The earlier engine, curve markets (below) |

## The earlier engine: curve markets

Before Battle, Flashpoint built short markets that open on match events: a price on a curve that
starts low and rises as people buy, a shared pool, and resolution by a trusted resolver key. That
engine (`programs/market`, a Rust keeper in `crates/keeper`, the web app in `apps/web`) runs its
full money lifecycle on a local chain with test USDC, and only there; it is not part of this
submission's demo. Its interface is [idl/market.json](idl/market.json).

## Hackathon and disclosures

Battle is our entry for the Solana Foundation's Perps and Prediction Markets hackathon (December
2026). The earlier engine, curve markets: "Built for the Colosseum Crypto World's Fair hackathon.
Also entered Superteam Ukraine's regional track and pitched at its Demo Day (10 Oct 2026); not a
Colosseum prize track."

- The curve specification v13 and its Python reference are dated 23 September 2026, the day before
  the repository started.
- Code from the founder's earlier projects, Apache-2.0: the workspace seed (`Cargo.toml`,
  `Cargo.lock`, `rust-toolchain.toml`) and an SPL-token test helper (now
  `crates/local-harness/src/token_fixture.rs`, also used by the Battle tests) started from
  Veritas-Match; the curve core `crates/curve-math/src/core.rs` started as a copy from the v13
  study. Touchline-MM and Roar-Markets supplied patterns and fixtures. No TxODDS code is included.
- Code, tests and reviews were produced by AI agents (Claude and Codex) under the founder's
  direction.

## Founder

**Roman Kamenev**, solo founder, full time, Kyiv.

- 800+ memecoin launches.
- A year full time building on Polymarket.
- First place in the Trading Tools & Agents track of the TxODDS World Cup Hackathon with [Touchline MM](https://github.com/kamenev72/touchline-mm), an autonomous market maker for football markets on Solana (an earlier, separate project).
- Grew promoted accounts by 500k+ followers on Reels and TikTok in under a year.

Launch, audience and background figures are the founder's own, not independently verified.

Contact: Telegram [@RomanKamenev](https://t.me/RomanKamenev).

## License and credits

Apache-2.0 — see [LICENSE](LICENSE) and [NOTICE](NOTICE). Copyright 2026 Roman Kamenev and contributors.

- **Public-data replay fixtures** are derived from the Wyscout public soccer-events dataset: Pappalardo et al., *Scientific Data* 6, 236 (2019), licensed CC BY 4.0.
- **Built with** Anchor, LiteSVM, Codama and `@solana/kit`.
- **Name.** "Flashpoint" is a working name. The project is not affiliated with the threat-intelligence company Flashpoint.
