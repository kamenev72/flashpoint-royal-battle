//! FP-064 step 6: rule-1 markets from creation to payouts on the pinned local
//! validator (Agave 3.1.10 solana-test-validator on 127.0.0.1, random port).
//! The real keeper binary runs `bonus enable|crank|fallback`; every other
//! instruction is a `market_client` builder sent over RPC and waited to
//! Finalized. After every finalized transaction (or keeper command) a money ledger runs: the USDC
//! mint supply sits in the wallets, the treasury, the market vaults and the
//! referral vault, each vault holds exactly what its market owes, and the
//! lamports of the transaction's accounts drop by exactly its signature fee.
//! The run ends with one `BONUS_LOCALHOST_REPORT` JSON line (SIMULATED, n=1).
//!
//! The validator clock is wall time: the 195 s hold is waited for in real
//! time, and only the "too early" refusals of the 7-day fallback and the
//! 30-day valve are reachable; their success paths are proven in LiteSVM
//! (`crates/local-harness/tests/bonus_cycle.rs`). Every signer is an ephemeral
//! key made here; the keeper reads throwaway key files written by this test.

use anchor_lang::{
    event::EVENT_IX_TAG_LE,
    prelude::Pubkey,
    solana_program::{
        instruction::{AccountMeta, Instruction},
        system_program,
    },
    AccountDeserialize, AnchorDeserialize, Discriminator, InstructionData, ToAccountMetas,
};
use flashpoint_keeper::{
    bonus::{
        crank::{self, CrankStep},
        frozen, market_records, plan_crank, position_records, wallet_records,
    },
    indexer::{
        accounting::{late_bonus_records, AccountingProjection, Availability, UnavailableReason},
        history::{self, OriginManifest},
        run::{self, Runner},
    },
    rpc::{Commitment, LoopbackRpc, RpcAccount, RpcLimits},
};
use local_harness::{
    localhost::{LedgerHistoryProfile, ValidatorProcess},
    token_fixture::{
        create_account_with_rent_ix, init_account3_ix, init_mint2_ix, mint_to_ix, TOKEN,
    },
    RoleKeys,
};
use market_client::{
    accounts,
    bonus::{self, BuyRecord, ClaimProgress, Frozen, MarketBonus, PassProgress, Scalars},
    events::{Bought, ReferralSwept, Settled, SettlementKind, TreasuryWithdrawn},
    instruction,
    state::{self, ClaimCursor, Market, Position, ReferrerLedger},
    transaction::{build_legacy_transaction, expected_message},
    CreateMarketArgs, InitAuthorities, MarketError, BONUS_BATCH_RECORDS, BONUS_CLAIM_RECORDS, ID,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use solana_hash::Hash;
use solana_keypair::Keypair;
use solana_signer::Signer;
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// USDC base units minted to each wallet.
const FUNDS: u64 = 50_000_000;
const SOL: u64 = 1_000_000_000;
/// Bound on one transaction's wait for Finalized.
const FINALITY: Duration = Duration::from_secs(180);
/// Bound on the index catching up with the chain.
const INDEX_HORIZON: Duration = Duration::from_secs(300);
/// Open seconds the late buys wait for, well past the early buys' hold.
const LATE_OPEN_SECS: u32 = 210;
/// Open seconds kept on each side of the 195 s hold.
const MARGIN: u32 = 20;
const LIMIT: u32 = 1_400_000;

/// Wallets, as in `bonus_cycle.rs`: A wins early and is held late, B and C win
/// and lose, D wins last among the early buys, E wins below 1x inside the hold
/// and leaves its claim to the valve, F only loses.
const A: usize = 0;
const B: usize = 1;
const C: usize = 2;
const D: usize = 3;
const E: usize = 4;
const F: usize = 5;

/// Buys of market 1: `bonus_cycle.rs`'s plan in the same order, so the curve
/// gives the same shares. The first eight go in the first open seconds, with a
/// VAR pause before the fifth; the last two wait for `LATE_OPEN_SECS`, inside
/// the hold of the final pause. Outcome 1 wins.
const PLAN: [(usize, u8, u64); 10] = [
    (A, 1, 1_000_000),
    (B, 0, 1_500_000),
    (C, 1, 1_000_000),
    (A, 0, 900_000),
    (B, 1, 1_000_000),
    (F, 0, 700_000),
    (C, 0, 2_000_000),
    (D, 1, 900_000),
    (A, 1, 1_000_000),
    (E, 1, 3_000_000),
];
const EARLY: usize = 8;

fn code(error: MarketError) -> u32 {
    error.into()
}

fn pda(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &ID).0
}

fn event_authority() -> Pubkey {
    pda(&[b"__event_authority"])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn chain_of<'a>(records: impl IntoIterator<Item = &'a BuyRecord>) -> [u8; 32] {
    records
        .into_iter()
        .fold(bonus::EMPTY_CHAIN, |chain, record| {
            bonus::chain_step(&chain, record)
        })
}

/// Loopback reads with room for a loaded machine; the node is local. The
/// size limits are the index runner's: the final lamport read includes the
/// program's ProgramData account, which holds the whole ELF.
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

/// System program transfer (instruction 2).
fn transfer_ix(from: &Pubkey, to: &Pubkey, lamports: u64) -> Instruction {
    let mut data = 2u32.to_le_bytes().to_vec();
    data.extend_from_slice(&lamports.to_le_bytes());
    Instruction {
        program_id: system_program::ID,
        accounts: vec![AccountMeta::new(*from, true), AccountMeta::new(*to, false)],
        data,
    }
}

/// A classic SPL token account's amount; an absent account holds nothing.
fn token_amount(account: &Option<RpcAccount>) -> u64 {
    let Some(account) = account else {
        return 0;
    };
    assert_eq!(account.owner, TOKEN.to_bytes(), "token account owner");
    assert_eq!(account.data.len(), 165, "token account size");
    u64::from_le_bytes(account.data[64..72].try_into().unwrap())
}

fn decode<T: AccountDeserialize>(account: &RpcAccount) -> T {
    T::try_deserialize(&mut account.data.as_slice()).expect("program account")
}

/// What a market still owes from its vault, by status (AC-7.2, as in
/// `bonus_cycle.rs`).
fn obligation(market: &Market) -> u128 {
    match market.status {
        state::status::OPEN | state::status::PAUSED => u128::from(market.total_gross),
        state::status::RESOLVED => {
            u128::from(market.r_final - market.paid_winnings) + u128::from(market.fee_locked)
                - u128::from(market.paid_cashback)
                - u128::from(market.referral_swept)
                - u128::from(market.treasury_withdrawn)
        }
        state::status::VOID => u128::from(market.total_gross - market.paid_refunds),
        other => panic!("unknown market status {other}"),
    }
}

/// `{"InstructionError":[index,{"Custom":code}]}` of a failed transaction.
fn instruction_error(index: u64, error: MarketError) -> Value {
    json!({"InstructionError": [index, {"Custom": code(error)}]})
}

