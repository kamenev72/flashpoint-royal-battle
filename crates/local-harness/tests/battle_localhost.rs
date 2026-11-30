//! FP-065 step 3b-4: the Battle program and the real CLI (`tools/battle/battle.mjs`) on a local
//! validator. The test starts its own `solana-test-validator` (Agave 3.1.10 on 127.0.0.1, a random
//! port, the loopback adapter) with the `battle_pin` ELF loaded by `--upgradeable-program`
//! (operator decision 2026-11-19 "Own test launcher": `crates/keeper/src/local_run.rs` does not
//! change; the pieces this test needs are copied from it, each naming its source). Setup (SOL,
//! the mint, the admins' and players' token accounts) is real transactions from Rust; every Battle
//! instruction is sent by the CLI, and every CLI chain command admits the program by its real key
//! (`--upgrade-authority U`, FP-065 step 4c): the JSON line of each must carry that deployment.
//!
//! Config first: `init-config` with a wrong expected upgrade authority is refused at admission
//! (no state file), then the admin F creates Config with U co-signing (again → already, another
//! keeper → refused), and a claim pinned to another authority or to `none` is refused. Then three
//! battles. Battle 66 is cancelled for too few players: joins, `run` → cancelled, refunds, a refund
//! again → already. Battle 68 is cancelled by the keeper for a match reason after a timeout cancel
//! by a player is refused, and refunded. Battle 65 runs the `fp065-localhost` journal with four
//! wallets: the keeper's `create` (and again → exists, and again while `run` holds the lock →
//! refused with the lock's detail), joins, a SIGKILLed top-up rerun to an exact target, picks,
//! negative probes with their program codes, a SIGTERM stop of the keeper at halftime and a
//! SIGKILL right after `sent open-4`, each with a restart, then claims. Then the fees
//! (`withdraw-fee`, refused for the keeper and for battle 66), the Config rotations (`set-config`,
//! ending with the admin handed over to F2), and the program made final: a `withdraw-fee` pinned
//! to `none` still reads its battle. The chain is the truth: money, rounds, entries, tokens,
//! Config and conservation are read back, and the CLI's state dir must hold exactly its state
//! files and no lock or temp file at the end. The run ends with one `BATTLE_LOCALHOST_REPORT` line
//! (SIMULATED, n=1, aggregates only).
//!
//! Throwaway keys only: every key is made here at run time, and the CLI gets key file PATHS in a
//! 0700 scratch dir. Nothing under the validator's ledger is read but `validator.log`. Linux only
//! (`battle_pin`, the server's Agave and node paths); elsewhere the cycle test fails on purpose.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

/// Price of one ticket, in base units of the six-decimal mint.
const ENTRY: u64 = 1_000_000;
/// Tokens minted to each player's associated token account.
const FUNDS: u64 = 5 * ENTRY;
/// Players (P0..P3).
const PLAYERS: usize = 4;
/// Tickets of battle 65: P0, P1 and P3 one each, P2 three (one at join, two by its top-up).
const MATCH_TICKETS: u32 = 6;
/// Fees of the counted rounds k0, k4, k5 and k6 in order (2% of the pot before each).
const FEES: [u64; 4] = [120_000, 117_600, 115_248, 112_943];
const FEE_TOTAL: u64 = 465_791;
const POT: u64 = 5_534_209;
/// Surviving tickets: P0's one and P2's three.
const SURVIVOR_TICKETS: u32 = 4;
const PRIZE: u64 = 1_383_552;
const DUST: u64 = 1;
/// The battle the keeper cancels for a match reason: its battle and vault PDAs take the
/// shallowest bump (255 each; `the_cancel_battle_has_the_shallowest_bumps`), so its create costs
/// no more than battles 65 and 66 (critique 19 of the 4c design).
const CANCEL_ID: u64 = 68;

/// The validator argv: the canonical owned-run argv of `local_run.rs` (`original_cli_args` and
/// `configure_validator_args_with_slot_profile`, 8 ticks per slot, `--limit-ledger-size u64::MAX`)
/// with the Battle program in place of the market. The program goes in as an address with its
/// upgrade authority: no program keypair is used.
fn validator_argv(
    port: u16,
    funder: &str,
    config: &Path,
    ledger: &Path,
    elf: &Path,
    authority: &str,
) -> Vec<OsString> {
    let mut argv: Vec<OsString> = Vec::new();
    let mut push = |a: &dyn AsRef<std::ffi::OsStr>| argv.push(a.as_ref().to_owned());
    for a in [
        "--quiet",
        "--reset",
        "--bind-address",
        "127.0.0.1",
        "--rpc-port",
    ] {
        push(&a);
    }
    push(&port.to_string());
    for a in [
        "--faucet-port",
        "0",
        "--gossip-port",
        "0",
        "--ticks-per-slot",
        "8",
        "--mint",
    ] {
        push(&a);
    }
    push(&funder);
    push(&"--url");
    push(&format!("http://127.0.0.1:{port}/"));
    push(&"--config");
    push(&config);
    push(&"--ledger");
    push(&ledger);
    push(&"--upgradeable-program");
    push(&flashpoint_battle::ID.to_string());
    push(&elf);
    push(&authority);
    push(&"--limit-ledger-size");
    push(&u64::MAX.to_string());
    argv
}

/// What every chain command of the CLI names: the loopback RPC, the cluster, the program's
/// expected upgrade authority (so every run admits the program by its real key), the SPL mint
/// (not the validator's `--mint` funder) and the state dir.
struct ChainFlags {
    rpc: String,
    genesis: String,
    upgrade_authority: String,
    mint: String,
    state: PathBuf,
}

/// A player command (`runner/player.ts`).
#[derive(Clone, Copy, Debug)]
enum PlayerOp {
    Join(u32),
    TopUp(u32),
    Pick(u8, u8),
    Claim,
    Refund,
}

impl PlayerOp {
    fn command(self) -> &'static str {
        match self {
            Self::Join(_) => "join",
            Self::TopUp(_) => "top-up",
            Self::Pick(..) => "pick",
            Self::Claim => "claim",
            Self::Refund => "refund",
        }
    }
}

fn os(items: &[&dyn AsRef<std::ffi::OsStr>]) -> Vec<OsString> {
    items.iter().map(|a| a.as_ref().to_owned()).collect()
}

/// The flags every chain command shares, the Config commands' too. `keypair` is absolute: the
/// CLI runs in the repo.
fn endpoint_argv(command: &str, c: &ChainFlags, keypair: &Path) -> Vec<OsString> {
    os(&[
        &command,
        &"--rpc",
        &c.rpc,
        &"--genesis",
        &c.genesis,
        &"--upgrade-authority",
        &c.upgrade_authority,
        &"--mint",
        &c.mint,
        &"--state",
        &c.state,
        &"--keypair",
        &keypair,
    ])
}

/// A command on one battle.
fn chain_argv(command: &str, c: &ChainFlags, keypair: &Path, battle_id: u64) -> Vec<OsString> {
    let mut argv = endpoint_argv(command, c, keypair);
    argv.extend(os(&[&"--battle-id", &battle_id.to_string()]));
    argv
}

/// A negative pin probe: the same command expecting another upgrade authority (an address or
/// `none`). The flag is replaced, not repeated: a repeated flag is refused `arguments`.
fn with_upgrade_authority(mut argv: Vec<OsString>, pin: &str) -> Vec<OsString> {
    let i = argv
        .iter()
        .position(|a| a == "--upgrade-authority")
        .expect("--upgrade-authority");
    argv[i + 1] = pin.into();
    argv
}

/// `init-config` (decision D2): the keypair is the admin, named again by `--admin`, who pays;
/// the upgrade authority's key co-signs. No `--battle-id`.
fn init_config_argv(
    c: &ChainFlags,
    admin_key: &Path,
    admin: &str,
    keeper: &str,
    upgrader_key: &Path,
) -> Vec<OsString> {
    let mut argv = endpoint_argv("init-config", c, admin_key);
    argv.extend(os(&[
        &"--admin",
        &admin,
        &"--keeper",
        &keeper,
        &"--upgrade-authority-keypair",
        &upgrader_key,
    ]));
    argv
}

/// `set-config`: the current admin pays; the new admin's key co-signs iff it is another key.
fn set_config_argv(
    c: &ChainFlags,
    admin_key: &Path,
    new_admin: &str,
    new_keeper: &str,
    new_admin_key: Option<&Path>,
) -> Vec<OsString> {
    let mut argv = endpoint_argv("set-config", c, admin_key);
    argv.extend(os(&[
        &"--new-admin",
        &new_admin,
        &"--new-keeper",
        &new_keeper,
    ]));
    if let Some(key) = new_admin_key {
        argv.extend(os(&[&"--new-admin-keypair", &key]));
    }
    argv
}

/// `cancel`: `--keeper` is the Config keeper; its key cancels for a match reason, any other key
/// only for `timeout`.
fn cancel_argv(
    c: &ChainFlags,
    keypair: &Path,
    battle_id: u64,
    keeper: &str,
    reason: &str,
) -> Vec<OsString> {
    let mut argv = chain_argv("cancel", c, keypair, battle_id);
    argv.extend(os(&[&"--keeper", &keeper, &"--reason", &reason]));
    argv
}

fn check_argv(journal: &Path, births: &Path) -> Vec<OsString> {
    os(&[&"check", &"--journal", &journal, &"--births", &births])
}

/// `create`: the keypair is the keeper (no `--keeper`).
#[allow(clippy::too_many_arguments)]
fn create_argv(
    c: &ChainFlags,
    keypair: &Path,
    battle_id: u64,
    journal: &Path,
    births: &Path,
    min_players: u32,
    join_deadline: i64,
    rules_hash: &str,
) -> Vec<OsString> {
    let mut argv = chain_argv("create", c, keypair, battle_id);
    argv.extend(os(&[
        &"--journal",
        &journal,
        &"--births",
        &births,
        &"--entry-amount",
        &ENTRY.to_string(),
        &"--min-players",
        &min_players.to_string(),
        &"--join-deadline",
        &join_deadline.to_string(),
        &"--rules-hash",
        &rules_hash,
    ]));
    argv
}

/// `run`, bounded at 600 s, with progress events on stderr.
fn run_argv(
    c: &ChainFlags,
    keypair: &Path,
    battle_id: u64,
    journal: &Path,
    births: &Path,
) -> Vec<OsString> {
    let mut argv = chain_argv("run", c, keypair, battle_id);
    argv.extend(os(&[
        &"--journal",
        &journal,
        &"--births",
        &births,
        &"--max-wall-s",
        &"600",
        &"--progress",
    ]));
    argv
}

fn player_argv(
    c: &ChainFlags,
    keypair: &Path,
    battle_id: u64,
    keeper: &str,
    op: PlayerOp,
    progress: bool,
) -> Vec<OsString> {
    let mut argv = chain_argv(op.command(), c, keypair, battle_id);
    argv.extend(os(&[&"--keeper", &keeper]));
    match op {
        PlayerOp::Join(n) => argv.extend(os(&[&"--tickets", &n.to_string()])),
        PlayerOp::TopUp(n) => argv.extend(os(&[&"--to", &n.to_string()])),
        PlayerOp::Pick(round, outcome) => argv.extend(os(&[
            &"--round",
            &round.to_string(),
            &"--outcome",
            &outcome.to_string(),
        ])),
        PlayerOp::Claim | PlayerOp::Refund => {}
    }
    if progress {
        argv.push("--progress".into());
    }
    argv
}

#[test]
#[ignore = "slow: local validator; battle-localnet-e2e group"]
fn battle_cycle_runs_on_the_local_validator_through_the_cli() {
    #[cfg(target_os = "linux")]
    cycle::run();
    #[cfg(not(target_os = "linux"))]
    panic!("battle-localnet-e2e is Linux only (battle_pin, Agave 3.1.10 server path)");
}

