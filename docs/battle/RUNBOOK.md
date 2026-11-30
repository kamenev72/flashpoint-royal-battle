# The Battle program on devnet: runbook (FP-065 step 4)

Status: step 4c. Plan: [FP-065](../plans/FP-065-battle.md), Steps 4a–4d. Tool versions are those of
the server: `solana-cli 3.1.10` and `spl-token-cli 5.5.0`
(`/opt/flashpoint/agave/3.1.10/bin`); every `solana`, `solana-keygen` and `spl-token`
flag below was checked against their `--help`. The Battle CLI (`tools/battle/battle.mjs`) runs on
Node 24.21.0 (section 6).

## Who does what

- **The operator** creates and keeps their own keys, funds devnet SOL and tokens, and signs or runs
  every devnet action with them: the deploy, the mint, and every Battle CLI command that signs
  with one of them (`init-config`, the keeper's, the test players', the admin's). Each devnet
  action needs the operator's own word (FP-059, 2026-10-24). The operator's key files never leave
  the operator's Mac: all of them, the keeper's and the test players' too, are there for the first
  runs (operator, 2026-11-20).
- **An external player** keeps their own key on their own machine and runs their own commands there
  (section 9, "External player"; executor, 2026-11-21, see Decided). Nobody ever sends a key file
  to anyone, and nobody asks for one.
- **The executor** prepares the code (4b, 4c) and gives the exact commands. It checks every result
  read-only: program account, ProgramData, ELF hash, Config, mint, balances, the CLI's JSON lines.
  It never reads, copies, prints or holds a key file, and never runs a command that signs with one.
  Its account must hold no Solana key file (no `~/.config/solana/id.json`): a read-only command that
  tried to load a default key then fails there instead of reading one.
- **Nothing secret goes into a chat.** Never print a key file (`cat`), and never paste a key file,
  its bytes or a seed phrase anywhere. Only addresses (what `solana-keygen pubkey` prints) and the
  CLI's JSON lines are pasted: they hold no key, no path and no raw RPC text.

Every command below passes `--url` (the Battle CLI: `--cluster devnet`) and every key flag
explicitly. None relies on a default `solana config` or the default `~/.config/solana/id.json`.
Run every command from the repository root (the Battle CLI's paths, `tools/battle/…` and
`--state .local/battle-state/devnet`, are relative to it; the key paths are not, see Keys).

## Keys

The operator keeps their keys in `~/.local/keys/`, in the home directory, outside any checkout of
the repository: the directory mode 0700, every file 0600. Every `~/.local/keys/` path in this
runbook is that directory, and every `~/.local/devnet/` path the operator's copies of the ELF and
of ProgramData (sections 2 and 4) and the operator's devnet RPC file (section 7), so those paths
hold from any directory.

```bash
mkdir -p -m 700 ~/.local/keys
```

`mkdir -m` does not change a directory that exists already, so set the mode and check it. The line
must start with `drwx------`:

```bash
chmod 700 ~/.local/keys && ls -ld ~/.local/keys
```

**Keys made under the old layout (once).** Until 2026-11-20 this runbook kept the keys in a
checkout's `.local/keys/`; the program key of step 4b was made there. Before section 2, in each
checkout of the repository that has a `.local/keys/` directory, from its root, first make sure
that directory is not `~/.local/keys/` itself, reached from the home directory or through a
symlink. This must print `move`:

```bash
[ -d .local/keys ] && [ ! -L .local/keys ] && [ "$(cd ./.local/keys && pwd -P)" != "$(cd ~/.local/keys && pwd -P)" ] && echo move || echo stop
```

`stop`: move nothing from here. There is no `.local/keys/`, it is a symlink, or it is
`~/.local/keys/` itself (this is the home directory, or `.local` links to `~/.local`). After `move`,
list every file, hidden ones too (names only), then move the keys (`mv -n` never overwrites a file
of the same name in `~/.local/keys/`):

```bash
ls -la .local/keys/
```

```bash
mv -n .local/keys/*.json ~/.local/keys/ && chmod 600 ~/.local/keys/*.json
```

Then `ls -la .local/keys/` must show only `.` and `..`. A file still there is a hidden one, one not
ending in `.json`, or one with a namesake in `~/.local/keys/`. Never `rm` it: it may be the only
copy of a key. For a namesake, first compare the two addresses:

```bash
solana-keygen pubkey .local/keys/<NAME>
```

```bash
solana-keygen pubkey ~/.local/keys/<NAME>
```

Equal: the same key twice. Different: two keys under one name; the commands below use the one in
`~/.local/keys/`, so stop before section 2 until you know which one holds funds or an authority.
Either way, and for every other file left, move it aside by name into a new dated directory under
`~/.local/keys/` (mode 0700, outside every checkout), one command per file:

```bash
d=$(mktemp -d ~/.local/keys/from-checkout-$(date +%Y%m%d).XXXX) && mv -n .local/keys/<NAME> "$d"/ && chmod 600 "$d"/<NAME> && ls -la "$d"
```

Remove the empty directory (`rmdir` refuses one that is not empty):

```bash
rmdir .local/keys
```

Then check the program key; it must print `CjRZ9JiX4wp7MtTFnSdHszFJSV7kZpC1Kyapxp1xpfsk`:

```bash
solana-keygen pubkey ~/.local/keys/flashpoint_battle-keypair.json
```

If the file is missing or the address differs, stop and find the step-4b file. Never create a new
program key: another program id would need section 1 again.

Create each new key with `--silent`, so no seed phrase is printed; print only its address. The
program key (`flashpoint_battle-keypair.json`) exists since step 4b: never create it again.

```bash
solana-keygen new --silent --no-bip39-passphrase --outfile ~/.local/keys/<FILE>
```

```bash
solana-keygen pubkey ~/.local/keys/<FILE>
```

| File | Role | Signs | SOL |
|---|---|---|---|
| `flashpoint_battle-keypair.json` | the program id (its address is the program address); exists since 4b, never create again | the first deploy only | none |
| `battle-upgrade-authority.json` | ProgramData upgrade authority | the deploy, a buffer close, `init-config` (co-signer) | none: it only signs |
| `battle-deployer.json` | pays the deploy (ProgramData rent) and a buffer close, funds the other keys | the deploy, a buffer close, `solana transfer` | about 3.6, plus what it passes on (section 3) |
| `battle-admin.json` | Config admin, payer of `init-config`, mint authority of the test mint, treasury owner | the mint commands, `init-config`, `set-config`, `withdraw-fee` | about 0.1 |
| `battle-keeper.json` | Config keeper | `create`, `run`, `cancel` with a match reason | about 0.05 per battle |
| `battle-player-<N>.json` | test players (four for the runs) | `join`, `top-up`, `pick`, `claim`, `refund`; `cancel --reason timeout` | about 0.01 each, and tokens |

The upgrade authority and the admin are separate keys (the operator's choice, 2026-11-19): the
deploy key stays away from day-to-day operation. The CLI refuses the same key in both roles.
`scripts/build-sbf.sh` writes no program keypair ([TOOLCHAIN](../TOOLCHAIN.md)). If another tool
ever leaves a `*-keypair.json` under `target/deploy/`, delete it: it is never the program identity.
Keep no key file inside a checkout: the executor's regeneration script deletes every
`*-keypair.json` under its tree.

`~/.local/devnet/rpc.env` and the variables `BATTLE_DEVNET_RPC_URL` and
`BATTLE_DEVNET_RPC_FALLBACK_URL` it sets are secrets as well: each URL carries the API key of one of
the operator's own devnet RPCs (section 7, "The operator's own devnet RPC" and "The fallback
RPC"). The file stays mode 600; never commit it, never paste it or a URL anywhere, never `cat`
the file or `echo` a variable. Never start an agent session (Claude Code, Codex) from a shell
that has the variable: the agent inherits it, and one `env` or `printenv` it runs puts the key into
its transcript. A shell gets it by sourcing the file, and also from where it was started: a tmux
server or an editor started from a sourced terminal hands it to every pane and terminal inside.
Never source `rpc.env` or `battle-env.sh` from a shell profile.

Source it only in a window of a plain terminal app (Terminal, iTerm2, a Linux terminal) that no
agent session can run commands in or read: not a tab of the Claude desktop app's Terminal panel
(an agent there can read the tab and type into it), and not an editor's terminal that an agent
extension uses. Turn shell tracing off first: with `set -x` or `set -v` on (bash, zsh or dash),
sourcing prints the file's line, URL and key included. `set +xv` turns both off and prints nothing:

```bash
set +xv; . ~/.local/devnet/rpc.env
```

Keep the battle terminals for the battle, or source the file per command in a subshell, which
leaves the shell itself clean (it starts with `set +xv` for the same reason):

```bash
( set +xv; . ~/.local/devnet/rpc.env && node tools/battle/battle.mjs <COMMAND> <FLAGS> )
```

Before starting an agent, run this in that shell (the check of section 7, for both variables); it
must print `public`. One `printenv` per name: the macOS `printenv` reads only its first name, so
never fold the two into one call. The closing `true` keeps a shell with `pipefail` on from printing
`public` when only the first variable is set:

```bash
{ printenv BATTLE_DEVNET_RPC_URL; printenv BATTLE_DEVNET_RPC_FALLBACK_URL; true; } | grep -q . && echo env || echo public
```

`env`: start the agent from a fresh terminal window instead (not a pane or tab of the same tmux
server or editor), and check there again.

## 1. The program address (4b, done)

Step 4b (c756cf3) set the operator's address `CjRZ9JiX4wp7MtTFnSdHszFJSV7kZpC1Kyapxp1xpfsk` in
`programs/battle/src/lib.rs` (`declare_id!`), `Anchor.toml` (`[programs.localnet]` and
`[programs.devnet]`), `idl/battle.json` and the generated TS client, re-pinned the ELF (`battle_pin`
in `crates/local-harness/src/program_fixture.rs`: the id is inside the ELF), and re-derived the
fixtures and the CU profile. Another program id would need all of that again before a deploy.

## 2. One verified copy of the ELF

On the server, at the main commit that includes 4c (no keys needed):

```bash
source scripts/env.sh && scripts/build-sbf.sh battle
```

```bash
mkdir -p -m 700 ~/.local/devnet && install -m 0444 "$SBF_OUT_DIR/flashpoint_battle.so" ~/.local/devnet/flashpoint_battle.so
```

The operator's keys are on the operator's Mac: copy that one file to the Mac's `~/.local/devnet/` (`scp`;
make that directory there first with the same `mkdir -p -m 700 ~/.local/devnet`). Then, **on the
Mac**, right before the deploy:

```bash
wc -c < ~/.local/devnet/flashpoint_battle.so
```

```bash
shasum -a 256 ~/.local/devnet/flashpoint_battle.so
```

```bash
solana-keygen pubkey ~/.local/keys/flashpoint_battle-keypair.json
```

The size and the hash must equal the `LinuxGnuX86_64` `battle_pin` in
`crates/local-harness/src/program_fixture.rs` (the `program-sbf` check pins the same pair; at 4b it
is 408,120 bytes, `e0814208…`). The address must equal `declare_id!` in
`programs/battle/src/lib.rs`. If any of the three differs, stop: do not deploy. Below,
`<ELF_BYTES>` and `<ELF_SHA256>` are that pin.

## 3. Fund the keys (operator)

Fund the keys before the deploy (the deployer pays it) and before the mint commands (the admin
pays them).

- **Deployer:** about 3.6 SOL for the deploy (section 4), plus what it passes on to the others.
- **Admin:** about 0.1 SOL: the mint, the associated token accounts, the Config rent (about
  0.0018 SOL) and fees.
- **Keeper:** about 0.05 SOL per battle. The Battle account (about 5.9 KB) locks about 0.042 SOL of
  rent and the vault 0.002 SOL. About 50 transactions per match cost about 0.0003 SOL in fees.
- **Players:** 0.01 SOL each (Entry rent about 0.0016 SOL, an associated token account if missing
  about 0.002 SOL, fees), plus tokens for their tickets.
- **Upgrade authority:** none; it only signs.

For one battle with four players, that is about 3.6 + 0.1 + 0.05 + 4 × 0.01 ≈ 3.8 SOL into the
deployer, or each key funded from the faucet directly. A faucet request (the public faucet limits
each one; repeat it, or use the web faucet at https://faucet.solana.com):

```bash
solana airdrop <SOL> <ADDRESS> --url https://api.devnet.solana.com --keypair ~/.local/keys/battle-deployer.json
```

`--keypair` only keeps the CLI away from a default key file; an airdrop signs nothing.

Fund a key from the deployer:

```bash
solana transfer <ADDRESS> <SOL> --url https://api.devnet.solana.com --keypair ~/.local/keys/battle-deployer.json --allow-unfunded-recipient
```

## 4. Deploy (operator)

Rent is 6,960 lamports per byte (two years), with 128 bytes of overhead per account:

- ProgramData holds `--max-len` bytes plus a 45-byte header. With `--max-len` at 1.25 × the ELF
  (512,000 bytes), its rent is about 3.565 SOL.
- `solana program deploy` funds its buffer with that same rent, and the deploy moves it into
  ProgramData. So the deployer needs about 3.6 SOL plus fees, not twice that.
- The Battle CLI admits a ProgramData of at most 1,048,576 bytes, so `--max-len` must stay at or
  below 1,048,531. A later upgrade with a larger ELF extends ProgramData itself (`solana program
  deploy` does unless `--no-auto-extend` is given).

```bash
solana program deploy --url https://api.devnet.solana.com \
  --keypair ~/.local/keys/battle-deployer.json \
  --program-id ~/.local/keys/flashpoint_battle-keypair.json \
  --upgrade-authority ~/.local/keys/battle-upgrade-authority.json \
  --max-len 512000 --with-compute-unit-price 1 \
  ~/.local/devnet/flashpoint_battle.so
```

On this first deploy the deployer only pays. The deploy buffer's authority is the upgrade
authority, so the buffer commands below name the upgrade authority, not the deployer.

**If it stops halfway,** a buffer holding the rent is left behind. List it (an address, no key
file):

```bash
solana program show --buffers --buffer-authority <UPGRADE_AUTHORITY_ADDRESS> --url https://api.devnet.solana.com
```

Then do one of two things:

- **Resume.** The failed deploy prints the buffer key's seed phrase in this terminal. Type it only
  into the command below, on this machine; never paste it into a chat. Then rerun the deploy
  command above with `--buffer ~/.local/keys/battle-buffer.json` added. If the writes keep timing
  out, add `--use-rpc` too (it sends them through the RPC instead of to validators directly).

  ```bash
  solana-keygen recover --outfile ~/.local/keys/battle-buffer.json
  ```

- **Give up.** Close the buffer and get the rent back to the deployer:

  ```bash
  solana program close --buffers --authority ~/.local/keys/battle-upgrade-authority.json --keypair ~/.local/keys/battle-deployer.json --recipient <DEPLOYER_ADDRESS> --url https://api.devnet.solana.com
  ```

**After the deploy,** the executor checks it read-only. `--buffer-authority` with an address keeps
`show` from loading a default key file, which it otherwise does even for one program:

```bash
solana program show CjRZ9JiX4wp7MtTFnSdHszFJSV7kZpC1Kyapxp1xpfsk --buffer-authority <UPGRADE_AUTHORITY_ADDRESS> --url https://api.devnet.solana.com
```

It must show the owner `BPFLoaderUpgradeab1e11111111111111111111111`, the upgrade authority's
address as `Authority`, and a data length of 512,000. Its `ProgramData Address` is
`<PROGRAM_DATA_ADDRESS>` below. Then save the ProgramData account's bytes (header, ELF, padding):

```bash
solana account <PROGRAM_DATA_ADDRESS> --output-file ~/.local/devnet/programdata.bin --url https://api.devnet.solana.com
```

```bash
wc -c < ~/.local/devnet/programdata.bin
```

```bash
tail -c +46 ~/.local/devnet/programdata.bin | head -c <ELF_BYTES> | shasum -a 256
```

```bash
tail -c +$((46 + <ELF_BYTES>)) ~/.local/devnet/programdata.bin | tr -d '\000' | wc -c
```

The size must be 512,045 (the 45-byte header and `--max-len`), the hash `<ELF_SHA256>`, and the
last count 0 (the padding after the ELF is all zero). The Battle CLI repeats these checks at the
start of every devnet command (section 7).

## 5. The mint and the treasury (operator)

The program takes any classic SPL mint with six decimals. The operator chose (2026-11-19) a test
mint of the operator's own: 6 decimals, the admin as mint authority, no freeze authority. Supply and player
funding stay in the operator's hands, and the runs do not depend on a faucet. **The mint is permanent for
this program id:** Config is created once, and `set-config` never changes the mint.

Create the mint (the command prints the mint address, `<MINT_ADDRESS>` below):

```bash
spl-token create-token --url https://api.devnet.solana.com --decimals 6 --mint-authority <ADMIN_ADDRESS> --fee-payer ~/.local/keys/battle-admin.json
```

Do not add `--enable-freeze` or `--program-2022`: `init-config` refuses a mint with a freeze
authority, and the program takes only classic SPL mints.

Create the treasury, the admin's associated token account on the mint. It must exist before
`init-config`, which derives the treasury as exactly this account:

```bash
spl-token create-account <MINT_ADDRESS> --url https://api.devnet.solana.com --owner <ADMIN_ADDRESS> --fee-payer ~/.local/keys/battle-admin.json
```

Create one player's associated token account; the command prints its address:

```bash
spl-token create-account <MINT_ADDRESS> --url https://api.devnet.solana.com --owner <PLAYER_ADDRESS> --fee-payer ~/.local/keys/battle-admin.json
```

Mint into it. `<AMOUNT>` is in whole tokens here, while the Battle CLI's `--entry-amount` is in
base units (6 decimals: 1 token = 1000000):

```bash
spl-token mint <MINT_ADDRESS> <AMOUNT> <PLAYER_TOKEN_ACCOUNT> --url https://api.devnet.solana.com --mint-authority ~/.local/keys/battle-admin.json --fee-payer ~/.local/keys/battle-admin.json
```

## 6. CLI setup on the signing machine (operator; each external player)

The Battle CLI runs where its signing key is: the operator's Mac for every command that signs with
the operator's own keys (operator, 2026-11-20); an external player's own machine for that player's
commands (section 9, "External player"; executor, 2026-11-21). A fresh machine first gets the
repository, Node and npm as that section says. There, once per commit:

1. Check out the main commit that includes step 4c (the executor names it, `<MAIN_COMMIT>`, all
   40 characters). A checkout leaves the gitignored `.local/` alone. The last line must print
   `<MAIN_COMMIT>`:

   ```bash
   git fetch origin && git checkout --detach <MAIN_COMMIT> && git rev-parse HEAD
   ```

   A player's checkout cloned from a bundle (section 9, "External player") has the bundle as
   `origin`: the line above works while that file stays at its path. A later commit comes in a new
   bundle from the operator; fetch that one instead:

   ```bash
   git fetch <NEW_BUNDLE_FILE> fp065-play && git checkout --detach <MAIN_COMMIT> && git rev-parse HEAD
   ```

2. Use Node 24.21.0 and npm 11.6.2 (`package.json` `engines`; the repository's `.npmrc` sets
   `engine-strict=true`). These must print `v24.21.0`, `11.6.2` and `function`:

   ```bash
   node --version
   ```

   ```bash
   npm --version
   ```

   ```bash
   node -e 'console.log(typeof JSON.rawJSON)'
   ```

   The devnet transport reads and writes integers losslessly through `JSON.rawJSON`. Without it,
   every chain command refuses before any file or network access: `battle refused: error: lossless
   JSON`.

3. Install the dependencies (the `npm-ci` step of `scripts/checks.json`; `.npmrc` sets
   `ignore-scripts=true`, so no dependency's install script runs on the machine with the keys):

   ```bash
   npm ci --no-audit --fund=false --no-update-notifier
   ```

4. Build the SDK the CLI imports as `@flashpoint/client/battle/runner` (the `sdk-dist` step of
   `scripts/checks.json`; it writes `clients/ts/dist`). Without it, every command prints
   `battle refused: sdk`. Rebuild after every checkout:

   ```bash
   npm --workspace clients/ts exec -- tsc -p tsconfig.test.json
   ```

5. Smoke test, with no key and no network. It must print one JSON line with `"outcome":"ok"`,
   `"births":7` and `"plan":17`:

   ```bash
   node tools/battle/battle.mjs check --journal tools/battle/journals/fp065-localhost.json --births tools/battle/journals/fp065-localhost.births.json
   ```

6. Make sure `NODE_TLS_REJECT_UNAUTHORIZED` and `NODE_OPTIONS` are not set in this shell (each line
   must print `unset`). The first would switch off TLS checks for devnet:

   ```bash
   echo "${NODE_TLS_REJECT_UNAUTHORIZED-unset}"
   ```

   ```bash
   echo "${NODE_OPTIONS-unset}"
   ```

7. Create the devnet state directory (one per cluster; section 7). The line must start with
   `drwx------`:

   ```bash
   mkdir -p -m 700 .local/battle-state/devnet && chmod 700 .local/battle-state/devnet && ls -ld .local/battle-state/devnet
   ```

## 7. The devnet CLI: what every command shares

Every chain command has the form `node tools/battle/battle.mjs <COMMAND> --cluster devnet
--upgrade-authority <UPGRADE_AUTHORITY_ADDRESS> --keypair <KEY_FILE> --mint <MINT_ADDRESS> --state
.local/battle-state/devnet …`. The flags:

- **`--cluster devnet`:** the public URL `https://api.devnet.solana.com` and the devnet genesis
  `EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG` are compiled in (an own Battle transport, operator
  decision 2026-11-20). No flag changes them. The environment variable `BATTLE_DEVNET_RPC_URL`
  replaces the URL with the operator's own devnet RPC ("The operator's own devnet RPC" below), and
  `BATTLE_DEVNET_RPC_FALLBACK_URL` puts a second one behind it ("The fallback RPC" below); the
  genesis never changes, and an RPC that answers another one is refused (`genesis`). `--rpc` and
  `--genesis` are for a local validator only (it ignores the variable). Either one next to
  `--cluster`, or `--rpc` with the devnet or mainnet-beta genesis, is refused before any network
  call.
- **`--upgrade-authority <ADDRESS|none>`,** required on every devnet command: the program's current
  upgrade authority. Before anything is signed, the CLI admits the program by its real key: program
  account, ProgramData, ELF hash (the pin of this commit), zero padding, upgrade authority. Pass the
  upgrade authority's address while the program is upgradeable. After a change to another authority
  (a multisig), pass the new address. Pass `none` once the program is final (section 13, "Making
  the program final"). Claims, refunds and `withdraw-fee` work in every case. A wrong value is
  refused (`admission`, `upgrade authority`) and signs nothing.
- **`--keypair`:** the payer and signer. A plain file (no symlink) holding the Solana CLI's 64-byte
  JSON array. The CLI keeps its bytes in memory only and never prints a key or a path.
- **`--state`:** one state directory per cluster, `.local/battle-state/devnet`, owned by you and
  writable by nobody else (else `battle refused: state: state dir`), on a local disk of this one
  machine: never a network share or a synced folder. The lock treats a lock written in another
  boot as stale, so a directory two machines share would let both run one state file. Never use a localhost state
  directory on devnet: a state file is bound to its cluster's genesis and is refused elsewhere.
  Each file `<ROLE>-<SUBJECT>-<SIGNER>.json` holds one signer's packets in flight. The roles are
  `keeper` (create, run), `player` (join, top-up, pick, claim, refund), `cancel`, `fee`
  (withdraw-fee) and `config` (init-config, set-config). The subject is the Battle PDA, or the
  Config PDA for the config commands. Run each signer's commands for one battle from one machine
  and this one directory. Never edit or delete a `.json` state file.
- **`--mint`, `--keeper`:** the Config's mint and keeper. The CLI refuses a Config that holds
  others (`admission`). `--keeper` is taken by the player commands, `cancel` and `init-config`;
  `create` and `run` use the `--keypair` key as the keeper.
- **Options:** `--cu-price <MICRO_LAMPORTS>` (a priority fee per compute unit, 0 to 100,000,
  default 0); `--max-wall-s <SECONDS>` (1 to 86,400; default 120 s for every command but `run`,
  which has no bound by default); `--progress` (one JSON event per line on stderr; on devnet the
  first one, before any network call, is `{"event":"rpc","rpc":"env"}` or `"public"`, with
  `"fallback":true` when a fallback RPC is set).

**Output.** A refusal before the first network call is one stderr line, `battle refused:
<category>` (for the state, keypair, error and rpc categories, `battle refused: <category>:
<detail>`), with exit 1 and nothing on stdout. After that, every command prints exactly one JSON
line on stdout, on failure too: `schema` (`fp065.battle-cli/v1`), `command`, on devnet `rpc`
(`"public"` or `"env"`: which RPC served it, never its URL; with a fallback RPC set, the first
RPC, and also `"rpc_fallback":true`, `rpc_fallback_ok` (the fallback answered the devnet genesis
in this command) and `rpc_switches`, how often the calls moved between the two: an odd count means
the fallback served last), `outcome`, `refusal` (`category` and
`detail`, or null), the packets and signatures, the command's own fields, and `deployment`
(`program_data`, `elf_sha256`, `elf_bytes`, `program_data_bytes`, `deploy_slot`,
`upgrade_authority`). Save every JSON line: it is the run's evidence and safe to paste.

**Exit codes.** 0 when the command's goal holds on chain: `ok` (check), `created` or `exists`
(create), `joined`, `confirmed` or `already` (player commands), `initialized` or `already`
(init-config), `set` or `already` (set-config), `cancelled` or `already` (cancel), `withdrawn` or
`already` (withdraw-fee). `run` exits 0 for `done` with births parity and no unexplained round, and
for `cancelled` (any reason; `cancel_reason` says which). Everything else exits 1: `refused`,
`stopped`, and an early refusal.

**Reruns are always safe.** What is done is read from the chain, and what is in flight from the
state file. Every command but `run` reports `in_flight` in its JSON line, also when it stopped
before it opened its state (in admission, or at a second signal): then from the state file as it
found it, and `false` when there is none (nothing was ever signed for it). A `stopped` line
without `in_flight` (`run`, or a state file the command cannot read: another cluster or journal,
a damaged file) is always rerun; where the file is the reason, the rerun refuses (`state`,
section 12). One that ends `stopped` with `"in_flight":true` left a signed packet that can still
land: rerun the same command with the same flags. It resends that packet, never a second one, and
reports the result (with `"in_flight":false` nothing it signed can still land: rerun it if its
goal still matters). A rerun with other arguments while that packet can
still land is refused (`state`, `another … in flight …`) and signs nothing: rerun with the first
arguments, or wait until the packet expires (one to two minutes) and rerun. The first signal
(Ctrl-C, SIGTERM or SIGHUP) stops at the next step and prints the JSON line; a second one prints
`stopped` at once. Both are safe.

**The operator's own devnet RPC.** The public devnet RPC throttles per IP: in the first devnet
battle (2026-11-20) the keeper was 36 to 101 s late and four rounds were voided. So the CLI takes
the operator's own devnet RPC (Helius) from the environment variable `BATTLE_DEVNET_RPC_URL`
(operator, 2026-11-20). Its URL carries the API key: it is a secret. Put it in
`~/.local/devnet/rpc.env`, outside any checkout, mode 600. First the directory (section 2 made it
on the operator's Mac; on any other machine this makes it); the line must start with `drwx------`:

```bash
mkdir -p -m 700 ~/.local/devnet && chmod 700 ~/.local/devnet && ls -ld ~/.local/devnet
```

If the file does not exist yet, create it empty (this never touches an existing file), then write
its one line with an editor (a URL typed on a command line stays in the shell history). Either
way, set and check its mode; the line must start with `-rw-------`:

```bash
[ -e ~/.local/devnet/rpc.env ] || install -m 600 /dev/null ~/.local/devnet/rpc.env
```

```bash
chmod 600 ~/.local/devnet/rpc.env && ls -l ~/.local/devnet/rpc.env
```

The file's line for the first RPC (the fallback's line follows below):

```bash
export BATTLE_DEVNET_RPC_URL='https://devnet.helius-rpc.com/?api-key=<API_KEY>'
```

Source it in each battle shell before its CLI commands, tracing off first:
`set +xv; . ~/.local/devnet/rpc.env` (the operator's `~/.local/devnet/battle-env.sh` sources it
too: `set +xv` before that as well), or per command in a subshell. Only in a plain terminal window
that no agent can use, and never in a shell that then starts an agent session (Keys). Never commit
it, paste it, `cat` it or `echo` the variable.
The CLI checks it before any network call: an https URL of a dotted host name (no IP address, no
localhost), no user or password, no `#`, no space, printable ASCII only, at most 2048 characters
(every cause: section 11); anything else is refused with `battle refused: rpc: devnet rpc url`, and
nothing names the URL. Unset or empty, the public URL serves as before. The URL is never printed
or stored: no JSON line, progress event, refusal, error text or state file holds it; the JSON line
says only `"rpc":"env"` (or `"public"`), so the reports can tell the two apart. The genesis pin,
the program admission and the pacing stay the same; the process cap is three on an own RPC and one
per IP on the public one (below). A free Helius plan is said to allow about 10 requests per second
(three processes make at most 7.5); that figure is not measured.

**Check the RPC in each terminal before the match,** without printing the URL. After the `source`,
in every terminal that will run a Battle CLI command (the keeper's and each player's on the Mac),
this must print `env`; it prints only the kind:

```bash
printenv BATTLE_DEVNET_RPC_URL | grep -q . && echo env || echo public
```

`printenv` is a child process: it sees exactly the environment the CLI gets, not the shell's own
variables. A variable set without `export` (the CLI never sees it) prints `public`, and so does an
empty one, which the CLI treats as unset. `public` after the `source`: the file's line lacks
`export` or a value; fix it with an editor (never print it) and source it again (`set +xv` first).

On the subshell route (the file sourced per command, Keys) the shell itself rightly prints
`public`. Check the file the same way the commands get it; this must print `env`:

```bash
( set +xv; . ~/.local/devnet/rpc.env && printenv BATTLE_DEVNET_RPC_URL | grep -q . && echo env || echo public )
```

The CLI says it too, before any network call: with `--progress` its first stderr line is
`{"event":"rpc","rpc":"env"}` (`"public"` without the variable). On the subshell route that line is
the check for each command. The keeper's `run` and the players' `pick` lines (section 9) run with
`--progress`, so each shows it at its start (an early pick: minutes before its round opens). Stop
one that says `"public"` (Ctrl-C; a waiting `pick` has signed nothing), source the file in that
terminal (`set +xv` first) or put the command in the subshell, and start it again. Every JSON line
carries `"rpc"` as well.

**The fallback RPC.** A second devnet RPC of the operator (OrbitFlare, operator 2026-11-24) stands
behind the first one: the environment variable `BATTLE_DEVNET_RPC_FALLBACK_URL`, in the same
`~/.local/devnet/rpc.env`, a secret like the first (Keys). OrbitFlare's devnet URL, as its
documentation gives it, is `https://devnet.rpc.orbitflare.com?api_key=<API_KEY>` (the key from the
Licenses section of its dashboard; the dashboard shows the devnet endpoint as `http://`, use
`https://` as below: the CLI refuses anything else). **Leave the license's devnet IP list empty.**
On OrbitFlare, devnet access is governed by the license's "Whitelisted IPs" list (the dashboard's
Devnet tab: "No IPs whitelisted = access from any IP"), not by its Authentication Mode: with
addresses on the list, devnet answered HTTP 403 with JSON-RPC code `-32404` even for a listed
address, before and after the switch to "API Key Only"; with the list empty and "API Key Only",
the key check below printed `devnet ok` (operator, 2026-11-28; realized, n = 1). Append the line
without the key ever reaching the screen or the shell history: this turns tracing off, asks for
the key with no echo, writes the line on a line of its own (an empty key writes nothing) and
forgets the key (zsh, the macOS shell; on bash, `read -rsp 'OrbitFlare API key: ' K` instead of
the `read` part):

```bash
set +xv; read -rs "K?OrbitFlare API key: "; echo; [ -n "$K" ] && printf "\nexport BATTLE_DEVNET_RPC_FALLBACK_URL='https://devnet.rpc.orbitflare.com/?api_key=%s'\n" "$K" >> ~/.local/devnet/rpc.env; chmod 600 ~/.local/devnet/rpc.env; unset K
```

To replace a wrong or regenerated key, first delete the old line (it prints nothing; on Linux
`sed -i` without the `''`), then append the new one with the command above:

```bash
sed -i '' '/BATTLE_DEVNET_RPC_FALLBACK_URL/d' ~/.local/devnet/rpc.env; chmod 600 ~/.local/devnet/rpc.env
```

Then the two count checks of section 11 (the second one for this variable too) and the terminal
check above, which must still print `env`. Those prove the lines, not the keys. This proves each
key, the IP list and the cluster: one `getGenesisHash` to each RPC, the URL passed to `curl` on
its standard input (never on its command line; `-q` first, so no `~/.curlrc` changes the request),
printing only the verdict. It must print `BATTLE_DEVNET_RPC_URL: devnet ok` and
`BATTLE_DEVNET_RPC_FALLBACK_URL: devnet ok`:

```bash
( set +xv; . ~/.local/devnet/rpc.env; for v in BATTLE_DEVNET_RPC_URL BATTLE_DEVNET_RPC_FALLBACK_URL; do printf 'url = "%s"\n' "$(printenv "$v")" | curl -q -s -K - --max-time 10 -H 'content-type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"getGenesisHash"}' | grep -q EtWTRABZaYq6iMfeYKouRu166VU2xqa1wcaWoxPkrZBG && echo "$v: devnet ok" || echo "$v: FAIL"; done )
```

A `FAIL`: the same request again, printing only the JSON-RPC error code from the answer, if any,
and the HTTP status (never the body or the URL):

```bash
( set +xv; . ~/.local/devnet/rpc.env; for v in BATTLE_DEVNET_RPC_URL BATTLE_DEVNET_RPC_FALLBACK_URL; do printf '%s:' "$v"; printf 'url = "%s"\n' "$(printenv "$v")" | curl -q -s -K - --max-time 10 -w ' http %{http_code}\n' -H 'content-type: application/json' -d '{"jsonrpc":"2.0","id":1,"method":"getGenesisHash"}' | grep -o '"code":-[0-9]*\| http [0-9]*' | tr '\n' ' '; echo; done )
```

| It prints | Meaning | Fix |
|---|---|---|
| only the name, and a curl `-K` error | the variable is empty or unset in the file | the line (section 11 count checks) |
| `http 000` | no answer: network, DNS or the 10 s bound | the network; check again |
| `http 401` | (OrbitFlare) no key in the URL | the line |
| `"code":-32402 http 403` | (OrbitFlare) the key is missing or was regenerated in the dashboard | replace the line (above) with the current key |
| `"code":-32404 http 403` | (OrbitFlare) an IP not allowed, or a region not on the license | empty the license's devnet IP list (above) |
| `http 429` | rate limited | wait a minute, check again |
| `http 200` and no code | the RPC answered, but another cluster's genesis: a mainnet or testnet URL | the URL in the line |
| `http 200` with a code | the provider returned its error with status 200 | read the code as above |

The OrbitFlare rows follow its documentation (error codes and authentication pages, read
2026-11-28); the operator's checks of 2026-11-28 saw `-32404` and `-32402` (realized, n = 1 each).
Another provider (Helius for the first RPC) may use other codes: then the code is a lead for its
documentation, not a diagnosis.

What it does. Every call goes to the first RPC (`BATTLE_DEVNET_RPC_URL`, or the public one when
that is unset: then its one-process-per-IP cap holds). When the first fails a call (no answer, an
HTTP error such as 429, 5xx or a refused key, a redirect, the 10 s deadline) or answers that its
node is behind (`minContextSlot` not reached, or an unhealthy node), the same request goes once to
the fallback; if the fallback serves it, the calls stay on the fallback until it fails a call in
turn, and then move back. When neither serves the call, the command waits and retries as with one
RPC (`rpc_waits`). Any other answer a node gives (a blockhash it lacks, a refused simulation) is no
failure and moves nothing. A resent packet is the same signed bytes: one signature, it lands at
most once. Each RPC answers the devnet genesis before it serves: the start of every command checks
both, and a URL of another cluster in either variable is refused there (`genesis`, detail
`primary rpc` or `fallback rpc`), before anything is signed. A fallback that does not answer at
the start (a wrong or empty key, a devnet IP list that is not empty, no network) does not stop the command: the
first RPC serves, and the start says so. With `--progress`,
`{"event":"rpc_check","rpc":"fallback","ok":false}`, and in the JSON line
`"rpc_fallback_ok":false`. Before a match, fix it (the key check above) rather than play on one
RPC. Such a fallback is checked again right before it would first serve. Each RPC has its own pacer
(400 ms, its own backoff), so a throttled first RPC never delays the fallback. A fallback that
hangs instead of refusing costs time: up to its 10 s deadline at the start of every command, and on
each call the first RPC fails. With `--progress` the first event says `"fallback":true`,
`rpc_check` events give each RPC's genesis check when it first passes or fails (and when that
changes), and each move is `{"event":"rpc_switch","to":"fallback"}` (or `"primary"`); the JSON
line counts the moves in `rpc_switches`. OrbitFlare's free plan is said to allow 10 requests and
1 transaction per second (its documentation; not measured): three processes make at most 7.5
requests per second, and Battle's sends are rare. The process cap stays three. Without the
variable (unset or empty) nothing changes: no `rpc_fallback`, `rpc_fallback_ok` or `rpc_switches`,
no `rpc_check`, the first event as before.

**Pacing on devnet.** Each CLI process starts at most one request every 400 ms and gives each call
10 s (per RPC, with a fallback). After a throttling answer (HTTP 429 or 5xx) or a call that hit its
10 s deadline, the next request to that RPC waits 1 s; each further one doubles that wait, up to 16 s, and a success resets it. Any
other refusal (another HTTP status, an answer outside the transport's bounds) comes back at once,
with no extra wait. The process checks a packet in flight at most every 3 s, and reads the genesis
once (once per RPC with a fallback, and again before the first call to an RPC that did not answer
it at the start).

**CLI processes at once: at most three on an own RPC (one keeper `run` and two player commands), one
per IP on the public RPC.** The budget, as `clients/ts/src/battle/chain/runner/devnet.ts` states it:
public devnet is said to allow about 100 requests per 10 s per IP and 40 per 10 s per method
(figures quoted from memory, not measured). One process makes at most 25 requests per 10 s, and
every chain read is two of them, `getEpochInfo` and `getMultipleAccounts`: a polling process makes
up to 12.5 of each per 10 s, so these two methods bind first. Three processes stay at 75 requests
and 37.5 per method; four would pass 40 per method. `getGenesisHash` costs one request per process.
Battle 1 (2026-11-20, public RPC, n = 1; `reports/battle/devnet-runs.md`) shows the real budget is
smaller: three processes on one IP, the keeper and two waiting picks, were already throttled, and
the keeper's `run` counted 24 RPC waits and was up to 101 s late. So on the public RPC run one CLI
process per IP at a time (section 9, "External player"); the three processes are for an own RPC
(`BATTLE_DEVNET_RPC_URL`), on which battle 2 ran its keeper and two waiting picks on time (n = 1).

## 8. `init-config` (operator)

`init-config` runs once per program. It creates Config with:

- **admin** = the `--keypair` key's address. The admin pays (the Config rent, about 0.0018 SOL).
- **keeper** = `--keeper`.
- **treasury** = the admin's associated token account on the mint (section 5). It is derived,
  never typed, and must exist, be initialized and not frozen.
- **mint** = `--mint`: 6 decimals, the admin as mint authority, no freeze authority.

The upgrade authority co-signs (`--upgrade-authority-keypair`): the program checks it against
ProgramData. Admin and upgrade authority must be different keys. Until `init-config` has run, the
upgrade authority must stay one usable key: no multisig, and not final.

**Before running,** print the three addresses and fill them in. `--admin` must equal the
`--keypair` key's address, and `--upgrade-authority` the co-signer's; the CLI checks both before
any network call and refuses if either differs (`battle refused: keypair: admin`, `keypair:
upgrade authority`; the same key twice: `keypair: duplicate`):

```bash
solana-keygen pubkey ~/.local/keys/battle-admin.json
```

```bash
solana-keygen pubkey ~/.local/keys/battle-upgrade-authority.json
```

```bash
solana-keygen pubkey ~/.local/keys/battle-keeper.json
```

```bash
node tools/battle/battle.mjs init-config --cluster devnet \
  --upgrade-authority <UPGRADE_AUTHORITY_ADDRESS> \
  --upgrade-authority-keypair ~/.local/keys/battle-upgrade-authority.json \
  --keypair ~/.local/keys/battle-admin.json --admin <ADMIN_ADDRESS> \
  --keeper <KEEPER_ADDRESS> --mint <MINT_ADDRESS> \
  --state .local/battle-state/devnet
```

**Outcomes.** `initialized`: this run created Config. `already`: a Config with exactly these
values exists (a rerun). The JSON line carries `config`, `admin`, `keeper`, `treasury`, `mint` and
`deployment`. Afterwards the executor checks the Config account read-only: owner (the program),
PDA, admin, keeper, treasury, mint.

**Refusals.**

| Where | What it means | What to do |
|---|---|---|
| `battle refused: arguments` | a flag missing, repeated or malformed | fix the command |
| `battle refused: keypair: <detail>` | `admin`: `--admin` is not the `--keypair` address; `upgrade authority`: `--upgrade-authority` is not the co-signer's address, or is `none`; `upgrade authority key`: no `--upgrade-authority-keypair` key; `duplicate`: the admin and co-signer are the same key; `keeper is the upgrade authority`: `--keeper` is the co-signer's address; `key file`, `key shape`, `pair`: a key file unreadable, not a 64-byte JSON array, or not one key (section 11) | compare the `solana-keygen pubkey` lines with the flags |
| `admission`, `upgrade authority` | ProgramData's authority is not `--upgrade-authority` | check `solana program show` (section 4) |
| `admission`, `mint authority` / `freeze authority` / `mint` | the mint is not the admin's, has a freeze authority, or is not a 6-decimal classic SPL mint | create the right mint (section 5); the mint is permanent |
| `admission`, `treasury` | the admin's associated token account on the mint is missing or frozen | create it (section 5) |
| `admission`, `another config` | a Config with another admin, keeper, treasury or mint exists | Config is created once: change admin and keeper with `set-config` (section 10); the mint never changes |
| `chain`, `another config` / `treasury` | the same, seen after admission (someone acted meanwhile) | rerun, then as above |
| `funds`, `init …` | the admin has too little SOL | fund it (section 3), rerun |

Every other refusal is in section 11.

## 9. A first battle (4d)

The keeper runs `create` and `run`; each player runs `join`, `pick`, and `claim` or `refund`; the
admin runs `withdraw-fee` (section 10). A player needs only public facts: `<BATTLE_ID>`,
`<KEEPER_ADDRESS>`, `<MINT_ADDRESS>`, `<UPGRADE_AUTHORITY_ADDRESS>`. `<JOURNAL>` and `<BIRTHS>` are
the match journal and its births file: for the first battle the synthetic
`tools/battle/journals/fp065-localhost.json` and `tools/battle/journals/fp065-localhost.births.json`
(operator, 2026-11-20; its match events are SIMULATED).

Check the journal first (no key, no network):

```bash
node tools/battle/battle.mjs check --journal <JOURNAL> --births <BIRTHS>
```

**Create** (keeper). `--entry-amount` is the price of one ticket in base units.
`--min-players` counts wallets (2 or more). `--join-deadline` is the kickoff, in Unix seconds and in
the future: joins close then, and the plan's times count from it (for example `echo $(( $(date +%s)
+ 1800 ))` for 30 minutes from now). `--rules-hash` is 64 lowercase hex characters: the sha256 of
the rules label. For the first battle the label is `fp065-localhost-rules-v1` (operator,
2026-11-20), as in the localhost cycle: the first field of
`printf '%s' 'fp065-localhost-rules-v1' | shasum -a 256`, which is
`325af82d05c8d451d091939b4a9a3fc9a4bb854b95e6a382ff461b8075e7db62`. The outcome is `created`, or
`exists` for a rerun:

```bash
node tools/battle/battle.mjs create --cluster devnet --upgrade-authority <UPGRADE_AUTHORITY_ADDRESS> \
  --keypair ~/.local/keys/battle-keeper.json --mint <MINT_ADDRESS> --state .local/battle-state/devnet \
  --battle-id <BATTLE_ID> --journal <JOURNAL> --births <BIRTHS> \
  --entry-amount <ENTRY_AMOUNT> --min-players <MIN_PLAYERS> \
  --join-deadline <JOIN_DEADLINE> --rules-hash <RULES_HASH>
```

**Run** (keeper), right after `create`, in its own terminal, with `--progress`. It waits for the
join deadline, then starts the battle, or cancels it when fewer than `--min-players` wallets joined
(`cancel_reason` 3). It opens, closes and resolves the rounds by the plan, and finalizes. Leave it
running until it prints its JSON line. A stopped or killed `run` continues when rerun with the same
flags.

The Mac must stay awake for the whole match: a sleeping Mac freezes `run` and the waiting picks,
the start and the opens land late, and rounds are lost. Keep it on its power adapter with the lid
open, and start `run` under `caffeinate -i`, which keeps the Mac from idle sleep while `run` is up
(the line below). Its first progress line must be `{"event":"rpc","rpc":"env"}`, or
`{"event":"rpc","rpc":"env","fallback":true}` with the fallback RPC set; `"public"` means this
terminal has no `BATTLE_DEVNET_RPC_URL`: stop it (Ctrl-C), source the file with
`set +xv; . ~/.local/devnet/rpc.env` (Keys) and start it again. With the fallback set, the next
progress lines are `rpc_check` events: `{"event":"rpc_check","rpc":"fallback","ok":true}` (and the
same for `primary`) before the match; `"ok":false` means that RPC did not answer the devnet genesis:
stop and run the key check of section 7.

```bash
caffeinate -i node tools/battle/battle.mjs run --cluster devnet --upgrade-authority <UPGRADE_AUTHORITY_ADDRESS> \
  --keypair ~/.local/keys/battle-keeper.json --mint <MINT_ADDRESS> --state .local/battle-state/devnet \
  --battle-id <BATTLE_ID> --journal <JOURNAL> --births <BIRTHS> --progress
```

**Join** (each player, before the join deadline). It pays `<TICKETS>` × the entry amount. The
outcome is `joined`, or `already`:

```bash
node tools/battle/battle.mjs join --cluster devnet --upgrade-authority <UPGRADE_AUTHORITY_ADDRESS> \
  --keypair ~/.local/keys/battle-player-<N>.json --mint <MINT_ADDRESS> --state .local/battle-state/devnet \
  --battle-id <BATTLE_ID> --keeper <KEEPER_ADDRESS> --tickets <TICKETS>
```

More tickets, also before the join deadline: the same command with `top-up` in place of `join` and
`--to <TICKETS>` (the new total) in place of `--tickets <TICKETS>`.

**Pick** (each player, while round `<ROUND>`'s window is open). The cue: the keeper's `--progress`
stream prints `{"event":"opened","round":<ROUND>}` once, the first time its reads show the round
pickable: the battle live, the round open on chain and its window not ended. The window lasts the
journal's `window_s` (in the births file's `params`) from the on-chain open, so pick at once. A
VAR check, a penalty or a feed gap in the journal closes the open windows early: with
`fp065-localhost`, rounds 1 and 2 get about 12 s and round 3 none (it is never announced). A
round closed at its open, or whose window ended while no `run` was up, is never announced; a
restarted `run` announces again the rounds still pickable.

Simpler: start `pick` early, before the round opens, even before the kickoff. It waits (its
`--progress` says `waiting`, `round not open`) while the battle is still joining, until the
keeper's start lands, and until the round opens; it signs and saves nothing meanwhile, and sends
the pick as soon as a read shows the round open, never before. The wait is bounded by
`--max-wall-s` (default 120 s); pass `--max-wall-s 600` to start it minutes ahead, and rerun it if
it stopped. A waiting `pick` reads the chain like any command and counts as a CLI process (three
at once on an own RPC, one per IP on the public RPC: section 7). It also holds that wallet's state
lock (`player-<BATTLE>-<WALLET>.json.lock`) for the whole wait: a second command of the same wallet
on the same battle meanwhile is refused (`battle refused: state: held by a live process`). So a
wallet runs its picks one at a time, in round order. Rounds that open in pairs (1 and 2, 4 and 5
in `fp065-localhost`) leave little time: rounds 1 and 2 get about 12 s, and a pick needs several
paced requests before it sends. So each wallet chains its two picks in ONE shell line, started
before the open, joined with `;` (not `&&`: the second pick runs even when the first is refused):

```bash
node tools/battle/battle.mjs pick <PICK_FLAGS> --round 1 --outcome <OUTCOME> --max-wall-s 600 --progress; node tools/battle/battle.mjs pick <PICK_FLAGS> --round 2 --outcome <OUTCOME> --max-wall-s 600 --progress
```

`<PICK_FLAGS>` are the flags of the `pick` command below without `--round`, `--outcome` and
`--progress` (a repeated flag is refused). The second pick starts the moment the first prints its
line. The pick lines carry `--progress` so that each pick names its RPC on its first stderr line,
before any network call and, started early, long before its round opens, while a wrong terminal can
still be fixed (section 7); its JSON line would say it only after the pick. While it waits, it adds
a `waiting` line on stderr about every second; its one JSON line comes last, on stdout.

A pick started on the `opened` cue is a CLI process too and counts the same way. On an own RPC,
with the keeper's `run` up, at most two player commands run at once, waiting or not; on the public
RPC, one CLI process per IP in all (section 7). A player beyond that starts only when another
player command has printed its line, or leaves the round: a round a player does not pick counts as
the majority's pick.

`<OUTCOME>` is 1, 2 or 3. One pick per round: the outcome is `confirmed`, or `already` for the
same pick again; another outcome for a round already picked is refused (`chain`, `picked another
outcome`). The program refuses the rest (`program-refused`, detail `pick-<ROUND> code <CODE>`):

| Code | Name | Meaning |
|---|---|---|
| 6016 | NotLive | the battle is not live: it ended or was cancelled (a waiting `pick` gets it at once) |
| 6020 | RoundNotOpen | the round was already answered (applied) |
| 6021 | WindowClosed | the round's window closed (its time, or a VAR, penalty or feed gap): the round is over for that player |
| 6023 | InvalidOutcome | `--outcome` above the round's outcomes (a two-way round takes 1 or 2) |
| 6024 | PlayerOut | the player lost every life: no more picks |

Nothing is signed when the simulation refused. A pick that passed its simulation and then raced
the window's end (a close or the window's time landing first) failed on chain: it was signed and
paid its fee, it is in `signatures` with state `failed`, and the line reports the same code. Count
it as a failed transaction, not as nothing signed.

A rerun of the same `pick` is always safe: it resends its packet in flight or reports `already`;
with another outcome while the first can still land it is refused (`state`) and signs nothing:

```bash
node tools/battle/battle.mjs pick --cluster devnet --upgrade-authority <UPGRADE_AUTHORITY_ADDRESS> \
  --keypair ~/.local/keys/battle-player-<N>.json --mint <MINT_ADDRESS> --state .local/battle-state/devnet \
  --battle-id <BATTLE_ID> --keeper <KEEPER_ADDRESS> --round <ROUND> --outcome <OUTCOME> --progress
```

**Claim or refund** (each player). After `run` printed `done`, the survivors run `claim`. After a
cancel (`run` printed `cancelled`), every player runs `refund`. The operator tells the players
which one `run` printed. The same flags as `join` without `--tickets`:

```bash
node tools/battle/battle.mjs claim --cluster devnet --upgrade-authority <UPGRADE_AUTHORITY_ADDRESS> \
  --keypair ~/.local/keys/battle-player-<N>.json --mint <MINT_ADDRESS> --state .local/battle-state/devnet \
  --battle-id <BATTLE_ID> --keeper <KEEPER_ADDRESS>
```

A player command refused `chain` says why: `no token account` (join, top-up: the player's
associated token account on the mint is missing; section 5), `no entry` (the player never joined),
`not final` (claim before the end, or of a cancelled battle), `not cancelled` (refund of a battle
that was not cancelled). The wrong one of the two is harmless: it signs nothing (exit 1). `claim`
refused `not final` after `run` printed `cancelled`: run `refund`. `refund` refused `not cancelled`
after `done`: run `claim`. A `claim` refused `program-refused`, `claim code 6024` (PlayerOut, by
simulation: nothing signed) means the player lost every life and has nothing to claim.

**Fees** (admin, after `done`): `withdraw-fee`, section 10.

**External player.** Done when asks for at least 2 external wallets: other people's keys used
through this CLI (operator, 2026-11-20); browser wallets through the FP-066 screen come later. An
external player's key never leaves their own machine (executor, 2026-11-21; the operator may change
it): nobody sends a key file, its bytes or a seed phrase to anyone, and the operator never asks for
one.

**The operator** gives the player the code (below) and shares only public facts: `<MAIN_COMMIT>`
(all 40 characters), `<BATTLE_ID>`, `<KEEPER_ADDRESS>`, `<MINT_ADDRESS>`,
`<UPGRADE_AUTHORITY_ADDRESS>`, the entry amount, the join deadline, and the journal and births files
(in the repository at `<MAIN_COMMIT>`). Never the RPC URL of `~/.local/devnet/rpc.env`. The admin,
on the operator's Mac, creates the player's associated token account on the mint and mints the
player's tokens into it (section 5, with the player's address as `--owner`), then tells the player
the amount (step 8). After the match the operator tells the player how `run` ended (step 10).

**The code goes to the player as a git bundle.** Collaborator access on GitHub is not read-only:
the repository belongs to a personal account, where every collaborator can push, to `main` as well
(there is no read-only role, and nothing on the server protects `main`), and the next
`<MAIN_COMMIT>` runs on the operator's Mac next to the operator's keys. Giving it is the operator's
decision alone. The operator makes the bundle in the CLI checkout (section 6; a normal clone of
the repository); `<SHORT>` is the first 7 characters of `<MAIN_COMMIT>`. A bundle needs a ref (one
made from a bare commit id is refused as empty), so a local branch `fp065-play` points at the
commit first:

```bash
git fetch origin && git branch -f fp065-play <MAIN_COMMIT> && git bundle create ~/fp065-<SHORT>.bundle fp065-play && git bundle verify ~/fp065-<SHORT>.bundle
```

It must say `is okay` and list `<MAIN_COMMIT> refs/heads/fp065-play`. The bundle holds the
repository's history up to that commit, as a clone does, and nothing gitignored (no `.local/`, no
key). The operator sends the file, and `<MAIN_COMMIT>` with the other facts in the message.

**The player,** on their own machine (macOS or Linux), once, in this order:

0. **git and curl.** On macOS, Apple's Command Line Tools bring git (a dialog asks to install them;
   if they are there already, the command says so):

   ```bash
   xcode-select --install
   ```

   On Debian or Ubuntu:

   ```bash
   sudo apt update && sudo apt install git curl
   ```

   Each of these must then print a version:

   ```bash
   git --version
   ```

   ```bash
   curl --version
   ```

1. **Node 24.21.0 and npm 11.6.2,** from the official Node archive directory
   https://nodejs.org/dist/v24.21.0/, in the home directory (not in a checkout). `<NODE_DIST>` is
   `node-v24.21.0-darwin-arm64` (a Mac with Apple silicon), `node-v24.21.0-darwin-x64` (an Intel
   Mac), `node-v24.21.0-linux-x64` or `node-v24.21.0-linux-arm64`. Download the archive and its
   checksum list:

   ```bash
   cd ~ && curl -fLO https://nodejs.org/dist/v24.21.0/<NODE_DIST>.tar.gz && curl -fLO https://nodejs.org/dist/v24.21.0/SHASUMS256.txt
   ```

   This must print `<NODE_DIST>.tar.gz: OK` (on Linux without `shasum`: `sha256sum -c -` in place
   of `shasum -a 256 -c -`):

   ```bash
   grep " <NODE_DIST>.tar.gz$" SHASUMS256.txt | shasum -a 256 -c -
   ```

   Unpack it into a directory of the player's own and put its `bin` first on `PATH`, in this and
   every other terminal of the battle (or once in the shell's profile):

   ```bash
   mkdir -p ~/.local/opt && tar -xzf <NODE_DIST>.tar.gz -C ~/.local/opt
   ```

   ```bash
   export PATH="$HOME/.local/opt/<NODE_DIST>/bin:$PATH"
   ```

   This Node ships npm 11.19.0, which `npm ci` refuses here (`engine-strict`). Install npm 11.6.2
   into it, still outside any checkout:

   ```bash
   npm install -g npm@11.6.2
   ```

2. **The Solana CLI,** only for `solana-keygen` (and `solana` for an airdrop): install it as its
   official page says, https://docs.anza.xyz/cli/install, at version 3.1.10, the version this
   runbook's flags were checked against. The player needs no `spl-token`.

3. **The code,** from the operator's bundle (above). Put `fp065-<SHORT>.bundle` in the home
   directory and keep it there: the clone's `origin` points at that file. Clone it, check the commit
   out and enter the checkout; every later command runs there, at the repository root. The last
   line must print `<MAIN_COMMIT>` as the operator's message gives it: a git commit id fixes the
   content of every file, so this is the integrity check of the bundle.

   ```bash
   git clone --no-checkout ~/fp065-<SHORT>.bundle flashpoint && cd flashpoint && git checkout --detach <MAIN_COMMIT> && git rev-parse HEAD
   ```

   A later commit comes as a new bundle: section 6, step 1. Only if the operator chose GitHub
   access instead (above), clone signed in to GitHub for git (HTTPS with a credential helper, or
   the SSH URL `git@github.com:kamenev72/flashpoint.git`):

   ```bash
   git clone https://github.com/kamenev72/flashpoint.git flashpoint && cd flashpoint
   ```

4. **Section 6, steps 1 to 7,** in full: the commit, the versions, `npm ci`, the SDK build, the
   smoke test, the two unset variables, the player's own `.local/battle-state/devnet`.

5. **The key,** the player's part of "Keys" (not the program key, not the move of old keys, not
   `rpc.env`). The directory, then its mode; the line must start with `drwx------`:

   ```bash
   mkdir -p -m 700 ~/.local/keys
   ```

   ```bash
   chmod 700 ~/.local/keys && ls -ld ~/.local/keys
   ```

   The key, made with `--silent` so no seed phrase is printed, then its address. That address
   (`<PLAYER_ADDRESS>`) is all the player sends the operator. In the player's commands,
   `--keypair` is `~/.local/keys/battle-player.json`:

   ```bash
   solana-keygen new --silent --no-bip39-passphrase --outfile ~/.local/keys/battle-player.json
   ```

   ```bash
   solana-keygen pubkey ~/.local/keys/battle-player.json
   ```

6. **Devnet SOL,** about 0.01 (section 3): the operator transfers it to `<PLAYER_ADDRESS>`, or the
   player takes it from the faucet (https://faucet.solana.com, or this request):

   ```bash
   solana airdrop <SOL> <PLAYER_ADDRESS> --url https://api.devnet.solana.com --keypair ~/.local/keys/battle-player.json
   ```

7. **The RPC.** Without `BATTLE_DEVNET_RPC_URL` the player's commands use the public devnet RPC
   (their JSON lines say `"rpc":"public"`). On it, run one CLI process per IP at a time: all the
   player's picks chained in one line (step 8), and no second wallet and no other player's command
   on the same IP (one home or office network is one IP) meanwhile. In battle 1, three processes
   on one IP were already throttled (section 7; n = 1). For the paired rounds (1 and 2, 4 and 5),
   a devnet RPC of the player's own is better: the same `BATTLE_DEVNET_RPC_URL` and `rpc.env` as
   in section 7, "The operator's own devnet RPC", from the player's own provider account with
   their own API key. That URL is the player's secret, kept as "Keys" says for `rpc.env`: on their
   machine, never sent to anyone, never in a shell that starts an agent session. Section 7's steps
   start with the directory, which a fresh machine lacks; the line must start with `drwx------`:

   ```bash
   mkdir -p -m 700 ~/.local/devnet && chmod 700 ~/.local/devnet && ls -ld ~/.local/devnet
   ```

   With the file in place, the per-terminal check of section 7 must print `env`.

8. **Join** once the operator confirms the player's token account and the tokens minted into it,
   and before the join deadline: `join` above, with `<TICKETS>` at most the minted amount divided
   by the entry amount (both in base units: 1 token = 1000000), or later `top-up` for more tickets.
   More tickets than the tokens cover are refused (`join code 1`, section 11) and sign nothing.

   **Pick** every round in ONE shell line, in round order, joined with `;`, started after `join`
   printed its line and within the last 5 minutes before the kickoff (the join deadline). The
   rounds of `fp065-localhost`, from its births file (`k`, `kind`, `outcomes`) and the keeper's plan
   (times in seconds after the kickoff, plus the keeper's lateness; Home and Away are its teams):

   | Round | Opens | Pickable | `--outcome` |
   |---|---|---|---|
   | 0 | 0 | about 30 s | next goal: 1 Home, 2 Away, 3 none before the whistle |
   | 1 | 50 | about 12 s: a penalty at 62 closes rounds 1 and 2 | next goal: 1, 2 or 3 |
   | 2 | 50 | about 12 s, with round 1 | equaliser by Away: 1 yes, 2 no |
   | 3 | 80 | no: its window ended with the penalty at 62, before it opened; the keeper closes it right after the open and never announces it | leave it out |
   | 4 | 162 | about 30 s | next goal: 1, 2 or 3 |
   | 5 | 162 | about 30 s, with round 4 | equaliser by Away: 1 yes, 2 no |
   | 6 | 212 | about 30 s | next goal: 1, 2 or 3 |

   `<PICK_FLAGS>` are those of the `pick` command above without `--round`, `--outcome` and
   `--progress`, with `--keypair ~/.local/keys/battle-player.json`. Leave out any round the player
   does not pick (it counts as the majority's pick):

   ```bash
   node tools/battle/battle.mjs pick <PICK_FLAGS> --round 0 --outcome <OUTCOME_0> --max-wall-s 900 --progress; node tools/battle/battle.mjs pick <PICK_FLAGS> --round 1 --outcome <OUTCOME_1> --max-wall-s 900 --progress; node tools/battle/battle.mjs pick <PICK_FLAGS> --round 2 --outcome <OUTCOME_2> --max-wall-s 900 --progress; node tools/battle/battle.mjs pick <PICK_FLAGS> --round 4 --outcome <OUTCOME_4> --max-wall-s 900 --progress; node tools/battle/battle.mjs pick <PICK_FLAGS> --round 5 --outcome <OUTCOME_5> --max-wall-s 900 --progress; node tools/battle/battle.mjs pick <PICK_FLAGS> --round 6 --outcome <OUTCOME_6> --max-wall-s 900 --progress
   ```

   Each pick waits until its round opens (signing nothing meanwhile), sends at once, and the next
   one starts when it has printed its line: one CLI process at a time, as the public RPC needs. A
   pick whose round is already over is refused at once (6021 or 6020, nothing signed) and the line
   goes on; that may happen to the second pick of rounds 1 and 2, which share about 12 s.

   `--max-wall-s 900`: each pick's wall bound counts from its own start. The first one starts at
   most 300 s before the kickoff and the last round opens 212 s after it, so no pick waits more than
   about 512 s plus the keeper's lateness (battle 1, public RPC: at most 101 s; battle 2, the
   operator's RPC: 6 s); 900 leaves 388 s for that. A later pick starts only when the one before it
   has ended, so it waits less. A pick that reached its bound while waiting stops (`stopped`,
   nothing signed) and the next one starts. Ctrl-C stops the pick that runs (it prints its line) and
   the line goes on with the next one: press it once per pick left to end the line. For another
   journal the operator relays its round list (the same columns, which the executor derives from its
   births file and plan as here), and nothing else: the line waits for each round by itself, without
   the `opened` cue.

9. **Keep the machine awake** while the picks wait and run: on power, lid open. On macOS, in a
   terminal of its own, this keeps the machine from idle sleep until Ctrl-C, pressed after the last
   pick has printed its JSON line:

   ```bash
   caffeinate -i
   ```

   On Linux, where `systemd-inhibit` exists (most desktops with systemd), the same:

   ```bash
   systemd-inhibit --what=idle:sleep --why='battle picks' sleep infinity
   ```

   Without it, turn automatic suspend off in the power settings for the match.

10. **Claim or refund.** The operator tells the player how `run` ended: `done`, then `claim`;
    `cancelled`, then `refund` (above). The wrong one signs nothing: `claim` refused `not final`
    after a cancel means `refund`, and `refund` refused `not cancelled` after `done` means `claim`.

11. **Paste back** to the operator only the JSON line each command prints at its end (on stdout; it
    starts with `{"schema":`). It holds no key, no path and no RPC URL. Never a key file, its
    bytes, a seed phrase or the player's own RPC URL.

Each run records the CLI's JSON lines and the on-chain result: rounds, survivors, payouts, fees,
and a CU census from the runs' receipts, checked against `programs/battle/src/cu.rs`. The report
labels its evidence: REALIZED for devnet transactions, SIMULATED for the journals' match events.

Before real money, the plan's open items still apply (FP-069 decisions, 2026-11-19):

- windows closed from feed signals;
- hidden picks;
- one account per person.

## 9a. Battle 3: the demo battle on `eng-arg`

The battle for the submission video (master plan: a trial on 2026-12-01 after 13:30Z, battle 3 on
2026-12-03, 2026-12-04 in reserve). One command, `tools/battle/demo-eng-arg.sh`, runs all of
section 9 for it on the operator's Mac, with the operator's four player wallets and fixed picks:
`check`, `create`, `run`, the joins and a top-up, two lanes of picks, the claims and
`withdraw-fee`, through the same CLI, at most three CLI processes at once (section 7). The operator
starts it, so the operator's keys sign every transaction; the executor signs nothing. It never
prints a key, a key path or an RPC URL, and saves every JSON line and progress event in
`~/dev/flashpoint-wt/flashpoint-wt-archives/FP-065/battle-<BATTLE_ID>/` (mode 700), next to a
`MANIFEST.md` it writes once (`Keep until: 2027-01-31`: `scripts/plan sweep` removes the entry
after that date). On a checkout without that folder beside it, `.local/tmp/battle-demo/<BATTLE_ID>/`.

**The match** (master plan question 10; this is the recommended answer, the operator decides):
`clients/ts/src/battle/journal/journals/eng-arg.json` and its births file `eng-arg.births.json`,
the public reconstruction of England against Argentina (2026) with real team names, goals at 55'
(England), 85' and 90+3' (Argentina), minute precision. Its match events are a public
reconstruction, not a live feed; its transactions are realized on devnet. The keeper's plan
compresses the match: rounds open at the kickoff (the join deadline) plus 0, 360, 450, 450, 630,
720 and 720 s, full time comes at 810 s, every gap between a round's open and its answer is at
least 90 s, so the keeper may open up to 20 s late before a round is voided (battle 2, own RPC:
at most 6 s). A battle takes the join phase (600 s by default) plus about 14 minutes.

**Rules hash:** the sha256 of `docs/submission/RULES.md` at the commit the CLI runs; the script
computes it and prints it in its first line (`RULES_HASH` overrides it). FP-061 froze the rules
text in `main` 377d1be until 2026-12-15 (its Decisions, 2026-11-30), so every later commit gives
`8aa71aa30138efb8baae3ffe9b1873bc0d1728b79a8a41470aac90b6f5236eed`, the hash that ties battle 3
(and the trial) to the public text; anyone can recompute it with
`git show 377d1be:docs/submission/RULES.md | shasum -a 256`. A first line with another hash means
the clone is not at `<MAIN_COMMIT>`: stop and check section 6, step 1.

**The choreography** (`tools/battle/demo-eng-arg.sh devnet --plan` prints it, with no key and no
network). England is outcome 1, Argentina 2; a "next goal" round has 3 for none, an "equalise"
round 1 yes and 2 no; "skip" takes the majority's pick:

| Round | Opens | Question | Answer | P1 (9 tickets) | P2 (2) | P3 (1) | P4 (1) |
|---|---|---|---|---|---|---|---|
| 0 | 0 s | first-half goal | 3 none | 3 | skip | 1 (out) | skip |
| 1 | 360 s | next goal | 1 (55') | 2 (out) | 1 (bonus) | | 1 (bonus) |
| 2 | 450 s | next goal | 2 (85') | | 2 | | 1 (bonus life lost) |
| 3 | 450 s | Argentina equalise | 1 yes | | 1 | | skip |
| 4 | 630 s | next goal | 2 (90+3') | | 2 | | 2 |
| 5 | 720 s | next goal | 3 none | | 3 | | skip |
| 6 | 720 s | England equalise | 2 no | | skip | | 2 |

P1 joins with 7 tickets and tops up to 9; P2 joins with 2, P3 and P4 with 1: 13 tickets. Round 1
is the bonus: England has 3 of the 12 tickets that picked, fewer than a third, so P2 and P4 get a
second life (rule s1_h2: only a round opened in the second half), and P1, wrong with one life, is
out. In round 2 P4 is wrong and keeps playing on the bonus life. The expected result, from a
per-player model of the rules (the localhost dry run checks it on a validator): survivors P2 and
P4; seven counted rounds at 2% take the pot from 13 to 11.285634 tokens (fees 1.714366); the prize
is 3.761878 per ticket: P2 claims 7.523756, P4 3.761878; P1 and P3 have nothing to claim
(`claim code 6024`, nothing signed). With P1 at 7 tickets (a top-up that failed) round 1 still
gives the bonus (3 of 10).

Two lanes of picks run at once next to the keeper's `run`; a wallet stays in one lane, because its
state lock admits one command at a time: lane A is P1 round 0, P4 round 1, P1 round 1, P4 rounds 2,
4 and 6; lane B is P3 round 0, P2 rounds 1 to 5. Each pick starts before its round opens and sends
at once (section 9). Two windows hold a pick sent after another one in the same lane: round 1
needs three picks, so lane A sends P4's and then P1's; rounds 2 and 3 open together, so lane B
sends P2's round 2 and then its round 3. If such a second pick lands too late (`code 6021`), the
story changes and the battle stays valid: without P1's round 1 pick P1 takes the majority's pick
(England), nobody gets the bonus, and P4 is out in round 2; without P2's round 3 pick round 3 has no
pick and does not count (six counted rounds, other numbers). The trial measures these margins; the
localhost dry run (plan Log, 2026-11-30) landed every pick within 1 s of its open.

**Before the trial,** in a plain terminal window that no agent uses or reads (Keys), in the CLI
clone `~/dev/flashpoint-wt/battle-cli`:

1. Move the clone to the commit the executor names (`<MAIN_COMMIT>`, all 40 characters; it holds
   step 4d-10's fallback RPC and this script): section 6, steps 1 to 5. Then this must print one
   line with `"outcome":"ok"` and `"births":7`:

   ```bash
   node tools/battle/battle.mjs check --journal clients/ts/src/battle/journal/journals/eng-arg.json --births clients/ts/src/battle/journal/journals/eng-arg.births.json
   ```

2. Both RPCs: source the file (`set +xv; . ~/.local/devnet/rpc.env`), the terminal check of
   section 7 (`env`), and its key check: both lines must say `devnet ok`.

3. SOL, read-only through the public RPC (no key is loaded; each line prints the key's name and
   its balance in lamports). The keeper needs about 0.044 SOL per battle (section 3: the Battle
   account's rent stays locked), so at least 150000000 (0.15 SOL) for the trial, battle 3 and its
   reserve run; each player and the admin at least 10000000 (0.01 SOL). Fund short ones as section 3
   says:

   ```bash
   for k in keeper admin player-1 player-2 player-3 player-4; do a=$(solana-keygen pubkey ~/.local/keys/battle-$k.json); printf '%s ' "$k"; curl -q -s https://api.devnet.solana.com -H 'content-type: application/json' -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getBalance\",\"params\":[\"$a\"]}" | grep -o '"value":[0-9]*'; done
   ```

4. Tokens, read-only the same way (each line: the player and its token balance on the mint). One
   battle takes 9, 2, 1 and 1 tokens from players 1 to 4. P2 and P4 get theirs back with the prize
   only when the story runs as planned, so count on nothing back: for the trial, battle 3 and its
   reserve run, players 1 to 4 need at least 27, 6, 3 and 3 tokens, minted before the trial. Check
   again before battle 3:

   ```bash
   for n in 1 2 3 4; do a=$(solana-keygen pubkey ~/.local/keys/battle-player-$n.json); printf 'player-%s ' "$n"; curl -q -s https://api.devnet.solana.com -H 'content-type: application/json' -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"getTokenAccountsByOwner\",\"params\":[\"$a\",{\"mint\":\"G7F4b9C8ec4YNU1R821nmChG6HqBUEjBgQwRhSJga3WK\"},{\"encoding\":\"jsonParsed\"}]}" | grep -o '"uiAmountString":"[0-9.]*"'; done
   ```

   Mint the shortfall (admin; whole tokens; the player's token account exists since the first
   battles), for example 27 tokens to player 1:

   ```bash
   spl-token mint G7F4b9C8ec4YNU1R821nmChG6HqBUEjBgQwRhSJga3WK 27 --recipient-owner $(solana-keygen pubkey ~/.local/keys/battle-player-1.json) --url https://api.devnet.solana.com --mint-authority ~/.local/keys/battle-admin.json --fee-payer ~/.local/keys/battle-admin.json
   ```

5. The battle id is new for each battle (an id names one Battle account forever): the trial
   `20261201`, battle 3 `20261203`, a rerun of battle 3 `20261204`.

**Run** (keeper and players: the operator), in the same terminal, the Mac on power with the lid
open. The addresses are the deployment's (section "Deployment" of `reports/battle/devnet-runs.md`);
the script finds the keeper's address with `solana-keygen pubkey`:

```bash
export BATTLE_ID=20261201 MINT=G7F4b9C8ec4YNU1R821nmChG6HqBUEjBgQwRhSJga3WK UPGRADE_AUTHORITY=ogCqi29U9824mjoQ2waA3AEwCkf3eQsaFigySwUsmMq KEEPER_KEY=$HOME/.local/keys/battle-keeper.json ADMIN_KEY=$HOME/.local/keys/battle-admin.json P1_KEY=$HOME/.local/keys/battle-player-1.json P2_KEY=$HOME/.local/keys/battle-player-2.json P3_KEY=$HOME/.local/keys/battle-player-3.json P4_KEY=$HOME/.local/keys/battle-player-4.json
```

```bash
caffeinate -i tools/battle/demo-eng-arg.sh devnet
```

With `--no-fallback` after `devnet` the run leaves the fallback RPC out (master plan question 14).
The script refuses to start without `BATTLE_DEVNET_RPC_URL` (the public RPC allows one CLI process
per IP; this runs three). Its first lines name the battle id, the fallback (`on` or `off`), the
rules hash and the log folder; then `create` with the battle account (what the FP-066 viewer and
the facts sheet of FP-061 need); then the keeper's `rpc` event (`"rpc":"env"`) and, with the
fallback on, one `rpc_check` per RPC, which must say `"ok":true` (else stop with Ctrl-C and run the
key check of section 7; with `--no-fallback` there are none); then each join, the lanes' start,
each transaction the keeper sends (with its lateness), each round it opens, each pick's outcome,
the claims and the fee.

**When something goes wrong.** A keeper `run` that refused or died without a line (RPC trouble)
is started again, up to five times; one that stopped on a signal is not. If the keeper ends
without `done` or `cancelled`, the script stops the pick lanes and says so. A join, top-up, claim
or pick that failed on RPC trouble, or left a packet in flight, is rerun (a pick once); a refusal
by the program or the chain state is final. Ctrl-C stops every command (each prints its JSON line). The same command
with the same `BATTLE_ID` continues: it keeps the join deadline once a `create` was sent with it
(`join_deadline` in the log folder) and every CLI command is safe to rerun (section 7). A battle
whose kickoff passed with fewer than two wallets is cancelled by `run`, and the script then runs
the refunds. A pick refused `6021` (window closed) or `6024` (player out) signed nothing or failed
on chain as section 9 says; the battle goes on.

**After the battle,** the executor reads only the log folder of that battle (never
`~/.local/devnet`, which holds `rpc.env`): its JSON lines hold no key, no key path and no URL, and
signatures stay out of Git. The report appends aggregates to `reports/battle/devnet-runs.md`.

## 10. The admin and escape commands

### `set-config` (admin)

It hands the admin and the keeper over. It always sets all three Config fields: admin, keeper,
and treasury = the new admin's associated token account on the mint (it must exist first). To keep
a value, pass the current one. `--keypair` is the current admin. When the new admin is another key,
`--new-admin-keypair` co-signs; when it is the same key, leave that flag out.

A new keeper only:

```bash
node tools/battle/battle.mjs set-config --cluster devnet --upgrade-authority <UPGRADE_AUTHORITY_ADDRESS> \
  --keypair ~/.local/keys/battle-admin.json --mint <MINT_ADDRESS> --state .local/battle-state/devnet \
  --new-admin <ADMIN_ADDRESS> --new-keeper <NEW_KEEPER_ADDRESS>
```

A new admin: first its treasury, then the hand-over, which the new admin's key co-signs:

```bash
spl-token create-account <MINT_ADDRESS> --url https://api.devnet.solana.com --owner <NEW_ADMIN_ADDRESS> --fee-payer ~/.local/keys/battle-admin.json
```

```bash
node tools/battle/battle.mjs set-config --cluster devnet --upgrade-authority <UPGRADE_AUTHORITY_ADDRESS> \
  --keypair ~/.local/keys/battle-admin.json --mint <MINT_ADDRESS> --state .local/battle-state/devnet \
  --new-admin <NEW_ADMIN_ADDRESS> --new-admin-keypair ~/.local/keys/<NEW_ADMIN_FILE> --new-keeper <KEEPER_ADDRESS>
```

**Outcomes.** `set`, or `already` when Config holds these values already (a rerun of the same
command after a landed hand-over says `already`). While an earlier set-config of this state file
with other values can still land, a rerun is refused (`state`, `another set-config in flight with
other arguments`) even when Config already shows its own values: that packet would overwrite them.
Rerun the earlier command, or wait one to two minutes until it expires. The JSON line carries `config`, `admin`,
`keeper` and `treasury`. A→B→A works from one state file: each landed hand-over is the next
generation.

**Refusals.** `battle refused: keypair: new admin key`: `--new-admin-keypair` given for the payer's
own address, missing for another address, or not that address's key. `chain`, `not the admin`: the `--keypair`
key is not the Config admin now. `chain`, `treasury`: the new admin's associated token account is
missing, frozen, or of another mint. `chain`, `new admin is the upgrade authority`: the admin and
the upgrade authority stay separate keys (operator, 2026-11-19). `chain`, `keeper is the upgrade
authority`: nor is the keeper the upgrade authority (its key lives where `run` runs). `chain`, `config account`: no
Config. `state`, `another set-config in flight with other arguments`: see reruns, section 7.

Change the keeper between battles, not during one: from then on the old keeper's packets are
refused (`NotKeeper`), `create` and `run` need the new keeper's key, and every `--keeper` names the
new address (else `admission`, `keeper`).

### `cancel` (keeper, or anyone after the timeout)

A cancel refunds every entry in full: fees accrued so far go back into the pot. The keeper cancels
before full time with a match reason: `match-cancelled` (the match did not take place) or
`match-abandoned` (it stopped midway):

```bash
node tools/battle/battle.mjs cancel --cluster devnet --upgrade-authority <UPGRADE_AUTHORITY_ADDRESS> \
  --keypair ~/.local/keys/battle-keeper.json --mint <MINT_ADDRESS> --state .local/battle-state/devnet \
  --battle-id <BATTLE_ID> --keeper <KEEPER_ADDRESS> --reason match-cancelled
```

Any other funded key cancels with `timeout`, once the battle timed out: 3 hours after the join
deadline for a battle that never started, 7 days after the start for a live one. `--keeper` still
names the Config keeper:

```bash
node tools/battle/battle.mjs cancel --cluster devnet --upgrade-authority <UPGRADE_AUTHORITY_ADDRESS> \
  --keypair ~/.local/keys/battle-player-<N>.json --mint <MINT_ADDRESS> --state .local/battle-state/devnet \
  --battle-id <BATTLE_ID> --keeper <KEEPER_ADDRESS> --reason timeout
```

**Outcomes.** `cancelled` with `cancel_reason` (1 match cancelled, 2 match abandoned, 4 timeout),
or `already` when the battle was cancelled before, by anyone (`cancel_reason` 3: too few players at
the start). The cancel has its own state file (`cancel-…`), so a running `run` does not block it.
That `run` then stops with `cancelled` and exit 0; its packets in flight fail on chain and cost
fees only. After a cancel, every player runs `refund` (section 9).

**Refusals.** `battle refused: arguments`: the keeper's key with `timeout`, or another key with a
match reason. `chain`, `not timed out: <SECONDS> s left`: too early for `timeout`. `chain`, `past
full time`: the match ended; it cannot be cancelled, and claims follow. `chain`, `battle account`:
no battle at `<BATTLE_ID>` (30 s of reads saw none). `chain`, `not the keeper`: the Config keeper
changed since `--keeper` (a match reason needs the current keeper's key). `chain`, `the keeper
cancels with a match reason`: the `timeout` key is the Config keeper now. `chain`, `config
account`: no Config.

### `withdraw-fee` (admin)

After `run` printed `done` (the battle is final), it sends the battle's fees and dust from its vault
to the treasury, once:

```bash
node tools/battle/battle.mjs withdraw-fee --cluster devnet --upgrade-authority <UPGRADE_AUTHORITY_ADDRESS> \
  --keypair ~/.local/keys/battle-admin.json --mint <MINT_ADDRESS> --state .local/battle-state/devnet \
  --battle-id <BATTLE_ID>
```

**Outcomes.** `withdrawn` with `amount` (base units; 0 moves nothing) and `treasury`, or `already`
when the fees were withdrawn before (a rerun says `already`, with any key).

**Refusals.** `chain`, `not final`: the match is not finalized yet (wait for `run`).
`chain`, `cancelled: no fee`: a cancelled battle keeps no fee. `chain`, `not the admin`: the
`--keypair` key is not the Config admin. `chain`, `treasury`: the treasury is missing or frozen.
`chain`, `vault`: the vault is not the battle's (report it).

## 11. When a command refuses

**Early, on stderr** (before any network call; nothing signed, nothing written):

| Line | Cause | What to do |
|---|---|---|
| `battle refused: arguments` | an unknown, repeated, missing or malformed flag; `--cluster` with `--rpc` or `--genesis`; no `--upgrade-authority` on devnet; cancel's key and reason do not match | fix the command |
| `battle refused: sdk` | `clients/ts/dist` is not built | section 6, step 4 |
| `battle refused: keypair: <detail>` | `key file`: a key file is missing, a symlink, a directory or over 1 KiB; `key shape`: not a 64-byte JSON array; `pair`: its public half is not its private key's; `duplicate`: the same key twice (admin and co-signer); `admin`, `upgrade authority`, `upgrade authority key`, `new admin key`: a flag does not match a key (init-config, set-config); `keeper is the upgrade authority`: init-config's `--keeper` is the co-signer's address; `co-signer`: a co-signer key on a command that takes none | compare `solana-keygen pubkey` with the flags |
| `battle refused: error: lossless JSON` | this Node has no `JSON.rawJSON` | section 6, step 2 |
| `battle refused: rpc: devnet rpc url` | `BATTLE_DEVNET_RPC_URL` is set, not empty, and refused as it stands (nothing is trimmed; `httpsEndpoint` in `clients/ts/examples/direct.ts`): a character outside printable ASCII, or a space (a typographic quote, a tab, a CR from CRLF line ends, a non-breaking space); a `#` anywhere; over 2048 characters; not a URL (straight quotes kept inside the value too); not `https:`; a user or password; a host that is not a dotted DNS name (an IP address, a name with no dot such as `localhost`, a label that starts or ends with `-`, a `_`, a label over 63 characters, a host over 253, a last label that starts with a digit, a trailing dot); a host ending in `.localhost` | check the file by count only (below); fix its line with an editor (never print it), source it in this shell (`set +xv; . ~/.local/devnet/rpc.env`, Keys), rerun; or `unset BATTLE_DEVNET_RPC_URL` for the public RPC, then one CLI process per IP (section 7) |
| `battle refused: rpc: devnet fallback rpc url` | `BATTLE_DEVNET_RPC_FALLBACK_URL` is set, not empty, and refused as it stands: every cause of the row above | as the row above, for this variable's line; or `unset BATTLE_DEVNET_RPC_FALLBACK_URL` to run without a fallback |
| `battle refused: journal` / `births` / `plan` | the journal or births file is unreadable, invalid, or the births file is not the journal's | use the pair the executor names; rerun `check` |
| `battle refused: genesis` | `--rpc` with the devnet or mainnet-beta genesis | use `--cluster devnet` |
| `battle refused: state: <detail>` | the state directory or its lock | section 12 |

**Checking `rpc.env` without printing it.** Each line prints a count, never a line of the file.
The first counts lines with a byte outside printable ASCII (a tab, a CR, a typographic quote; the
space after `export` passes) and must print 0:

```bash
LC_ALL=C grep -c '[^ -~]' ~/.local/devnet/rpc.env
```

The second counts lines exactly in the form of section 7: `export`, the name, `=`, then `https://`
and the rest in straight single quotes, with no space, `#` or quote inside. It must print 1:

```bash
LC_ALL=C grep -c "^export BATTLE_DEVNET_RPC_URL='https://[^ #']*'\$" ~/.local/devnet/rpc.env
```

With a fallback RPC (section 7), the same for its line; it must print 1 as well:

```bash
LC_ALL=C grep -c "^export BATTLE_DEVNET_RPC_FALLBACK_URL='https://[^ #']*'\$" ~/.local/devnet/rpc.env
```

Both right and still refused: look at the rest in the editor: the host (an IP address, no dot,
`localhost` or a name ending in `.localhost`, a `_`, a label that starts or ends with `-`, a label
over 63 characters, a host over 253, a last label that starts with a digit, a trailing dot), a
user or password before it, or a value over 2048 characters.

**In the JSON line** (`"outcome":"refused"`; `refusal.category`, `refusal.detail`):

| Category | Cause | What to do |
|---|---|---|
| `rpc` | devnet kept failing (rate limits, an outage) through every retry. With `"rpc":"env"` (detail `genesis` at the start: its first call never succeeded) it is most likely the operator's RPC itself: a wrong or revoked API key (the provider refuses every call), a host name with a typo or no network to it, or the provider's own limit. With `"rpc_fallback":true`: neither RPC served the same calls (each one's key, host, IP list and limit, as above; `"rpc_fallback_ok":false`: the fallback never answered) | `"public"`: wait, make sure at most one CLI process runs on this IP (section 7: battle 1 throttled three), rerun; a devnet RPC of one's own avoids it (section 9, "External player", step 7). `"env"`: check the key in the provider's dashboard and the URL in `~/.local/devnet/rpc.env` (with an editor, never printed), source it (`set +xv` first, Keys), rerun; or `unset BATTLE_DEVNET_RPC_URL` for the public RPC (slower: rounds may come late), then one CLI process per IP (section 7). With a fallback: the same for `BATTLE_DEVNET_RPC_FALLBACK_URL`. The key check of section 7 and its `FAIL` code check name the cause per variable |
| `genesis` | the endpoint answered another cluster's genesis. With `"rpc":"env"`: the URL is not a devnet one (a mainnet or testnet URL of the provider). With `"rpc_fallback":true` the detail names which: `primary rpc` (`BATTLE_DEVNET_RPC_URL`, or the public RPC when that is unset) or `fallback rpc` (`BATTLE_DEVNET_RPC_FALLBACK_URL`) | `"env"`, `primary rpc` or `fallback rpc`: put the provider's devnet URL in that line of `~/.local/devnet/rpc.env`, source it (`set +xv` first, Keys), rerun. At the start of a command nothing was signed; a `fallback rpc` refusal partway through (the fallback did not answer at the start, then answered another genesis when it was first needed) may leave packets in flight: rerun with the same state directory, which resends or reconciles them. `"public"` (detail empty, or `primary rpc` with only a fallback set): stop and report |
| `admission` | the program, Config, mint or keeper is not what the command expects (table below) | as below; nothing was signed |
| `chain` | the chain state refuses this command (per command, sections 8–10; `run`: the battle is bound to another journal) | as the detail says |
| `program-refused` | the program refused the simulation (nothing signed), or a packet failed on chain (signed, fee paid: in `signatures` with state `failed`) and the next simulation refused, or three failed; the detail names the operation and the program's error code | a `pick-<ROUND>` code: the table in section 9 (6016 NotLive, 6020 RoundNotOpen, 6021 WindowClosed, 6023 InvalidOutcome, 6024 PlayerOut); any other: look the code up in `idl/battle.json` (`errors`, from 6000); `code 1` (`create code 1`, `init code 1`, `join code 1`): the System program, the payer has too little SOL for a new account's rent: fund the payer (section 3), rerun. `join code 1` can also be, and `topup-<TO> code 1` is, the token program (InsufficientFunds, `Custom(1)`): the player's token account holds less than the new tickets cost (the entry amount each): join with fewer tickets, or ask the operator for more tokens (section 5), rerun |
| `funds` | the payer has too little SOL, or does not exist | fund it (section 3), rerun |
| `state` | the state file, its lock, or an attempt in flight with other arguments | section 12; reruns, section 7 |
| `stalled` | the chain shows no effect after many tries | report the JSON line |
| `error` | an unexpected error | report the JSON line |

`"outcome":"stopped"` is no refusal: a signal or the wall bound. Every command but `run` says
`in_flight`, even when it stopped before it opened its state: rerun it if `in_flight` is true (its
signed packet can still land; the rerun resends it). A `stopped` line without `in_flight` (`run`,
or a state file it cannot read) is always rerun.

**Admission details:**

| Detail | Cause | What to do |
|---|---|---|
| `program account`, `program owner`, `program executable`, `program data address` | no deployed upgradeable program at the address (yet) | check the deploy (section 4) |
| `program data missing` | no ProgramData account (the program was closed, or the deploy is not in the node's confirmed bank yet) | check `solana program show`; rerun |
| `program data owner`, `program data variant`, `program data size`, `program data slot` | ProgramData malformed, over 1,048,576 bytes, or newer than the node's bank | check `solana program show`; rerun |
| `elf magic`, `elf hash`, `program data tail` | the deployed bytes are not this commit's pinned ELF (another build, an upgrade, a CLI of another commit) | stop: do not init or play; report |
| `upgrade authority` | ProgramData's authority is not `--upgrade-authority` | pass the current authority, or `none` if final |
| `genesis hash` | another cluster | stop and report |
| `config account`, `config owner`, `config bytes`, `config bump` | no Config of this program | run `init-config` (section 8) |
| `keeper` | Config's keeper is not `--keeper` (create and run: not the `--keypair` key) | use the Config keeper |
| `config mint` | Config's mint is not `--mint` | use the Config's mint |
| `mint account`, `mint owner`, `mint bytes`, `mint` | no account at `--mint` (a typo), or not an initialized classic SPL mint with 6 decimals | fix `--mint` |
| `mint authority`, `freeze authority`, `treasury`, `another config` | init-config only | section 8 |
| any other detail, or none | an unexpected admission failure | report the JSON line |

## 12. When the CLI says `battle refused: state: <detail>`

The state directory or its lock refused the command, and nothing changed. A lock file
`<ROLE>-<SUBJECT>-<SIGNER>.json.lock` sits next to each state file while a CLI uses it. It holds
`<PID> <NONCE> <BOOT_ID>/<PID_NAMESPACE>` (`none/none` on macOS). It is no key; to see the locks and
their holders:

```bash
ls -l .local/battle-state/devnet/*.lock
```

```bash
cat .local/battle-state/devnet/<ROLE>-<SUBJECT>-<SIGNER>.json.lock
```

```bash
ps -p <PID> -o pid=,user=,command=
```

```bash
ps ax -o pid=,user=,command= | grep '[b]attle\.mjs'
```

**Never remove a lock whose holder is a running `battle.mjs`,** and never remove or edit the
`.json` state file: it holds the packets in flight. The CLI itself takes a stale lock over: one
whose process is gone, one of another boot, one with a malformed line (a pid above 2^31 − 1
included). The details:

| Detail | Cause | Safe action |
|---|---|---|
| `held by a live process` | the pid in the lock runs, in this boot and pid namespace: another CLI for this role, subject and signer | let it finish, or stop it (Ctrl-C in its terminal, or `kill -TERM <PID>`), then rerun. Only if `ps` shows the pid is not `battle.mjs` (a reused pid) may you remove this one lock |
| `holder not signalable` | the pid runs as another user (EPERM): a CLI started with `sudo` or from another account, or a reused pid | stop that CLI as its user; if `ps` shows no `battle.mjs` at that pid, remove the lock |
| `holder unknown` | checking the pid failed in another way | as for `held by a live process` |
| `unknown boot` | the lock was written where `/proc` has no boot id (macOS, a sandbox) and is read where it has one, or the other way round: the same state directory used from two systems | use one state directory per machine; on the machine that wrote the lock, check for a running CLI; if none, remove the lock |
| `another pid namespace` | the same boot, another pid namespace (a container or a sandbox) | check for a running CLI inside that namespace; if none, remove the lock |
| `taken over meanwhile` | another process took the stale lock at the same moment, or the lock vanished while being read and another process took it first (no verdict on any holder) | rerun; if it then says `held by a live process`, another CLI runs |
| `lock unreadable` | the lock is not a plain readable file of at most 256 bytes (a symlink, a directory, no permission) | do not remove it: `ls -la` the directory and report, someone else wrote there |
| `lock` | taking the lock failed (the directory is not writable, the disk is full) | fix the directory or the disk, rerun |
| `read` | the state file is not a plain readable file of at most 4 MiB | do not remove it; report |
| `write` (JSON line) | saving the state failed (disk full, permissions) | fix it, rerun: the save comes before any send |
| `lock lost` (JSON line) | another process took the lock over while this one ran; this one stopped before sending what it recorded | make sure one CLI per state file runs, then rerun |
| `state dir` | `--state` is not a directory you own, or others can write to it | `chmod 700` it, or create it (section 6, step 7) |

Other `state` details come only in the JSON line, after the lock is held:
`another battle, signer, cluster or journal` (a state directory of another cluster, or `run` with
another journal: use the right directory and journal), `another … in flight …` (reruns, section
7), and the file's own checks (`json`, `schema`, `record`, …: do not edit the file; report).

## 13. Safety notes

- **The upgrade authority can replace the program.** Keep it off the server between upgrades.
  After any change of authority (a multisig, or final), every command passes the new value
  (`none` once final); claims, refunds and `withdraw-fee` keep working. Change it only after
  `init-config`, which needs it as one usable key.
- **An upgrade stops every command** of this commit (`admission`, `elf hash`) until a CLI with the
  new pin. The CLI checks the program only when a command starts: never upgrade while a `run`
  is going.
- **Never close the program** (`solana program close`) while any battle holds money. Its accounts
  would become unreadable and the vaults stuck.
- **A cancel refunds everyone in full.** The keeper cancels before full time with a match reason;
  anyone cancels a battle that never started 3 hours after its join deadline, and a live one 7
  days after its start (section 10).
- **Lost key file:** nobody else can change the program or Config.
  - A lost keeper key needs `set-config` by the admin (section 10).
  - A lost admin key leaves the fees in the vaults and the keeper as it is.

**Making the program final (operator; irreversible).** Only after `init-config` has landed (it
needs the upgrade authority as one usable key) and when no upgrade will ever be needed. Every flag
explicit, so no default key file and no default cluster is used:

```bash
solana program set-upgrade-authority <PROGRAM_ADDRESS> --final \
  --upgrade-authority ~/.local/keys/battle-upgrade-authority.json \
  --keypair ~/.local/keys/battle-deployer.json \
  --url https://api.devnet.solana.com
```

Then the read-only check, which must print `Authority: none` (`--buffer-authority` with an address
keeps `show` from loading a default key file, as in section 4):

```bash
solana program show <PROGRAM_ADDRESS> --buffer-authority <UPGRADE_AUTHORITY_ADDRESS> --url https://api.devnet.solana.com
```

From then on every command passes `--upgrade-authority none` (the CLI checks only ProgramData's
"no authority" flag; the loader keeps the old address in the bytes after it). Check it at once with
a command that changes nothing, for example a rerun of `withdraw-fee` for a battle already
withdrawn, which must say `already`:

```bash
node tools/battle/battle.mjs withdraw-fee --cluster devnet --upgrade-authority none \
  --keypair ~/.local/keys/battle-admin.json --mint <MINT_ADDRESS> --state .local/battle-state/devnet \
  --battle-id <BATTLE_ID>
```

No multisig is planned. Handing the upgrade authority to one is that multisig's own procedure
(its tooling and checks), not this runbook's; every command then passes the multisig's address as
`--upgrade-authority`.

## Decided

- The mint: a test mint with six decimals, the admin as its mint authority (operator, 2026-11-19,
  «1а»). It is permanent for this program id.
- Separate upgrade-authority and admin keys (operator, 2026-11-19, «2а»).
- The program keypair is on the operator's Mac (`~/.local/keys/`); its address is
  `CjRZ9JiX4wp7MtTFnSdHszFJSV7kZpC1Kyapxp1xpfsk`.
- The runbook's open questions (operator, 2026-11-20, «1а 2б 3а 4а»):
  1. `--max-len` 512,000 for the deploy (1.25 × the ELF; rent about 3.565 SOL). An upgrade with a
     larger ELF extends ProgramData itself.
  2. Every key, the keeper's and the players' too, on the operator's Mac (`~/.local/keys/`,
     outside any checkout) for the first runs. `run` must stay up for the whole match, so the Mac
     must not sleep while it runs; one IP for all: one keeper and two player commands at once
     (section 7).
  3. External wallets for the devnet runs (Done when): other people's keys used through the CLI.
     Browser wallets through the FP-066 screen come once that screen runs on devnet.
  4. The first devnet battle plays the synthetic `tools/battle/journals/fp065-localhost.json` and
     its births file, with `--rules-hash` the sha256 of the label `fp065-localhost-rules-v1`
     (section 9). Its match events are SIMULATED evidence.
- Items 2 and 3 narrowed (executor, 2026-11-21, after the 4d-6 review; the operator may change
  it): an external player's key stays on its owner's machine; the player sets up the CLI there
  (section 6) and signs their own commands (section 9, "External player"). Nobody sends a key
  file, its bytes or a seed phrase, and the operator never asks for one. On the operator's Mac
  only the operator's own keys, among them the keeper's, the admin's and the test players'.
- An own Battle devnet transport in FP-065 code (operator, 2026-11-20, «Yes, own transport»): the
  fixed devnet URL and genesis (`--cluster devnet`), the program admitted by its real key on every
  command (`--upgrade-authority`). FP-059's files do not change.
- The operator's own devnet RPC (operator, 2026-11-20, «Поставь его в env и с его помощью сделай
  чтобы норм работало», after the first devnet battle ran 36 to 101 s late on the public RPC):
  the operator's Helius devnet RPC through `BATTLE_DEVNET_RPC_URL` (section 7). The URL is a
  secret; the genesis pin, the program admission and the pacing stay.
- The fallback devnet RPC (operator, 2026-11-24: OrbitFlare as a second, fallback devnet RPC for
  Battle): `BATTLE_DEVNET_RPC_FALLBACK_URL`, a full URL like the first, a secret (section 7, "The
  fallback RPC"). Executor defaults (the operator may change them): a call the active RPC fails
  goes once to the other, which then stays active until it fails; both RPCs answer the devnet
  genesis before they serve; one pacer per RPC.
- Executor defaults of step 4c (2026-11-20; the operator may change them):
  - `init-config`: the admin pays and becomes the Config admin, named again by a required
    `--admin`; the upgrade authority co-signs; the treasury is the admin's associated token
    account; the mint has the admin as mint authority and no freeze authority.
  - `cancel` has its own state file; `run` reports `cancelled` for any cancel reason.
  - Devnet pacing: 400 ms between requests per process (one pacer per process; per RPC since the
    fallback of 2026-11-24), 10 s per call,
    backoff 1 to 16 s on HTTP 429, 5xx or a call's deadline; the genesis read once per process (per
    RPC with the fallback of 2026-11-24).
    The 4c default for the process cap was at most three CLI processes per IP (every read is
    `getEpochInfo` plus `getMultipleAccounts`: four would pass 40 per method per 10 s). Battle 1
    (2026-11-20, n = 1) corrected it: three processes on one IP were throttled on the public RPC,
    so there the cap is one per IP; three stay for an own RPC (section 7, and the entry below).
  - `--upgrade-authority none` checks only ProgramData's "no authority" flag: the loader leaves the
    old address in the bytes after it.
  - The program key stays: no transcript holds its `solana-keygen` output or seed phrase.
- Executor defaults after the 4d-7 review (2026-11-22; the operator may change them):
  - The code reaches an external player as a git bundle by default (branch `fp065-play`, checked
    with `git bundle verify` by the operator and `git rev-parse HEAD` by the player; section 9,
    "External player"). The reason: the repository is private on a personal GitHub account, where
    a collaborator has no read-only role and can push, `main` included, and the next
    `<MAIN_COMMIT>` runs on the operator's Mac next to the operator's keys. GitHub access is the
    operator's decision alone.
  - One CLI process per IP on the public RPC (battle 1, n = 1: with three processes on one IP the
    keeper was up to 101 s late); three only on an own RPC (section 7).