/// A directory under `$TMPDIR` for the throwaway key files, the index and its
/// origin manifest; removed also when the test fails.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "fp064-bonus-localhost-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        // The origin reader refuses symlinked components.
        Self(path.canonicalize().unwrap())
    }

    /// A Solana CLI key file (JSON array of 64 bytes, mode 0600) for one of
    /// this test's ephemeral keys; the keeper's `--keypair` reads it.
    fn key_file(&self, name: &str, key: &Keypair) -> PathBuf {
        let path = self.0.join(name);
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
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Wallet {
    key: Keypair,
    token: Pubkey,
}

struct MarketKeys {
    id: [u8; 32],
    address: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
    /// Every buy's record with its buyer, in chain order.
    records: Vec<([u8; 32], BuyRecord)>,
    /// Wallets whose buys carry the admin as referrer (cashback).
    referred: Vec<usize>,
}

/// A finalized transaction: whether it failed, and the payloads of the
/// market program's `emit_cpi` events.
struct Receipt {
    failed: bool,
    events: Vec<Vec<u8>>,
}

impl Receipt {
    /// The single event of type `E`.
    fn event<E: AnchorDeserialize + Discriminator>(&self) -> E {
        let mut found = self
            .events
            .iter()
            .filter(|data| data.len() >= 16 && data[8..16] == E::DISCRIMINATOR[..])
            .map(|data| E::try_from_slice(&data[16..]).expect("event body"));
        let event = found.next().expect("event emitted");
        assert!(found.next().is_none(), "one event of the kind");
        event
    }
}

/// Money and step counts for the report.
#[derive(Default)]
struct Tally {
    transactions: u64,
    signatures: u64,
    fees: u64,
    buys: u64,
    gross: u64,
    winnings: u64,
    cashback: u64,
    refunds: u64,
    treasury: u64,
    swept: u64,
    refusals: u64,
    claims: BTreeMap<&'static str, u64>,
    keeper: Vec<Value>,
}

struct Run {
    rpc: LoopbackRpc,
    url: String,
    genesis: [u8; 32],
    lamports_per_signature: u64,
    faucet: Keypair,
    roles: RoleKeys,
    cranker: Keypair,
    mint: Pubkey,
    treasury: Pubkey,
    config: Pubkey,
    referral_vault: Pubkey,
    wallets: Vec<Wallet>,
    markets: Vec<MarketKeys>,
    /// Highest finalized slot of a transaction this run admitted.
    floor: u64,
    minted: u64,
    intent: u8,
    /// Lamports of every account a transaction touched, before the first
    /// transaction that touched it.
    seen: BTreeMap<Pubkey, u64>,
    tally: Tally,
    started: Instant,
}

impl Run {
    /// Funds the roles and `wallets` from the validator's genesis mint, makes
    /// the USDC mint, the treasury and the wallets' token accounts, and
    /// initializes the config with a separate key per role.
    fn new(url: &str, faucet: Keypair, roles: RoleKeys, wallets: usize, started: Instant) -> Self {
        let rpc = LoopbackRpc::new(url, limits()).unwrap();
        let genesis = rpc.genesis_hash().unwrap();
        let mint = Keypair::new();
        let treasury = Keypair::new();
        let mut run = Self {
            rpc,
            url: url.to_owned(),
            genesis,
            lamports_per_signature: 0,
            faucet,
            roles,
            cranker: Keypair::new(),
            mint: mint.pubkey(),
            treasury: treasury.pubkey(),
            config: pda(&[state::seeds::CONFIG]),
            referral_vault: pda(&[state::seeds::REFERRAL_VAULT]),
            wallets: Vec::new(),
            markets: Vec::new(),
            floor: 0,
            minted: 0,
            intent: 0,
            seen: BTreeMap::new(),
            tally: Tally::default(),
            started,
        };
        run.lamports_per_signature = run.signature_fee();
        let keys: Vec<Keypair> = (0..wallets).map(|_| Keypair::new()).collect();
        let faucet = run.faucet.insecure_clone();
        let funded: Vec<Pubkey> = [
            run.roles.payer.pubkey(),
            run.roles.admin.pubkey(),
            run.roles.creator.pubkey(),
            run.roles.pauser.pubkey(),
            run.roles.resolver.pubkey(),
            run.cranker.pubkey(),
        ]
        .into_iter()
        .chain(keys.iter().map(Signer::pubkey))
        .collect();
        let ixs: Vec<Instruction> = funded
            .iter()
            .map(|to| transfer_ix(&faucet.pubkey(), to, 10 * SOL))
            .collect();
        run.send(&faucet, &[], &ixs);

        let payer = run.roles.payer.insecure_clone();
        let mint_rent = run.rpc.minimum_balance_for_rent_exemption(82).unwrap();
        let token_rent = run.rpc.minimum_balance_for_rent_exemption(165).unwrap();
        run.send(
            &payer,
            &[&mint, &treasury],
            &[
                create_account_with_rent_ix(&payer.pubkey(), &mint.pubkey(), 82, mint_rent),
                init_mint2_ix(&mint.pubkey(), &payer.pubkey(), None),
                create_account_with_rent_ix(&payer.pubkey(), &treasury.pubkey(), 165, token_rent),
                init_account3_ix(
                    &treasury.pubkey(),
                    &mint.pubkey(),
                    &run.roles.admin.pubkey(),
                ),
            ],
        );
        for chunk in keys.chunks(3) {
            let accounts: Vec<Keypair> = chunk.iter().map(|_| Keypair::new()).collect();
            let mut ixs = Vec::new();
            for (key, account) in chunk.iter().zip(&accounts) {
                ixs.push(create_account_with_rent_ix(
                    &payer.pubkey(),
                    &account.pubkey(),
                    165,
                    token_rent,
                ));
                ixs.push(init_account3_ix(
                    &account.pubkey(),
                    &mint.pubkey(),
                    &key.pubkey(),
                ));
                ixs.push(mint_to_ix(
                    &mint.pubkey(),
                    &account.pubkey(),
                    &payer.pubkey(),
                    FUNDS,
                ));
                run.wallets.push(Wallet {
                    key: key.insecure_clone(),
                    token: account.pubkey(),
                });
                run.minted += FUNDS;
            }
            let signers: Vec<&Keypair> = accounts.iter().collect();
            run.send(&payer, &signers, &ixs);
        }

        let admin = run.roles.admin.insecure_clone();
        let loader: Pubkey = "BPFLoaderUpgradeab1e11111111111111111111111"
            .parse()
            .unwrap();
        let init = Instruction {
            program_id: ID,
            accounts: accounts::InitConfig {
                config: run.config,
                referral_vault: run.referral_vault,
                payer: payer.pubkey(),
                upgrade_authority: admin.pubkey(),
                program_data: Pubkey::find_program_address(&[ID.as_ref()], &loader).0,
                usdc_mint: run.mint,
                treasury_destination: run.treasury,
                token_program: TOKEN,
                system_program: system_program::ID,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::InitConfig {
                authorities: InitAuthorities {
                    admin: admin.pubkey(),
                    creator_authority: run.roles.creator.pubkey(),
                    resolver_authority: run.roles.resolver.pubkey(),
                    pauser_authority: run.roles.pauser.pubkey(),
                },
            }
            .data(),
        };
        run.send(&payer, &[&admin], &[init]);
        run.step("setup");
        run
    }

    fn step(&self, what: &str) {
        eprintln!(
            "bonus_localhost {:>6.1}s {what}",
            self.started.elapsed().as_secs_f64()
        );
    }

    // ---------------------------------------------------------------- reads

    /// The node's fee for a one-signature message without priority fee
    /// (`getFeeForMessage`): the lamports per signature, read once.
    fn signature_fee(&self) -> u64 {
        let latest = self.rpc.latest_blockhash(0).unwrap();
        let message = expected_message(
            Hash::new_from_array(latest.blockhash),
            &self.faucet.pubkey(),
            &[transfer_ix(
                &self.faucet.pubkey(),
                &self.roles.payer.pubkey(),
                1,
            )],
            200_000,
            0,
        );
        let packet =
            bincode::serialize(&solana_transaction::Transaction::new_unsigned(message)).unwrap();
        let costs = self
            .rpc
            .native_confirmed_user_costs(
                &packet,
                &self.faucet.pubkey().to_bytes(),
                &[],
                latest.context_slot,
            )
            .unwrap();
        assert!(costs.fee() > 0, "the node charges a signature fee");
        costs.fee()
    }

    fn accounts(&self, keys: &[Pubkey]) -> Vec<Option<RpcAccount>> {
        let keys: Vec<[u8; 32]> = keys.iter().map(Pubkey::to_bytes).collect();
        let mut out = Vec::with_capacity(keys.len());
        for chunk in keys.chunks(100) {
            let snapshot = self.rpc.multiple_accounts(chunk, self.floor).unwrap();
            assert_eq!(snapshot.accounts.len(), chunk.len());
            out.extend(snapshot.accounts);
        }
        out
    }

    fn account(&self, key: &Pubkey) -> Option<RpcAccount> {
        self.accounts(&[*key]).pop().unwrap()
    }

    fn token(&self, key: &Pubkey) -> u64 {
        token_amount(&self.account(key))
    }

    fn balance(&self, wallet: usize) -> u64 {
        self.token(&self.wallets[wallet].token)
    }

    fn market(&self, m: usize) -> Market {
        decode(
            &self
                .account(&self.markets[m].address)
                .expect("Market exists"),
        )
    }

    fn fields(&self, m: usize) -> MarketBonus {
        MarketBonus::decode(&self.market(m)._reserved).expect("market layout")
    }

    fn position_address(&self, m: usize, wallet: usize) -> Pubkey {
        pda(&[
            state::seeds::POSITION,
            self.markets[m].address.as_ref(),
            self.wallets[wallet].key.pubkey().as_ref(),
        ])
    }

    fn position(&self, m: usize, wallet: usize) -> Option<Position> {
        self.account(&self.position_address(m, wallet))
            .map(|account| decode(&account))
    }

    fn cursor_address(&self, m: usize, wallet: usize) -> Pubkey {
        pda(&[
            state::seeds::CLAIM_CURSOR,
            self.position_address(m, wallet).as_ref(),
        ])
    }

    fn records_of(&self, m: usize, wallet: usize) -> Vec<BuyRecord> {
        let owner = self.wallets[wallet].key.pubkey().to_bytes();
        self.markets[m]
            .records
            .iter()
            .filter(|(authority, _)| *authority == owner)
            .map(|(_, record)| *record)
            .collect()
    }

    /// The finalized bank clock (Clock sysvar `unix_timestamp`); the bank that
    /// runs the next transaction is at or after it.
    fn clock(&self) -> i64 {
        let clock: Pubkey = "SysvarC1ock11111111111111111111111111111111"
            .parse()
            .unwrap();
        let account = self.account(&clock).expect("clock sysvar");
        i64::from_le_bytes(account.data[32..40].try_into().unwrap())
    }

    /// Market `m`'s open seconds now, by the finalized clock.
    fn open_secs(&self, m: usize) -> u32 {
        let market = self.market(m);
        assert_eq!(market.status, state::status::OPEN, "market {} open", m + 1);
        let fields = MarketBonus::decode(&market._reserved).expect("market layout");
        bonus::open_secs_at(fields.open_secs, fields.last_resume_ts, self.clock())
            .expect("open seconds")
    }

    /// Waits until market `m` has been open `target` seconds by the chain's
    /// clock, which follows wall time.
    fn wait_open_secs(&self, m: usize, target: u32) {
        let start = Instant::now();
        loop {
            let open = self.open_secs(m);
            if open >= target {
                self.step(&format!("market {} open {open} s", m + 1));
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(u64::from(target) * 3 + 60),
                "the chain clock stalled at {open} open seconds of {target}"
            );
            thread::sleep(Duration::from_secs(u64::from(target - open).min(5)));
        }
    }

    /// The money ledger (AC-7.2), after every finalized transaction: the mint
    /// supply sits in the wallets, the treasury, the referral vault and the
    /// market vaults, and each vault holds exactly what its market owes. A
    /// transfer that differs from its counter, or a payout beyond R or the
    /// accrued cashback, breaks it.
    fn check_ledger(&self) {
        let mut keys = vec![self.mint, self.treasury, self.referral_vault];
        keys.extend(self.wallets.iter().map(|wallet| wallet.token));
        for market in &self.markets {
            keys.push(market.vault);
            keys.push(market.address);
        }
        let accounts = self.accounts(&keys);
        let supply = accounts[0].as_ref().map_or(0, |mint| {
            assert_eq!(mint.owner, TOKEN.to_bytes());
            u64::from_le_bytes(mint.data[36..44].try_into().unwrap())
        });
        assert_eq!(supply, self.minted, "mint supply");
        let tokens = 3 + self.wallets.len();
        let mut held: u64 = accounts[1..tokens].iter().map(token_amount).sum();
        for m in 0..self.markets.len() {
            let vault = token_amount(&accounts[tokens + 2 * m]);
            held += vault;
            let market: Market = decode(
                accounts[tokens + 2 * m + 1]
                    .as_ref()
                    .expect("a created market exists"),
            );
            assert!(market.paid_winnings <= market.r_final, "winnings within R");
            assert!(market.paid_cashback <= market.cashback_accrued);
            assert_eq!(
                u128::from(vault),
                obligation(&market),
                "market {} vault holds what it owes",
                m + 1
            );
        }
        assert_eq!(held, supply, "USDC is conserved");
    }

    /// At the end: the lamports of every account any transaction touched equal
    /// what they held before the first one, less every fee.
    fn check_lamports(&self) -> (u128, u128) {
        let keys: Vec<Pubkey> = self.seen.keys().copied().collect();
        let now: u128 = self
            .accounts(&keys)
            .iter()
            .map(|account| account.as_ref().map_or(0, |a| u128::from(a.lamports)))
            .sum();
        let before: u128 = self
            .seen
            .values()
            .map(|&lamports| u128::from(lamports))
            .sum();
        assert_eq!(
            now + u128::from(self.tally.fees),
            before,
            "lamports leave only as fees"
        );
        (before, now)
    }

    // ---------------------------------------------------------------- sending

    /// Reads a finalized transaction and checks its lamports: the fee is the
    /// signature fee (no priority fee at price 0) and the accounts it lists
    /// lose exactly that fee together.
    fn admit(&mut self, signature: [u8; 64]) -> Receipt {
        let start = Instant::now();
        let raw = loop {
            if let Ok(Some(raw)) = self
                .rpc
                .transaction_receipt(&signature, &Commitment::Finalized)
            {
                break raw;
            }
            assert!(start.elapsed() < FINALITY, "finalized receipt unavailable");
            thread::sleep(Duration::from_millis(200));
        };
        let meta = &raw["meta"];
        let keys: Vec<Pubkey> = raw["transaction"]["message"]["accountKeys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|key| key.as_str().unwrap().parse().unwrap())
            .collect();
        let numbers = |name: &str| -> Vec<u64> {
            meta[name]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_u64().unwrap())
                .collect()
        };
        let (pre, post) = (numbers("preBalances"), numbers("postBalances"));
        assert_eq!((pre.len(), post.len()), (keys.len(), keys.len()));
        let signatures = raw["transaction"]["signatures"].as_array().unwrap().len() as u64;
        let fee = meta["fee"].as_u64().unwrap();
        assert_eq!(
            fee,
            signatures * self.lamports_per_signature,
            "the fee is the signature fee"
        );
        let sum = |values: &[u64]| values.iter().map(|&v| u128::from(v)).sum::<u128>();
        assert_eq!(
            sum(&pre) - sum(&post),
            u128::from(fee),
            "lamports leave only as the fee"
        );
        for (key, lamports) in keys.iter().zip(&pre) {
            self.seen.entry(*key).or_insert(*lamports);
        }
        let mut events = Vec::new();
        for inner in meta["innerInstructions"].as_array().into_iter().flatten() {
            for ix in inner["instructions"].as_array().unwrap() {
                let program = keys[ix["programIdIndex"].as_u64().unwrap() as usize];
                let data = bs58::decode(ix["data"].as_str().unwrap())
                    .into_vec()
                    .unwrap();
                if program == ID && data.len() >= 16 && data[..8] == EVENT_IX_TAG_LE[..] {
                    events.push(data);
                }
            }
        }
        let slot = raw["slot"].as_u64().unwrap();
        self.floor = self.floor.max(slot);
        self.tally.transactions += 1;
        self.tally.signatures += signatures;
        self.tally.fees += fee;
        Receipt {
            failed: !meta["err"].is_null(),
            events,
        }
    }

    /// Signs with a fresh finalized blockhash, sends with preflight, waits for
    /// Finalized, admits the receipt and runs the money ledger.
    fn send(&mut self, payer: &Keypair, others: &[&Keypair], ixs: &[Instruction]) -> Receipt {
        let latest = self.rpc.latest_blockhash(self.floor).unwrap();
        let others: Vec<&dyn Signer> = others.iter().map(|key| *key as &dyn Signer).collect();
        let checked = build_legacy_transaction(
            Hash::new_from_array(latest.blockhash),
            payer,
            &others,
            ixs,
            LIMIT,
            0,
        )
        .expect("packet fits 1232 bytes");
        let signature: [u8; 64] = checked.signature().as_ref().try_into().unwrap();
        if let Err(error) = self
            .rpc
            .send_transaction(checked.packet_bytes(), latest.context_slot)
        {
            let simulation = self
                .rpc
                .simulate_transaction(checked.packet_bytes(), latest.context_slot);
            panic!(
                "send refused: {error:?}; simulation {:?}",
                simulation.map(|s| (s.error.map(|e| e.value().clone()), s.logs))
            );
        }
        let start = Instant::now();
        loop {
            if let Ok(snapshot) = self.rpc.signature_statuses(&[signature]) {
                if let Some(Some(status)) = snapshot.statuses.first() {
                    if status.commitment == Some(Commitment::Finalized) {
                        assert!(
                            status.error.is_none(),
                            "finalized with {:?}",
                            status.error.as_ref().map(|e| e.value())
                        );
                        break;
                    }
                }
            }
            assert!(start.elapsed() < FINALITY, "transaction finality timeout");
            thread::sleep(Duration::from_millis(150));
        }
        let receipt = self.admit(signature);
        assert!(!receipt.failed);
        self.check_ledger();
        receipt
    }

    /// Simulates `ixs` paid by `payer` and checks that the program refuses
    /// instruction `index` (the two compute-budget ones come first) with
    /// `expected`. Nothing is sent, no fee is paid.
    fn refused(&mut self, payer: &Keypair, ixs: &[Instruction], index: u64, expected: MarketError) {
        let latest = self.rpc.latest_blockhash(self.floor).unwrap();
        let checked = build_legacy_transaction(
            Hash::new_from_array(latest.blockhash),
            payer,
            &[],
            ixs,
            LIMIT,
            0,
        )
        .expect("packet fits 1232 bytes");
        let simulation = self
            .rpc
            .simulate_transaction(checked.packet_bytes(), latest.context_slot)
            .unwrap();
        let error = simulation.error.as_ref().map(|e| e.value().clone());
        assert_eq!(
            error,
            Some(instruction_error(index, expected)),
            "program refusal {}",
            code(expected)
        );
        self.tally.refusals += 1;
    }

    /// Runs `flashpoint-keeper bonus <command>` on market `m` with a throwaway
    /// key file, admits every packet it paid for, runs the money ledger and
    /// returns its one-line report.
    fn keeper(&mut self, command: &str, m: usize, key: &Path, db: Option<&Path>) -> Value {
        let mut keeper = Command::new(env!("CARGO_BIN_EXE_flashpoint-keeper"));
        keeper
            .args(["bonus", command, "--rpc", &self.url, "--market"])
            .arg(hex(&self.markets[m].id))
            .arg("--keypair")
            .arg(key);
        match db {
            Some(db) => keeper.arg("--db").arg(db),
            None => keeper.arg("--genesis").arg(hex(&self.genesis)),
        };
        let output = keeper.output().unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        let mut lines = stdout.lines();
        let line = lines.next().unwrap_or_else(|| {
            panic!(
                "keeper bonus {command}: no report, stderr {:?}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
        assert!(lines.next().is_none(), "one report line");
        let report: Value = serde_json::from_str(line).unwrap();
        assert_eq!(
            output.status.success(),
            !report["outcome"].is_object(),
            "exit status follows the outcome: {report}"
        );
        let mut kinds = BTreeMap::new();
        for list in ["sent", "failed"] {
            let mut names = Vec::new();
            for step in report[list].as_array().unwrap() {
                let signature: [u8; 64] = bs58::decode(step["signature"].as_str().unwrap())
                    .into_vec()
                    .unwrap()
                    .try_into()
                    .unwrap();
                let receipt = self.admit(signature);
                assert_eq!(receipt.failed, list == "failed");
                names.push(step["kind"].clone());
            }
            kinds.insert(list, names);
        }
        assert!(
            kinds["failed"].is_empty(),
            "keeper bonus {command}: a packet failed on chain: {report}"
        );
        self.check_ledger();
        self.tally.keeper.push(json!({
            "command": command,
            "market": m + 1,
            "outcome": report["outcome"],
            "sent": kinds["sent"],
            "failed": kinds["failed"],
        }));
        self.step(&format!(
            "keeper bonus {command} market {}: {report}",
            m + 1
        ));
        report
    }

    // ---------------------------------------------------------------- instructions

    /// Creates a k=2 market for `fixture_id`; it starts OPEN under rule 0.
    fn create_market(&mut self, fixture_id: u64) -> usize {
        let args = CreateMarketArgs {
            source_id: 1,
            fixture_id,
            template_id: 2,
            template_version: 1,
            question_key: [3; 32],
            birth_ref: [4; 32],
            terms_hash: [5; 32],
            k: 2,
            admission_deadline_slot: 0,
        };
        let id = market_client::market_id(
            args.source_id,
            args.fixture_id,
            args.template_id,
            args.template_version,
            &args.question_key,
            &args.birth_ref,
        );
        let address = pda(&[state::seeds::MARKET, &id]);
        let active_slot = pda(&[
            state::seeds::ACTIVE_SLOT,
            &[args.source_id],
            &args.fixture_id.to_le_bytes(),
            &args.template_id.to_le_bytes(),
            &args.question_key,
        ]);
        let vault = pda(&[state::seeds::VAULT, address.as_ref()]);
        let payer = self.roles.payer.insecure_clone();
        let creator = self.roles.creator.insecure_clone();
        let create = Instruction {
            program_id: ID,
            accounts: accounts::CreateMarket {
                config: self.config,
                creator: creator.pubkey(),
                payer: payer.pubkey(),
                usdc_mint: self.mint,
                market: address,
                active_slot,
                vault,
                token_program: TOKEN,
                system_program: system_program::ID,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket { args }.data(),
        };
        self.markets.push(MarketKeys {
            id,
            address,
            active_slot,
            vault,
            records: Vec::new(),
            referred: Vec::new(),
        });
        self.send(&payer, &[&creator], &[create]);
        let m = self.markets.len() - 1;
        assert_eq!(self.market(m).status, state::status::OPEN);
        m
    }

    fn enable_ix(&self, m: usize) -> Instruction {
        market_client::enable_late_bonus(accounts::EnableLateBonus {
            config: self.config,
            market: self.markets[m].address,
            creator: self.roles.creator.pubkey(),
            event_authority: event_authority(),
            program: ID,
        })
    }

    fn lifecycle_ix(&self, m: usize, data: impl InstructionData) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market: self.markets[m].address,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: data.data(),
        }
    }

    fn pause(&mut self, m: usize) {
        let pauser = self.roles.pauser.insecure_clone();
        let ix = self.lifecycle_ix(m, instruction::Pause {});
        self.send(&pauser, &[], &[ix]);
        assert_eq!(self.market(m).status, state::status::PAUSED);
    }

    fn resume(&mut self, m: usize) {
        let pauser = self.roles.pauser.insecure_clone();
        let ix = self.lifecycle_ix(
            m,
            instruction::Resume {
                expected_lifecycle_seq: self.market(m).lifecycle_seq,
            },
        );
        self.send(&pauser, &[], &[ix]);
        assert_eq!(self.market(m).status, state::status::OPEN);
    }

    fn resolver_accounts(&self, m: usize) -> Vec<AccountMeta> {
        accounts::Resolve {
            config: self.config,
            market: self.markets[m].address,
            active_slot: self.markets[m].active_slot,
            rent_refund_to: self.roles.payer.pubkey(),
            resolver: self.roles.resolver.pubkey(),
            event_authority: event_authority(),
            program: ID,
        }
        .to_account_metas(None)
    }

    fn resolve(&mut self, m: usize, outcome: u8) {
        let resolver = self.roles.resolver.insecure_clone();
        let ix = Instruction {
            program_id: ID,
            accounts: self.resolver_accounts(m),
            data: instruction::Resolve {
                expected_lifecycle_seq: self.market(m).lifecycle_seq,
                outcome,
                resolution_ref: [7; 32],
            }
            .data(),
        };
        self.send(&resolver, &[], &[ix]);
        assert_eq!(self.market(m).status, state::status::RESOLVED);
    }

    fn void(&mut self, m: usize) {
        let resolver = self.roles.resolver.insecure_clone();
        let ix = Instruction {
            program_id: ID,
            accounts: self.resolver_accounts(m),
            data: instruction::Void {
                expected_lifecycle_seq: self.market(m).lifecycle_seq,
                reason: state::void_reason::FALSE_PREMISE,
                resolution_ref: [8; 32],
            }
            .data(),
        };
        self.send(&resolver, &[], &[ix]);
        assert_eq!(self.market(m).status, state::status::VOID);
    }

    fn open_ix(&self, m: usize, wallet: usize) -> Instruction {
        let key = self.wallets[wallet].key.pubkey();
        Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: key,
                market: self.markets[m].address,
                authority: key,
                position: self.position_address(m, wallet),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        }
    }

    fn accrual(&self, m: usize) -> Pubkey {
        pda(&[
            state::seeds::REFERRAL_ACCRUAL,
            self.markets[m].address.as_ref(),
            self.roles.admin.pubkey().as_ref(),
        ])
    }

    fn referrer_ledger(&self) -> Pubkey {
        pda(&[
            state::seeds::REFERRER_LEDGER,
            self.roles.admin.pubkey().as_ref(),
        ])
    }

    /// Opens the admin's referral accrual on market `m`; `wallets` then buy
    /// with it.
    fn refer(&mut self, m: usize, wallets: &[usize]) {
        let payer = self.roles.payer.insecure_clone();
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: payer.pubkey(),
                market: self.markets[m].address,
                referrer: self.roles.admin.pubkey(),
                referral_accrual: self.accrual(m),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        };
        self.send(&payer, &[], &[ix]);
        self.markets[m].referred.extend_from_slice(wallets);
    }

    fn buy_ix(&mut self, m: usize, wallet: usize, outcome: u8, gross: u64) -> Instruction {
        self.intent += 1;
        let referred = self.markets[m].referred.contains(&wallet);
        let w = &self.wallets[wallet];
        Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: self.markets[m].address,
                position: self.position_address(m, wallet),
                buyer: w.key.pubkey(),
                buyer_token: w.token,
                vault: self.markets[m].vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: referred.then(|| self.accrual(m)),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome,
                gross,
                min_shares: 1,
                expected_epoch: self.market(m).epoch,
                client_intent_id: [self.intent; 16],
                referrer: referred.then(|| self.roles.admin.pubkey()),
            }
            .data(),
        }
    }

    /// A buy on rule-1 market `m`; keeps the record the program chains, built
    /// from the `Bought` event's clock and the market's open-time fields, and
    /// checks it against the market and position chains.
    fn buy(&mut self, m: usize, wallet: usize, outcome: u8, gross: u64) -> BuyRecord {
        let before = self.fields(m);
        assert_eq!(before.rule, bonus::RULE_LATE_BONUS, "rule-1 market");
        let mut ixs = Vec::new();
        if self.position(m, wallet).is_none() {
            ixs.push(self.open_ix(m, wallet));
        }
        ixs.push(self.buy_ix(m, wallet, outcome, gross));
        let key = self.wallets[wallet].key.insecure_clone();
        let receipt = self.send(&key, &[], &ixs);
        let bought: Bought = receipt.event();
        assert_eq!(
            (bought.authority, bought.outcome, bought.gross),
            (key.pubkey(), outcome, gross)
        );
        let record = BuyRecord {
            outcome,
            since: bonus::open_secs_at(
                before.open_secs,
                before.last_resume_ts,
                bought.envelope.unix_ts,
            )
            .expect("open seconds"),
            shares: bought.shares,
            gross,
        };
        self.markets[m]
            .records
            .push((key.pubkey().to_bytes(), record));
        assert_eq!(
            self.fields(m).buy_chain,
            chain_of(self.markets[m].records.iter().map(|(_, record)| record)),
            "market chain"
        );
        let position = self.position(m, wallet).expect("position");
        assert_eq!(
            bonus::decode_position_chain(&position._reserved).expect("position layout"),
            chain_of(&self.records_of(m, wallet)),
            "position chain"
        );
        self.tally.buys += 1;
        self.tally.gross += gross;
        record
    }

    fn settle_accounts(&self, m: usize, wallet: usize) -> accounts::SettlePosition {
        let w = &self.wallets[wallet];
        accounts::SettlePosition {
            config: self.config,
            market: self.markets[m].address,
            position: self.position_address(m, wallet),
            authority: w.key.pubkey(),
            vault: self.markets[m].vault,
            destination: w.token,
            usdc_mint: self.mint,
            token_program: TOKEN,
            event_authority: event_authority(),
            program: ID,
        }
    }

    fn settle_position_ix(&self, m: usize, wallet: usize) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: self.settle_accounts(m, wallet).to_account_metas(None),
            data: instruction::SettlePosition {}.data(),
        }
    }

    fn settle_bonus_ix(
        &self,
        m: usize,
        wallet: usize,
        records: Vec<BuyRecord>,
        cursor: bool,
    ) -> Instruction {
        assert!(records.len() <= BONUS_CLAIM_RECORDS);
        let w = &self.wallets[wallet];
        market_client::settle_bonus(
            accounts::SettleBonus {
                config: self.config,
                market: self.markets[m].address,
                position: self.position_address(m, wallet),
                authority: w.key.pubkey(),
                vault: self.markets[m].vault,
                destination: w.token,
                usdc_mint: self.mint,
                token_program: TOKEN,
                claim_cursor: cursor.then(|| self.cursor_address(m, wallet)),
                event_authority: event_authority(),
                program: ID,
            },
            records,
        )
    }

    fn feed_ix(
        &self,
        m: usize,
        wallet: usize,
        expected_count: u32,
        records: Vec<BuyRecord>,
    ) -> Instruction {
        market_client::feed_claim_cursor(
            accounts::FeedClaimCursor {
                market: self.markets[m].address,
                position: self.position_address(m, wallet),
                authority: self.wallets[wallet].key.pubkey(),
                claim_cursor: self.cursor_address(m, wallet),
                system_program: system_program::ID,
                event_authority: event_authority(),
                program: ID,
            },
            expected_count,
            records,
        )
    }

    fn valve_ix(&self, m: usize, wallet: usize) -> Instruction {
        market_client::settle_bonus_valve(self.settle_accounts(m, wallet))
    }

    // ---------------------------------------------------------------- claims

    /// Settles `wallet` on market `m` with `ixs` and checks the paid amount:
    /// the wallet receives exactly `winnings` plus its cashback, as the
    /// `Settled` event says, and the vault loses exactly that.
    fn settle(
        &mut self,
        m: usize,
        wallet: usize,
        ixs: &[Instruction],
        winnings: u64,
        path: &'static str,
    ) {
        let cashback = self.position(m, wallet).expect("position").cashback_accrued;
        let (before, vault) = (self.balance(wallet), self.token(&self.markets[m].vault));
        let market = self.market(m);
        let key = self.wallets[wallet].key.insecure_clone();
        let receipt = self.send(&key, &[], ixs);
        let settled: Settled = receipt.event();
        assert_eq!((settled.winnings, settled.cashback), (winnings, cashback));
        let kind = if winnings > 0 {
            SettlementKind::Win
        } else {
            SettlementKind::CashbackOnly
        };
        assert!(settled.kind == kind);
        let paid = winnings + cashback;
        assert_eq!(
            self.balance(wallet) - before,
            paid,
            "wallet receives its claim"
        );
        assert_eq!(vault - self.token(&self.markets[m].vault), paid);
        assert_eq!(
            self.market(m).paid_winnings,
            market.paid_winnings + winnings
        );
        assert!(self.position(m, wallet).expect("position").settled);
        self.tally.winnings += winnings;
        self.tally.cashback += cashback;
        *self.tally.claims.entry(path).or_default() += 1;
    }

    /// A VOID market's refund: exactly the gross the position paid.
    fn refund(&mut self, m: usize, wallet: usize) {
        let gross = self.position(m, wallet).expect("position").gross_paid;
        let before = self.balance(wallet);
        let ix = self.settle_position_ix(m, wallet);
        let key = self.wallets[wallet].key.insecure_clone();
        let receipt = self.send(&key, &[], &[ix]);
        let settled: Settled = receipt.event();
        assert!(settled.kind == SettlementKind::Refund);
        assert_eq!(settled.refund, gross);
        assert_eq!(self.balance(wallet) - before, gross);
        self.tally.refunds += gross;
        *self.tally.claims.entry("void_refund").or_default() += 1;
    }

    /// What the program must pay `wallet` on market `m` from its records.
    fn records_claim(&self, m: usize, wallet: usize, frozen: &Frozen, scalars: &Scalars) -> u64 {
        let position = self.position(m, wallet).expect("position");
        let mut claim = ClaimProgress::default();
        claim
            .feed(
                &self.records_of(m, wallet),
                frozen,
                scalars,
                position.buy_count,
            )
            .expect("claim records");
        claim
            .finish(
                &bonus::decode_position_chain(&position._reserved).expect("position chain"),
                position.buy_count,
                position.shares[usize::from(frozen.winning_outcome)],
                frozen,
            )
            .expect("records claim")
    }

    /// Today's claim of `wallet`: its share of R by its winning shares.
    fn status_quo_claim(&self, m: usize, wallet: usize) -> u64 {
        let market = self.market(m);
        let shares =
            self.position(m, wallet).expect("position").shares[usize::from(market.winning_outcome)];
        if shares == 0 {
            return 0;
        }
        curve_math::claim_floor(market.r_final, shares, market.s_winner).expect("claim floor")
    }
}