#[cfg(target_os = "linux")]
mod cycle {
    use super::*;
    use anchor_lang::{AccountDeserialize, Discriminator};
    use flashpoint_battle::{
        cu,
        engine::Reason,
        state::{
            battle_state, cancel_reason, round_status, seeds, Battle, Config, Entry,
            START_TIMEOUT_SECS,
        },
        BattleError, ID,
    };
    use flashpoint_keeper::rpc::{Commitment, LoopbackRpc, RpcAccount, RpcLimits};
    use local_harness::{
        program_fixture::{battle_artifact_identity, program_data_address},
        token_fixture::{create_account_with_rent_ix, init_mint2_ix, mint_to_ix, TOKEN},
    };
    use market_client::transaction::build_legacy_transaction;
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};
    use solana_instruction::{AccountMeta, Instruction};
    use solana_keypair::Keypair;
    use solana_pubkey::{pubkey, Pubkey};
    use solana_signer::Signer;
    use std::{
        cell::Cell,
        collections::BTreeMap,
        fs,
        io::{Read, Seek, SeekFrom, Write},
        net::TcpListener,
        os::unix::{
            fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
            process::{CommandExt, ExitStatusExt},
        },
        process::{Child, Command, ExitStatus, Stdio},
        thread,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    // ------------------------------------------------------------------ 1. constants

    /// Linux runtime (`local_run.rs` `local_runtime`, linux arm).
    const VALIDATOR: &str = "/opt/flashpoint/agave/3.1.10/bin/solana-test-validator";
    const CC: &str = "/usr/bin/cc";
    const LSOF: &str = "/usr/bin/lsof";
    const AGAVE_VERSION: &str = "3.1.10 (src:7bc9c805;";
    /// The pinned node (`fp005_native_setup.rs`); `/opt/flashpoint/bin` holds the
    /// npm wrapper, not node.
    const NODE: &str = "/opt/flashpoint/node-24.21.0/bin/node";
    const NODE_VERSION: &str = "v24.21.0";
    const SCHEMA: &str = "fp065.battle-cli/v1";

    const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
    const LOADER_V3: Pubkey = pubkey!("BPFLoaderUpgradeab1e11111111111111111111111");
    const ASSOCIATED_TOKEN: Pubkey = pubkey!("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
    const CLOCK: Pubkey = pubkey!("SysvarC1ock11111111111111111111111111111111");

    /// The match battle and the battle cancelled for too few players.
    const MATCH_ID: u64 = 65;
    const CANCELLED_ID: u64 = 66;
    const SOL: u64 = 1_000_000_000;
    /// Compute-unit limit of the setup transactions (several instructions each).
    const SETUP_LIMIT: u32 = 1_400_000;
    /// The test bounds itself: `scripts/plan` sets no timeout.
    const TEST_DEADLINE: Duration = Duration::from_secs(900);
    const READY_LIMIT: Duration = Duration::from_secs(120);
    /// Bound on one helper command (compiler, adapter probe, `--version`, lsof).
    const HELPER_LIMIT: Duration = Duration::from_secs(60);
    const FINALITY: Duration = Duration::from_secs(60);
    /// Harness bounds on one CLI command (the players' own default bound is 120 s).
    const PLAYER_LIMIT: Duration = Duration::from_secs(180);
    const CREATE_LIMIT: Duration = Duration::from_secs(90);
    /// A keeper stopped or at its end waits up to 60 s for its packets to settle.
    const SETTLE_LIMIT: Duration = Duration::from_secs(65);
    /// Wall-clock slack on top of a chain-time bound.
    const SLACK: Duration = Duration::from_secs(20);
    /// An open later than this past its planned time turns a counted round into a first-window
    /// void (window 30 s, delta 5 s, answers 50 s apart).
    const OPEN_SLACK: i64 = 15;

    /// Phase A deadline and Phase B deadline, seconds after the chain clock at create.
    const JOIN_WINDOW_66: i64 = 30;
    const JOIN_WINDOW_65: i64 = 45;
    /// Battle 68's join deadline: far enough that it is still joining when the keeper cancels it
    /// (no keeper `run` starts it).
    const JOIN_WINDOW_68: i64 = 900;

    // The plan of `fp065-localhost` (births `schedule_s [0,50,60,62,112,162,212,262]`), relative
    // to the join deadline, and what each round must show on chain at the end.
    const ROUNDS: usize = 7;
    const PLANNED_OPEN: [i64; ROUNDS] = [0, 50, 50, 80, 162, 162, 212];
    const EVENT_AT: [i64; ROUNDS] = [50, 60, 112, 112, 212, 262, 262];
    const PENALTY_AT: i64 = 62;
    /// Chain seconds a keeper read may lag a landed open (its loop reads every 0.3 to 1 s): a
    /// round opened this long before a closing event is surely read open, so announced.
    const READ_LAG: i64 = 5;
    const HALFTIME_AT: i64 = 112;
    const FULL_TIME_AT: i64 = 262;
    const REASON: [Reason; ROUNDS] = [
        Reason::Counted,
        Reason::Void,
        Reason::NobodyPicked,
        Reason::Void,
        Reason::Counted,
        Reason::Counted,
        Reason::Counted,
    ];
    const WINNER: [u8; ROUNDS] = [1, 0, 2, 0, 2, 2, 3];
    const MAJORITY: [u8; ROUNDS] = [1, 0, 0, 0, 2, 2, 3];
    const ROUND_FEE: [u64; ROUNDS] = [FEES[0], 0, 0, 0, FEES[1], FEES[2], FEES[3]];
    const TALLY: [[u32; 3]; ROUNDS] = [
        [5, 1, 0],
        [0, 0, 0],
        [0, 0, 0],
        [0, 0, 0],
        [1, 4, 0],
        [0, 4, 0],
        [0, 0, 4],
    ];
    const OPEN_HALF: [u8; ROUNDS] = [1, 1, 1, 1, 2, 2, 2];
    const STEPS: [u8; 8] = [0, 1, 2, 3, flashpoint_battle::state::HALFTIME_STEP, 4, 5, 6];

    /// Entries of battle 65 at the end: tickets, picks of rounds 0..6, claimed.
    const TICKETS: [u32; PLAYERS] = [1, 1, 3, 1];
    const PICKS: [[u8; ROUNDS]; PLAYERS] = [
        [1, 0, 0, 0, 2, 2, 3],
        [1, 0, 0, 0, 1, 0, 0],
        [1, 0, 0, 0, 2, 2, 3],
        [2, 0, 0, 0, 0, 0, 0],
    ];
    const CLAIMED: [bool; PLAYERS] = [true, false, true, false];

    const P0: usize = 0;
    const P1: usize = 1;
    const P2: usize = 2;
    const P3: usize = 3;

    fn code(e: BattleError) -> u32 {
        e.into()
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn secs(d: Duration) -> f64 {
        (d.as_secs_f64() * 10.0).round() / 10.0
    }

    // ------------------------------------------------------------------ 2. scratch

    /// The test's own 0700 dir under `$TMPDIR` (`bonus_localhost.rs` `Scratch`): key files, the
    /// CLI's state dir and logs, the validator's ledger. Removed also when the test fails, after
    /// the tails of the CLI and node logs are printed.
    struct Scratch {
        root: PathBuf,
    }

    impl Scratch {
        fn new() -> Self {
            // Short: the node puts its admin socket under the ledger dir.
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .subsec_nanos();
            let path =
                std::env::temp_dir().join(format!("fp065-bl-{}-{nanos:x}", std::process::id()));
            fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
            let root = path.canonicalize().unwrap();
            for dir in ["keys", "state", "logs", "home", "tmp"] {
                fs::DirBuilder::new()
                    .mode(0o700)
                    .create(root.join(dir))
                    .unwrap();
            }
            Self { root }
        }

        /// A Solana CLI key file (JSON array of 64 bytes, mode 0600) for one of this test's
        /// ephemeral keys; only its path goes to the CLI.
        fn key_file(&self, name: &str, key: &Keypair) -> PathBuf {
            let path = self.root.join("keys").join(format!("{name}.json"));
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
                .unwrap();
            file.write_all(&serde_json::to_vec(&key.to_bytes().to_vec()).unwrap())
                .unwrap();
            path
        }

        /// A read-only copy of public bytes (the admitted ELF).
        fn read_only(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.root.join(name);
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o400)
                .open(&path)
                .unwrap();
            file.write_all(bytes).unwrap();
            file.sync_all().unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            if thread::panicking() {
                dump_logs(&self.root);
            }
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    /// The last `n` lines of a log this test owns, read bounded.
    fn tail(path: &Path, n: usize) -> String {
        let Ok(mut file) = fs::File::open(path) else {
            return String::new();
        };
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        let _ = file.seek(SeekFrom::Start(len.saturating_sub(64 * 1024)));
        let mut bytes = Vec::new();
        let _ = file.take(64 * 1024).read_to_end(&mut bytes);
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        lines[lines.len().saturating_sub(n)..].join("\n")
    }

    /// On failure: the CLI logs (JSON reports and progress events: public data only) and the
    /// node's own output, never anything else under the ledger.
    fn dump_logs(root: &Path) {
        let mut names: Vec<PathBuf> = fs::read_dir(root.join("logs"))
            .map(|d| d.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        names.sort();
        for path in names {
            let text = tail(&path, 12);
            if !text.is_empty() {
                eprintln!(
                    "---- {}\n{text}",
                    path.file_name().unwrap().to_string_lossy()
                );
            }
        }
        for n in 0..3 {
            let text = tail(&root.join(format!("node-process-{n}.log")), 30);
            if !text.is_empty() {
                eprintln!("---- node-process-{n}.log\n{text}");
            }
        }
    }

    // ------------------------------------------------------------------ 3. processes

    /// A child this test owns: killed and reaped on drop, which never panics.
    struct Proc {
        name: String,
        child: Child,
    }

    impl Proc {
        fn pid(&self) -> u32 {
            self.child.id()
        }

        fn exited(&mut self) -> Option<ExitStatus> {
            self.child.try_wait().expect("try_wait")
        }

        /// A signal to a child not yet reaped (so its pid is still its own).
        fn signal(&mut self, signal: libc::c_int) {
            assert!(
                self.exited().is_none(),
                "{}: exited before signal {signal}",
                self.name
            );
            // SAFETY: kill(2) on our own unreaped child.
            let rc = unsafe { libc::kill(self.pid() as libc::pid_t, signal) };
            assert_eq!(rc, 0, "{}: kill({signal})", self.name);
        }

        fn wait_until(&mut self, until: Instant) -> Option<ExitStatus> {
            loop {
                if let Some(status) = self.exited() {
                    return Some(status);
                }
                if Instant::now() >= until {
                    return None;
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
    }

    impl Drop for Proc {
        fn drop(&mut self) {
            if let Ok(None) = self.child.try_wait() {
                let _ = self.child.kill();
                let end = Instant::now() + Duration::from_secs(30);
                while Instant::now() < end {
                    match self.child.try_wait() {
                        Ok(None) => thread::sleep(Duration::from_millis(50)),
                        _ => break,
                    }
                }
            }
        }
    }

    /// Every child dies with the test: SIGKILL when the spawning thread (the test thread; never
    /// spawn from a helper thread) goes away, also on abort or SIGKILL of the test binary. The
    /// children stay in the test's process group, so Ctrl-C reaches them too.
    fn guarded(mut cmd: Command) -> Command {
        let parent = std::process::id() as libc::pid_t;
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL as libc::c_ulong) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() != parent {
                    libc::_exit(1);
                }
                Ok(())
            });
        }
        cmd
    }

    /// A short helper command, run under `guarded` with its output in `<root>/helpers/`, bounded
    /// by `HELPER_LIMIT` and the test deadline: killed, and a panic, past them. Its status and
    /// stdout.
    fn helper(
        root: &Path,
        name: &str,
        mut cmd: Command,
        deadline: Instant,
    ) -> (ExitStatus, String) {
        let dir = root.join("helpers");
        if !dir.is_dir() {
            fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        }
        let (out, err) = (
            dir.join(format!("{name}.out")),
            dir.join(format!("{name}.err")),
        );
        cmd.stdin(Stdio::null())
            .stdout(fs::File::create(&out).unwrap())
            .stderr(fs::File::create(&err).unwrap());
        let mut proc = Proc {
            name: name.into(),
            child: cmd.spawn().unwrap_or_else(|e| panic!("spawn {name}: {e}")),
        };
        let until = (Instant::now() + HELPER_LIMIT).min(deadline);
        let Some(status) = proc.wait_until(until) else {
            let _ = proc.child.kill();
            panic!("{name} did not finish within {HELPER_LIMIT:?}");
        };
        if !status.success() {
            eprintln!("{name} exited {status}:\n{}", tail(&err, 30));
        }
        (status, fs::read_to_string(&out).unwrap_or_default())
    }

    // ------------------------------------------------------------------ 4. validator

    /// Loopback reads with room for a loaded machine (`bonus_localhost.rs` `limits`): the program
    /// check reads ProgramData, which holds the whole ELF (about 408 KB).
    fn limits() -> RpcLimits {
        RpcLimits {
            connect_timeout: Duration::from_secs(2),
            read_timeout: Duration::from_secs(10),
            write_timeout: Duration::from_secs(5),
            exchange_timeout: Duration::from_secs(15),
            max_body_bytes: 8_388_608,
            max_account_data_bytes: 1_048_576,
            ..RpcLimits::default()
        }
    }

    /// A startup failure's category (`local_run.rs` `StartupCategory::classify`).
    fn startup_category(text: &str) -> &'static str {
        let text = text.to_ascii_lowercase();
        let resource =
            text.contains("resource temporarily unavailable") || text.contains("wouldblock");
        let thread = text.contains("threadpoolbuilderror")
            || text.contains("failed to spawn thread")
            || text.contains("failed to create thread");
        if thread && resource {
            "thread_creation_resource"
        } else if thread {
            "thread_pool_build"
        } else if text.contains("no space left on device") {
            "disk_full"
        } else if text.contains("too many open files") {
            "file_limit"
        } else if text.contains("address already in use") {
            "address_in_use"
        } else if text.contains("ledger lock") || text.contains("lock held by another process") {
            "ledger_lock"
        } else if resource {
            "resource_unavailable"
        } else if text.contains("panicked") {
            "panic"
        } else if text.contains("error") {
            "unknown_error"
        } else {
            "unknown"
        }
    }

    /// A port P and P+1 (the websocket) both free a moment ago.
    fn free_port_pair() -> u16 {
        for _ in 0..50 {
            let Ok(a) = TcpListener::bind("127.0.0.1:0") else {
                continue;
            };
            let port = a.local_addr().unwrap().port();
            if port < u16::MAX && TcpListener::bind(("127.0.0.1", port + 1)).is_ok() {
                return port;
            }
        }
        panic!("no free loopback port pair");
    }

    struct Validator {
        proc: Proc,
        url: String,
        attempts: u32,
        root: PathBuf,
        deadline: Instant,
    }

    impl Validator {
        /// Adapter, probe, version, then up to three launches (a fresh ledger, config and port
        /// each) while the node reports `address already in use`; then readiness and the census.
        fn start(
            s: &Scratch,
            repo: &Path,
            funder: &Pubkey,
            authority: &Pubkey,
            elf: &Path,
            deadline: Instant,
        ) -> Self {
            // Adapter and probe compile (`local_run.rs` `start_launcher_with_slot_profile`).
            let adapter = s.root.join("localhost.so");
            let probe = s.root.join("probe");
            for (source, out, shared) in [
                ("localhost_bind.c", &adapter, true),
                ("localhost_bind_probe.c", &probe, false),
            ] {
                let mut cc = guarded(Command::new(CC));
                cc.env_remove("LD_PRELOAD")
                    .args(["-O2", "-Wall", "-Wextra", "-Werror"]);
                if shared {
                    cc.args(["-shared", "-fPIC"]);
                }
                cc.arg(repo.join("crates/local-harness/tests/common").join(source))
                    .arg("-o")
                    .arg(out);
                if shared {
                    cc.args(["-ldl", "-pthread"]);
                }
                let (status, _) = helper(&s.root, &format!("cc-{source}"), cc, deadline);
                assert!(status.success(), "compile {source}");
            }
            let mut probe_cmd = guarded(Command::new(&probe));
            probe_cmd
                .env_remove("LD_PRELOAD")
                .env("LD_PRELOAD", &adapter);
            let (status, stdout) = helper(&s.root, "adapter-probe", probe_cmd, deadline);
            assert!(status.success(), "loopback adapter probe failed");
            let verdict: Value = serde_json::from_str(&stdout).expect("probe JSON");
            assert_eq!(verdict["failures"], json!(0), "loopback adapter probe");
            assert!(verdict["cases"].as_u64().unwrap_or(0) > 0, "probe cases");
            let mut version = guarded(Command::new(VALIDATOR));
            version.env_remove("LD_PRELOAD").arg("--version");
            let (status, stdout) = helper(&s.root, "validator-version", version, deadline);
            assert!(
                status.success() && stdout.contains(AGAVE_VERSION),
                "pinned Agave 3.1.10"
            );
            for attempt in 0..3u32 {
                let port = free_port_pair();
                let url = format!("http://127.0.0.1:{port}/");
                let ledger = s.root.join(format!("ledger-{attempt}"));
                let config = s.root.join(format!("public-config-{attempt}.yml"));
                // `local_run.rs`: the config names a key file that does not exist.
                fs::write(
                    &config,
                    format!(
                        "json_rpc_url: {url}\nwebsocket_url: ws://127.0.0.1:{}/\nkeypair_path: {}\ncommitment: finalized\n",
                        port + 1,
                        s.root.join("forbidden-unused-key-input").display()
                    ),
                )
                .unwrap();
                let log_path = s.root.join(format!("node-process-{attempt}.log"));
                let log = fs::File::create(&log_path).unwrap();
                let mut cmd = guarded(Command::new(VALIDATOR));
                cmd.current_dir(&s.root)
                    .env_clear()
                    .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
                    .env("HOME", s.root.join("home"))
                    .env("TMPDIR", s.root.join("tmp"))
                    .env("LANG", "C")
                    .env("LC_ALL", "C")
                    .env("TZ", "UTC")
                    .env("LD_PRELOAD", &adapter)
                    .args(validator_argv(
                        port,
                        &funder.to_string(),
                        &config,
                        &ledger,
                        elf,
                        &authority.to_string(),
                    ))
                    .stdin(Stdio::null())
                    .stdout(Stdio::from(log.try_clone().unwrap()))
                    .stderr(Stdio::from(log));
                let mut proc = Proc {
                    name: "validator".into(),
                    child: cmd.spawn().expect("spawn the validator"),
                };
                let started = Instant::now();
                let logs = || {
                    format!(
                        "{}\n{}",
                        tail(&log_path, 200),
                        tail(&ledger.join("validator.log"), 200)
                    )
                };
                loop {
                    let ready = LoopbackRpc::new(&url, limits())
                        .is_ok_and(|rpc| rpc.genesis_hash().is_ok() && rpc.slot(1).is_ok());
                    if ready {
                        let mut v = Self {
                            proc,
                            url,
                            attempts: attempt + 1,
                            root: s.root.clone(),
                            deadline,
                        };
                        v.census();
                        return v;
                    }
                    if let Some(status) = proc.exited() {
                        let category = startup_category(&logs());
                        if category == "address_in_use" && attempt < 2 {
                            eprintln!("battle_localhost: port {port} taken, retrying");
                            break;
                        }
                        panic!(
                            "validator exited {status}: {category}\n{}",
                            tail(&log_path, 30)
                        );
                    }
                    assert!(
                        started.elapsed() < READY_LIMIT && Instant::now() < deadline,
                        "validator readiness timeout: {}",
                        startup_category(&logs())
                    );
                    thread::sleep(Duration::from_millis(200));
                }
            }
            panic!("validator: three ports taken");
        }

        /// Every socket of the node is loopback, and there is one (`local_run.rs`
        /// `socket_census`; `-O` avoids lsof's helper fork).
        fn census(&mut self) {
            assert!(self.proc.exited().is_none(), "validator is alive");
            let mut lsof = guarded(Command::new(LSOF));
            lsof.args(["-O", "-nP", "-a", "-p", &self.proc.pid().to_string(), "-i"]);
            let (status, text) = helper(&self.root, "socket-census", lsof, self.deadline);
            assert!(status.success(), "socket census");
            let mut n = 0;
            for row in text.lines().skip(1) {
                let fields: Vec<_> = row.split_whitespace().collect();
                let proto = fields
                    .iter()
                    .position(|x| matches!(*x, "TCP" | "UDP"))
                    .expect("socket protocol");
                let name = fields.get(proto + 1).expect("socket address");
                assert!(
                    name.split("->")
                        .all(|part| part.starts_with("127.0.0.1:") || part.starts_with("[::1]:")),
                    "nonliteral socket in census: {name}"
                );
                n += 1;
            }
            assert!(n > 0, "nonempty validator socket census");
        }

        fn stop(mut self) -> ExitStatus {
            let _ = self.proc.child.kill();
            self.proc
                .wait_until(Instant::now() + Duration::from_secs(30))
                .expect("validator reaped")
        }
    }

    // ------------------------------------------------------------------ 5. chain

    fn pda(seeds: &[&[u8]]) -> (Pubkey, u8) {
        Pubkey::find_program_address(seeds, &ID)
    }

    fn battle_key(id: u64) -> Pubkey {
        pda(&[seeds::BATTLE, &id.to_le_bytes()]).0
    }

    fn vault_key(battle: &Pubkey) -> Pubkey {
        pda(&[seeds::VAULT, battle.as_ref()]).0
    }

    fn entry_key(battle: &Pubkey, player: &Pubkey) -> Pubkey {
        pda(&[seeds::ENTRY, battle.as_ref(), player.as_ref()]).0
    }

    fn ata(owner: &Pubkey, mint: &Pubkey) -> Pubkey {
        Pubkey::find_program_address(
            &[owner.as_ref(), TOKEN.as_ref(), mint.as_ref()],
            &ASSOCIATED_TOKEN,
        )
        .0
    }

    /// A player key whose associated token account has the shallowest bump (255), so the ATA
    /// program's bump search takes one try and the creating path costs the same on every run (each
    /// deeper try adds 1,500 CU, so random owners would make `REAL_ATA_CREATE_CU` flaky).
    fn shallow_ata_key(mint: &Pubkey) -> Keypair {
        loop {
            let key = Keypair::new();
            let bump = Pubkey::find_program_address(
                &[key.pubkey().as_ref(), TOKEN.as_ref(), mint.as_ref()],
                &ASSOCIATED_TOKEN,
            )
            .1;
            if bump == u8::MAX {
                return key;
            }
        }
    }

    /// System program transfer (instruction 2), as `bonus_localhost.rs`.
    fn transfer_ix(from: &Pubkey, to: &Pubkey, lamports: u64) -> Instruction {
        let mut data = 2u32.to_le_bytes().to_vec();
        data.extend_from_slice(&lamports.to_le_bytes());
        Instruction {
            program_id: SYSTEM,
            accounts: vec![AccountMeta::new(*from, true), AccountMeta::new(*to, false)],
            data,
        }
    }

    /// The associated-token `CreateIdempotent` instruction (`battle_cycle.rs`).
    fn create_ata_idempotent_ix(payer: &Pubkey, owner: &Pubkey, mint: &Pubkey) -> Instruction {
        Instruction {
            program_id: ASSOCIATED_TOKEN,
            accounts: vec![
                AccountMeta::new(*payer, true),
                AccountMeta::new(ata(owner, mint), false),
                AccountMeta::new_readonly(*owner, false),
                AccountMeta::new_readonly(*mint, false),
                AccountMeta::new_readonly(SYSTEM, false),
                AccountMeta::new_readonly(TOKEN, false),
            ],
            data: vec![1],
        }
    }

    fn battle_of(account: &RpcAccount) -> Battle {
        let size = std::mem::size_of::<Battle>();
        assert_eq!(account.owner, ID.to_bytes(), "battle owner");
        assert!(account.data.len() >= 8 + size, "battle size");
        assert_eq!(
            &account.data[..8],
            Battle::DISCRIMINATOR,
            "battle discriminator"
        );
        bytemuck::pod_read_unaligned::<Battle>(&account.data[8..8 + size])
    }

    fn entry_of(account: &RpcAccount) -> Entry {
        assert_eq!(account.owner, ID.to_bytes(), "entry owner");
        Entry::try_deserialize(&mut account.data.as_slice()).expect("entry")
    }

    fn clock_of(account: &RpcAccount) -> i64 {
        assert_eq!(account.data.len(), 40, "clock sysvar");
        i64::from_le_bytes(account.data[32..40].try_into().unwrap())
    }

    /// A classic SPL token account's amount, checked for mint and owner; absent holds nothing.
    fn token_amount(account: &Option<RpcAccount>, mint: &Pubkey, owner: Option<&Pubkey>) -> u64 {
        let Some(account) = account else {
            return 0;
        };
        assert_eq!(account.owner, TOKEN.to_bytes(), "token account owner");
        assert_eq!(account.data.len(), 165, "token account size");
        assert_eq!(&account.data[0..32], mint.as_ref(), "token account mint");
        if let Some(owner) = owner {
            assert_eq!(&account.data[32..64], owner.as_ref(), "token account owner");
        }
        u64::from_le_bytes(account.data[64..72].try_into().unwrap())
    }

    /// Round k takes picks: live, opened, open, and its window not ended by the chain clock.
    fn pickable(b: &Battle, k: usize, now: i64) -> bool {
        b.state == battle_state::LIVE
            && usize::from(b.rounds_len) > k
            && b.rounds[k].status == round_status::OPEN
            && now < b.rounds[k].window_end
    }

    /// RPC reads and setup sends. Finalized and confirmed reads each keep a monotonic floor;
    /// the last confirmed Clock maps chain time to wall time for bounds.
    struct Chain {
        rpc: LoopbackRpc,
        finalized_floor: Cell<u64>,
        confirmed_floor: Cell<u64>,
        clock: Cell<(i64, Instant)>,
        deadline: Instant,
    }

    impl Chain {
        fn new(url: &str, deadline: Instant) -> Self {
            Self {
                rpc: LoopbackRpc::new(url, limits()).unwrap(),
                finalized_floor: Cell::new(0),
                confirmed_floor: Cell::new(0),
                clock: Cell::new((0, Instant::now())),
                deadline,
            }
        }

        /// An RPC call retried every 200 ms (a loaded node may time out), within the deadline.
        fn retry<T, E: std::fmt::Debug>(
            &self,
            what: &str,
            mut f: impl FnMut() -> Result<T, E>,
        ) -> T {
            let mut last = None;
            for _ in 0..50 {
                match f() {
                    Ok(v) => return v,
                    Err(e) => last = Some(e),
                }
                assert!(Instant::now() < self.deadline, "test deadline in {what}");
                thread::sleep(Duration::from_millis(200));
            }
            panic!("{what}: {last:?}");
        }

        fn bytes(keys: &[Pubkey]) -> Vec<[u8; 32]> {
            keys.iter().map(Pubkey::to_bytes).collect()
        }

        fn finalized(&self, keys: &[Pubkey]) -> Vec<Option<RpcAccount>> {
            let keys = Self::bytes(keys);
            let snapshot = self.retry("finalized read", || {
                self.rpc
                    .multiple_accounts(&keys, self.finalized_floor.get())
            });
            assert_eq!(snapshot.accounts.len(), keys.len());
            self.finalized_floor
                .set(self.finalized_floor.get().max(snapshot.context_slot));
            snapshot.accounts
        }

        /// The CLI's own commitment (`chain.ts` reads and simulates at confirmed).
        fn confirmed(&self, keys: &[Pubkey]) -> Vec<Option<RpcAccount>> {
            let keys = Self::bytes(keys);
            let exchange = self.retry("confirmed read", || {
                self.rpc
                    .native_confirmed_user_accounts(&keys, self.confirmed_floor.get())
            });
            let snapshot = exchange.snapshot();
            assert_eq!(snapshot.accounts.len(), keys.len());
            self.confirmed_floor
                .set(self.confirmed_floor.get().max(snapshot.context_slot));
            snapshot.accounts.clone()
        }

        /// The battle (if any) and the chain clock from one confirmed bank.
        fn battle_now(&self, battle: &Pubkey) -> (Option<Battle>, i64) {
            let rows = self.confirmed(&[*battle, CLOCK]);
            let now = clock_of(rows[1].as_ref().expect("clock sysvar"));
            self.clock.set((now, Instant::now()));
            (rows[0].as_ref().map(battle_of), now)
        }

        fn now(&self) -> i64 {
            let rows = self.confirmed(&[CLOCK]);
            let now = clock_of(rows[0].as_ref().expect("clock sysvar"));
            self.clock.set((now, Instant::now()));
            now
        }

        /// The wall-clock instant for chain time `ts`, plus slack, within the deadline.
        fn wall(&self, ts: i64) -> Instant {
            let (now, at) = self.clock.get();
            let ahead = Duration::from_secs(u64::try_from(ts - now).unwrap_or(0));
            (at + ahead + SLACK).min(self.deadline)
        }

        fn lamports(&self, key: &Pubkey) -> u64 {
            self.confirmed(&[*key])[0]
                .as_ref()
                .map_or(0, |a| a.lamports)
        }

        /// Simulate (refused → panic with logs), then send with preflight at the compute-unit
        /// `limit`; the signature.
        fn send(
            &self,
            payer: &Keypair,
            others: &[&Keypair],
            ixs: &[Instruction],
            limit: u32,
        ) -> [u8; 64] {
            let latest = self.retry("latest blockhash", || {
                self.rpc.latest_blockhash(self.finalized_floor.get())
            });
            let others: Vec<&dyn Signer> = others.iter().map(|k| *k as &dyn Signer).collect();
            let tx =
                build_legacy_transaction(latest.blockhash.into(), payer, &others, ixs, limit, 0)
                    .expect("setup packet fits and is signed");
            let signature: [u8; 64] = tx.signature().as_ref().try_into().unwrap();
            let simulation = self
                .rpc
                .simulate_transaction(tx.packet_bytes(), latest.context_slot)
                .expect("setup simulation");
            assert!(
                simulation.error.is_none(),
                "setup simulation refused: {:?}\n{}",
                simulation.error.as_ref().map(|e| e.value().clone()),
                simulation.logs.join("\n")
            );
            let sent = self
                .rpc
                .send_transaction(tx.packet_bytes(), latest.context_slot)
                .expect("setup send");
            assert_eq!(sent, signature);
            signature
        }

        /// Wait until every signature is finalized without error; raise the finalized floor.
        fn finalize(&self, signatures: &[[u8; 64]]) {
            let until = (Instant::now() + FINALITY).min(self.deadline);
            loop {
                if let Ok(snapshot) = self.rpc.signature_statuses(signatures) {
                    let done: Vec<_> = snapshot
                        .statuses
                        .iter()
                        .flatten()
                        .filter(|s| s.commitment == Some(Commitment::Finalized))
                        .collect();
                    for s in &done {
                        assert!(
                            s.error.is_none(),
                            "setup failed: {:?}",
                            s.error.as_ref().map(|e| e.value())
                        );
                    }
                    if done.len() == signatures.len() {
                        let slot = done.iter().map(|s| s.slot).max().unwrap_or(0);
                        self.finalized_floor
                            .set(self.finalized_floor.get().max(slot));
                        return;
                    }
                }
                assert!(Instant::now() < until, "setup finality timeout");
                thread::sleep(Duration::from_millis(100));
            }
        }

        /// Poll finalized reads of `keys` until `cond` holds.
        fn wait_finalized(
            &self,
            what: &str,
            keys: &[Pubkey],
            limit: Duration,
            cond: impl Fn(&[Option<RpcAccount>]) -> bool,
        ) -> Vec<Option<RpcAccount>> {
            let until = (Instant::now() + limit).min(self.deadline);
            loop {
                let rows = self.finalized(keys);
                if cond(&rows) {
                    return rows;
                }
                assert!(
                    Instant::now() < until,
                    "timed out waiting for {what} (finalized)"
                );
                thread::sleep(Duration::from_millis(200));
            }
        }

        /// Poll the battle and the clock (confirmed) every 200 ms until `cond` holds, by chain
        /// time `bound` plus slack; each poll also checks that no process in `alive` exited.
        fn wait_chain(
            &self,
            what: &str,
            battle: &Pubkey,
            bound: i64,
            alive: &mut [&mut Running],
            mut cond: impl FnMut(&Battle, i64) -> bool,
        ) -> (Battle, i64) {
            let _ = self.battle_now(battle);
            let until = self.wall(bound);
            loop {
                let (b, now) = self.battle_now(battle);
                if let Some(b) = b {
                    if cond(&b, now) {
                        return (b, now);
                    }
                }
                for r in alive.iter_mut() {
                    if let Some(status) = r.proc.exited() {
                        panic!("{} exited while waiting for {what}: {status}", r.tag);
                    }
                }
                assert!(
                    Instant::now() < until,
                    "timed out waiting for {what} (chain clock {now}, bound {bound})"
                );
                thread::sleep(Duration::from_millis(200));
            }
        }
    }

    // ------------------------------------------------------------------ 6. setup

    struct Keys {
        /// F: the validator's funder, the mint authority and Config's first admin; its associated
        /// token account is the treasury.
        funder: Keypair,
        /// U: the program's upgrade authority (init-config's co-signer).
        upgrader: Keypair,
        mint: Keypair,
        keeper: Keypair,
        /// F2: the admin Config is handed over to at the end (the hand-over's co-signer).
        admin2: Keypair,
        /// K2: the keeper of the first rotation (an address only).
        keeper2: Pubkey,
        players: Vec<Keypair>,
    }

    /// The program as loaded: an upgradeable program whose ProgramData holds exactly the admitted
    /// ELF under authority `U`; the token and associated-token programs are in genesis. Returns
    /// the deployment every CLI JSON line must report (`deploymentReport`, runner/commands.ts),
    /// made from these bytes.
    fn check_programs(chain: &Chain, elf: &[u8], authority: &Pubkey) -> Value {
        let program_data = program_data_address(&ID);
        let rows = chain.finalized(&[ID, program_data, TOKEN, ASSOCIATED_TOKEN, CLOCK]);
        let program = rows[0].as_ref().expect("Battle program account");
        assert_eq!(program.owner, LOADER_V3.to_bytes(), "program owner");
        assert!(program.executable, "program executable");
        assert_eq!(&program.data[0..4], &2u32.to_le_bytes(), "Program variant");
        assert_eq!(
            &program.data[4..36],
            program_data.as_ref(),
            "ProgramData address"
        );
        let data = &rows[1].as_ref().expect("ProgramData account").data;
        assert_eq!(&data[0..4], &3u32.to_le_bytes(), "ProgramData variant");
        assert_eq!(data[12], 1, "upgrade authority set");
        assert_eq!(&data[13..45], authority.as_ref(), "upgrade authority");
        assert!(data.len() >= 45 + elf.len(), "ProgramData size");
        assert_eq!(
            &data[45..45 + elf.len()],
            elf,
            "ProgramData holds the admitted ELF"
        );
        assert!(
            data[45 + elf.len()..].iter().all(|&b| b == 0),
            "ProgramData tail"
        );
        assert!(
            rows[2].as_ref().is_some_and(|a| a.executable),
            "token program executable"
        );
        assert!(
            rows[3].as_ref().is_some_and(|a| a.executable),
            "ATA program absent from Agave 3.1.10 genesis"
        );
        assert!(rows[4].is_some(), "clock sysvar");
        json!({
            "program_data": program_data.to_string(),
            "elf_sha256": hex(&Sha256::digest(elf)),
            "elf_bytes": elf.len(),
            "program_data_bytes": data.len(),
            "deploy_slot": u64::from_le_bytes(data[4..12].try_into().unwrap()).to_string(),
            "upgrade_authority": authority.to_string(),
        })
    }

    /// SOL for the keeper and players, the mint (authority F, no freeze authority), the
    /// associated token accounts of F (the treasury init-config admits) and of F2 (the treasury
    /// of the hand-over at the end), and each player's with `FUNDS`. Then the accounts are
    /// checked as finalized. Config is the CLI's (`init_config`). Returns the signatures (for the
    /// CU census).
    fn setup(chain: &Chain, k: &Keys) -> Vec<[u8; 64]> {
        let f = &k.funder;
        let mut transfers = vec![transfer_ix(&f.pubkey(), &k.keeper.pubkey(), 2 * SOL)];
        for p in &k.players {
            transfers.push(transfer_ix(&f.pubkey(), &p.pubkey(), SOL / 2));
        }
        let mint_rent = chain.retry("rent", || chain.rpc.minimum_balance_for_rent_exemption(82));
        let mint = k.mint.pubkey();
        let first = [
            chain.send(f, &[], &transfers, SETUP_LIMIT),
            chain.send(
                f,
                &[&k.mint],
                &[
                    create_account_with_rent_ix(&f.pubkey(), &mint, 82, mint_rent),
                    init_mint2_ix(&mint, &f.pubkey(), None),
                ],
                SETUP_LIMIT,
            ),
        ];
        chain.finalize(&first);
        let admins = [f.pubkey(), k.admin2.pubkey()];
        let mut second = vec![chain.send(
            f,
            &[],
            &admins.map(|a| create_ata_idempotent_ix(&f.pubkey(), &a, &mint)),
            SETUP_LIMIT,
        )];
        for pair in k.players.chunks(2) {
            let mut ixs = Vec::new();
            for p in pair {
                ixs.push(create_ata_idempotent_ix(&f.pubkey(), &p.pubkey(), &mint));
                ixs.push(mint_to_ix(
                    &mint,
                    &ata(&p.pubkey(), &mint),
                    &f.pubkey(),
                    FUNDS,
                ));
            }
            second.push(chain.send(f, &[], &ixs, SETUP_LIMIT));
        }
        chain.finalize(&second);
        let signatures: Vec<[u8; 64]> = first.iter().chain(&second).copied().collect();

        let mut keys = vec![mint];
        keys.extend(admins.iter().map(|a| ata(a, &mint)));
        keys.extend(k.players.iter().map(|p| ata(&p.pubkey(), &mint)));
        let rows = chain.finalized(&keys);
        let m = rows[0].as_ref().expect("mint");
        assert_eq!(m.owner, TOKEN.to_bytes(), "mint owner");
        assert_eq!(m.data.len(), 82, "mint size");
        assert_eq!(&m.data[0..4], &1u32.to_le_bytes(), "mint authority set");
        assert_eq!(&m.data[4..36], f.pubkey().as_ref(), "mint authority F");
        assert_eq!(m.data[44], 6, "six decimals");
        assert_eq!(m.data[45], 1, "mint initialized");
        assert_eq!(&m.data[46..50], &[0; 4], "no freeze authority");
        assert_eq!(
            u64::from_le_bytes(m.data[36..44].try_into().unwrap()),
            PLAYERS as u64 * FUNDS,
            "mint supply"
        );
        for (i, a) in admins.iter().enumerate() {
            assert_eq!(
                token_amount(&rows[1 + i], &mint, Some(a)),
                0,
                "treasury {i}"
            );
        }
        for (i, p) in k.players.iter().enumerate() {
            assert_eq!(
                token_amount(&rows[3 + i], &mint, Some(&p.pubkey())),
                FUNDS,
                "P{i} funded"
            );
        }
        signatures
    }

    /// Config as finalized, once it holds `(admin, keeper, treasury)`: owned by the program at its
    /// PDA with the canonical bump, the mint unchanged.
    fn wait_config(chain: &Chain, what: &str, mint: &Pubkey, want: (Pubkey, Pubkey, Pubkey)) {
        let (config, bump) = pda(&[seeds::CONFIG]);
        let of = |row: &Option<RpcAccount>| -> Option<Config> {
            let account = row.as_ref()?;
            assert_eq!(account.owner, ID.to_bytes(), "Config owner");
            Some(Config::try_deserialize(&mut account.data.as_slice()).expect("Config"))
        };
        let rows = chain.wait_finalized(what, &[config], FINALITY, |rows| {
            of(&rows[0]).is_some_and(|c| (c.admin, c.keeper, c.treasury) == want)
        });
        let cfg = of(&rows[0]).unwrap();
        assert_eq!(cfg.mint, *mint, "{what}: Config mint");
        assert_eq!(cfg.bump, bump, "{what}: Config bump");
    }

    // ------------------------------------------------------------------ 7. CLI

    /// A CLI child, its stdout and stderr in files (so `--progress` never fills a pipe).
    struct Running {
        proc: Proc,
        tag: String,
        command: String,
        progress: bool,
        out: PathBuf,
        err: PathBuf,
    }

    /// One CLI result: either the one JSON line on stdout, or an early refusal category (with
    /// its detail for the state, keypair and error categories: `battle refused: state: <detail>`).
    struct CliOut {
        tag: String,
        status: ExitStatus,
        json: Value,
        early: Option<String>,
        early_detail: Option<String>,
        progress: Vec<Value>,
    }

    impl CliOut {
        fn exit(&self) -> Option<i32> {
            self.status.code()
        }

        fn outcome(&self) -> &str {
            self.json["outcome"].as_str().unwrap_or("")
        }

        fn context(&self) -> String {
            format!("{} (exit {:?}): {}", self.tag, self.exit(), self.json)
        }
    }

    /// Complete JSON lines a child wrote to its stderr so far.
    fn progress_so_far(r: &Running) -> Vec<Value> {
        let text = fs::read_to_string(&r.err).unwrap_or_default();
        let complete = text.rfind('\n').map_or("", |i| &text[..=i]);
        complete
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .collect()
    }

    fn is_sent(e: &Value, op: &str) -> bool {
        e["event"] == "sent" && e["op"] == op
    }

    /// The rounds a keeper run announced (`{"event":"opened","round":k}`), each at most once.
    fn opened_rounds(progress: &[Value], tag: &str) -> Vec<usize> {
        let mut rounds = Vec::new();
        for e in progress.iter().filter(|e| e["event"] == "opened") {
            let keys: Vec<&String> = e.as_object().expect("event").keys().collect();
            assert_eq!(keys, ["event", "round"], "{tag}: opened event {e}");
            let k = e["round"]
                .as_u64()
                .unwrap_or_else(|| panic!("{tag}: round {e}")) as usize;
            assert!(!rounds.contains(&k), "{tag}: round {k} announced twice");
            rounds.push(k);
        }
        rounds
    }

    /// A pick started before its round opened: it waited (`round not open`), then sent its one
    /// packet, and nothing was refused.
    fn assert_early_pick(out: &CliOut, op: &str) {
        let waited = out
            .progress
            .iter()
            .position(|e| e["event"] == "waiting" && e["reason"] == "round not open");
        let sent: Vec<usize> = (0..out.progress.len())
            .filter(|&i| is_sent(&out.progress[i], op))
            .collect();
        assert!(
            waited.is_some_and(|w| sent.len() == 1 && w < sent[0]),
            "{}: waited for the open, then sent once: {:?}",
            out.tag,
            out.progress
        );
        assert!(
            !out.progress.iter().any(|e| e["event"] == "refused"),
            "{}: refused",
            out.tag
        );
        assert_eq!(out.json["packets"]["sent"], 1, "{}", out.context());
    }

    /// What a refused command must show.
    #[derive(Clone, Copy, Debug)]
    enum Refusal {
        /// The program refused the simulation with this code; nothing was signed.
        Program(u32),
        /// Refused client side (category `chain`) with this detail; no program call.
        Client(&'static str),
        /// Refused client side (category `chain`) with a detail that starts with this.
        ClientPrefix(&'static str),
    }

    struct Cli {
        repo: PathBuf,
        script: PathBuf,
        root: String,
        logs: PathBuf,
        home: PathBuf,
        tmp: PathBuf,
        seq: u32,
        deadline: Instant,
        /// The deployment every report of an admitted command must carry (`check_programs`).
        deployment: Value,
        /// Reports that carried it: commands that passed program admission.
        admitted: Cell<u32>,
    }

    impl Cli {
        fn new(s: &Scratch, repo: &Path, deployment: Value, deadline: Instant) -> Self {
            assert!(
                repo.join("clients/ts/dist/src/battle/chain/runner/index.js")
                    .is_file(),
                "sdk-dist missing: npm --workspace clients/ts exec -- tsc -p tsconfig.test.json"
            );
            let mut version = guarded(Command::new(NODE));
            version.arg("--version");
            let (status, stdout) = helper(&s.root, "node-version", version, deadline);
            assert!(status.success(), "node --version");
            assert_eq!(stdout.trim(), NODE_VERSION, "pinned node");
            Self {
                repo: repo.to_owned(),
                script: repo.join("tools/battle/battle.mjs"),
                root: s.root.to_str().unwrap().to_owned(),
                logs: s.root.join("logs"),
                home: s.root.join("home"),
                tmp: s.root.join("tmp"),
                seq: 0,
                deadline,
                deployment,
                admitted: Cell::new(0),
            }
        }

        fn spawn(&mut self, tag: &str, argv: Vec<OsString>) -> Running {
            self.seq += 1;
            let base = format!("{:02}-{tag}", self.seq);
            let out = self.logs.join(format!("{base}.out"));
            let err = self.logs.join(format!("{base}.err"));
            let command = argv[0].to_str().unwrap().to_owned();
            let progress = argv.iter().any(|a| a == "--progress");
            let mut cmd = guarded(Command::new(NODE));
            cmd.arg(&self.script)
                .args(&argv)
                .current_dir(&self.repo)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", &self.home)
                .env("TMPDIR", &self.tmp)
                .env("LANG", "C")
                .env("TZ", "UTC")
                .stdin(Stdio::null())
                .stdout(fs::File::create(&out).unwrap())
                .stderr(fs::File::create(&err).unwrap());
            Running {
                proc: Proc {
                    name: tag.into(),
                    child: cmd.spawn().expect("spawn node"),
                },
                tag: tag.into(),
                command,
                progress,
                out,
                err,
            }
        }

        /// Wait for the child within `limit`; past it SIGTERM, 5 s, SIGTERM, 3 s, SIGKILL, and
        /// panic with the tag.
        fn finish(&self, mut r: Running, limit: Duration) -> CliOut {
            let until = (Instant::now() + limit).min(self.deadline);
            let status = match r.proc.wait_until(until) {
                Some(status) => status,
                None => {
                    for grace in [5, 3] {
                        if r.proc.exited().is_none() {
                            r.proc.signal(libc::SIGTERM);
                            let _ = r
                                .proc
                                .wait_until(Instant::now() + Duration::from_secs(grace));
                        }
                    }
                    let _ = r.proc.child.kill();
                    panic!("{} did not finish within {limit:?}", r.tag);
                }
            };
            self.parse(&r, status)
        }

        fn run(&mut self, tag: &str, argv: Vec<OsString>, limit: Duration) -> CliOut {
            let r = self.spawn(tag, argv);
            self.finish(r, limit)
        }

        /// The CLI contract (`battle.mjs` header): exactly one JSON line on stdout with the
        /// schema and the command, or nothing on stdout and one `battle refused: <category>`
        /// (`battle refused: <category>: <detail>` for state, keypair, error and rpc) on stderr;
        /// without `--progress` a JSON result
        /// leaves stderr empty; no path ever printed. Every report of a command (it has packet
        /// counters, so it passed admission) carries the admitted deployment. A loopback line
        /// names no devnet RPC (`rpc`): the cycle never sees `BATTLE_DEVNET_RPC_URL` (env_clear).
        fn parse(&self, r: &Running, status: ExitStatus) -> CliOut {
            let stdout = fs::read_to_string(&r.out).unwrap();
            let stderr = fs::read_to_string(&r.err).unwrap();
            for (name, text) in [("stdout", &stdout), ("stderr", &stderr)] {
                assert!(
                    !text.contains(&self.root) && !text.contains("keys/"),
                    "{}: {name} names a path",
                    r.tag
                );
            }
            if stdout.is_empty() {
                let line = stderr
                    .strip_prefix("battle refused: ")
                    .and_then(|s| s.strip_suffix('\n'))
                    .filter(|c| !c.is_empty() && !c.contains('\n'))
                    .unwrap_or_else(|| {
                        panic!(
                            "{}: no JSON line and no early refusal ({status}); stderr: {stderr}",
                            r.tag
                        )
                    });
                let (category, detail) = match line.split_once(": ") {
                    Some((category, detail)) => (category, Some(detail.to_owned())),
                    None => (line, None),
                };
                assert_eq!(
                    detail.is_some(),
                    matches!(category, "state" | "keypair" | "error" | "rpc"),
                    "{}: only the state, keypair, error and rpc categories have a detail: {line}",
                    r.tag
                );
                return CliOut {
                    tag: r.tag.clone(),
                    status,
                    json: Value::Null,
                    early: Some(category.to_owned()),
                    early_detail: detail,
                    progress: Vec::new(),
                };
            }
            let line = stdout
                .strip_suffix('\n')
                .filter(|l| !l.contains('\n'))
                .unwrap_or_else(|| panic!("{}: stdout is not one line: {stdout}", r.tag));
            let json: Value = serde_json::from_str(line)
                .unwrap_or_else(|e| panic!("{}: stdout is not JSON ({e}): {line}", r.tag));
            assert_eq!(json["schema"], SCHEMA, "{}: schema", r.tag);
            assert_eq!(json["command"], r.command.as_str(), "{}: command", r.tag);
            assert!(
                json.get("rpc").is_none(),
                "{}: a loopback line names no devnet rpc",
                r.tag
            );
            if json.get("packets").is_some() {
                assert_eq!(
                    json["deployment"], self.deployment,
                    "{}: the admitted deployment",
                    r.tag
                );
                self.admitted.set(self.admitted.get() + 1);
            }
            let mut progress = Vec::new();
            if r.progress {
                for l in stderr.lines() {
                    let v: Value = serde_json::from_str(l).unwrap_or_else(|e| {
                        panic!("{}: stderr line is not a progress event ({e}): {l}", r.tag)
                    });
                    assert!(v["event"].is_string(), "{}: progress event: {l}", r.tag);
                    progress.push(v);
                }
            } else {
                assert!(
                    stderr.is_empty(),
                    "{}: stderr without --progress: {stderr}",
                    r.tag
                );
            }
            CliOut {
                tag: r.tag.clone(),
                status,
                json,
                early: None,
                early_detail: None,
                progress,
            }
        }

        /// Wait for a progress line matching `pred`, then SIGKILL the child at once (the CLI
        /// sleeps 300/400 ms after a send) and reap it (a zombie's pid still answers kill(0),
        /// so its lock would look alive) before anything else starts.
        fn kill_on(
            &self,
            mut r: Running,
            until: Instant,
            pred: impl Fn(&Value) -> bool,
        ) -> Vec<Value> {
            let until = until.min(self.deadline);
            loop {
                if progress_so_far(&r).iter().any(&pred) {
                    if let Some(status) = r.proc.exited() {
                        panic!("{}: kill raced, the child exited first: {status}", r.tag);
                    }
                    r.proc.signal(libc::SIGKILL);
                    let status = r
                        .proc
                        .wait_until(Instant::now() + Duration::from_secs(10))
                        .expect("killed child reaped");
                    assert_eq!(status.signal(), Some(9), "{}: kill raced: {status}", r.tag);
                    return progress_so_far(&r);
                }
                if let Some(status) = r.proc.exited() {
                    panic!("{} exited before the progress line: {status}", r.tag);
                }
                assert!(
                    Instant::now() < until,
                    "{}: no matching progress line",
                    r.tag
                );
                thread::sleep(Duration::from_millis(20));
            }
        }

        /// Wait for a progress line matching `pred` while the child keeps running; panic if it
        /// exits first or `until` passes.
        fn wait_progress(&self, r: &mut Running, until: Instant, pred: impl Fn(&Value) -> bool) {
            let until = until.min(self.deadline);
            loop {
                if progress_so_far(r).iter().any(&pred) {
                    return;
                }
                if let Some(status) = r.proc.exited() {
                    panic!("{} exited before the progress line: {status}", r.tag);
                }
                assert!(
                    Instant::now() < until,
                    "{}: no matching progress line",
                    r.tag
                );
                thread::sleep(Duration::from_millis(20));
            }
        }
    }

    /// Exit 0 and an outcome among `outcomes`.
    fn expect_ok(out: &CliOut, outcomes: &[&str]) {
        assert!(
            out.early.is_none(),
            "{}: early refusal {:?}",
            out.tag,
            out.early
        );
        assert!(
            outcomes.contains(&out.outcome()) && out.exit() == Some(0),
            "{}: expected {outcomes:?}",
            out.context()
        );
    }

    /// Exit 1, refused as `want`, nothing sent.
    fn expect_refused(out: &CliOut, want: Refusal) {
        assert!(
            out.early.is_none(),
            "{}: early refusal {:?}",
            out.tag,
            out.early
        );
        let j = &out.json;
        assert!(
            out.outcome() == "refused" && out.exit() == Some(1),
            "{}: expected refused",
            out.context()
        );
        assert_eq!(j["packets"]["sent"], 0, "{}: nothing sent", out.context());
        match want {
            Refusal::Program(c) => {
                assert_eq!(j["code"], c, "{}: program code", out.context());
                assert_eq!(
                    j["refusal"]["category"],
                    "program-refused",
                    "{}",
                    out.context()
                );
            }
            Refusal::Client(detail) => {
                assert!(j["code"].is_null(), "{}: no program code", out.context());
                assert_eq!(j["refusal"]["category"], "chain", "{}", out.context());
                assert_eq!(j["refusal"]["detail"], detail, "{}", out.context());
            }
            Refusal::ClientPrefix(prefix) => {
                assert!(j["code"].is_null(), "{}: no program code", out.context());
                assert_eq!(j["refusal"]["category"], "chain", "{}", out.context());
                assert!(
                    j["refusal"]["detail"]
                        .as_str()
                        .is_some_and(|d| d.starts_with(prefix)),
                    "{}: detail {prefix}...",
                    out.context()
                );
            }
        }
    }

    /// Refused at admission, before any state opened (so nothing signed and no state file):
    /// exit 1, category `admission` with `detail`, no packet counters and no deployment.
    fn expect_admission(out: &CliOut, detail: &str) {
        assert!(
            out.early.is_none(),
            "{}: early refusal {:?}",
            out.tag,
            out.early
        );
        let j = &out.json;
        assert!(
            out.outcome() == "refused" && out.exit() == Some(1),
            "{}: expected refused",
            out.context()
        );
        assert_eq!(j["refusal"]["category"], "admission", "{}", out.context());
        assert_eq!(j["refusal"]["detail"], detail, "{}", out.context());
        assert!(
            j.get("packets").is_none() && j.get("deployment").is_none(),
            "{}: refused before any state opened",
            out.context()
        );
    }

    /// The early refusal `battle refused: <category>` (the state, keypair and error categories
    /// with their `detail`), exit 1.
    fn expect_early(out: &CliOut, category: &str, detail: Option<&str>) {
        assert_eq!(out.early.as_deref(), Some(category), "{}", out.tag);
        assert_eq!(out.early_detail.as_deref(), detail, "{}", out.tag);
        assert_eq!(out.exit(), Some(1), "{}", out.tag);
    }

    fn assert_parity(report: &Value, applied: u64, tag: &str) {
        let p = &report["parity"];
        assert_eq!(p["applied"], applied, "{tag}: parity {p}");
        assert_eq!(p["matched"], applied, "{tag}: parity {p}");
        assert_eq!(p["explained_by_late"], 0, "{tag}: parity {p}");
        assert_eq!(p["unexplained"], 0, "{tag}: parity {p}");
        assert_eq!(p["discrepancies"], json!([]), "{tag}: parity {p}");
    }

    fn num(v: &Value) -> u64 {
        v.as_u64().unwrap_or_else(|| panic!("a count: {v}"))
    }

    /// A keeper run's progress stream agrees with its report (one `sent` event per packet
    /// counted sent), and none of its packets failed on chain or in simulation.
    fn assert_progress(out: &CliOut) {
        let sent = out.progress.iter().filter(|e| e["event"] == "sent").count() as u64;
        let packets = &out.json["packets"];
        assert_eq!(
            sent,
            num(&packets["sent"]),
            "{}: sent events",
            out.context()
        );
        assert_eq!(packets["failed"], 0, "{}: failed packets", out.context());
        assert_eq!(
            packets["sim_refused"],
            0,
            "{}: refused simulations",
            out.context()
        );
    }

    // ------------------------------------------------------------------ 8. scenario

    struct World<'a> {
        chain: &'a Chain,
        cli: Cli,
        keys: &'a Keys,
        flags: ChainFlags,
        keeper_file: PathBuf,
        admin_file: PathBuf,
        upgrader_file: PathBuf,
        admin2_file: PathBuf,
        player_files: Vec<PathBuf>,
        journal: PathBuf,
        births: PathBuf,
        rules_hash: String,
        program_refusals: Vec<u32>,
        client_refusals: Vec<String>,
        admission_refusals: Vec<String>,
        early_refusals: Vec<String>,
    }

    impl World<'_> {
        fn player(&self, i: usize) -> Pubkey {
            self.keys.players[i].pubkey()
        }

        fn mint(&self) -> Pubkey {
            self.keys.mint.pubkey()
        }

        fn keeper(&self) -> Pubkey {
            self.keys.keeper.pubkey()
        }

        /// F, Config's admin until the hand-over.
        fn admin(&self) -> Pubkey {
            self.keys.funder.pubkey()
        }

        /// A Config treasury: the admin's associated token account of the mint.
        fn treasury(&self, admin: &Pubkey) -> Pubkey {
            ata(admin, &self.mint())
        }

        /// init-config by F with `upgrader_key` co-signing, for the Config keeper `keeper`.
        fn init_config(&self, upgrader_key: &Path, keeper: &Pubkey) -> Vec<OsString> {
            init_config_argv(
                &self.flags,
                &self.admin_file,
                &self.admin().to_string(),
                &keeper.to_string(),
                upgrader_key,
            )
        }

        fn withdraw_fee(&self, keypair: &Path, id: u64) -> Vec<OsString> {
            chain_argv("withdraw-fee", &self.flags, keypair, id)
        }

        fn cancel(&self, keypair: &Path, id: u64, reason: &str) -> Vec<OsString> {
            cancel_argv(&self.flags, keypair, id, &self.keeper().to_string(), reason)
        }

        /// A command of `who` that must be refused as `want` with nothing signed (its lamports
        /// unchanged).
        fn refused_run(
            &mut self,
            tag: &str,
            who: &Pubkey,
            argv: Vec<OsString>,
            want: Refusal,
        ) -> CliOut {
            let before = self.chain.lamports(who);
            let out = self.cli.run(tag, argv, PLAYER_LIMIT);
            expect_refused(&out, want);
            assert_eq!(
                self.chain.lamports(who),
                before,
                "{}: nothing signed, no fee",
                out.tag
            );
            match want {
                Refusal::Program(c) => self.program_refusals.push(c),
                Refusal::Client(d) | Refusal::ClientPrefix(d) => {
                    self.client_refusals.push(d.to_owned())
                }
            }
            out
        }

        /// A command of `who` refused at admission with `detail`, nothing signed.
        fn admission_run(&mut self, tag: &str, who: &Pubkey, argv: Vec<OsString>, detail: &str) {
            let before = self.chain.lamports(who);
            let out = self.cli.run(tag, argv, PLAYER_LIMIT);
            expect_admission(&out, detail);
            assert_eq!(
                self.chain.lamports(who),
                before,
                "{}: nothing signed, no fee",
                out.tag
            );
            self.admission_refusals.push(detail.to_owned());
        }

        /// The names of the CLI's state files now.
        fn state_names(&self) -> Vec<String> {
            let mut got: Vec<String> = fs::read_dir(&self.flags.state)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            got.sort();
            got
        }

        fn create(&self, id: u64, min_players: u32, join_deadline: i64) -> Vec<OsString> {
            create_argv(
                &self.flags,
                &self.keeper_file,
                id,
                &self.journal,
                &self.births,
                min_players,
                join_deadline,
                &self.rules_hash,
            )
        }

        fn run_cmd(&self, id: u64) -> Vec<OsString> {
            run_argv(
                &self.flags,
                &self.keeper_file,
                id,
                &self.journal,
                &self.births,
            )
        }

        fn play(&self, i: usize, id: u64, op: PlayerOp, progress: bool) -> Vec<OsString> {
            player_argv(
                &self.flags,
                &self.player_files[i],
                id,
                &self.keeper().to_string(),
                op,
                progress,
            )
        }

        fn spawn_play(&mut self, tag: &str, i: usize, id: u64, op: PlayerOp) -> Running {
            let argv = self.play(i, id, op, false);
            self.cli.spawn(tag, argv)
        }

        /// Several player commands of different wallets at once; each must succeed.
        fn parallel_ok(
            &mut self,
            id: u64,
            runs: &[(&str, usize, PlayerOp, &[&str])],
        ) -> Vec<CliOut> {
            let running: Vec<Running> = runs
                .iter()
                .map(|(tag, i, op, _)| self.spawn_play(tag, *i, id, *op))
                .collect();
            let outs: Vec<CliOut> = running
                .into_iter()
                .map(|r| self.cli.finish(r, PLAYER_LIMIT))
                .collect();
            for (out, (_, _, _, outcomes)) in outs.iter().zip(runs) {
                expect_ok(out, outcomes);
            }
            outs
        }

        /// A refused command of wallet `i` (which runs nothing else meanwhile), spawned now and
        /// checked by `probe_finish`: refused as expected, nothing sent, lamports unchanged.
        fn probe_spawn(&mut self, tag: &str, i: usize, id: u64, op: PlayerOp) -> (Running, u64) {
            let before = self.chain.lamports(&self.player(i));
            (self.spawn_play(tag, i, id, op), before)
        }

        fn probe_finish(&mut self, i: usize, (r, before): (Running, u64), want: Refusal) {
            let out = self.cli.finish(r, PLAYER_LIMIT);
            expect_refused(&out, want);
            assert_eq!(
                self.chain.lamports(&self.player(i)),
                before,
                "{}: nothing signed, no fee",
                out.tag
            );
            match want {
                Refusal::Program(c) => self.program_refusals.push(c),
                Refusal::Client(d) | Refusal::ClientPrefix(d) => {
                    self.client_refusals.push(d.to_owned())
                }
            }
        }

        fn probe(&mut self, tag: &str, i: usize, id: u64, op: PlayerOp, want: Refusal) {
            let p = self.probe_spawn(tag, i, id, op);
            self.probe_finish(i, p, want);
        }

        fn entry(&self, battle: &Pubkey, i: usize) -> Option<Entry> {
            self.chain.confirmed(&[entry_key(battle, &self.player(i))])[0]
                .as_ref()
                .map(entry_of)
        }

        fn ata_amount(&self, i: usize) -> u64 {
            let p = self.player(i);
            token_amount(
                &self.chain.confirmed(&[ata(&p, &self.mint())])[0],
                &self.mint(),
                Some(&p),
            )
        }

        fn state_file(&self, role: &str, battle: &Pubkey, signer: &Pubkey) -> PathBuf {
            self.flags
                .state
                .join(format!("{role}-{battle}-{signer}.json"))
        }
    }

    /// Wait until `lock` holds a line whose pid is `r`'s (it took the lock), while `r` lives.
    fn wait_lock(lock: &Path, r: &mut Running, limit: Duration) {
        let until = Instant::now() + limit;
        let pid = r.proc.pid().to_string();
        loop {
            if let Ok(text) = fs::read_to_string(lock) {
                if text.split(' ').next() == Some(pid.as_str()) {
                    return;
                }
            }
            if let Some(status) = r.proc.exited() {
                panic!("{} exited before taking its lock: {status}", r.tag);
            }
            assert!(Instant::now() < until, "{}: no lock", r.tag);
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// The Config through the CLI (decision D2): the admin F pays and the upgrade authority U
    /// co-signs. The keeper's own key as the co-signer is refused before any network call (the
    /// keeper is never the upgrade authority); another co-signer that is not the upgrade authority
    /// is refused by the program check of admission, before any state opens (no `config-*.json`);
    /// then Config is created (Rust reads
    /// it back), again → already, and with another keeper → refused (by admission, which reads the
    /// Config the command would create: category `admission`, detail `another config`). Then the
    /// negative pin probes: a claim expecting K, or `none`, as the upgrade authority is refused at
    /// admission too.
    fn config_phase(w: &mut World) {
        let (f, k) = (w.admin(), w.keeper());
        let config = pda(&[seeds::CONFIG]).0;
        let treasury = w.treasury(&f);

        // a0. K's key co-signs, K is the expected authority and the keeper: refused offline
        // (review 4c-2 #7), nothing written.
        let argv = with_upgrade_authority(w.init_config(&w.keeper_file, &k), &k.to_string());
        let out = w.cli.run("init-config-keeper-ua", argv, PLAYER_LIMIT);
        expect_early(&out, "keypair", Some("keeper is the upgrade authority"));
        w.early_refusals
            .push(format!("keypair: {}", out.early_detail.unwrap()));
        // a. P0's key co-signs and P0 is the expected authority (one flag, replaced): admission
        // reads U in ProgramData.
        let p0 = w.player(P0);
        let argv = with_upgrade_authority(w.init_config(&w.player_files[P0], &k), &p0.to_string());
        w.admission_run("init-config-p0", &f, argv, "upgrade authority");
        assert!(
            !w.state_names().iter().any(|n| n.starts_with("config-")),
            "a refused admission opens no state: {:?}",
            w.state_names()
        );

        // b. and c.: created, then already.
        let want = json!({
            "config": config.to_string(), "admin": f.to_string(), "keeper": k.to_string(),
            "treasury": treasury.to_string(), "mint": w.mint().to_string(),
        });
        for (tag, outcome) in [
            ("init-config", "initialized"),
            ("init-config-again", "already"),
        ] {
            let argv = w.init_config(&w.upgrader_file, &k);
            let out = w.cli.run(tag, argv, CREATE_LIMIT);
            expect_ok(&out, &[outcome]);
            for (field, value) in want.as_object().unwrap() {
                assert_eq!(&out.json[field], value, "{}: {field}", out.context());
            }
            let sent = if outcome == "initialized" { 1 } else { 0 };
            assert_eq!(out.json["packets"]["sent"], sent, "{}", out.context());
            if outcome == "initialized" {
                wait_config(w.chain, "Config created", &w.mint(), (f, k, treasury));
            }
        }

        // d. Another keeper: Config exists with other values.
        let p0 = w.player(P0);
        let argv = w.init_config(&w.upgrader_file, &p0);
        w.admission_run("init-config-other-keeper", &f, argv, "another config");

        // The pin is per run: another expected authority, or `none`, refuses any command.
        let battle = battle_key(MATCH_ID);
        for (tag, pin) in [
            ("p0-claim-pin-k", k.to_string()),
            ("p0-claim-pin-none", "none".to_owned()),
        ] {
            let argv = with_upgrade_authority(w.play(P0, MATCH_ID, PlayerOp::Claim, false), &pin);
            w.admission_run(tag, &p0, argv, "upgrade authority");
            assert!(
                !w.state_file("player", &battle, &p0).exists(),
                "{tag}: no state"
            );
        }
        let names = w.state_names();
        assert_eq!(
            names,
            vec![format!("config-{config}-{f}.json")],
            "state after the Config phase"
        );
    }

    /// Phase C: battle 68 (`CANCEL_ID`), created by the keeper with a far deadline; P0 joins;
    /// P1, not the keeper, may cancel only for `timeout`, which has not come (refused client
    /// side with the time left); the keeper cancels it for a match reason (again → already); P0
    /// refunds in full.
    fn phase_c(w: &mut World) {
        let id = CANCEL_ID;
        let battle = battle_key(id);
        let vault = vault_key(&battle);
        let now = w.chain.now();
        let jd = now + JOIN_WINDOW_68;
        let out = w.cli.run("create68", w.create(id, 2, jd), CREATE_LIMIT);
        expect_ok(&out, &["created"]);
        w.parallel_ok(id, &[("p0-join68", P0, PlayerOp::Join(1), &["joined"])]);
        assert_eq!(w.ata_amount(P0), FUNDS - ENTRY, "P0 paid one ticket");

        let p1 = w.player(P1);
        let argv = w.cancel(&w.player_files[P1], id, "timeout");
        let out = w.refused_run(
            "p1-cancel68-timeout",
            &p1,
            argv,
            Refusal::ClientPrefix("not timed out: "),
        );
        let left: i64 = out.json["refusal"]["detail"]
            .as_str()
            .and_then(|d| d.strip_prefix("not timed out: "))
            .and_then(|d| d.strip_suffix(" s left"))
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("{}: seconds left", out.context()));
        let at = jd + START_TIMEOUT_SECS;
        assert!(
            left > 0 && left <= at - now,
            "{}: {left} s left of {}",
            out.context(),
            at - now
        );

        let keeper = w.keeper();
        for (tag, outcome, sent) in [
            ("cancel68", "cancelled", 1),
            ("cancel68-again", "already", 0),
        ] {
            let argv = w.cancel(&w.keeper_file, id, "match-cancelled");
            let out = w.cli.run(tag, argv, PLAYER_LIMIT);
            expect_ok(&out, &[outcome]);
            assert_eq!(out.json["battle"], battle.to_string(), "{}", out.context());
            assert_eq!(
                out.json["cancel_reason"],
                cancel_reason::MATCH_CANCELLED,
                "{}",
                out.context()
            );
            assert_eq!(out.json["packets"]["sent"], sent, "{}", out.context());
        }
        assert!(
            w.state_file("cancel", &battle, &keeper).exists(),
            "the keeper's cancel state"
        );
        w.parallel_ok(id, &[("p0-refund68", P0, PlayerOp::Refund, &["confirmed"])]);

        let mint = w.mint();
        let p0 = w.player(P0);
        let keys = [battle, vault, ata(&p0, &mint)];
        let rows = w
            .chain
            .wait_finalized("battle 68 refunded", &keys, FINALITY, |rows| {
                rows[0].as_ref().is_some_and(|a| battle_of(a).refunded == 1)
            });
        let b = battle_of(rows[0].as_ref().unwrap());
        assert_eq!(b.state, battle_state::CANCELLED);
        assert_eq!(b.cancel_reason, cancel_reason::MATCH_CANCELLED);
        assert_eq!((b.players, b.tickets, b.refunded), (1, 1, 1));
        assert_eq!(
            (b.bump, b.vault_bump),
            (u8::MAX, u8::MAX),
            "battle 68's bumps, as checked"
        );
        assert_eq!(token_amount(&rows[1], &mint, None), 0, "vault 68 empty");
        assert_eq!(
            token_amount(&rows[2], &mint, Some(&p0)),
            FUNDS,
            "P0 refunded"
        );
        assert!(
            w.entry(&battle, P0).expect("entry").refunded,
            "P0 refunded flag"
        );
    }

    /// Phase A: battle 66 with three players needed and two joined is cancelled at its deadline;
    /// both refund, a refund again is `already`, a wallet without an entry is refused.
    fn phase_a(w: &mut World) {
        let id = CANCELLED_ID;
        let battle = battle_key(id);
        let jd = w.chain.now() + JOIN_WINDOW_66;
        let out = w.cli.run("create66", w.create(id, 3, jd), CREATE_LIMIT);
        expect_ok(&out, &["created"]);
        let out = w
            .cli
            .run("create66-again", w.create(id, 3, jd), CREATE_LIMIT);
        expect_ok(&out, &["exists"]);
        let argv = w.run_cmd(id);
        let run = w.cli.spawn("run66", argv);
        let outs = w.parallel_ok(
            id,
            &[
                ("p0-join66", P0, PlayerOp::Join(1), &["joined"]),
                ("p1-join66", P1, PlayerOp::Join(1), &["joined"]),
            ],
        );
        for out in &outs {
            assert_eq!(out.json["tickets"], 1, "{}", out.context());
        }
        let now = w.chain.now();
        assert!(
            now < jd - 3,
            "battle 66 join phase overran its deadline ({now} vs {jd})"
        );
        w.probe(
            "p2-refund66",
            P2,
            id,
            PlayerOp::Refund,
            Refusal::Client("no entry"),
        );

        let limit = w.chain.wall(jd).saturating_duration_since(Instant::now()) + SETTLE_LIMIT;
        let out = w.cli.finish(run, limit);
        expect_ok(&out, &["cancelled"]);
        assert_progress(&out);
        let j = &out.json;
        assert!(num(&j["restored"]["records"]) >= 1, "{}", out.context());
        assert_eq!(j["steps"]["start"], 1, "{}", out.context());
        assert_eq!(j["parity"]["applied"], 0, "{}", out.context());

        let (b, _) = w.chain.battle_now(&battle);
        let b = b.expect("battle 66");
        assert_eq!(b.state, battle_state::CANCELLED);
        assert_eq!(b.cancel_reason, cancel_reason::TOO_FEW_PLAYERS);
        assert_eq!((b.players, b.tickets), (2, 2));

        w.parallel_ok(
            id,
            &[
                ("p0-refund66", P0, PlayerOp::Refund, &["confirmed"]),
                ("p1-refund66", P1, PlayerOp::Refund, &["confirmed"]),
            ],
        );
        w.parallel_ok(
            id,
            &[("p0-refund66-again", P0, PlayerOp::Refund, &["already"])],
        );
        let mint = w.mint();
        let (p0, p1) = (w.player(P0), w.player(P1));
        let keys = [battle, vault_key(&battle), ata(&p0, &mint), ata(&p1, &mint)];
        w.chain
            .wait_finalized("battle 66 refunded", &keys, FINALITY, |rows| {
                rows[0].as_ref().is_some_and(|a| battle_of(a).refunded == 2)
            });
        let rows = w.chain.finalized(&keys);
        assert_eq!(token_amount(&rows[1], &mint, None), 0, "vault 66 empty");
        assert_eq!(
            token_amount(&rows[2], &mint, Some(&p0)),
            FUNDS,
            "P0 refunded"
        );
        assert_eq!(
            token_amount(&rows[3], &mint, Some(&p1)),
            FUNDS,
            "P1 refunded"
        );
        for i in [P0, P1] {
            assert!(
                w.entry(&battle, i).expect("entry").refunded,
                "P{i} refunded flag"
            );
        }
    }

    /// What Phase B reports.
    struct MatchReport {
        jd: i64,
        keeper_reports: Vec<Value>,
        run1_parity: Value,
        open_late: Vec<i64>,
        close_gap_k3: i64,
        pending_open: Value,
    }

    /// Phase B: the match on battle 65.
    fn phase_b(w: &mut World) -> MatchReport {
        let id = MATCH_ID;
        let battle = battle_key(id);
        let keeper = w.keeper();
        let jd = w.chain.now() + JOIN_WINDOW_65;

        // ---- keeper: create, run#1, a second keeper command while run#1 holds the lock
        let out = w.cli.run("create65", w.create(id, 4, jd), CREATE_LIMIT);
        expect_ok(&out, &["created"]);
        let argv = w.run_cmd(id);
        let mut run1 = w.cli.spawn("run65-1", argv);
        let lock = PathBuf::from(format!(
            "{}.lock",
            w.state_file("keeper", &battle, &keeper).display()
        ));
        wait_lock(&lock, &mut run1, Duration::from_secs(30));
        let out = w
            .cli
            .run("create65-held", w.create(id, 4, jd), CREATE_LIMIT);
        expect_early(&out, "state", Some("held by a live process"));
        w.early_refusals
            .push(format!("state: {}", out.early_detail.unwrap()));

        // ---- joins, then a pick before the start
        let outs = w.parallel_ok(
            id,
            &[
                ("p0-join65", P0, PlayerOp::Join(1), &["joined"]),
                ("p1-join65", P1, PlayerOp::Join(1), &["joined"]),
                ("p2-join65", P2, PlayerOp::Join(1), &["joined"]),
                ("p3-join65", P3, PlayerOp::Join(1), &["joined"]),
            ],
        );
        for out in &outs {
            assert_eq!(out.json["tickets"], 1, "{}", out.context());
        }
        for i in 0..PLAYERS {
            assert_eq!(w.entry(&battle, i).expect("entry").tickets, 1);
            assert_eq!(w.ata_amount(i), FUNDS - ENTRY, "P{i} paid one ticket");
        }
        let outs = w.parallel_ok(
            id,
            &[("p0-join65-again", P0, PlayerOp::Join(1), &["already"])],
        );
        assert_eq!(outs[0].json["tickets"], 1, "{}", outs[0].context());

        // ---- P0 picks round 0 while the battle is still joining (review 4c-3 #2): the pick
        // waits for the keeper's start and the open, then lands in round 0's window. Started
        // right after the joins, with most of the join window left; it starts up while P2's
        // top-up runs, and its `waiting` line is checked only at the end of the join phase (review
        // 4d-2: waiting for it here would add a CLI start-up to the join phase). A `waiting` line
        // seen while the battle is still JOINING proves it waited while joining, whatever the
        // host's speed (review 4d-1 #5): the state never goes back. It holds P0's state lock until
        // it ends, so P0 runs nothing else on battle 65 meanwhile; 300 s keeps it robust on a
        // loaded host.
        let mut argv = w.play(P0, id, PlayerOp::Pick(0, 1), true);
        argv.extend(os(&[&"--max-wall-s", &"300"]));
        let mut early0 = w.cli.spawn("p0-pick0-joining", argv);

        // ---- P2's top-up to 3, SIGKILLed right after its send, then run again
        let argv = w.play(P2, id, PlayerOp::TopUp(3), true);
        let topup = w.cli.spawn("p2-topup3-killed", argv);
        let until = Instant::now() + PLAYER_LIMIT;
        w.cli.kill_on(topup, until, |e| is_sent(e, "topup-3"));
        let outs = w.parallel_ok(
            id,
            &[(
                "p2-topup3-rerun",
                P2,
                PlayerOp::TopUp(3),
                &["confirmed", "already"],
            )],
        );
        assert_eq!(outs[0].json["tickets"], 3, "{}", outs[0].context());
        let outs = w.parallel_ok(
            id,
            &[("p2-topup3-again", P2, PlayerOp::TopUp(3), &["already"])],
        );
        assert_eq!(outs[0].json["tickets"], 3, "{}", outs[0].context());
        assert_eq!(w.entry(&battle, P2).expect("entry").tickets, 3);
        assert_eq!(w.entry(&battle, P0).expect("entry").tickets, 1);
        assert_eq!(
            w.ata_amount(P2),
            FUNDS - 3 * ENTRY,
            "P2 bought exactly to 3"
        );
        assert_eq!(w.ata_amount(P0), FUNDS - ENTRY, "P0 bought one");
        w.cli
            .wait_progress(&mut early0, Instant::now() + PLAYER_LIMIT, |e| {
                e["event"] == "waiting" && e["reason"] == "round not open"
            });
        let (b, now) = w.chain.battle_now(&battle);
        assert_eq!(
            b.expect("battle 65").state,
            battle_state::JOINING,
            "p0-pick0-joining waited while joining ({}s before JD)",
            jd - now
        );
        assert!(now < jd - 3, "join phase overran JD ({now} vs {jd})");
        eprintln!("battle_localhost: join phase done {}s before JD", jd - now);

        // ---- round 0
        let (b, _) = w.chain.wait_chain(
            "round 0 open",
            &battle,
            jd + OPEN_SLACK,
            &mut [&mut run1],
            |b, now| pickable(b, 0, now),
        );
        assert_eq!(b.tickets, MATCH_TICKETS);
        w.parallel_ok(
            id,
            &[
                ("p1-pick0", P1, PlayerOp::Pick(0, 1), &["confirmed"]),
                ("p2-pick0", P2, PlayerOp::Pick(0, 1), &["confirmed"]),
                ("p3-pick0", P3, PlayerOp::Pick(0, 2), &["confirmed"]),
            ],
        );
        let out = w.cli.finish(early0, PLAYER_LIMIT);
        expect_ok(&out, &["confirmed"]);
        assert_early_pick(&out, "pick-0");
        for (i, want) in [(P0, 1), (P1, 1), (P2, 1), (P3, 2)] {
            assert_eq!(
                w.entry(&battle, i).expect("entry").picks[0],
                want,
                "P{i} pick 0"
            );
        }
        w.parallel_ok(
            id,
            &[("p0-pick0-again", P0, PlayerOp::Pick(0, 1), &["already"])],
        );
        w.probe(
            "p0-pick0-other",
            P0,
            id,
            PlayerOp::Pick(0, 2),
            Refusal::Client("picked another outcome"),
        );
        // A top-up while LIVE is refused client side (operations.ts: not taking entries).
        w.probe(
            "p3-topup2-live",
            P3,
            id,
            PlayerOp::TopUp(2),
            Refusal::Client("Battle top-up refused: the battle is not taking entries"),
        );

        // ---- round 0 applied at JD+50
        let (b, _) = w.chain.wait_chain(
            "round 0 applied",
            &battle,
            jd + EVENT_AT[0],
            &mut [&mut run1],
            |b, _| b.rounds_len > 0 && b.rounds[0].status == round_status::APPLIED,
        );
        let r = &b.rounds[0];
        assert_eq!((r.reason, r.winner), (Reason::Counted as u8, 1), "round 0");
        assert_eq!(r.tally, TALLY[0], "round 0 tally");
        assert_eq!((b.alive, b.alive_wallets), (5, 3), "after round 0");
        assert_eq!(r.fee, FEES[0], "round 0 fee");

        // ---- the penalty at JD+62 closes rounds 1 and 2 live: P3 (out) gets WindowClosed,
        // not PlayerOut, so the close landed.
        let (b, now) = w.chain.wait_chain(
            "round 2 closed early",
            &battle,
            jd + PENALTY_AT + 17,
            &mut [&mut run1],
            |b, now| {
                let r = &b.rounds[2];
                b.rounds_len > 2
                    && r.status == round_status::OPEN
                    && r.window_end < r.open_ts + 30
                    && now >= r.window_end
            },
        );
        assert!(now < jd + HALFTIME_AT - 10, "round 2 probe too late");
        assert!(
            b.rounds[1].window_end < b.rounds[1].open_ts + 30,
            "round 1 closed early"
        );
        w.probe(
            "p3-pick2-closed",
            P3,
            id,
            PlayerOp::Pick(2, 1),
            Refusal::Program(code(BattleError::WindowClosed)),
        );

        // ---- halftime at JD+112: a claim is refused before the end
        w.chain.wait_chain(
            "halftime",
            &battle,
            jd + HALFTIME_AT,
            &mut [&mut run1],
            |b, _| b.phase == 2 && b.steps_len == 5,
        );
        w.probe(
            "p0-claim-early",
            P0,
            id,
            PlayerOp::Claim,
            Refusal::Client("not final"),
        );

        // ---- restart 1: SIGTERM run#1 once; it stops at its next step and releases its lock
        run1.proc.signal(libc::SIGTERM);
        let out = w.cli.finish(run1, SETTLE_LIMIT);
        assert!(
            out.outcome() == "stopped" && out.exit() == Some(1),
            "{}",
            out.context()
        );
        assert_parity(&out.json, 4, &out.tag);
        assert_progress(&out);
        assert!(num(&out.json["steps"]["open"]) >= 4, "{}", out.context());
        assert!(num(&out.json["steps"]["close"]) >= 3, "{}", out.context());
        assert!(!lock.exists(), "run#1 released its lock");
        let run1_parity = out.json["parity"].clone();
        let mut keeper_reports = vec![out.json.clone()];
        let mut opened = vec![opened_rounds(&out.progress, &out.tag)];

        // ---- restart 2: run#2 is SIGKILLed right after `sent open-4`; run#3 takes the dead lock
        let argv = w.run_cmd(id);
        let run2 = w.cli.spawn("run65-2", argv);
        let run2_pid = run2.proc.pid().to_string();
        let until = w.chain.wall(jd + PLANNED_OPEN[4] + OPEN_SLACK);
        let events = w.cli.kill_on(run2, until, |e| is_sent(e, "open-4"));
        assert!(
            !events.iter().any(|e| is_sent(e, "open-5")),
            "run#2 got past open-4 before the kill"
        );
        opened.push(opened_rounds(&events, "run65-2"));
        let held = fs::read_to_string(&lock).expect("run#2's lock is left behind");
        assert_eq!(
            held.split(' ').next(),
            Some(run2_pid.as_str()),
            "run#2's lock"
        );
        let argv = w.run_cmd(id);
        let mut run3 = w.cli.spawn("run65-3", argv);

        // ---- round 4 (and round 5 right after): picks; P3 is out
        let (b, now) = w.chain.wait_chain(
            "round 4 open",
            &battle,
            jd + PLANNED_OPEN[4] + OPEN_SLACK,
            &mut [&mut run3],
            |b, now| pickable(b, 4, now),
        );
        assert!(
            now < b.rounds[4].window_end - 5,
            "round 4 window too short for the probe"
        );
        let probe = w.probe_spawn("p3-pick4-out", P3, id, PlayerOp::Pick(4, 1));
        w.parallel_ok(
            id,
            &[
                ("p0-pick4", P0, PlayerOp::Pick(4, 2), &["confirmed"]),
                ("p1-pick4", P1, PlayerOp::Pick(4, 1), &["confirmed"]),
                ("p2-pick4", P2, PlayerOp::Pick(4, 2), &["confirmed"]),
            ],
        );
        w.probe_finish(P3, probe, Refusal::Program(code(BattleError::PlayerOut)));
        w.chain.wait_chain(
            "round 5 open",
            &battle,
            jd + PLANNED_OPEN[5] + OPEN_SLACK,
            &mut [&mut run3],
            |b, now| pickable(b, 5, now),
        );
        w.parallel_ok(
            id,
            &[
                ("p0-pick5", P0, PlayerOp::Pick(5, 2), &["confirmed"]),
                ("p2-pick5", P2, PlayerOp::Pick(5, 2), &["confirmed"]),
            ],
        );
        // P0 picks round 6 about 40 s before it opens (review 4c-2 #1): the pick waits for the
        // open, then lands in the window. A wall bound of 300 s keeps it robust on a loaded host.
        let (b, _) = w.chain.battle_now(&battle);
        assert!(
            b.expect("battle 65").rounds_len <= 6,
            "round 6 opened before the early pick"
        );
        let mut argv = w.play(P0, id, PlayerOp::Pick(6, 3), true);
        argv.extend(os(&[&"--max-wall-s", &"300"]));
        let early6 = w.cli.spawn("p0-pick6-early", argv);

        // ---- JD+212: round 4 applied (P1 out), round 6 open
        let (b, now) = w.chain.wait_chain(
            "round 4 applied and round 6 open",
            &battle,
            jd + PLANNED_OPEN[6] + OPEN_SLACK,
            &mut [&mut run3],
            |b, now| b.rounds[4].status == round_status::APPLIED && pickable(b, 6, now),
        );
        assert_eq!(b.rounds[4].tally, TALLY[4], "round 4 tally");
        assert_eq!(b.rounds[4].bonus, 0, "no bonus: 3 x 4 >= 5");
        assert!(
            now < b.rounds[6].window_end - 5,
            "round 6 window too short for the probe"
        );
        let probe = w.probe_spawn("p1-pick6-out", P1, id, PlayerOp::Pick(6, 1));
        w.parallel_ok(
            id,
            &[("p2-pick6", P2, PlayerOp::Pick(6, 3), &["confirmed"])],
        );
        w.probe_finish(P1, probe, Refusal::Program(code(BattleError::PlayerOut)));
        let out = w.cli.finish(early6, PLAYER_LIMIT);
        expect_ok(&out, &["confirmed"]);
        assert_early_pick(&out, "pick-6");
        assert_eq!(
            w.entry(&battle, P0).expect("entry").picks[6],
            3,
            "P0 pick 6"
        );

        // ---- JD+262: full time, finalize; run#3 ends done with full parity
        let limit = w
            .chain
            .wall(jd + FULL_TIME_AT)
            .saturating_duration_since(Instant::now())
            + SETTLE_LIMIT;
        let out = w.cli.finish(run3, limit);
        expect_ok(&out, &["done"]);
        assert_progress(&out);
        let j = &out.json;
        assert_parity(j, ROUNDS as u64, &out.tag);
        assert_eq!(j["skipped"], 0, "{}", out.context());
        assert!(num(&j["steps"]["end"]) >= 1, "{}", out.context());
        assert!(num(&j["steps"]["finalize"]) >= 1, "{}", out.context());
        // open-4 is persisted before its `sent` event: `pending_open == 4` is what proves that
        // run#3 restored it as pending. Smoke check only: run#3 usually reads after open-4
        // landed and never acts on it; if it does act, it may only resend, wait for or see
        // the restored attempt land, never build or send a new one.
        assert!(num(&j["restored"]["records"]) > 0, "{}", out.context());
        let pending_open = j["restored"]["pending_open"].clone();
        assert_eq!(pending_open, 4, "{}: pending_open", out.context());
        for e in out.progress.iter().filter(|e| e["op"] == "open-4") {
            assert!(
                ["resent", "waiting", "landed"].contains(&e["event"].as_str().unwrap_or("")),
                "run#3 acted on open-4 other than through the restored attempt: {e}"
            );
        }
        keeper_reports.push(j.clone());
        assert!(!lock.exists(), "run#3 released the lock it took over");
        opened.push(opened_rounds(&out.progress, &out.tag));
        // Every pickable round was announced to the players: at least one `opened` per round
        // across the keeper runs (a restarted run announces again what it first sees pickable),
        // once per run. Round 3 is closed at its open (a closing event before its planned open):
        // never announced (review 4c-3 #1). Rounds 1 and 2 open at JD+50 and the penalty closes
        // them at JD+62: announced when a keeper read showed them open before it, so required
        // only for an open READ_LAG before it, and never for one at or after it (review 4d-1 #4:
        // on a loaded host a late open is closed by the first read that shows it).
        let (b, _) = w.chain.battle_now(&battle);
        let b = b.expect("battle 65");
        let close_at = jd + PENALTY_AT;
        for k in 0..ROUNDS {
            let announced = opened.iter().any(|run| run.contains(&k));
            let open_ts = b.rounds[k].open_ts;
            match k {
                3 => assert!(!announced, "round 3 announced: {opened:?}"),
                1 | 2 if open_ts + READ_LAG < close_at => assert!(
                    announced,
                    "round {k} opened {}s before the penalty, not announced: {opened:?}",
                    close_at - open_ts
                ),
                1 | 2 if open_ts >= close_at => assert!(
                    !announced,
                    "round {k} opened at or after the penalty, announced: {opened:?}"
                ),
                1 | 2 => eprintln!(
                    "battle_localhost: round {k} opened {}s before the penalty: announced {announced}",
                    close_at - open_ts
                ),
                _ => assert!(announced, "round {k} not announced: {opened:?}"),
            }
        }
        eprintln!("battle_localhost: opened per keeper run {opened:?}");

        // ---- claims
        w.parallel_ok(
            id,
            &[
                ("p0-claim", P0, PlayerOp::Claim, &["confirmed"]),
                ("p2-claim", P2, PlayerOp::Claim, &["confirmed"]),
            ],
        );
        let p1 = w.probe_spawn("p1-claim-out", P1, id, PlayerOp::Claim);
        let p3 = w.probe_spawn("p3-claim-out", P3, id, PlayerOp::Claim);
        w.probe_finish(P1, p1, Refusal::Program(code(BattleError::PlayerOut)));
        w.probe_finish(P3, p3, Refusal::Program(code(BattleError::PlayerOut)));
        w.parallel_ok(id, &[("p0-claim-again", P0, PlayerOp::Claim, &["already"])]);
        w.probe(
            "p0-refund-final",
            P0,
            id,
            PlayerOp::Refund,
            Refusal::Client("not cancelled"),
        );

        let (b, _) = w.chain.battle_now(&battle);
        let b = b.expect("battle 65");
        let open_late: Vec<i64> = (0..ROUNDS)
            .map(|k| b.rounds[k].open_ts - (jd + PLANNED_OPEN[k]))
            .collect();
        MatchReport {
            jd,
            keeper_reports,
            run1_parity,
            open_late,
            close_gap_k3: b.rounds[3].window_end - b.rounds[3].open_ts,
            pending_open,
        }
    }

    /// Battle 65, its entries and every token account at the end (finalized), conservation, and
    /// the CLI's state dir.
    fn final_checks(w: &World, m: &MatchReport, journal_sha256: &str) {
        let jd = m.jd;
        let battle = battle_key(MATCH_ID);
        let cancelled = battle_key(CANCELLED_ID);
        let by_keeper = battle_key(CANCEL_ID);
        let mint = w.mint();
        let (f, f2) = (w.admin(), w.keys.admin2.pubkey());
        let mut keys = vec![
            battle,
            vault_key(&battle),
            vault_key(&cancelled),
            w.treasury(&f),
            mint,
        ];
        for i in 0..PLAYERS {
            keys.push(entry_key(&battle, &w.player(i)));
        }
        for i in 0..PLAYERS {
            keys.push(ata(&w.player(i), &mint));
        }
        keys.extend([vault_key(&by_keeper), w.treasury(&f2)]);
        let rows = w
            .chain
            .wait_finalized("claims finalized", &keys, FINALITY, |rows| {
                rows[0]
                    .as_ref()
                    .is_some_and(|a| battle_of(a).claimed == SURVIVOR_TICKETS)
            });
        let b = battle_of(rows[0].as_ref().unwrap());
        assert_eq!((b.state, b.phase), (battle_state::FINAL, 2), "final");
        assert_eq!((b.players, b.tickets), (PLAYERS as u32, MATCH_TICKETS));
        assert_eq!(
            (b.alive, b.alive_wallets),
            (SURVIVOR_TICKETS, 2),
            "survivors"
        );
        assert_eq!((b.claimed, b.refunded), (SURVIVOR_TICKETS, 0));
        assert_eq!(
            (b.pot, b.fee_total, b.prize, b.dust),
            (POT, FEE_TOTAL, PRIZE, DUST),
            "money"
        );
        assert_eq!(usize::from(b.rounds_len), ROUNDS);
        assert_eq!(b.open_count, 0);
        assert_eq!(usize::from(b.steps_len), STEPS.len());
        assert_eq!(b.steps[..STEPS.len()], STEPS);
        assert_eq!(usize::from(b.last_round_plus_one), ROUNDS);
        assert_eq!(b.last_event_ts, jd + FULL_TIME_AT);
        assert_eq!((b.fee_withdrawn, b.cancel_reason), (1, 0), "fee withdrawn");
        assert_eq!((b.entry_amount, b.min_players), (ENTRY, PLAYERS as u32));
        assert_eq!(b.join_deadline, jd);
        assert_eq!((b.window_secs, b.delta_secs), (30, 5));
        assert_eq!(
            hex(&b.match_id),
            journal_sha256,
            "match id = journal sha256"
        );
        assert_eq!(hex(&b.rules_hash), w.rules_hash, "rules hash");
        for k in 0..ROUNDS {
            let r = &b.rounds[k];
            assert_eq!(r.status, round_status::APPLIED, "round {k} applied");
            assert_eq!(r.reason, REASON[k] as u8, "round {k} reason");
            assert_eq!(r.winner, WINNER[k], "round {k} winner");
            assert_eq!(r.majority, MAJORITY[k], "round {k} majority");
            assert_eq!(r.bonus, 0, "round {k} bonus");
            assert_eq!(r.fee, ROUND_FEE[k], "round {k} fee");
            assert_eq!(r.tally, TALLY[k], "round {k} tally");
            assert_eq!(r.event_ts, jd + EVENT_AT[k], "round {k} event time");
            assert_eq!(r.open_half, OPEN_HALF[k], "round {k} open half");
            assert!(
                m.open_late[k] < OPEN_SLACK,
                "round {k} opened {} s late: server load (an open past its slack makes a first-window void)",
                m.open_late[k]
            );
        }
        for k in [1, 2] {
            let r = &b.rounds[k];
            assert!(
                (jd + PENALTY_AT..=jd + PENALTY_AT + 10).contains(&r.window_end)
                    && r.window_end < r.open_ts + 30,
                "round {k} closed live at the penalty: window_end {} (JD {jd})",
                r.window_end
            );
        }
        assert!(
            b.rounds[3].window_end < b.rounds[3].open_ts + 30,
            "round 3 closed at its open"
        );

        for i in 0..PLAYERS {
            let e = entry_of(rows[5 + i].as_ref().expect("entry"));
            assert_eq!(e.player, w.player(i));
            assert_eq!(e.tickets, TICKETS[i], "P{i} tickets");
            assert_eq!(e.picks[..ROUNDS], PICKS[i], "P{i} picks");
            assert!(
                e.picks[ROUNDS..].iter().all(|&p| p == 0),
                "P{i} later picks"
            );
            assert_eq!(e.claimed, CLAIMED[i], "P{i} claimed");
            assert!(!e.refunded, "P{i} not refunded");
            if CLAIMED[i] {
                assert_eq!(
                    (e.lives, usize::from(e.cursor)),
                    (1, STEPS.len()),
                    "P{i} synced"
                );
            }
        }

        let ata_want = [
            FUNDS - ENTRY + PRIZE,
            FUNDS - ENTRY,
            FUNDS - 3 * ENTRY + 3 * PRIZE,
            FUNDS - ENTRY,
        ];
        let mut total = 0;
        for i in 0..PLAYERS {
            let amount = token_amount(&rows[5 + PLAYERS + i], &mint, Some(&w.player(i)));
            assert_eq!(amount, ata_want[i], "P{i} tokens");
            total += amount;
        }
        let vault = token_amount(&rows[1], &mint, None);
        assert_eq!(vault, 0, "vault 65 emptied by withdraw_fee");
        let vault66 = token_amount(&rows[2], &mint, None);
        assert_eq!(vault66, 0, "vault 66 empty");
        let treasury = token_amount(&rows[3], &mint, Some(&f));
        assert_eq!(
            treasury,
            FEE_TOTAL + DUST,
            "the treasury ATA(F) holds fees and dust"
        );
        let vault68 = token_amount(&rows[5 + 2 * PLAYERS], &mint, None);
        assert_eq!(vault68, 0, "vault 68 empty");
        let treasury2 = token_amount(&rows[6 + 2 * PLAYERS], &mint, Some(&f2));
        assert_eq!(treasury2, 0, "F2's treasury got nothing");
        total += vault + vault66 + treasury + vault68 + treasury2;
        let m_row = rows[4].as_ref().expect("mint");
        let supply = u64::from_le_bytes(m_row.data[36..44].try_into().unwrap());
        assert_eq!(supply, PLAYERS as u64 * FUNDS, "mint supply");
        assert_eq!(
            total, supply,
            "every token is in a wallet, a vault or the treasury"
        );

        // The durable state: exactly the per-(role, subject, signer) files, 0600 JSON, nothing
        // left by the killed runs (no lock, temp, link or aside file). A command refused at
        // admission opened none; one refused later by the chain did.
        let keeper = w.keeper();
        let config = pda(&[seeds::CONFIG]).0;
        let mut want: Vec<String> = vec![
            format!("keeper-{cancelled}-{keeper}.json"),
            format!("keeper-{battle}-{keeper}.json"),
            format!("keeper-{by_keeper}-{keeper}.json"),
            format!("player-{by_keeper}-{}.json", w.player(P0)),
            format!("cancel-{by_keeper}-{keeper}.json"),
            format!("cancel-{by_keeper}-{}.json", w.player(P1)),
            format!("config-{config}-{f}.json"),
            format!("fee-{battle}-{f}.json"),
            format!("fee-{battle}-{keeper}.json"),
            format!("fee-{cancelled}-{f}.json"),
        ];
        for i in [P0, P1, P2] {
            want.push(format!("player-{cancelled}-{}.json", w.player(i)));
        }
        for i in 0..PLAYERS {
            want.push(format!("player-{battle}-{}.json", w.player(i)));
        }
        want.sort();
        let got = w.state_names();
        assert_eq!(
            got, want,
            "state dir: no .lock, .tmp-*, .new-* or .stale-* left"
        );
        for name in &got {
            let path = w.flags.state.join(name);
            let meta = fs::symlink_metadata(&path).unwrap();
            assert!(meta.is_file(), "{name} is a plain file");
            assert_eq!(meta.permissions().mode() & 0o777, 0o600, "{name} mode");
            let text = fs::read_to_string(&path).unwrap();
            assert!(
                serde_json::from_str::<Value>(&text).is_ok(),
                "{name} is JSON"
            );
        }
    }

    /// The fees through the CLI, once every prize is paid: K, not the admin, is refused on battle
    /// 65 first (withdraw-fee decides "done" before the admin check, so after F's withdrawal K
    /// would read `already`); F withdraws its fees and dust to the treasury ATA(F), again →
    /// already; battle 66, cancelled, has no fee.
    fn fees(w: &mut World) {
        let battle = battle_key(MATCH_ID);
        let vault = vault_key(&battle);
        let mint = w.mint();
        let f = w.admin();
        let treasury = w.treasury(&f);
        let keys = [battle, vault, treasury];
        let rows = w
            .chain
            .wait_finalized("claims finalized", &keys, FINALITY, |rows| {
                rows[0]
                    .as_ref()
                    .is_some_and(|a| battle_of(a).claimed == SURVIVOR_TICKETS)
            });
        assert_eq!(
            token_amount(&rows[1], &mint, None),
            FEE_TOTAL + DUST,
            "vault 65 holds fees and dust before withdraw-fee"
        );
        assert_eq!(
            token_amount(&rows[2], &mint, Some(&f)),
            0,
            "treasury before withdraw-fee"
        );

        let k = w.keeper();
        let argv = w.withdraw_fee(&w.keeper_file, MATCH_ID);
        w.refused_run("k-withdraw65", &k, argv, Refusal::Client("not the admin"));
        let amount = (FEE_TOTAL + DUST).to_string();
        for (tag, outcome, sent) in [
            ("withdraw65", "withdrawn", 1),
            ("withdraw65-again", "already", 0),
        ] {
            let argv = w.withdraw_fee(&w.admin_file, MATCH_ID);
            let out = w.cli.run(tag, argv, PLAYER_LIMIT);
            expect_ok(&out, &[outcome]);
            assert_eq!(out.json["battle"], battle.to_string(), "{}", out.context());
            assert_eq!(out.json["amount"], amount, "{}", out.context());
            assert_eq!(
                out.json["treasury"],
                treasury.to_string(),
                "{}",
                out.context()
            );
            assert_eq!(out.json["packets"]["sent"], sent, "{}", out.context());
        }
        let argv = w.withdraw_fee(&w.admin_file, CANCELLED_ID);
        w.refused_run("withdraw66", &f, argv, Refusal::Client("cancelled: no fee"));
        w.chain
            .wait_finalized("fees withdrawn", &[treasury], FINALITY, |rows| {
                token_amount(&rows[0], &mint, Some(&f)) == FEE_TOTAL + DUST
            });
    }

    /// The Config rotations at the end, through the CLI: F keeps the admin and hands the keeper to
    /// K2 (again → already), then hands the admin over to F2, who co-signs, with the keeper back to
    /// K (a rerun by F → already: "done" is read before the admin check). Rust reads each Config.
    fn rotations(w: &mut World) {
        let mint = w.mint();
        let (f, f2) = (w.admin(), w.keys.admin2.pubkey());
        let (k, k2) = (w.keeper(), w.keys.keeper2);
        let config = pda(&[seeds::CONFIG]).0;
        let f2_key = w.admin2_file.clone();
        let steps: [(&str, Pubkey, Pubkey, Option<&Path>, &str); 4] = [
            ("set-config-k2", f, k2, None, "set"),
            ("set-config-k2-again", f, k2, None, "already"),
            ("set-config-f2", f2, k, Some(&f2_key), "set"),
            ("set-config-f2-again", f2, k, Some(&f2_key), "already"),
        ];
        for (tag, admin, keeper, admin_key, outcome) in steps {
            let argv = set_config_argv(
                &w.flags,
                &w.admin_file,
                &admin.to_string(),
                &keeper.to_string(),
                admin_key,
            );
            let out = w.cli.run(tag, argv, PLAYER_LIMIT);
            expect_ok(&out, &[outcome]);
            let treasury = w.treasury(&admin);
            let want = json!({
                "config": config.to_string(), "admin": admin.to_string(),
                "keeper": keeper.to_string(), "treasury": treasury.to_string(),
            });
            for (field, value) in want.as_object().unwrap() {
                assert_eq!(&out.json[field], value, "{}: {field}", out.context());
            }
            let sent = if outcome == "set" { 1 } else { 0 };
            assert_eq!(out.json["packets"]["sent"], sent, "{}", out.context());
            wait_config(w.chain, tag, &mint, (admin, keeper, treasury));
        }
    }

    /// The program made final: U sets its upgrade authority to none (loader-v3 `SetAuthority`
    /// without a new authority, from Rust), which rewrites only the serialized option, so the old
    /// key stays in ProgramData's bytes 13..45; a `withdraw-fee --upgrade-authority none` still
    /// admits the program (decision D7) and reads battle 65 as done. Returns whether the old key
    /// stayed.
    fn final_pin(w: &mut World) -> bool {
        let program_data = program_data_address(&ID);
        let u = w.keys.upgrader.pubkey();
        let ix = Instruction {
            program_id: LOADER_V3,
            accounts: vec![
                AccountMeta::new(program_data, false),
                AccountMeta::new_readonly(u, true),
            ],
            data: 4u32.to_le_bytes().to_vec(),
        };
        let signature = w
            .chain
            .send(&w.keys.funder, &[&w.keys.upgrader], &[ix], SETUP_LIMIT);
        w.chain.finalize(&[signature]);
        let rows = w.chain.finalized(&[program_data]);
        let data = &rows[0].as_ref().expect("ProgramData").data;
        assert_eq!(data[12], 0, "no upgrade authority");
        let stale = &data[13..45] == u.as_ref();
        // D7's premise, on a real loader: the run below must exercise the stale-bytes accept.
        assert!(
            stale,
            "Agave 3.1.10 SetAuthority(None) keeps the old key in ProgramData[13..45]"
        );

        w.cli.deployment["upgrade_authority"] = Value::Null;
        let argv = with_upgrade_authority(w.withdraw_fee(&w.admin_file, MATCH_ID), "none");
        let out = w.cli.run("withdraw65-final", argv, PLAYER_LIMIT);
        expect_ok(&out, &["already"]);
        assert_eq!(out.json["packets"]["sent"], 0, "{}", out.context());
        stale
    }

    // ------------------------------------------------------------------ 9. compute units

    /// The ATA create when the account exists already (no nested call), kept apart from the
    /// creating path, which is the `cu` shape.
    const ATA_SHAPE: &str = "battle_create_ata_idempotent";
    const ATA_EXISTS: &str = "battle_create_ata_idempotent_exists";
    /// Every shape the cycle executes: every Battle instruction and the ATA create's two paths.
    const CENSUS_SHAPES: [&str; 19] = [
        "battle_add_tickets",
        "battle_cancel",
        "battle_claim_prize",
        "battle_close_window",
        ATA_SHAPE,
        ATA_EXISTS,
        "battle_create_battle",
        "battle_end_match",
        "battle_finalize",
        "battle_halftime",
        "battle_init_config",
        "battle_join",
        "battle_open_round",
        "battle_refund",
        "battle_resolve_round",
        "battle_set_config",
        "battle_start_battle",
        "battle_submit_pick",
        "battle_withdraw_fee",
    ];
    const COMPUTE_BUDGET: Pubkey = pubkey!("ComputeBudget111111111111111111111111111111");
    /// What a compute-budget instruction costs; it logs no `consumed` line. Pinned against every
    /// receipt's `computeUnitsConsumed`.
    const BUILTIN_CU: u64 = 150;
    /// The two compute-budget instructions (limit and price) a packet starts with: they draw on
    /// the packet's limit but are outside the instruction's own total.
    const BUDGET_IXS_CU: u64 = 2 * BUILTIN_CU;
    /// Shapes whose cost does not depend on the battle state: on the validator they cost exactly
    /// their LiteSVM row in `reports/battle/cu_profile.json` (a whole transaction, so with the
    /// budget instructions) minus `BUDGET_IXS_CU`, because both run the same cost model.
    const STATE_FREE: [&str; 3] = [
        "battle_init_config",
        "battle_start_battle",
        "battle_finalize",
    ];
    /// The payouts the CLI sends behind an ATA create in one packet.
    const PAYOUTS: [&str; 2] = ["battle_claim_prize", "battle_refund"];

    /// One shape on the real validator: the largest total of an instruction (its `Program <id>
    /// consumed N of M compute units` line at depth 1), the largest sum of the SPL Token
    /// `consumed` lines nested in one, and how many the cycle executed.
    #[derive(Clone, Copy, Default)]
    struct CuRow {
        total: u64,
        token: u64,
        n: u64,
    }

    #[derive(Default)]
    struct Census {
        shapes: BTreeMap<String, CuRow>,
        /// Per payout shape, the largest ATA create + payout + budget instructions of a packet.
        packets: BTreeMap<String, u64>,
        receipts: u64,
        /// Receipts whose `computeUnitsConsumed` was checked against their logs (every one with
        /// no top-level builtin besides the compute-budget instructions).
        pinned: u64,
        /// The CLI's receipts, and how many of them were pinned (all: the CLI sends no builtin).
        cli_receipts: u64,
        cli_pinned: u64,
        /// The most compute-budget instructions in one transaction.
        budget_max: u64,
        failed: u64,
        unlanded: u64,
        /// The CLI's expired attempts (proven gone, or failed on chain: `act` expires both), and
        /// those with a receipt: executed (a double send) or failed.
        expired: u64,
        expired_landed: u64,
        expired_failed: u64,
    }

    /// One transaction's logs, by top-level instruction.
    #[derive(Default)]
    struct TxCu {
        /// (shape, total, token) of every top-level Battle instruction and ATA create.
        shapes: Vec<(String, u64, u64)>,
        /// The sum of every top-level `consumed` line (any program).
        consumed: u64,
        /// Top-level compute-budget instructions.
        budget: u64,
        /// Other top-level instructions without a `consumed` line (builtins such as System).
        builtins: u64,
    }

    /// `AddTickets` → `add_tickets` (Anchor logs the instruction name in CamelCase).
    fn snake(name: &str) -> String {
        let mut out = String::new();
        for (i, c) in name.chars().enumerate() {
            if c.is_ascii_uppercase() {
                if i > 0 {
                    out.push('_');
                }
                out.push(c.to_ascii_lowercase());
            } else {
                out.push(c);
            }
        }
        out
    }

    /// Parse one transaction's logs: every top-level instruction's total, and for a Battle
    /// instruction or an ATA create its shape and the SPL Token CU nested in it.
    fn tx_cu(logs: &[&str]) -> TxCu {
        let (battle, token, ata, budget) = (
            ID.to_string(),
            TOKEN.to_string(),
            ASSOCIATED_TOKEN.to_string(),
            COMPUTE_BUDGET.to_string(),
        );
        let mut tx = TxCu::default();
        // The open invocations; for the top-level one, its name (Battle), total, the token CU
        // nested in it, whether it called anything and whether it logged a total.
        let mut stack: Vec<String> = Vec::new();
        let (mut name, mut total, mut token_cu, mut nested, mut counted) =
            (None, 0u64, 0u64, false, false);
        for line in logs {
            if let Some(rest) = line.strip_prefix("Program log: Instruction: ") {
                if stack.len() == 1 && stack[0] == battle && name.is_none() {
                    name = Some(snake(rest.trim()));
                }
                continue;
            }
            let Some(rest) = line.strip_prefix("Program ") else {
                continue;
            };
            let mut words = rest.split(' ');
            let (Some(id), Some(verb)) = (words.next(), words.next()) else {
                continue;
            };
            match verb {
                "invoke" => {
                    if stack.is_empty() {
                        (name, total, token_cu, nested, counted) = (None, 0, 0, false, false);
                    } else {
                        nested = true;
                    }
                    stack.push(id.to_owned());
                }
                "consumed" => {
                    let n: u64 = words
                        .next()
                        .and_then(|w| w.parse().ok())
                        .unwrap_or_else(|| panic!("consumed line: {line}"));
                    if stack.len() == 1 {
                        (total, counted) = (n, true);
                    } else if id == token {
                        token_cu += n;
                    }
                }
                "success" | "failed:" => {
                    assert_eq!(stack.pop().as_deref(), Some(id), "program log nesting");
                    if !stack.is_empty() {
                        continue;
                    }
                    if counted {
                        tx.consumed += total;
                    } else if id == budget {
                        tx.budget += 1;
                    } else {
                        tx.builtins += 1;
                    }
                    if id == battle {
                        let name = name.take().expect("a Battle instruction logs its name");
                        tx.shapes.push((format!("battle_{name}"), total, token_cu));
                    } else if id == ata {
                        let shape = if nested { ATA_SHAPE } else { ATA_EXISTS };
                        tx.shapes.push((shape.to_owned(), total, token_cu));
                    }
                }
                _ => {}
            }
        }
        assert!(stack.is_empty(), "unbalanced program log");
        tx
    }

    impl Census {
        fn note(&mut self, shape: String, total: u64, token: u64) {
            let row = self.shapes.entry(shape).or_default();
            row.total = row.total.max(total);
            row.token = row.token.max(token);
            row.n += 1;
        }

        /// Per payout shape, the largest packet (ATA create, payout and budget instructions) and
        /// the sum of the two limits it runs under: reported, implied by the per-shape rule.
        fn payouts_json(&self) -> Value {
            Value::Object(
                self.packets
                    .iter()
                    .map(|(s, packet)| {
                        let limit = cu::requested_limit(ATA_SHAPE).unwrap()
                            + cu::requested_limit(s).expect("a payout limit");
                        (s.clone(), json!({"packet": packet, "limit": limit}))
                    })
                    .collect(),
            )
        }

        /// `{shape: {"total": n, "token": n}}`, as the report carries it.
        fn json(&self) -> Value {
            Value::Object(
                self.shapes
                    .iter()
                    .map(|(s, r)| (s.clone(), json!({"total": r.total, "token": r.token})))
                    .collect(),
            )
        }
    }

    /// Every packet the CLI signed, from its state files (they hold public packets and statuses,
    /// no key): the live ones, and the expired ones (proven gone, or failed on chain).
    fn cli_signatures(state: &Path) -> (Vec<[u8; 64]>, Vec<[u8; 64]>) {
        let (mut live, mut gone) = (Vec::new(), Vec::new());
        for entry in fs::read_dir(state).unwrap() {
            let doc: Value =
                serde_json::from_str(&fs::read_to_string(entry.unwrap().path()).unwrap()).unwrap();
            let expired: Vec<&str> = doc["expired"]
                .as_array()
                .expect("expired ids")
                .iter()
                .filter_map(Value::as_str)
                .collect();
            for r in doc["records"].as_array().expect("records") {
                let Some(packet) = r["packet"].as_str() else {
                    continue;
                };
                let out = if expired.contains(&r["id"].as_str().unwrap_or("")) {
                    &mut gone
                } else {
                    &mut live
                };
                let packet: Value = serde_json::from_str(packet).expect("packet JSON");
                let bytes = bs58::decode(packet["signature"].as_str().expect("signature"))
                    .into_vec()
                    .unwrap();
                let signature: [u8; 64] = bytes.try_into().expect("64-byte signature");
                if !out.contains(&signature) {
                    out.push(signature);
                }
            }
        }
        (live, gone)
    }

    /// The finalized receipt's logs of every signature of the setup and of the CLI's live
    /// attempts; one that never landed or failed is counted (and refused by `check_census`).
    /// Each expired attempt is looked up once (long final by now): a receipt without an error
    /// is a double send, one with an error a failure `act` expired.
    fn census(chain: &Chain, setup: &[[u8; 64]], cli: &[[u8; 64]], gone: &[[u8; 64]]) -> Census {
        let mut c = Census::default();
        for signature in gone {
            c.expired += 1;
            let receipt = chain.retry("receipt", || {
                chain
                    .rpc
                    .transaction_receipt(signature, &Commitment::Finalized)
            });
            if let Some(receipt) = receipt {
                if receipt["meta"]["err"].is_null() {
                    c.expired_landed += 1;
                } else {
                    c.expired_failed += 1;
                }
            }
        }
        for (i, signature) in setup.iter().chain(cli).enumerate() {
            let from_cli = i >= setup.len();
            let mut receipt = None;
            for _ in 0..10 {
                receipt = chain.retry("receipt", || {
                    chain
                        .rpc
                        .transaction_receipt(signature, &Commitment::Finalized)
                });
                if receipt.is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(300));
            }
            let Some(receipt) = receipt else {
                c.unlanded += 1;
                continue;
            };
            let meta = &receipt["meta"];
            if !meta["err"].is_null() {
                c.failed += 1;
                continue;
            }
            let logs: Vec<&str> = meta["logMessages"]
                .as_array()
                .expect("receipt logs")
                .iter()
                .map(|l| l.as_str().expect("log line"))
                .collect();
            assert!(
                !logs.iter().any(|l| l.contains("Log truncated")),
                "receipt logs truncated"
            );
            let tx = tx_cu(&logs);
            c.budget_max = c.budget_max.max(tx.budget);
            if tx.builtins == 0 {
                let units = meta["computeUnitsConsumed"]
                    .as_u64()
                    .expect("computeUnitsConsumed");
                assert_eq!(
                    units,
                    tx.consumed + BUILTIN_CU * tx.budget,
                    "a receipt's compute units are its programs' totals plus {BUILTIN_CU} per compute-budget instruction: {logs:?}"
                );
                c.pinned += 1;
                c.cli_pinned += u64::from(from_cli);
            }
            c.cli_receipts += u64::from(from_cli);
            if let Some((payout, total, _)) = tx
                .shapes
                .iter()
                .find(|(s, _, _)| PAYOUTS.contains(&s.as_str()))
            {
                let (_, ata_total, _) = tx
                    .shapes
                    .iter()
                    .find(|(s, _, _)| s == ATA_SHAPE || s == ATA_EXISTS)
                    .expect("a payout packet starts with the ATA create");
                let packet = ata_total + total + BUDGET_IXS_CU;
                let row = c.packets.entry(payout.clone()).or_default();
                *row = (*row).max(packet);
            }
            for (shape, total, token) in tx.shapes {
                c.note(shape, total, token);
            }
            c.receipts += 1;
        }
        c
    }

    /// Every packet the cycle signed landed and executed, every CLI receipt was pinned, no
    /// expired attempt executed, every shape it executes was measured, its SPL Token calls cost
    /// no more than `cu::real_token_cu`, and its limit is at least 1.25 x its real total with the
    /// budget instructions. The creating ATA path is within `cu::REAL_ATA_CREATE_CU`, and the
    /// state-independent shapes cost exactly their LiteSVM rows minus the budget instructions.
    /// The payout packets (ATA create, payout and budget instructions against both limits) are
    /// only reported: the per-shape rule implies them, since each shape's limit covers its own
    /// total plus the 300 budget CU.
    fn check_census(c: &Census, profile: &Value) {
        let table = c.json();
        assert_eq!(
            (c.failed, c.unlanded),
            (0, 0),
            "every live packet signed landed and executed: {table}"
        );
        assert_eq!(
            c.expired_landed, 0,
            "no expired attempt executed (a double send)"
        );
        assert_eq!(
            c.cli_pinned, c.cli_receipts,
            "every CLI receipt is pinned: the CLI sends no top-level builtin"
        );
        assert!(
            c.budget_max <= 2,
            "at most two compute-budget instructions per packet"
        );
        let mut want = CENSUS_SHAPES.to_vec();
        want.sort_unstable();
        let got: Vec<&str> = c.shapes.keys().map(String::as_str).collect();
        assert_eq!(got, want, "census shapes: {table}");
        for (shape, row) in &c.shapes {
            let base = if shape == ATA_EXISTS {
                ATA_SHAPE
            } else {
                shape.as_str()
            };
            let limit = u64::from(cu::requested_limit(base).expect("a limit"));
            let real = u64::from(cu::real_token_cu(base));
            assert!(
                row.token <= real,
                "{shape}: token CU {} above real_token_cu {real}: {table}",
                row.token
            );
            assert!(
                (row.total + BUDGET_IXS_CU) * 5 <= limit * 4,
                "{shape}: needs limit >= 1.25 x real total ({} + {BUDGET_IXS_CU} budget), has {limit}: {table}",
                row.total
            );
        }
        let creating = c.shapes[ATA_SHAPE].total;
        assert!(
            creating <= u64::from(cu::REAL_ATA_CREATE_CU),
            "ATA create {creating} above REAL_ATA_CREATE_CU {}: {table}",
            cu::REAL_ATA_CREATE_CU
        );
        let rows = profile["rows"].as_array().expect("cu_profile.json rows");
        for shape in STATE_FREE {
            let litesvm = rows
                .iter()
                .find(|r| r["shape"] == shape)
                .and_then(|r| r["cu"].as_u64())
                .unwrap_or_else(|| panic!("{shape} in cu_profile.json"));
            assert_eq!(
                c.shapes[shape].total + BUDGET_IXS_CU,
                litesvm,
                "{shape}: the same cost model gives its LiteSVM row less the budget instructions: {table}"
            );
        }
    }

    pub fn run() {
        let started = Instant::now();
        let deadline = started + TEST_DEADLINE;
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_owned();
        let elf = fs::read(
            PathBuf::from(std::env::var("SBF_OUT_DIR").expect("SBF_OUT_DIR from scripts/env.sh"))
                .join("flashpoint_battle.so"),
        )
        .expect("the pinned Battle ELF (sbf-battle)");
        if let Err(refusal) = battle_artifact_identity(&elf) {
            panic!("battle ELF refused by battle_pin: {refusal:?}");
        }
        let step = |what: &str| {
            eprintln!(
                "battle_localhost {:>6.1}s {what}",
                started.elapsed().as_secs_f64()
            )
        };

        // Declaration order is drop order reversed: CLI children, then the node, then the dir.
        let scratch = Scratch::new();
        // The exact admitted bytes go to the node: no gap between the pin check and the load.
        let elf_copy = scratch.read_only("flashpoint_battle.so", &elf);
        let mint = Keypair::new();
        // Every owner of an associated token account the cycle creates takes the shallowest ATA
        // bump: the census holds the creating path to `REAL_ATA_CREATE_CU`.
        let keys = Keys {
            funder: shallow_ata_key(&mint.pubkey()),
            upgrader: Keypair::new(),
            keeper: Keypair::new(),
            admin2: shallow_ata_key(&mint.pubkey()),
            keeper2: Keypair::new().pubkey(),
            players: (0..PLAYERS)
                .map(|_| shallow_ata_key(&mint.pubkey()))
                .collect(),
            mint,
        };
        let validator = Validator::start(
            &scratch,
            &repo,
            &keys.funder.pubkey(),
            &keys.upgrader.pubkey(),
            &elf_copy,
            deadline,
        );
        let chain = Chain::new(&validator.url, deadline);
        let deployment = check_programs(&chain, &elf, &keys.upgrader.pubkey());
        let boot = started.elapsed();
        step("validator ready, program and genesis programs checked");

        let setup_signatures = setup(&chain, &keys);
        let setup_s = started.elapsed() - boot;
        step("setup finalized");

        let genesis =
            bs58::encode(chain.retry("genesis", || chain.rpc.genesis_hash())).into_string();
        let journal = repo.join("tools/battle/journals/fp065-localhost.json");
        let births = repo.join("tools/battle/journals/fp065-localhost.births.json");
        let births_bytes = fs::read(&births).unwrap();
        let births_doc: Value = serde_json::from_slice(&births_bytes).unwrap();
        let journal_sha256 = births_doc["journal_sha256"].as_str().unwrap().to_owned();
        let births_sha256 = hex(&Sha256::digest(&births_bytes));
        let mut w = World {
            chain: &chain,
            cli: Cli::new(&scratch, &repo, deployment, deadline),
            keys: &keys,
            flags: ChainFlags {
                rpc: validator.url.clone(),
                genesis,
                upgrade_authority: keys.upgrader.pubkey().to_string(),
                mint: keys.mint.pubkey().to_string(),
                state: scratch.root.join("state"),
            },
            keeper_file: scratch.key_file("keeper", &keys.keeper),
            admin_file: scratch.key_file("admin", &keys.funder),
            upgrader_file: scratch.key_file("upgrader", &keys.upgrader),
            admin2_file: scratch.key_file("admin2", &keys.admin2),
            player_files: (0..PLAYERS)
                .map(|i| scratch.key_file(&format!("p{i}"), &keys.players[i]))
                .collect(),
            journal,
            births,
            rules_hash: hex(&Sha256::digest(b"fp065-localhost-rules-v1")),
            program_refusals: Vec::new(),
            client_refusals: Vec::new(),
            admission_refusals: Vec::new(),
            early_refusals: Vec::new(),
        };

        let out = w
            .cli
            .run("check", check_argv(&w.journal, &w.births), CREATE_LIMIT);
        expect_ok(&out, &["ok"]);
        let j = &out.json;
        assert_eq!(
            (&j["births"], &j["skipped"], &j["plan"], &j["closes"]),
            (&json!(7), &json!(0), &json!(17), &json!(1)),
            "{}",
            out.context()
        );
        assert_eq!(
            j["journal_sha256"],
            journal_sha256.as_str(),
            "journal sha256"
        );
        assert_eq!(j["births_sha256"], births_sha256.as_str(), "births sha256");

        let t = Instant::now();
        config_phase(&mut w);
        let config_s = t.elapsed();
        step("Config: init-config refused, created, already, refused; pin probes refused");

        let t = Instant::now();
        phase_a(&mut w);
        let phase_a_s = t.elapsed();
        step("phase A: battle 66 cancelled and refunded");

        let t = Instant::now();
        phase_c(&mut w);
        let phase_c_s = t.elapsed();
        step("phase C: battle 68 cancelled by the keeper and refunded");

        let t = Instant::now();
        let m = phase_b(&mut w);
        for r in &m.keeper_reports {
            assert_eq!(r["journal_sha256"], journal_sha256.as_str());
            assert_eq!(r["births_sha256"], births_sha256.as_str());
        }
        let match_s = t.elapsed();
        step("phase B: battle 65 played, claimed");

        let t = Instant::now();
        fees(&mut w);
        rotations(&mut w);
        let stale_authority = final_pin(&mut w);
        final_checks(&w, &m, &journal_sha256);
        let admin_s = t.elapsed();
        step("fees withdrawn, Config handed over, program final, final checks");

        let (live, gone) = cli_signatures(&w.flags.state);
        let census = census(&chain, &setup_signatures, &live, &gone);
        let rows: BTreeMap<&str, Value> = census
            .shapes
            .iter()
            .map(|(s, r)| {
                let base = if s == ATA_EXISTS {
                    ATA_SHAPE
                } else {
                    s.as_str()
                };
                let row = json!({
                    "n": r.n, "total": r.total, "token": r.token,
                    "limit": cu::requested_limit(base), "real_token_cu": cu::real_token_cu(base),
                });
                (s.as_str(), row)
            })
            .collect();
        eprintln!(
            "BATTLE_LOCALHOST_CU {}",
            json!({
                "receipts": census.receipts, "pinned": census.pinned,
                "cli_receipts": census.cli_receipts, "cli_pinned": census.cli_pinned,
                "failed": census.failed, "unlanded": census.unlanded,
                "expired": census.expired, "expired_landed": census.expired_landed,
                "expired_failed": census.expired_failed, "budget_ixs_max": census.budget_max,
                "payout_packets": census.payouts_json(), "shapes": rows,
            })
        );
        let profile: Value = serde_json::from_slice(
            &fs::read(repo.join("reports/battle/cu_profile.json")).expect("cu_profile.json"),
        )
        .unwrap();
        check_census(&census, &profile);
        step("CU census checked");

        let attempts = validator.attempts;
        let status = validator.stop();
        assert_eq!(
            status.signal(),
            Some(libc::SIGKILL),
            "validator stopped: {status}"
        );
        let total = started.elapsed();

        let rounds: Vec<Value> = (0..ROUNDS)
            .map(|k| {
                json!({
                    "k": k, "reason": REASON[k] as u8, "winner": WINNER[k],
                    "open_late_s": m.open_late[k], "tally": TALLY[k],
                })
            })
            .collect();
        let report = json!({
            "schema": "fp065.battle-localhost/v1",
            "evidence": "simulated",
            "n": 1,
            "agave": "3.1.10",
            "ticks_per_slot": 8,
            "validator_attempts": attempts,
            "durations_s": {
                "boot": secs(boot), "setup": secs(setup_s), "config": secs(config_s),
                "phase_a": secs(phase_a_s), "phase_c": secs(phase_c_s), "match": secs(match_s),
                "admin": secs(admin_s), "total": secs(total),
            },
            "program_admissions": w.cli.admitted.get(),
            "battle": {
                "tickets": MATCH_TICKETS, "players": PLAYERS, "survivor_tickets": SURVIVOR_TICKETS,
                "survivor_wallets": 2, "pot": POT.to_string(), "fee_total": FEE_TOTAL.to_string(),
                "prize": PRIZE.to_string(), "dust": DUST.to_string(),
            },
            "rounds": rounds,
            "open_late_max_s": m.open_late.iter().max(),
            "round3_close_gap_s": m.close_gap_k3,
            "parity": {
                "applied": ROUNDS, "matched": ROUNDS, "explained_by_late": 0, "unexplained": 0,
                "at_halftime_stop": {
                    "applied": m.run1_parity["applied"], "matched": m.run1_parity["matched"],
                },
            },
            "restarts": {
                "keeper_sigterm": 1, "keeper_sigkill": 1, "player_sigkill": 1,
                "pending_open_after_kill": m.pending_open,
            },
            "refusals": {
                "program": w.program_refusals, "client": w.client_refusals,
                "admission": w.admission_refusals, "early": w.early_refusals,
            },
            "cancelled_battle": { "refunded_tickets": 2 },
            "keeper_cancelled_battle": {
                "id": CANCEL_ID, "cancel_reason": cancel_reason::MATCH_CANCELLED,
                "refunded_tickets": 1,
            },
            "config": { "init_config": "initialized", "set_config": 2, "handed_over": true },
            "final_program": { "authority_none": true, "stale_key_bytes": stale_authority },
            "money": {
                "mint_supply": (PLAYERS as u64 * FUNDS).to_string(), "conserved": true,
                "fee_withdrawn": (FEE_TOTAL + DUST).to_string(),
            },
            "cu": census.json(),
            "cu_receipts": {
                "transactions": census.receipts, "units_pinned": census.pinned,
                "cli": census.cli_receipts, "cli_pinned": census.cli_pinned,
                "failed": census.failed, "unlanded": census.unlanded,
                "expired": census.expired, "expired_landed": census.expired_landed,
                "expired_failed": census.expired_failed,
            },
            "cu_payout_packets": census.payouts_json(),
        });
        // Past the test harness's capture, so the line shows without --nocapture.
        let mut stdout = std::io::stdout().lock();
        writeln!(stdout, "BATTLE_LOCALHOST_REPORT {report}").unwrap();
        stdout.flush().unwrap();
    }
}

#[cfg(test)]
mod unit {
    use super::*;
    use flashpoint_battle::engine::{round_fee, split};
    use serde_json::Value;

    #[test]
    fn validator_argv_is_the_canonical_battle_argv() {
        let got = validator_argv(
            18899,
            "synthetic-public-mint",
            Path::new("/synthetic-owned-run/public-config-0.yml"),
            Path::new("/synthetic-owned-run/ledger-0"),
            Path::new("/synthetic-owned-run/flashpoint_battle.so"),
            "synthetic-public-authority",
        );
        let want: Vec<OsString> = [
            "--quiet",
            "--reset",
            "--bind-address",
            "127.0.0.1",
            "--rpc-port",
            "18899",
            "--faucet-port",
            "0",
            "--gossip-port",
            "0",
            "--ticks-per-slot",
            "8",
            "--mint",
            "synthetic-public-mint",
            "--url",
            "http://127.0.0.1:18899/",
            "--config",
            "/synthetic-owned-run/public-config-0.yml",
            "--ledger",
            "/synthetic-owned-run/ledger-0",
            "--upgradeable-program",
            "CjRZ9JiX4wp7MtTFnSdHszFJSV7kZpC1Kyapxp1xpfsk",
            "/synthetic-owned-run/flashpoint_battle.so",
            "synthetic-public-authority",
            "--limit-ledger-size",
            "18446744073709551615",
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn expected_money_matches_the_engine() {
        let mut pot = u64::from(MATCH_TICKETS) * ENTRY;
        let mut fees = Vec::new();
        for _ in 0..FEES.len() {
            let fee = round_fee(pot);
            fees.push(fee);
            pot -= fee;
        }
        assert_eq!(fees, FEES);
        assert_eq!(fees.iter().sum::<u64>(), FEE_TOTAL);
        assert_eq!(pot, POT);
        assert_eq!(split(pot, SURVIVOR_TICKETS), Some((PRIZE, DUST)));
        assert_eq!(
            PRIZE * u64::from(SURVIVOR_TICKETS) + DUST + FEE_TOTAL,
            u64::from(MATCH_TICKETS) * ENTRY
        );
        // The token accounts at the end add up to the mint supply.
        let atas = (FUNDS - ENTRY + PRIZE)
            + (FUNDS - ENTRY)
            + (FUNDS - 3 * ENTRY + 3 * PRIZE)
            + (FUNDS - ENTRY);
        assert_eq!(atas + FEE_TOTAL + DUST, PLAYERS as u64 * FUNDS);
    }

    /// A command's flags in the CLI grammar fixture (`clients/ts/tests/fixtures/
    /// battle-cli-grammar.json`, which the SDK tests deep-compare with `CLI_GRAMMAR` in
    /// `runner/args.ts`): required, optional (a chain command's with the loopback endpoint's),
    /// and the switches, which take no value.
    struct Grammar {
        required: Vec<String>,
        optional: Vec<String>,
        switches: Vec<String>,
        endpoint: bool,
    }

    fn grammar(command: &str) -> Grammar {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../clients/ts/tests/fixtures/battle-cli-grammar.json");
        let doc: Value =
            serde_json::from_slice(&std::fs::read(&path).expect("the CLI grammar fixture"))
                .expect("grammar JSON");
        assert_eq!(doc["schema"], "fp065.battle-cli-grammar/v1");
        let names = |v: &Value| -> Vec<String> {
            v.as_array()
                .expect("a flag list")
                .iter()
                .map(|f| f.as_str().expect("a flag name").to_owned())
                .collect()
        };
        let spec = &doc["commands"][command];
        assert!(spec.is_object(), "unknown command {command}");
        let endpoint = spec["endpoint"].as_bool().expect("endpoint: bool");
        let (mut required, mut optional) = (names(&spec["required"]), names(&spec["optional"]));
        if endpoint {
            required.extend(names(&doc["endpoint"]["loopback"]["required"]));
            optional.extend(names(&doc["endpoint"]["loopback"]["optional"]));
        }
        Grammar {
            required,
            optional,
            switches: names(&doc["switches"]),
            endpoint,
        }
    }

    #[test]
    fn cli_argv_has_no_keeper_on_keeper_commands_and_closed_flags() {
        let flags = ChainFlags {
            rpc: "http://127.0.0.1:18899/".into(),
            genesis: "synthetic-genesis".into(),
            upgrade_authority: "synthetic-authority".into(),
            mint: "synthetic-mint".into(),
            state: PathBuf::from("/synthetic-owned-run/state"),
        };
        let key = Path::new("/synthetic-owned-run/keys/keeper.json");
        let other = Path::new("/synthetic-owned-run/keys/upgrader.json");
        let journal = Path::new("/synthetic-repo/tools/battle/journals/fp065-localhost.json");
        let births = Path::new("/synthetic-repo/tools/battle/journals/fp065-localhost.births.json");
        let hash = "ab".repeat(32);
        let mut cases = vec![
            check_argv(journal, births),
            create_argv(&flags, key, 65, journal, births, 4, 1_800_000_000, &hash),
            run_argv(&flags, key, 65, journal, births),
            init_config_argv(&flags, key, "synthetic-admin", "synthetic-keeper", other),
            set_config_argv(&flags, key, "synthetic-admin", "synthetic-keeper", None),
            set_config_argv(
                &flags,
                key,
                "synthetic-admin-2",
                "synthetic-keeper",
                Some(other),
            ),
            cancel_argv(&flags, key, 68, "synthetic-keeper", "match-cancelled"),
            cancel_argv(&flags, key, 68, "synthetic-keeper", "timeout"),
            chain_argv("withdraw-fee", &flags, key, 65),
        ];
        for op in [
            PlayerOp::Join(1),
            PlayerOp::TopUp(3),
            PlayerOp::Pick(4, 2),
            PlayerOp::Claim,
            PlayerOp::Refund,
        ] {
            for progress in [false, true] {
                cases.push(player_argv(
                    &flags,
                    key,
                    65,
                    "synthetic-keeper",
                    op,
                    progress,
                ));
            }
        }
        // The negative pin probes replace the flag: still one, with the probe's value.
        for pin in ["synthetic-other-authority", "none"] {
            let probe = with_upgrade_authority(
                player_argv(&flags, key, 65, "synthetic-keeper", PlayerOp::Claim, false),
                pin,
            );
            let at: Vec<usize> = (0..probe.len())
                .filter(|&i| probe[i] == "--upgrade-authority")
                .collect();
            assert_eq!(at.len(), 1, "one --upgrade-authority");
            assert_eq!(probe[at[0] + 1], pin);
            cases.push(probe);
        }
        for argv in cases {
            let argv: Vec<String> = argv.into_iter().map(|a| a.into_string().unwrap()).collect();
            let g = grammar(&argv[0]);
            let mut seen = Vec::new();
            let mut i = 1;
            while i < argv.len() {
                let name = argv[i]
                    .strip_prefix("--")
                    .unwrap_or_else(|| panic!("flag: {argv:?}"));
                assert!(
                    g.required.iter().chain(&g.optional).any(|f| f == name),
                    "{name} is not a flag of {}",
                    argv[0]
                );
                assert!(!seen.contains(&name), "{name} twice");
                seen.push(name);
                if g.switches.iter().any(|s| s == name) {
                    i += 1;
                    continue;
                }
                let value = &argv[i + 1];
                assert!(
                    !value.is_empty() && !value.starts_with("--"),
                    "{name} value"
                );
                let paths = [
                    "keypair",
                    "state",
                    "journal",
                    "births",
                    "upgrade-authority-keypair",
                    "new-admin-keypair",
                ];
                if paths.contains(&name) {
                    assert!(Path::new(value).is_absolute(), "{name} is absolute");
                }
                i += 2;
            }
            for name in &g.required {
                assert!(seen.contains(&name.as_str()), "{} lacks --{name}", argv[0]);
            }
            // The cycle's own rule: every chain command admits the program by its real key.
            assert_eq!(
                seen.contains(&"upgrade-authority"),
                g.endpoint,
                "{}: --upgrade-authority on every chain command",
                argv[0]
            );
            if ["create", "run"].contains(&argv[0].as_str()) {
                assert!(
                    !seen.contains(&"keeper"),
                    "{}: the keypair is the keeper",
                    argv[0]
                );
            }
        }
    }

    /// Battle 68's create searches two PDAs (battle and vault, keyed by the id): both take the
    /// first try, so the create costs no more than the measured battles 65 and 66.
    #[test]
    fn the_cancel_battle_has_the_shallowest_bumps() {
        use flashpoint_battle::{state::seeds, ID};
        use solana_pubkey::Pubkey;
        let (battle, bump) =
            Pubkey::find_program_address(&[seeds::BATTLE, &CANCEL_ID.to_le_bytes()], &ID);
        let (_, vault_bump) = Pubkey::find_program_address(&[seeds::VAULT, battle.as_ref()], &ID);
        assert_eq!((bump, vault_bump), (u8::MAX, u8::MAX));
    }
}