/// The keeper index's origin: the validator's own public genesis artifact,
/// the ELF and the ABI, as `fp005_fixture.rs` writes it.
fn origin_manifest(
    validator: &mut ValidatorProcess,
    run: &Run,
    scratch: &Scratch,
    elf_sha256: &[u8; 32],
) -> OriginManifest {
    let artifact = validator.public_genesis().unwrap();
    let value = json!({
        "version": 1,
        "genesis": bs58::encode(run.genesis).into_string(),
        "program": ID.to_string(),
        "usdc_mint": run.mint.to_string(),
        "abi_digest": hex(&run::abi_digest()),
        "origin_slot": 0,
        "origin_signature": null,
        "proof": {
            "kind": "controlled_local_genesis_artifact",
            "elf_digest": hex(elf_sha256),
            "genesis_config_digest": hex(&run.genesis),
            "initial_census_digest": hex(&history::initial_census_digest()),
            "public_genesis": {
                "schema": "flashpoint.public-genesis/v1",
                "path": artifact.path,
                "sha256": artifact.sha256,
                "byte_length": artifact.byte_length.to_string(),
            },
        },
    });
    let path = scratch.0.join("bonus.origin.json");
    fs::write(&path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
    run::read_manifest(&path).unwrap()
}

/// Ticks the index until `done` gives a value; fails with the last tick error
/// after `INDEX_HORIZON`.
fn tick_until<T>(
    runner: &mut Runner,
    what: &str,
    mut done: impl FnMut(&Runner) -> Result<T, String>,
) -> T {
    let start = Instant::now();
    let mut last = String::from("no tick yet");
    loop {
        if let Err(error) = runner.tick() {
            last = format!("tick {error:?}");
        }
        match done(runner) {
            Ok(value) => return value,
            Err(reason) => last = format!("{last}; {reason}"),
        }
        assert!(
            start.elapsed() < INDEX_HORIZON,
            "the index did not reach {what}: {last}"
        );
        last.clear();
        thread::sleep(Duration::from_millis(500));
    }
}

/// Market 2: rule 1, resolved, no pass. The fallback's 7 days cannot pass on
/// a wall-clock validator, so `keeper bonus fallback` waits and sends nothing;
/// a winner cannot claim yet, a loser can.
fn market_waiting_for_fallback(run: &mut Run, creator: &Path, signer: &Path) -> usize {
    let m = run.create_market(65);
    run.pause(m);
    let report = run.keeper("enable", m, creator, None);
    assert_eq!(report["outcome"], "done");
    run.resume(m);
    run.buy(m, B, 1, 1_000_000);
    run.buy(m, C, 0, 2_000_000);
    run.pause(m);
    run.resolve(m, 1);
    let report = run.keeper("fallback", m, signer, None);
    assert_eq!(report["outcome"], "waiting", "the fallback is 7 days away");
    assert_eq!(report["sent"], json!([]));
    assert_eq!(report["failed"], json!([]));
    let fields = run.fields(m);
    assert_eq!(fields.final_state, bonus::FINAL_OPEN);
    let key = run.wallets[B].key.insecure_clone();
    let ix = run.settle_position_ix(m, B);
    run.refused(&key, &[ix], 2, MarketError::BonusNotFinal);
    let ix = run.settle_position_ix(m, C);
    run.settle(m, C, &[ix], 0, "loser_settle_position");
    run.step("market 2 resolved, waiting for a pass or the fallback");
    m
}

/// Market 3: rule 1, VOID. The bonus instructions refuse it and each refund
/// returns the gross paid, which empties the vault.
fn void_market(run: &mut Run, creator: &Path) -> usize {
    let m = run.create_market(66);
    run.pause(m);
    let report = run.keeper("enable", m, creator, None);
    assert_eq!(report["outcome"], "done");
    run.resume(m);
    run.buy(m, A, 1, 1_000_000);
    run.buy(m, F, 0, 3_000_000);
    run.pause(m);
    run.void(m);
    let cranker = run.cranker.insecure_clone();
    let ix = crank::crank_instruction(
        &run.market(m),
        cranker.pubkey(),
        0,
        &CrankStep::Batch {
            expected_count: 0,
            records: run.records_of(m, A),
        },
    )
    .expect("batch instruction");
    run.refused(&cranker, &[ix], 2, MarketError::NotResolved);
    let key = run.wallets[A].key.insecure_clone();
    let ix = run.settle_bonus_ix(m, A, run.records_of(m, A), false);
    run.refused(&key, &[ix], 2, MarketError::NotResolved);
    let ix = run.feed_ix(m, A, 0, run.records_of(m, A));
    run.refused(&key, &[ix], 2, MarketError::NotResolved);
    run.refund(m, A);
    run.refund(m, F);
    assert_eq!(
        run.token(&run.markets[m].vault),
        0,
        "refunds empty the vault"
    );
    run.step("market 3 void, refunded");
    m
}

#[test]
#[ignore = "slow: local validator; bonus-localhost group"]
fn rule1_market_runs_from_creation_to_payouts_on_the_local_validator() {
    let started = Instant::now();
    let elf = fs::read(
        PathBuf::from(std::env::var("SBF_OUT_DIR").expect("SBF_OUT_DIR from scripts/env.sh"))
            .join("flashpoint_market.so"),
    )
    .expect("the pinned ELF; run scripts/build-sbf.sh");
    let elf_sha256: [u8; 32] = Sha256::digest(&elf).into();
    let scratch = Scratch::new();
    let faucet = Keypair::new();
    let roles = RoleKeys::new();
    // The program's upgrade authority is the admin, which signs InitConfig.
    let mut validator = ValidatorProcess::start_with_history(
        &faucet.pubkey().to_string(),
        &roles.admin.pubkey().to_string(),
        LedgerHistoryProfile::OwnedRun,
        |url| {
            LoopbackRpc::new(url, limits())
                .is_ok_and(|rpc| rpc.genesis_hash().is_ok() && rpc.slot(1).is_ok())
        },
    );
    assert!(validator.url.starts_with("http://127.0.0.1:"));
    let mut run = Run::new(&validator.url, faucet, roles, 6, started);
    let creator_key = scratch.key_file("creator.json", &run.roles.creator);
    let cranker_key = scratch.key_file("cranker.json", &run.cranker);
    let creator = run.roles.creator.insecure_clone();
    let cranker = run.cranker.insecure_clone();
    let wallet = |run: &Run, w: usize| run.wallets[w].key.insecure_clone();

    // ------------------------------------------------------------ market 1
    // An open market refuses the switch, in the program and in the keeper: a
    // buy quoted under rule 0 must not land under rule 1.
    let m1 = run.create_market(64);
    let ix = run.enable_ix(m1);
    run.refused(&creator, &[ix], 2, MarketError::InvalidStatus);
    let report = run.keeper("enable", m1, &creator_key, None);
    assert_eq!(report["outcome"], json!({"error": "Keeper(NotPaused)"}));
    assert_eq!(report["sent"], json!([]));
    // A buy built against the rule-0 market before the pause...
    let stale = [run.open_ix(m1, A), run.buy_ix(m1, A, 1, 1_000_000)];
    run.pause(m1);
    let report = run.keeper("enable", m1, &creator_key, None);
    assert_eq!(report["outcome"], "done");
    assert_eq!(report["sent"][0]["kind"], "enable_late_bonus");
    assert_eq!(report["sent"].as_array().unwrap().len(), 1);
    let fields = run.fields(m1);
    assert_eq!(
        (fields.rule, fields.final_state, fields.open_secs),
        (bonus::RULE_LATE_BONUS, bonus::FINAL_OPEN, 0)
    );
    let report = run.keeper("enable", m1, &creator_key, None);
    assert_eq!(report["outcome"], "done", "enable is idempotent");
    assert_eq!(report["sent"], json!([]));
    run.refer(m1, &[A, D]);
    run.resume(m1);
    // ...cannot land under rule 1: the resume moved the epoch.
    run.refused(&wallet(&run, A), &stale, 3, MarketError::StaleEpoch);

    for (index, &(w, outcome, gross)) in PLAN[..EARLY].iter().enumerate() {
        if index == 4 {
            // A VAR pause: no buy while paused, and paused time is not open time.
            run.pause(m1);
            let ix = run.buy_ix(m1, w, outcome, gross);
            run.refused(&wallet(&run, w), &[ix], 2, MarketError::NotOpen);
            run.resume(m1);
        }
        run.buy(m1, w, outcome, gross);
    }
    run.step(&format!(
        "market 1 early buys, open {} s",
        run.open_secs(m1)
    ));

    // Markets 2 and 3 run while market 1's early buys age past the hold.
    let m2 = market_waiting_for_fallback(&mut run, &creator_key, &cranker_key);
    let m3 = void_market(&mut run, &creator_key);

    run.wait_open_secs(m1, LATE_OPEN_SECS);
    for &(w, outcome, gross) in &PLAN[EARLY..] {
        run.buy(m1, w, outcome, gross);
    }
    let since: Vec<u32> = run.markets[m1]
        .records
        .iter()
        .map(|(_, r)| r.since)
        .collect();
    let early_max = *since[..EARLY].iter().max().unwrap();
    let late_max = *since[EARLY..].iter().max().unwrap();
    // The answer clock: past every early buy's hold by MARGIN.
    run.wait_open_secs(
        m1,
        (early_max + bonus::HOLD_SECS + MARGIN).max(late_max + 1),
    );
    run.pause(m1);
    let answer_since = run.fields(m1).open_secs;
    // The categories the plan needs, read back from the chain's clock.
    let eligible = |s: u32| s + bonus::HOLD_SECS < answer_since;
    assert!(
        since[..EARLY].iter().all(|&s| eligible(s)) && since[EARLY..].iter().all(|&s| !eligible(s)),
        "planned categories missed: since {since:?}, answer {answer_since}, hold {}",
        bonus::HOLD_SECS
    );
    assert!(
        since[..EARLY]
            .iter()
            .all(|&s| s + bonus::HOLD_SECS + MARGIN <= answer_since)
            && since[EARLY..]
                .iter()
                .all(|&s| s + bonus::HOLD_SECS >= answer_since + MARGIN),
        "hold margins missed: since {since:?}, answer {answer_since}"
    );
    run.resolve(m1, 1);
    let resolved_ts = run.fields(m1).resolved_ts;
    run.step(&format!(
        "market 1 resolved, since {since:?}, answer {answer_since}"
    ));

    // Before the pass: no rule-1 claim and no status-quo claim for a winner; a
    // wallet without winning shares takes its cashback.
    let a_records = run.records_of(m1, A);
    let ix = run.settle_bonus_ix(m1, A, a_records.clone(), false);
    run.refused(&wallet(&run, A), &[ix], 2, MarketError::BonusNotFinal);
    let ix = run.feed_ix(m1, A, 0, a_records[..1].to_vec());
    run.refused(&wallet(&run, A), &[ix], 2, MarketError::BonusNotFinal);
    let ix = run.settle_position_ix(m1, A);
    run.refused(&wallet(&run, A), &[ix], 2, MarketError::BonusNotFinal);
    let ix = run.settle_position_ix(m1, F);
    run.settle(m1, F, &[ix], 0, "loser_settle_position");

    // The keeper's index replays the market's records from the chain; the
    // crank needs the writer lock, so the runner closes first.
    let db = scratch.0.join("index.sqlite");
    let manifest = origin_manifest(&mut validator, &run, &scratch, &elf_sha256);
    let market1 = run.markets[m1].address.to_bytes();
    let buy_count = run.market(m1).buy_count;
    let rows = {
        let mut runner = Runner::open(&run.url, &db, manifest.clone()).unwrap();
        tick_until(&mut runner, "market 1's records", |runner| {
            let snapshot = runner
                .store()
                .index_snapshot()
                .map_err(|e| format!("{e:?}"))?;
            let rows =
                late_bonus_records(&snapshot, market1).map_err(|e| format!("records {e:?}"))?;
            if rows.len() as u64 == buy_count {
                Ok(rows)
            } else {
                Err(format!("{} of {buy_count} records", rows.len()))
            }
        })
    };
    assert_eq!(
        rows, run.markets[m1].records,
        "the index derives every record"
    );
    run.step("index has market 1's records");

    // The keeper's pass from the index, then a rerun that has nothing to do.
    let report = run.keeper("crank", m1, &cranker_key, Some(&db));
    assert_eq!(report["outcome"], "done");
    assert_eq!(report["records"], "index");
    let kinds: Vec<&str> = report["sent"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step["kind"].as_str().unwrap())
        .collect();
    let batches = run.markets[m1].records.len().div_ceil(BONUS_BATCH_RECORDS);
    let mut expected_kinds = vec!["bonus_batch"; batches];
    expected_kinds.push("close_bonus_pass");
    assert_eq!(kinds, expected_kinds);
    let report = run.keeper("crank", m1, &cranker_key, Some(&db));
    assert_eq!(report["outcome"], "done");
    assert_eq!(report["sent"], json!([]), "a finished pass sends nothing");

    // The pass the keeper finished is the one the records give.
    let market = run.market(m1);
    let records = market_records(&market, &wallet_records(&rows)).expect("market records");
    let plan = plan_crank(&market, &records, BONUS_BATCH_RECORDS).expect("crank plan");
    let frozen = frozen(&market).expect("frozen");
    assert_eq!(frozen.answer_since, answer_since);
    let mut expected = PassProgress::new(plan.lam);
    expected
        .feed(&records, &frozen, market.buy_count)
        .expect("pass");
    let scalars = expected
        .finish(&run.fields(m1).buy_chain, market.buy_count)
        .expect("scalars");
    let fields = run.fields(m1);
    assert_eq!(fields.final_state, bonus::FINAL_PASS);
    assert_eq!(fields.scalars, scalars);
    assert!(
        plan.lam > 0 && scalars.tau > 0,
        "the market has a bonus to pay"
    );
    // E's late buy is below 1x and the pot pays its floor in full.
    assert!(expected.sums.need > 0 && scalars.k == bonus::ONE);
    let pass = crank::pass_address(&run.markets[m1].address, &cranker.pubkey()).0;
    assert!(run.account(&pass).is_none(), "the cranker's pass is closed");
    // A final market takes no more batches and no fallback.
    let ix = crank::crank_instruction(
        &market,
        cranker.pubkey(),
        plan.lam,
        &CrankStep::Batch {
            expected_count: 0,
            records: plan.batches[0].clone(),
        },
    )
    .expect("batch instruction");
    run.refused(&cranker, &[ix], 2, MarketError::BonusAlreadyFinal);
    let report = run.keeper("fallback", m1, &cranker_key, None);
    assert_eq!(report["outcome"], "done");
    assert_eq!(report["sent"], json!([]));

    // A winner must claim with records; foreign records do not match.
    let ix = run.settle_position_ix(m1, A);
    run.refused(
        &wallet(&run, A),
        &[ix],
        2,
        MarketError::BonusRecordsRequired,
    );
    let ix = run.settle_bonus_ix(m1, E, run.records_of(m1, D), false);
    run.refused(&wallet(&run, E), &[ix], 2, MarketError::BonusChainMismatch);

    // Every wallet's records claim, against today's claim.
    let claims: Vec<u64> = (0..6)
        .map(|w| run.records_claim(m1, w, &frozen, &scalars))
        .collect();
    let today: Vec<u64> = (0..6).map(|w| run.status_quo_claim(m1, w)).collect();
    assert_eq!((claims[F], today[F]), (0, 0));
    assert!(claims[A] < today[A], "the early buyer pays the tax");
    assert!(claims.iter().sum::<u64>() <= today.iter().sum::<u64>());
    assert!(today.iter().sum::<u64>() <= market.r_final);
    // The 1x floor: every winning wallet gets back at least what it paid for
    // its winning buys, less one micro of rounding per buy.
    for w in [A, B, C, D, E] {
        let winning: Vec<BuyRecord> = run
            .records_of(m1, w)
            .into_iter()
            .filter(|record| record.outcome == 1)
            .collect();
        let gross: u64 = winning.iter().map(|record| record.gross).sum();
        assert!(claims[w] + winning.len() as u64 >= gross, "1x floor");
    }
    assert!(
        today[E] < 3_000_000 && claims[E] >= 3_000_000 - 1,
        "E's buy is below 1x and the floor lifts it"
    );

    // A claims through a cursor fed twice (its taxed first record, then its
    // losing one), then settles its held record with the cursor; its claim
    // includes cashback.
    assert_eq!(a_records.len(), 3);
    assert!(run.position(m1, A).unwrap().cashback_accrued > 0);
    let ix = run.feed_ix(m1, A, 1, a_records[..1].to_vec());
    run.refused(&wallet(&run, A), &[ix], 2, MarketError::BonusPassMismatch);
    let ix = run.feed_ix(m1, A, 0, a_records[..1].to_vec());
    run.send(&wallet(&run, A), &[], &[ix]);
    let ix = run.feed_ix(m1, A, 1, a_records[1..2].to_vec());
    run.send(&wallet(&run, A), &[], &[ix]);
    let cursor: ClaimCursor = decode(&run.account(&run.cursor_address(m1, A)).expect("cursor"));
    let mut prefix = ClaimProgress::default();
    prefix
        .feed(
            &a_records[..2],
            &frozen,
            &scalars,
            run.position(m1, A).unwrap().buy_count,
        )
        .expect("prefix");
    assert_eq!(
        (
            cursor.count,
            cursor.chain,
            cursor.adjustment,
            cursor.winning_shares
        ),
        (
            prefix.count,
            prefix.chain,
            prefix.adjustment,
            prefix.winning_shares
        )
    );
    assert!(cursor.adjustment < 0, "the cursor carries A's tax");
    let ix = run.settle_bonus_ix(m1, A, a_records[2..].to_vec(), true);
    run.settle(m1, A, &[ix], claims[A], "winner_cursor");
    assert!(
        run.account(&run.cursor_address(m1, A)).is_none(),
        "the cursor closes with the claim"
    );
    let ix = run.settle_bonus_ix(m1, A, a_records.clone(), false);
    run.refused(&wallet(&run, A), &[ix], 2, MarketError::AlreadySettled);
    // B and C claim with their own records, D with the keeper's.
    for w in [B, C] {
        let ix = run.settle_bonus_ix(m1, w, run.records_of(m1, w), false);
        run.settle(m1, w, &[ix], claims[w], "winner_records");
    }
    let d_records = position_records(
        &run.market(m1),
        &run.position(m1, D).unwrap(),
        &wallet_records(&rows),
    )
    .expect("keeper records of D");
    let ix = run.settle_bonus_ix(m1, D, d_records, false);
    run.settle(m1, D, &[ix], claims[D], "winner_keeper_records");
    // E's valve is 30 days away; E's claim stays in the vault.
    let ix = run.valve_ix(m1, E);
    run.refused(&wallet(&run, E), &[ix], 2, MarketError::BonusTooEarly);
    *run.tally
        .claims
        .entry("valve_refused_too_early")
        .or_default() += 1;
    let position = run.position(m1, E).unwrap();
    let valve = bonus::valve_winnings(position.shares[1], position.buy_count, &frozen, scalars.tau)
        .expect("valve");
    assert!(
        valve <= claims[E],
        "the valve never beats the records claim"
    );

    // The treasury takes its share and the referral sweep moves the admin's
    // accrual; the claim needs more than this market accrued.
    let admin = run.roles.admin.insecure_clone();
    let payer = run.roles.payer.insecure_clone();
    let market = run.market(m1);
    let available = market.fee_locked
        - market.cashback_accrued
        - market.referral_accrued
        - market.treasury_withdrawn;
    assert!(available > 0);
    let treasury_before = run.token(&run.treasury);
    let withdraw = Instruction {
        program_id: ID,
        accounts: accounts::WithdrawTreasury {
            config: run.config,
            market: run.markets[m1].address,
            admin: admin.pubkey(),
            vault: run.markets[m1].vault,
            destination: run.treasury,
            usdc_mint: run.mint,
            token_program: TOKEN,
            event_authority: event_authority(),
            program: ID,
        }
        .to_account_metas(None),
        data: instruction::WithdrawTreasury { amount: available }.data(),
    };
    let receipt = run.send(&admin, &[], &[withdraw]);
    let withdrawn: TreasuryWithdrawn = receipt.event();
    assert_eq!(withdrawn.amount, available);
    assert_eq!(run.token(&run.treasury) - treasury_before, available);
    run.tally.treasury += available;
    let ledger = run.referrer_ledger();
    let open = market_client::open_referrer_ledger(accounts::OpenReferrerLedger {
        payer: payer.pubkey(),
        referrer: admin.pubkey(),
        referrer_ledger: ledger,
        system_program: system_program::ID,
    });
    run.send(&payer, &[], &[open]);
    let referral_before = run.token(&run.referral_vault);
    let sweep = market_client::sweep_referral(accounts::SweepReferral {
        config: run.config,
        market: run.markets[m1].address,
        referrer: admin.pubkey(),
        referral_accrual: run.accrual(m1),
        referrer_ledger: ledger,
        vault: run.markets[m1].vault,
        referral_vault: run.referral_vault,
        usdc_mint: run.mint,
        token_program: TOKEN,
        event_authority: event_authority(),
        program: ID,
    });
    let receipt = run.send(&payer, &[], &[sweep]);
    let swept: ReferralSwept = receipt.event();
    assert_eq!(swept.amount, market.referral_accrued);
    assert!(swept.amount > 0);
    assert_eq!(
        run.token(&run.referral_vault) - referral_before,
        swept.amount
    );
    run.tally.swept += swept.amount;
    let balance = decode::<ReferrerLedger>(&run.account(&ledger).expect("ledger")).balance;
    assert!(balance < state::REFERRER_MIN_CLAIM);
    let claim = market_client::claim_referral(
        accounts::ClaimReferral {
            config: run.config,
            referrer_ledger: ledger,
            referrer: admin.pubkey(),
            referral_vault: run.referral_vault,
            recipient: run.treasury,
            usdc_mint: run.mint,
            token_program: TOKEN,
            event_authority: event_authority(),
            program: ID,
        },
        balance,
    );
    run.refused(&admin, &[claim], 2, MarketError::ClaimBelowMinimum);

    // What stays in market 1's vault: the rounding dust of the records claims,
    // within the AC-7.4 bound, and E's unclaimed records claim.
    let market = run.market(m1);
    let records_total: u64 = claims.iter().sum();
    let dust = market.r_final - records_total;
    let winning_buys = records.iter().filter(|record| record.outcome == 1).count() as u64;
    let winners = (0..6)
        .filter(|&w| run.position(m1, w).unwrap().shares[1] > 0)
        .count() as u64;
    let profit_ceil = u64::try_from(expected.sums.profit.div_ceil(1 << 64)).unwrap();
    let bound = winning_buys + winners + profit_ceil;
    assert!(dust <= bound, "dust {dust} above {bound}");
    let vault1 = run.token(&run.markets[m1].vault);
    assert_eq!(
        vault1,
        dust + claims[E],
        "market 1 keeps dust and E's claim"
    );
    let vault2 = run.token(&run.markets[m2].vault);
    let market2 = run.market(m2);
    assert_eq!(u128::from(vault2), obligation(&market2));
    let vault3 = run.token(&run.markets[m3].vault);
    assert_eq!(vault3, 0);
    let referral_vault = run.token(&run.referral_vault);
    assert_eq!(referral_vault, balance);
    run.step("claims, treasury and referral done");

    // The keeper's accounting from the index matches the chain's counters,
    // and its conservation proof holds against the real vaults.
    let last = run.floor;
    let projection: AccountingProjection = {
        let mut runner = Runner::open(&run.url, &db, manifest).unwrap();
        tick_until(&mut runner, "the last transaction", |runner| {
            let snapshot = runner
                .store()
                .index_snapshot()
                .map_err(|e| format!("{e:?}"))?;
            if snapshot.watermark < last {
                return Err(format!("watermark {} below {last}", snapshot.watermark));
            }
            let projection = runner
                .store()
                .index_accounting()
                .map_err(|e| format!("accounting {e:?}"))?;
            match &projection.availability {
                Availability::Available => Ok(projection),
                Availability::Unavailable(reasons) => Err(format!("unavailable {reasons:?}")),
            }
        })
    };
    let mut positions = 0;
    for m in [m1, m2, m3] {
        let chain = run.market(m);
        let index = &projection.markets[&run.markets[m].address.to_bytes()];
        assert_eq!(
            (
                index.status,
                index.epoch,
                index.event_seq,
                index.lifecycle_seq,
                index.buy_count,
                index.r_final,
                index.s_winner,
                index.winning_outcome,
            ),
            (
                chain.status,
                chain.epoch,
                chain.event_seq,
                chain.lifecycle_seq,
                chain.buy_count,
                chain.r_final,
                chain.s_winner,
                chain.winning_outcome,
            ),
            "market {} scalars",
            m + 1
        );
        let wide = |v: u64| u128::from(v);
        assert_eq!(
            [
                index.reserve_r,
                index.fee_locked,
                index.total_gross,
                index.cashback_accrued,
                index.referral_accrued,
                index.referral_swept,
                index.treasury_withdrawn,
                index.paid_winnings,
                index.paid_cashback,
                index.paid_refunds,
            ],
            [
                wide(chain.reserve_r),
                wide(chain.fee_locked),
                wide(chain.total_gross),
                wide(chain.cashback_accrued),
                wide(chain.referral_accrued),
                wide(chain.referral_swept),
                wide(chain.treasury_withdrawn),
                wide(chain.paid_winnings),
                wide(chain.paid_cashback),
                wide(chain.paid_refunds),
            ],
            "market {} money counters",
            m + 1
        );
        let pending = m == m2;
        assert_eq!(
            index.availability,
            if pending {
                Availability::Unavailable(vec![UnavailableReason::BonusPending])
            } else {
                Availability::Available
            },
            "market {} availability",
            m + 1
        );
        for w in 0..run.wallets.len() {
            let Some(position) = run.position(m, w) else {
                continue;
            };
            let index = &projection.positions[&(
                run.markets[m].address.to_bytes(),
                run.wallets[w].key.pubkey().to_bytes(),
            )];
            assert_eq!(
                (
                    index.shares,
                    index.gross,
                    index.buy_count,
                    index.cashback_accrued,
                    index.delivered,
                ),
                (
                    position.shares,
                    u128::from(position.gross_paid),
                    u64::from(position.buy_count),
                    u128::from(position.cashback_accrued),
                    position.settled,
                ),
                "market {} position {w}",
                m + 1
            );
            positions += 1;
        }
    }
    run.step("index accounting matches the chain");
    let (lamports_before, lamports_after) = run.check_lamports();

    let text = |value: u64| value.to_string();
    let report = json!({
        "schema": "fp064-bonus-localhost/v1",
        "evidence_class": "simulated",
        "n_runs": 1,
        "node": "solana-test-validator 3.1.10, 127.0.0.1, ticks-per-slot 8",
        "elf_sha256": hex(&elf_sha256),
        "wall_secs": text(started.elapsed().as_secs()),
        "markets": {
            "count": run.markets.len(),
            "rule1_passed": 1,
            "rule1_waiting_for_fallback": 1,
            "rule1_void": 1,
        },
        "buys": {
            "total": run.tally.buys,
            "market1": run.markets[m1].records.len(),
            "market2": run.markets[m2].records.len(),
            "market3": run.markets[m3].records.len(),
            "market1_eligible": EARLY,
            "market1_in_hold": PLAN.len() - EARLY,
            "market1_below_1x": 1,
            "market1_since": since,
            "market1_answer_since": answer_since,
            "hold_secs": bonus::HOLD_SECS,
            "margin_secs": MARGIN,
        },
        "claims": run.tally.claims,
        "keeper": run.tally.keeper,
        "simulated_refusals": run.tally.refusals,
        "index": {
            "watermark": text(projection.as_of),
            "markets_compared": 3,
            "positions_compared": positions,
            "market2": "bonus_pending",
        },
        "ledger": {
            "usdc": {
                "minted": text(run.minted),
                "buys_gross": text(run.tally.gross),
                "winnings_paid": text(run.tally.winnings),
                "cashback_paid": text(run.tally.cashback),
                "refunds_paid": text(run.tally.refunds),
                "treasury_withdrawn": text(run.tally.treasury),
                "referral_swept": text(run.tally.swept),
            },
            "lamports": {
                "per_signature": text(run.lamports_per_signature),
                "transactions": run.tally.transactions,
                "signatures": run.tally.signatures,
                "fees": text(run.tally.fees),
                "accounts": run.seen.len(),
                "before": lamports_before.to_string(),
                "after": lamports_after.to_string(),
            },
            "final_vaults": [
                {
                    "market": 1,
                    "balance": text(vault1),
                    "rounding_dust": text(dust),
                    "dust_bound": text(bound),
                    "unclaimed_records_claim_of_valve_wallet": text(claims[E]),
                },
                {
                    "market": 2,
                    "balance": text(vault2),
                    "reason": "resolved without a pass: R and the fees wait for a pass or the 7-day fallback",
                },
                { "market": 3, "balance": text(vault3), "reason": "void, fully refunded" },
            ],
            "referral_vault": {
                "balance": text(referral_vault),
                "reason": "the admin's swept referral, below the claim minimum",
                "claim_minimum": text(state::REFERRER_MIN_CLAIM),
            },
            "resolved_ts": resolved_ts.to_string(),
        },
    });
    // Written to the process stdout, past the test harness's capture, so the
    // line shows without --nocapture.
    let mut stdout = std::io::stdout().lock();
    writeln!(stdout, "BONUS_LOCALHOST_REPORT {report}").unwrap();
    stdout.flush().unwrap();
}
