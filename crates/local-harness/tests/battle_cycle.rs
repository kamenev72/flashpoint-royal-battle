//! FP-065: the Battle program end to end in LiteSVM with classic SPL tokens: config,
//! entries, picks in the chain-clock window, rounds, halftime, payouts, fees and refunds, and
//! one account-substitution matrix over every instruction (`MATRIX`). Needs
//! `$SBF_OUT_DIR/flashpoint_battle.so` (`scripts/build-sbf.sh battle`).

use anchor_lang::{
    error::ErrorCode as AnchorError, AccountDeserialize, AccountSerialize, AnchorDeserialize,
    AnchorSerialize, Discriminator, InstructionData, ToAccountMetas,
};
use base64::Engine;
use flashpoint_battle::{
    accounts, cu, instruction,
    state::{battle_state, seeds, Battle, Config, Entry, Round},
    BattleError, CreateBattleArgs, OpenRoundArgs, RoundApplied, RoundOpened, ID,
};
use litesvm::{
    types::{FailedTransactionMetadata, TransactionMetadata},
    LiteSVM,
};
use local_harness::{
    build_legacy_transaction,
    program_fixture::{battle_artifact_identity, program_data_address, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{
        create_account_with_rent_ix, init_account3_ix, init_mint2_ix, mint_to_ix, token_amount,
        transfer_checked_ix, DECIMALS,
    },
};
use sha2::{Digest, Sha256};
use solana_instruction::{AccountMeta, Instruction};
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;
use std::path::PathBuf;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const TOKEN: Pubkey = pubkey!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const ASSOCIATED_TOKEN: Pubkey = pubkey!("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
const ENTRY_AMOUNT: u64 = 5_000_000;
const T0: i64 = 1_800_000_000;
const WINDOW: i64 = 20;
/// `build_legacy_transaction` puts the two compute-budget instructions first, so the
/// Battle instruction of every test transaction is at index 2.
const PROGRAM_IX: u8 = 2;

/// The built Battle ELF, admitted only if it matches this host's `battle_pin`
/// (`program_fixture.rs`): the cycle runs the pinned program, and a program change updates the
/// pin in the same PR.
fn battle_elf() -> Vec<u8> {
    let path = PathBuf::from(std::env::var("SBF_OUT_DIR").expect("source scripts/env.sh"))
        .join("flashpoint_battle.so");
    let bytes = std::fs::read(path).expect("built battle ELF: scripts/build-sbf.sh battle");
    if let Err(refusal) = battle_artifact_identity(&bytes) {
        panic!("battle ELF refused by battle_pin: {refusal:?}");
    }
    bytes
}

/// A fixed keypair per number, so every run derives the same addresses and PDA bumps (and so
/// the same compute units).
fn fixed_key(n: u32) -> Keypair {
    let mut seed_bytes = [0u8; 32];
    seed_bytes[..4].copy_from_slice(&n.to_le_bytes());
    seed_bytes[4..8].copy_from_slice(b"FP65");
    Keypair::new_from_array(seed_bytes)
}

struct World {
    svm: LiteSVM,
    next_key: u32,
    payer: Keypair,
    upgrader: Keypair,
    admin: Keypair,
    keeper: Keypair,
    mint: Pubkey,
    mint_authority: Keypair,
    treasury: Pubkey,
    program_data: Pubkey,
}

#[allow(clippy::result_large_err)]
fn send(
    svm: &mut LiteSVM,
    signers: &[&Keypair],
    ix: Instruction,
) -> Result<TransactionMetadata, FailedTransactionMetadata> {
    let checked = build_legacy_transaction(svm, signers[0], &signers[1..], &[ix], 400_000, 0)
        .expect("battle test transaction must fit and be signed");
    let r = send_legacy_transaction(svm, checked);
    svm.expire_blockhash();
    r
}

fn assert_custom(r: Result<TransactionMetadata, FailedTransactionMetadata>, e: BattleError) {
    let code = u32::from(e);
    match r {
        Err(f) => assert_eq!(
            f.err,
            TransactionError::InstructionError(PROGRAM_IX, InstructionError::Custom(code)),
            "expected {e:?}; logs: {:#?}",
            f.meta.logs
        ),
        Ok(m) => panic!("expected {e:?}, got success; logs: {:#?}", m.logs),
    }
}

fn set_time(svm: &mut LiteSVM, unix: i64) {
    let mut clock: anchor_lang::prelude::Clock = svm.get_sysvar();
    clock.unix_timestamp = unix;
    clock.slot += 1;
    svm.set_sysvar(&clock);
}

impl World {
    fn new() -> Self {
        let mut svm = LiteSVM::new();
        svm.add_program(ID, &battle_elf()).expect("load battle ELF");
        let payer = fixed_key(1);
        svm.airdrop(&payer.pubkey(), 100_000_000_000).unwrap();
        let upgrader = fixed_key(2);
        let program_data = set_upgrade_authority(&mut svm, &ID, &upgrader.pubkey());
        let mint_authority = fixed_key(3);
        let mint = fixed_key(4);
        send(
            &mut svm,
            &[&payer, &mint],
            create_account_with_rent_ix(&payer.pubkey(), &mint.pubkey(), 82, 3_000_000),
        )
        .unwrap();
        send(
            &mut svm,
            &[&payer],
            init_mint2_ix(&mint.pubkey(), &mint_authority.pubkey(), None),
        )
        .unwrap();
        let mut w = World {
            svm,
            next_key: 100,
            payer,
            upgrader,
            admin: fixed_key(5),
            keeper: fixed_key(6),
            mint: mint.pubkey(),
            mint_authority,
            treasury: Pubkey::default(),
            program_data,
        };
        let treasury_owner = Pubkey::new_unique();
        w.treasury = w.token_account(&treasury_owner, 0);
        let keeper = w.keeper.pubkey();
        w.svm.airdrop(&keeper, 10_000_000_000).unwrap();
        w
    }

    fn key(&mut self) -> Keypair {
        self.next_key += 1;
        fixed_key(self.next_key)
    }

    /// Another mint with the same authority, for substitution probes.
    fn new_mint(&mut self, decimals: u8) -> Pubkey {
        let mint = self.key();
        send(
            &mut self.svm,
            &[&self.payer, &mint],
            create_account_with_rent_ix(&self.payer.pubkey(), &mint.pubkey(), 82, 3_000_000),
        )
        .unwrap();
        let mut init = init_mint2_ix(&mint.pubkey(), &self.mint_authority.pubkey(), None);
        init.data[1] = decimals; // InitializeMint2 { decimals, .. }
        send(&mut self.svm, &[&self.payer], init).unwrap();
        mint.pubkey()
    }

    fn token_account(&mut self, owner: &Pubkey, amount: u64) -> Pubkey {
        let mint = self.mint;
        self.token_account_of(&mint, owner, amount)
    }

    fn token_account_of(&mut self, mint: &Pubkey, owner: &Pubkey, amount: u64) -> Pubkey {
        let account = self.key();
        send(
            &mut self.svm,
            &[&self.payer, &account],
            create_account_with_rent_ix(&self.payer.pubkey(), &account.pubkey(), 165, 3_000_000),
        )
        .unwrap();
        send(
            &mut self.svm,
            &[&self.payer],
            init_account3_ix(&account.pubkey(), mint, owner),
        )
        .unwrap();
        if amount > 0 {
            send(
                &mut self.svm,
                &[&self.payer, &self.mint_authority],
                mint_to_ix(
                    mint,
                    &account.pubkey(),
                    &self.mint_authority.pubkey(),
                    amount,
                ),
            )
            .unwrap();
        }
        account.pubkey()
    }

    /// A wallet with lamports and one entry plus a spare unit of tokens.
    fn fund(&mut self) -> (Keypair, Pubkey) {
        self.fund_with(ENTRY_AMOUNT + 1)
    }

    fn fund_with(&mut self, tokens: u64) -> (Keypair, Pubkey) {
        let p = self.key();
        self.svm.airdrop(&p.pubkey(), 1_000_000_000).unwrap();
        let token = self.token_account(&p.pubkey(), tokens);
        (p, token)
    }

    /// A copy of `account` at a new address, owned by another program.
    fn foreign_copy(&mut self, account: &Pubkey) -> Pubkey {
        let mut copy = self.svm.get_account(account).expect("account to copy");
        copy.owner = Pubkey::new_unique();
        let address = Pubkey::new_unique();
        self.svm.set_account(address, copy).unwrap();
        address
    }

    fn config(&self) -> Pubkey {
        Pubkey::find_program_address(&[seeds::CONFIG], &ID).0
    }

    fn init_config_ix(&self, upgrade_authority: &Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::InitConfig {
                config: self.config(),
                payer: self.payer.pubkey(),
                upgrade_authority: *upgrade_authority,
                program_data: self.program_data,
                mint: self.mint,
                treasury: self.treasury,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::InitConfig {
                admin: self.admin.pubkey(),
                keeper: self.keeper.pubkey(),
            }
            .data(),
        }
    }

    fn init_config(&mut self) {
        let ix = self.init_config_ix(&self.upgrader.pubkey());
        let (payer, up) = (self.payer.insecure_clone(), self.upgrader.insecure_clone());
        send(&mut self.svm, &[&payer, &up], ix).unwrap();
    }

    /// `signer` is the current admin, `new_admin` the signer that must equal `admin`.
    fn set_config_ix(
        &self,
        signer: &Pubkey,
        new_admin: &Pubkey,
        admin: Pubkey,
        keeper: Pubkey,
        treasury: &Pubkey,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::SetConfig {
                config: self.config(),
                admin: *signer,
                new_admin: *new_admin,
                treasury: *treasury,
            }
            .to_account_metas(None),
            data: instruction::SetConfig { admin, keeper }.data(),
        }
    }

    fn config_account(&self) -> Config {
        let account = self
            .svm
            .get_account(&self.config())
            .expect("config account");
        Config::try_deserialize(&mut account.data.as_slice()).unwrap()
    }

    fn battle_key(id: u64) -> Pubkey {
        Pubkey::find_program_address(&[seeds::BATTLE, &id.to_le_bytes()], &ID).0
    }

    fn vault_key(battle: &Pubkey) -> Pubkey {
        Pubkey::find_program_address(&[seeds::VAULT, battle.as_ref()], &ID).0
    }

    fn entry_key(battle: &Pubkey, player: &Pubkey) -> Pubkey {
        Pubkey::find_program_address(&[seeds::ENTRY, battle.as_ref(), player.as_ref()], &ID).0
    }

    fn create_battle(&mut self, id: u64, min_players: u32) -> Pubkey {
        let keeper = self.keeper.insecure_clone();
        let ix = self.create_battle_ix(id, min_players, &keeper.pubkey());
        send(&mut self.svm, &[&keeper], ix).unwrap();
        Self::battle_key(id)
    }

    fn create_battle_ix(&self, id: u64, min_players: u32, keeper: &Pubkey) -> Instruction {
        let battle = Self::battle_key(id);
        Instruction {
            program_id: ID,
            accounts: accounts::CreateBattle {
                config: self.config(),
                keeper: *keeper,
                battle,
                vault: Self::vault_key(&battle),
                mint: self.mint,
                token_program: TOKEN,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::CreateBattle {
                args: CreateBattleArgs {
                    battle_id: id,
                    match_id: [7; 32],
                    rules_hash: [9; 32],
                    entry_amount: ENTRY_AMOUNT,
                    min_players,
                    join_deadline: T0 + 100,
                    window_secs: WINDOW,
                    delta_secs: 5,
                },
            }
            .data(),
        }
    }

    fn join_ix(&self, battle: &Pubkey, player: &Pubkey, player_token: &Pubkey) -> Instruction {
        self.join_tickets_ix(battle, player, player_token, 1)
    }

    fn join_tickets_ix(
        &self,
        battle: &Pubkey,
        player: &Pubkey,
        player_token: &Pubkey,
        tickets: u32,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Join {
                battle: *battle,
                entry: Self::entry_key(battle, player),
                player: *player,
                player_token: *player_token,
                vault: Self::vault_key(battle),
                mint: self.mint,
                token_program: TOKEN,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::Join { tickets }.data(),
        }
    }

    fn add_tickets_ix(
        &self,
        battle: &Pubkey,
        player: &Pubkey,
        player_token: &Pubkey,
        tickets: u32,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::AddTickets {
                battle: *battle,
                entry: Self::entry_key(battle, player),
                player: *player,
                player_token: *player_token,
                vault: Self::vault_key(battle),
                mint: self.mint,
                token_program: TOKEN,
            }
            .to_account_metas(None),
            data: instruction::AddTickets { tickets }.data(),
        }
    }

    fn keeper_ix(&self, battle: &Pubkey, data: Vec<u8>, keeper: &Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::KeeperAction {
                config: self.config(),
                keeper: *keeper,
                battle: *battle,
            }
            .to_account_metas(None),
            data,
        }
    }

    fn keeper_send(
        &mut self,
        battle: &Pubkey,
        data: Vec<u8>,
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        let keeper = self.keeper.insecure_clone();
        let ix = self.keeper_ix(battle, data, &keeper.pubkey());
        send(&mut self.svm, &[&keeper], ix)
    }

    fn permissionless_ix(battle: &Pubkey, data: Vec<u8>) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Permissionless { battle: *battle }.to_account_metas(None),
            data,
        }
    }

    fn pick_ix(battle: &Pubkey, player: &Pubkey, round: u8, outcome: u8) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::SubmitPick {
                battle: *battle,
                entry: Self::entry_key(battle, player),
                player: *player,
            }
            .to_account_metas(None),
            data: instruction::SubmitPick { round, outcome }.data(),
        }
    }

    fn pick(
        &mut self,
        battle: &Pubkey,
        player: &Keypair,
        round: u8,
        outcome: u8,
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        let ix = Self::pick_ix(battle, &player.pubkey(), round, outcome);
        send(&mut self.svm, &[player], ix)
    }

    fn payout_ix(
        &self,
        battle: &Pubkey,
        player: &Pubkey,
        player_token: &Pubkey,
        data: Vec<u8>,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Payout {
                battle: *battle,
                entry: Self::entry_key(battle, player),
                player: *player,
                player_token: *player_token,
                vault: Self::vault_key(battle),
                mint: self.mint,
                token_program: TOKEN,
            }
            .to_account_metas(None),
            data,
        }
    }

    fn cancel_ix(&self, battle: &Pubkey, signer: &Pubkey, reason: u8) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Cancel {
                config: self.config(),
                signer: *signer,
                battle: *battle,
            }
            .to_account_metas(None),
            data: instruction::Cancel { reason }.data(),
        }
    }

    fn withdraw_fee_ix(&self, battle: &Pubkey, treasury: &Pubkey, admin: &Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::WithdrawFee {
                config: self.config(),
                admin: *admin,
                battle: *battle,
                vault: Self::vault_key(battle),
                mint: self.mint,
                treasury: *treasury,
                token_program: TOKEN,
            }
            .to_account_metas(None),
            data: instruction::WithdrawFee {}.data(),
        }
    }

    fn battle(&self, battle: &Pubkey) -> Battle {
        let account = self.svm.get_account(battle).expect("battle account");
        bytemuck::pod_read_unaligned::<Battle>(&account.data[8..8 + std::mem::size_of::<Battle>()])
    }

    fn entry(&self, battle: &Pubkey, player: &Pubkey) -> Entry {
        let account = self
            .svm
            .get_account(&Self::entry_key(battle, player))
            .expect("entry account");
        Entry::try_deserialize(&mut account.data.as_slice()).unwrap()
    }

    /// Fund `n` players with one entry each plus a spare unit, and join them.
    fn players(&mut self, battle: &Pubkey, n: usize) -> Vec<(Keypair, Pubkey)> {
        (0..n)
            .map(|_| {
                let (p, token) = self.fund();
                let ix = self.join_ix(battle, &p.pubkey(), &token);
                send(&mut self.svm, &[&p], ix).unwrap();
                (p, token)
            })
            .collect()
    }
}

/// The same instruction with one account replaced, to probe a constraint.
fn swap(mut ix: Instruction, from: Pubkey, to: Pubkey) -> Instruction {
    let meta = ix
        .accounts
        .iter_mut()
        .find(|m| m.pubkey == from)
        .expect("account to swap");
    meta.pubkey = to;
    ix
}

/// The same instruction with `key` passed but not signing.
fn unsign(mut ix: Instruction, key: Pubkey) -> Instruction {
    for meta in ix.accounts.iter_mut().filter(|m| m.pubkey == key) {
        meta.is_signer = false;
    }
    ix
}

fn open_round(outcomes: u8, crosses_half: bool, cause_seq: u16) -> Vec<u8> {
    instruction::OpenRound {
        args: OpenRoundArgs {
            kind: 0,
            team: 0,
            outcomes,
            crosses_half,
            cause_seq,
        },
    }
    .data()
}

/// The tie-break the program uses, computed on the host: sha256("battle-tie" || battle || k
/// || tally as little-endian u32), first 8 bytes as a little-endian u64, modulo the number of
/// leaders, which are taken in outcome order.
fn host_tie_majority(battle: &Pubkey, k: u8, tally: [u32; 3], leaders: &[u8]) -> u8 {
    let mut h = Sha256::new();
    h.update(b"battle-tie");
    h.update(battle.as_ref());
    h.update([k]);
    for t in tally {
        h.update(t.to_le_bytes());
    }
    let d = h.finalize();
    let r = u64::from_le_bytes(d[..8].try_into().unwrap());
    leaders[usize::try_from(r % leaders.len() as u64).unwrap()]
}

fn resolve(round: u8, winner: u8, event_ts: i64, answer_half: u8) -> Vec<u8> {
    instruction::ResolveRound {
        round,
        winner,
        event_ts,
        answer_half,
    }
    .data()
}

// ---------------------------------------------------------------- substitution matrix

/// What the program must answer to one substitution.
#[derive(Clone, Copy)]
enum Expect {
    Battle(BattleError),
    /// Anchor framework error (`anchor_lang::error::ErrorCode`).
    Anchor(u32),
    /// SPL Token error raised inside the program's CPI (`TokenError` number).
    Token(u32),
}

impl Expect {
    fn code(self) -> u32 {
        match self {
            Expect::Battle(e) => u32::from(e),
            Expect::Anchor(code) | Expect::Token(code) => code,
        }
    }
}

struct Row {
    ix: &'static str,
    /// The account field in the instruction's `Accounts` struct that is substituted.
    account: &'static str,
    case: &'static str,
    expect: Expect,
    /// The account Anchor names in "caused by account: …"; `None` for handler and CPI errors.
    cause: Option<&'static str>,
}

const fn row(
    ix: &'static str,
    account: &'static str,
    case: &'static str,
    expect: Expect,
    cause: Option<&'static str>,
) -> Row {
    Row {
        ix,
        account,
        case,
        expect,
        cause,
    }
}

const fn err(e: BattleError) -> Expect {
    Expect::Battle(e)
}

const SEEDS: Expect = Expect::Anchor(AnchorError::ConstraintSeeds as u32);
const WRONG_OWNER: Expect = Expect::Anchor(AnchorError::AccountOwnedByWrongProgram as u32);
const NOT_SIGNER: Expect = Expect::Anchor(AnchorError::AccountNotSigner as u32);
/// spl-token `TokenError::OwnerMismatch`.
const OWNER_MISMATCH: Expect = Expect::Token(4);

const OTHER_PROGRAM: &str = "owned by another program";
const TOKEN_ACCOUNT: &str = "a Token-program account";
const STRANGER: &str = "a stranger signs";
const OTHER_MINT: &str = "another mint";
const OTHER_ENTRY: &str = "another player's entry";
const SIGNS_FOR_OTHER: &str = "signs for another player's entry";
const OTHER_VAULT: &str = "another battle's vault";

const INSTRUCTIONS: &[&str] = &[
    "init_config",
    "set_config",
    "create_battle",
    "join",
    "add_tickets",
    "start_battle",
    "open_round",
    "close_window",
    "submit_pick",
    "resolve_round",
    "halftime",
    "end_match",
    "finalize",
    "claim_prize",
    "cancel",
    "refund",
    "withdraw_fee",
];

/// Account-substitution coverage contract: an account of an instruction is replaced by a
/// foreign account of the same kind and the program must refuse it with this error, raised by
/// this account. `matrix_covers_every_idl_instruction_and_account` checks that `INSTRUCTIONS`
/// equals the instructions of the frozen `idl/battle.json` and that the rows plus `EXEMPT`
/// name exactly each instruction's IDL accounts (the program-idl check keeps the IDL equal to
/// the program); `every_account_substitution_is_refused` probes every row against the pinned
/// ELF and runs one honest control per instruction.
#[rustfmt::skip]
const MATRIX: &[Row] = &[
    row("init_config", "config", "a non-canonical address", SEEDS, Some("config")),
    row("init_config", "upgrade_authority", STRANGER, err(BattleError::WrongUpgradeAuthority), Some("program_data")),
    row("init_config", "program_data", "another program's, the signer is its authority", err(BattleError::ForeignProgramData), Some("program_data")),
    row("init_config", "mint", "nine decimals", err(BattleError::InvalidMint), None),
    row("init_config", "treasury", OTHER_MINT, err(BattleError::InvalidMint), Some("treasury")),
    row("set_config", "config", TOKEN_ACCOUNT, WRONG_OWNER, Some("config")),
    row("set_config", "admin", STRANGER, err(BattleError::NotAdmin), Some("config")),
    row("set_config", "new_admin", "another signer than the new admin", err(BattleError::NewAdminSignatureRequired), None),
    row("set_config", "new_admin", "the new admin does not sign", NOT_SIGNER, Some("new_admin")),
    row("set_config", "treasury", OTHER_MINT, err(BattleError::InvalidMint), Some("treasury")),
    row("create_battle", "config", TOKEN_ACCOUNT, WRONG_OWNER, Some("config")),
    row("create_battle", "keeper", STRANGER, err(BattleError::NotKeeper), Some("keeper")),
    row("create_battle", "battle", "another battle id's address", SEEDS, Some("battle")),
    row("create_battle", "vault", OTHER_VAULT, SEEDS, Some("vault")),
    row("create_battle", "mint", OTHER_MINT, err(BattleError::InvalidMint), Some("mint")),
    row("join", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("join", "entry", OTHER_ENTRY, SEEDS, Some("entry")),
    row("join", "player", "pays from another owner's account", OWNER_MISMATCH, None),
    row("join", "player_token", OTHER_MINT, err(BattleError::InvalidMint), Some("player_token")),
    row("join", "vault", "the player's own account", err(BattleError::InvalidVault), Some("vault")),
    row("join", "vault", OTHER_VAULT, err(BattleError::InvalidVault), Some("vault")),
    row("join", "mint", OTHER_MINT, err(BattleError::InvalidMint), Some("mint")),
    row("add_tickets", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("add_tickets", "entry", OTHER_ENTRY, SEEDS, Some("entry")),
    row("add_tickets", "player", SIGNS_FOR_OTHER, SEEDS, Some("entry")),
    row("add_tickets", "player_token", "another owner's account", OWNER_MISMATCH, None),
    row("add_tickets", "player_token", OTHER_MINT, err(BattleError::InvalidMint), Some("player_token")),
    row("add_tickets", "vault", "the player's own account", err(BattleError::InvalidVault), Some("vault")),
    row("add_tickets", "vault", OTHER_VAULT, err(BattleError::InvalidVault), Some("vault")),
    row("add_tickets", "mint", OTHER_MINT, err(BattleError::InvalidMint), Some("mint")),
    row("start_battle", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("open_round", "config", TOKEN_ACCOUNT, WRONG_OWNER, Some("config")),
    row("open_round", "keeper", STRANGER, err(BattleError::NotKeeper), Some("keeper")),
    row("open_round", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("close_window", "config", TOKEN_ACCOUNT, WRONG_OWNER, Some("config")),
    row("close_window", "keeper", STRANGER, err(BattleError::NotKeeper), Some("keeper")),
    row("close_window", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("submit_pick", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("submit_pick", "entry", OTHER_ENTRY, SEEDS, Some("entry")),
    row("submit_pick", "player", SIGNS_FOR_OTHER, SEEDS, Some("entry")),
    row("resolve_round", "config", TOKEN_ACCOUNT, WRONG_OWNER, Some("config")),
    row("resolve_round", "keeper", STRANGER, err(BattleError::NotKeeper), Some("keeper")),
    row("resolve_round", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("halftime", "config", TOKEN_ACCOUNT, WRONG_OWNER, Some("config")),
    row("halftime", "keeper", STRANGER, err(BattleError::NotKeeper), Some("keeper")),
    row("halftime", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("end_match", "config", TOKEN_ACCOUNT, WRONG_OWNER, Some("config")),
    row("end_match", "keeper", STRANGER, err(BattleError::NotKeeper), Some("keeper")),
    row("end_match", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("finalize", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("claim_prize", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("claim_prize", "entry", OTHER_ENTRY, SEEDS, Some("entry")),
    row("claim_prize", "player", SIGNS_FOR_OTHER, SEEDS, Some("entry")),
    row("claim_prize", "player_token", "another owner's account", err(BattleError::NotOwnWallet), Some("player_token")),
    row("claim_prize", "player_token", OTHER_MINT, err(BattleError::InvalidMint), Some("player_token")),
    row("claim_prize", "vault", OTHER_VAULT, err(BattleError::InvalidVault), Some("vault")),
    row("claim_prize", "mint", OTHER_MINT, err(BattleError::InvalidMint), Some("mint")),
    row("cancel", "config", TOKEN_ACCOUNT, WRONG_OWNER, Some("config")),
    row("cancel", "signer", "a stranger before the timeout", err(BattleError::CannotCancel), None),
    row("cancel", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("refund", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("refund", "entry", OTHER_ENTRY, SEEDS, Some("entry")),
    row("refund", "player", SIGNS_FOR_OTHER, SEEDS, Some("entry")),
    row("refund", "player_token", "another owner's account", err(BattleError::NotOwnWallet), Some("player_token")),
    row("refund", "player_token", OTHER_MINT, err(BattleError::InvalidMint), Some("player_token")),
    row("refund", "vault", OTHER_VAULT, err(BattleError::InvalidVault), Some("vault")),
    row("refund", "mint", OTHER_MINT, err(BattleError::InvalidMint), Some("mint")),
    row("withdraw_fee", "config", TOKEN_ACCOUNT, WRONG_OWNER, Some("config")),
    row("withdraw_fee", "admin", STRANGER, err(BattleError::NotAdmin), Some("config")),
    row("withdraw_fee", "battle", OTHER_PROGRAM, WRONG_OWNER, Some("battle")),
    row("withdraw_fee", "vault", "a player's token account", err(BattleError::InvalidVault), Some("vault")),
    row("withdraw_fee", "mint", OTHER_MINT, err(BattleError::InvalidMint), Some("mint")),
    row("withdraw_fee", "treasury", "a player's token account", err(BattleError::InvalidTreasury), Some("treasury")),
];

/// Accounts without a row: the Token and System programs (Anchor's `Program<_>` pins their
/// ids) and the rent payer of `init_config`, which any signer may be.
const EXEMPT: &[(&str, &[&str])] = &[
    ("init_config", &["payer", "system_program"]),
    ("create_battle", &["token_program", "system_program"]),
    ("join", &["token_program", "system_program"]),
    ("add_tickets", &["token_program"]),
    ("claim_prize", &["token_program"]),
    ("refund", &["token_program"]),
    ("withdraw_fee", &["token_program"]),
];

#[derive(Default)]
struct Matrix {
    probed: Vec<usize>,
    controls: Vec<&'static str>,
}

impl Matrix {
    /// Send `ix` with one account substituted; check the row's error and the account Anchor
    /// blames.
    fn refused(
        &mut self,
        w: &mut World,
        ix_name: &str,
        account: &str,
        case: &str,
        ix: Instruction,
        signers: &[&Keypair],
    ) {
        let at = MATRIX
            .iter()
            .position(|r| r.ix == ix_name && r.account == account && r.case == case)
            .unwrap_or_else(|| panic!("no matrix row {ix_name}.{account} ({case})"));
        let row = &MATRIX[at];
        let failure = match send(&mut w.svm, signers, ix) {
            Err(f) => f,
            Ok(m) => panic!(
                "{ix_name}.{account} ({case}) was accepted; logs: {:#?}",
                m.logs
            ),
        };
        assert_eq!(
            failure.err,
            TransactionError::InstructionError(
                PROGRAM_IX,
                InstructionError::Custom(row.expect.code())
            ),
            "{ix_name}.{account} ({case}); logs: {:#?}",
            failure.meta.logs
        );
        if let Some(cause) = row.cause {
            let needle = format!("caused by account: {cause}.");
            assert!(
                failure.meta.logs.iter().any(|l| l.contains(&needle)),
                "{ix_name}.{account} ({case}) not raised by `{cause}`; logs: {:#?}",
                failure.meta.logs
            );
        }
        self.probed.push(at);
    }

    /// The honest instruction: it must succeed.
    fn control(
        &mut self,
        w: &mut World,
        ix_name: &'static str,
        ix: Instruction,
        signers: &[&Keypair],
    ) {
        if let Err(f) = send(&mut w.svm, signers, ix) {
            panic!("{ix_name} control failed; logs: {:#?}", f.meta.logs);
        }
        self.controls.push(ix_name);
    }

    fn finish(self) {
        for (at, row) in MATRIX.iter().enumerate() {
            assert!(
                INSTRUCTIONS.contains(&row.ix),
                "unknown instruction {}",
                row.ix
            );
            assert!(
                self.probed.contains(&at),
                "row {}.{} ({}) was never probed",
                row.ix,
                row.account,
                row.case
            );
        }
        for &name in INSTRUCTIONS {
            assert!(
                self.controls.contains(&name),
                "{name} has no honest control"
            );
        }
    }
}

/// Account names a matrix instruction covers: its rows plus its exemptions, sorted.
fn covered_accounts(name: &str) -> Vec<&'static str> {
    let mut covered: Vec<&str> = MATRIX
        .iter()
        .filter(|r| r.ix == name)
        .map(|r| r.account)
        .chain(
            EXEMPT
                .iter()
                .filter(|(n, _)| *n == name)
                .flat_map(|(_, a)| a.iter().copied()),
        )
        .collect();
    covered.sort_unstable();
    covered.dedup();
    covered
}

/// Instructions and their account names from the frozen IDL.
fn idl_instructions() -> Vec<(String, Vec<String>)> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../idl/battle.json");
    let idl: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path).expect("idl/battle.json")).expect("IDL JSON");
    let name = |v: &serde_json::Value| v["name"].as_str().expect("IDL name").to_string();
    idl["instructions"]
        .as_array()
        .expect("IDL instructions")
        .iter()
        .map(|ix| {
            let accounts = ix["accounts"].as_array().expect("IDL accounts");
            (name(ix), accounts.iter().map(name).collect())
        })
        .collect()
}

#[test]
fn matrix_covers_every_idl_instruction_and_account() {
    let idl = idl_instructions();
    let mut names: Vec<&str> = idl.iter().map(|(n, _)| n.as_str()).collect();
    let mut listed = INSTRUCTIONS.to_vec();
    names.sort_unstable();
    listed.sort_unstable();
    assert_eq!(
        names, listed,
        "INSTRUCTIONS must equal the IDL instructions"
    );
    for row in MATRIX {
        assert!(
            INSTRUCTIONS.contains(&row.ix),
            "unknown instruction {}",
            row.ix
        );
    }
    for (name, accounts) in &idl {
        let mut want: Vec<&str> = accounts.iter().map(String::as_str).collect();
        want.sort_unstable();
        assert_eq!(
            covered_accounts(name),
            want,
            "{name}: matrix rows and exemptions must name exactly its IDL accounts"
        );
    }
}

/// Config, keeper and battle substitutions for one keeper instruction, then its control.
fn keeper_rows(
    m: &mut Matrix,
    w: &mut World,
    name: &'static str,
    battle: &Pubkey,
    data: Vec<u8>,
    stranger: &Keypair,
    alien: &Pubkey,
) {
    let keeper = w.keeper.insecure_clone();
    let ix = swap(
        w.keeper_ix(battle, data.clone(), &keeper.pubkey()),
        w.config(),
        *alien,
    );
    m.refused(w, name, "config", TOKEN_ACCOUNT, ix, &[&keeper]);
    let ix = w.keeper_ix(battle, data.clone(), &stranger.pubkey());
    m.refused(w, name, "keeper", STRANGER, ix, &[stranger]);
    let copy = w.foreign_copy(battle);
    let ix = swap(
        w.keeper_ix(battle, data.clone(), &keeper.pubkey()),
        *battle,
        copy,
    );
    m.refused(w, name, "battle", OTHER_PROGRAM, ix, &[&keeper]);
    let ix = w.keeper_ix(battle, data, &keeper.pubkey());
    m.control(w, name, ix, &[&keeper]);
}

#[test]
fn every_account_substitution_is_refused() {
    let mut w = World::new();
    let mut m = Matrix::default();
    let payer = w.payer.insecure_clone();
    let up = w.upgrader.insecure_clone();
    let admin = w.admin.insecure_clone();
    let keeper = w.keeper.insecure_clone();
    let stranger = w.key();
    w.svm.airdrop(&stranger.pubkey(), 10_000_000_000).unwrap();
    let alien = w.token_account(&stranger.pubkey(), 0);
    let fake = w.new_mint(DECIMALS);
    let (mint, treasury, config) = (w.mint, w.treasury, w.config());

    // init_config
    let ix = swap(w.init_config_ix(&up.pubkey()), config, Pubkey::new_unique());
    let case = "a non-canonical address";
    m.refused(&mut w, "init_config", "config", case, ix, &[&payer, &up]);
    let ix = w.init_config_ix(&stranger.pubkey());
    m.refused(
        &mut w,
        "init_config",
        "upgrade_authority",
        STRANGER,
        ix,
        &[&payer, &stranger],
    );
    let foreign = Pubkey::new_unique();
    w.svm
        .add_program(foreign, &battle_elf())
        .expect("load foreign program");
    let foreign_data = set_upgrade_authority(&mut w.svm, &foreign, &stranger.pubkey());
    let ix = swap(
        w.init_config_ix(&stranger.pubkey()),
        w.program_data,
        foreign_data,
    );
    let case = "another program's, the signer is its authority";
    m.refused(
        &mut w,
        "init_config",
        "program_data",
        case,
        ix,
        &[&payer, &stranger],
    );
    let nine = w.new_mint(9);
    let nine_treasury = w.token_account_of(&nine, &Pubkey::new_unique(), 0);
    let ix = swap(
        swap(w.init_config_ix(&up.pubkey()), mint, nine),
        treasury,
        nine_treasury,
    );
    m.refused(
        &mut w,
        "init_config",
        "mint",
        "nine decimals",
        ix,
        &[&payer, &up],
    );
    let fake_treasury = w.token_account_of(&fake, &Pubkey::new_unique(), 0);
    let ix = swap(w.init_config_ix(&up.pubkey()), treasury, fake_treasury);
    m.refused(
        &mut w,
        "init_config",
        "treasury",
        OTHER_MINT,
        ix,
        &[&payer, &up],
    );
    let ix = w.init_config_ix(&up.pubkey());
    m.control(&mut w, "init_config", ix, &[&payer, &up]);

    // set_config
    let (a, k) = (admin.pubkey(), keeper.pubkey());
    let next = w.key();
    let ix = swap(w.set_config_ix(&a, &a, a, k, &treasury), config, alien);
    m.refused(
        &mut w,
        "set_config",
        "config",
        TOKEN_ACCOUNT,
        ix,
        &[&payer, &admin],
    );
    let s = stranger.pubkey();
    let ix = w.set_config_ix(&s, &s, s, k, &treasury);
    m.refused(
        &mut w,
        "set_config",
        "admin",
        STRANGER,
        ix,
        &[&payer, &stranger],
    );
    let ix = w.set_config_ix(&a, &s, next.pubkey(), k, &treasury);
    let case = "another signer than the new admin";
    m.refused(
        &mut w,
        "set_config",
        "new_admin",
        case,
        ix,
        &[&payer, &admin, &stranger],
    );
    let ix = unsign(
        w.set_config_ix(&a, &next.pubkey(), next.pubkey(), k, &treasury),
        next.pubkey(),
    );
    let case = "the new admin does not sign";
    m.refused(
        &mut w,
        "set_config",
        "new_admin",
        case,
        ix,
        &[&payer, &admin],
    );
    let ix = w.set_config_ix(&a, &a, a, k, &fake_treasury);
    m.refused(
        &mut w,
        "set_config",
        "treasury",
        OTHER_MINT,
        ix,
        &[&payer, &admin],
    );
    let ix = w.set_config_ix(&a, &a, a, k, &treasury);
    m.control(&mut w, "set_config", ix, &[&payer, &admin]);

    // create_battle
    set_time(&mut w.svm, T0);
    let battle = World::battle_key(1);
    let ix = swap(w.create_battle_ix(1, 2, &k), config, alien);
    m.refused(
        &mut w,
        "create_battle",
        "config",
        TOKEN_ACCOUNT,
        ix,
        &[&keeper],
    );
    let ix = w.create_battle_ix(1, 2, &s);
    m.refused(
        &mut w,
        "create_battle",
        "keeper",
        STRANGER,
        ix,
        &[&stranger],
    );
    let ix = swap(w.create_battle_ix(1, 2, &k), battle, World::battle_key(99));
    let case = "another battle id's address";
    m.refused(&mut w, "create_battle", "battle", case, ix, &[&keeper]);
    let ix = swap(
        w.create_battle_ix(1, 2, &k),
        World::vault_key(&battle),
        World::vault_key(&World::battle_key(99)),
    );
    m.refused(
        &mut w,
        "create_battle",
        "vault",
        OTHER_VAULT,
        ix,
        &[&keeper],
    );
    let ix = swap(w.create_battle_ix(1, 2, &k), mint, fake);
    m.refused(&mut w, "create_battle", "mint", OTHER_MINT, ix, &[&keeper]);
    let ix = w.create_battle_ix(1, 2, &k);
    m.control(&mut w, "create_battle", ix, &[&keeper]);
    let other = w.create_battle(2, 2); // foreign vault, cancel and refund
    let (vault, other_vault) = (World::vault_key(&battle), World::vault_key(&other));

    // join (battle 1); player 0 can pay for one more ticket
    let (p0, t0) = w.fund_with(2 * ENTRY_AMOUNT + 1);
    let (p1, t1) = w.fund();
    let (p2, t2) = w.fund();
    let f0 = w.token_account_of(&fake, &p0.pubkey(), ENTRY_AMOUNT);
    let (e0, e1) = (
        World::entry_key(&battle, &p0.pubkey()),
        World::entry_key(&battle, &p1.pubkey()),
    );
    let copy = w.foreign_copy(&battle);
    let ix = swap(w.join_ix(&battle, &p0.pubkey(), &t0), battle, copy);
    m.refused(&mut w, "join", "battle", OTHER_PROGRAM, ix, &[&p0]);
    let ix = swap(w.join_ix(&battle, &p0.pubkey(), &t0), e0, e1);
    m.refused(&mut w, "join", "entry", OTHER_ENTRY, ix, &[&p0]);
    let ix = w.join_ix(&battle, &s, &t0);
    let case = "pays from another owner's account";
    m.refused(&mut w, "join", "player", case, ix, &[&stranger]);
    let ix = w.join_ix(&battle, &p0.pubkey(), &f0);
    m.refused(&mut w, "join", "player_token", OTHER_MINT, ix, &[&p0]);
    let own = w.token_account(&p0.pubkey(), 0);
    let ix = swap(w.join_ix(&battle, &p0.pubkey(), &t0), vault, own);
    let case = "the player's own account";
    m.refused(&mut w, "join", "vault", case, ix, &[&p0]);
    let ix = swap(w.join_ix(&battle, &p0.pubkey(), &t0), vault, other_vault);
    m.refused(&mut w, "join", "vault", OTHER_VAULT, ix, &[&p0]);
    let ix = swap(w.join_ix(&battle, &p0.pubkey(), &f0), mint, fake);
    m.refused(&mut w, "join", "mint", OTHER_MINT, ix, &[&p0]);
    assert_eq!(
        token_amount(&w.svm, &vault),
        0,
        "no refused join moved money"
    );
    let ix = w.join_ix(&battle, &p0.pubkey(), &t0);
    m.control(&mut w, "join", ix, &[&p0]);
    for (p, t) in [(&p1, &t1), (&p2, &t2)] {
        let ix = w.join_ix(&battle, &p.pubkey(), t);
        send(&mut w.svm, &[p], ix).unwrap();
    }
    assert_eq!(token_amount(&w.svm, &vault), 3 * ENTRY_AMOUNT);

    // add_tickets (battle 1, before the deadline)
    let add = |w: &World, p: &Pubkey, t: &Pubkey| w.add_tickets_ix(&battle, p, t, 1);
    let copy = w.foreign_copy(&battle);
    let ix = swap(add(&w, &p0.pubkey(), &t0), battle, copy);
    m.refused(&mut w, "add_tickets", "battle", OTHER_PROGRAM, ix, &[&p0]);
    let ix = swap(add(&w, &p0.pubkey(), &t0), e0, e1);
    m.refused(&mut w, "add_tickets", "entry", OTHER_ENTRY, ix, &[&p0]);
    let ix = swap(add(&w, &p1.pubkey(), &t1), e1, e0);
    m.refused(&mut w, "add_tickets", "player", SIGNS_FOR_OTHER, ix, &[&p1]);
    // Funded, so the token program reaches the owner check.
    let rich = w.token_account(&s, 10 * ENTRY_AMOUNT);
    let ix = add(&w, &p0.pubkey(), &rich);
    let case = "another owner's account";
    m.refused(&mut w, "add_tickets", "player_token", case, ix, &[&p0]);
    let ix = add(&w, &p0.pubkey(), &f0);
    m.refused(
        &mut w,
        "add_tickets",
        "player_token",
        OTHER_MINT,
        ix,
        &[&p0],
    );
    let ix = swap(add(&w, &p0.pubkey(), &t0), vault, own);
    let case = "the player's own account";
    m.refused(&mut w, "add_tickets", "vault", case, ix, &[&p0]);
    let ix = swap(add(&w, &p0.pubkey(), &t0), vault, other_vault);
    m.refused(&mut w, "add_tickets", "vault", OTHER_VAULT, ix, &[&p0]);
    let ix = swap(add(&w, &p0.pubkey(), &f0), mint, fake);
    m.refused(&mut w, "add_tickets", "mint", OTHER_MINT, ix, &[&p0]);
    assert_eq!(
        token_amount(&w.svm, &vault),
        3 * ENTRY_AMOUNT,
        "no refused top-up moved money"
    );
    let ix = add(&w, &p0.pubkey(), &t0);
    m.control(&mut w, "add_tickets", ix, &[&p0]);
    assert_eq!(token_amount(&w.svm, &vault), 4 * ENTRY_AMOUNT);
    assert_eq!(w.entry(&battle, &p0.pubkey()).tickets, 2);

    // cancel and refund (battle 2)
    let qs = w.players(&other, 2);
    let ((q0, u0), (q1, u1)) = (&qs[0], &qs[1]);
    let g0 = w.token_account_of(&fake, &q0.pubkey(), ENTRY_AMOUNT);
    let (d0, d1) = (
        World::entry_key(&other, &q0.pubkey()),
        World::entry_key(&other, &q1.pubkey()),
    );
    let ix = swap(w.cancel_ix(&other, &k, 1), config, alien);
    m.refused(&mut w, "cancel", "config", TOKEN_ACCOUNT, ix, &[&keeper]);
    let ix = w.cancel_ix(&other, &s, 1);
    let case = "a stranger before the timeout";
    m.refused(&mut w, "cancel", "signer", case, ix, &[&stranger]);
    let copy = w.foreign_copy(&other);
    let ix = swap(w.cancel_ix(&other, &k, 1), other, copy);
    m.refused(&mut w, "cancel", "battle", OTHER_PROGRAM, ix, &[&keeper]);
    let ix = w.cancel_ix(&other, &k, 1);
    m.control(&mut w, "cancel", ix, &[&keeper]);
    let refund = || instruction::Refund {}.data();
    let ix = swap(w.payout_ix(&other, &q0.pubkey(), u0, refund()), other, copy);
    m.refused(&mut w, "refund", "battle", OTHER_PROGRAM, ix, &[q0]);
    let ix = swap(w.payout_ix(&other, &q0.pubkey(), u0, refund()), d0, d1);
    m.refused(&mut w, "refund", "entry", OTHER_ENTRY, ix, &[q0]);
    let ix = swap(w.payout_ix(&other, &q1.pubkey(), u1, refund()), d1, d0);
    m.refused(&mut w, "refund", "player", SIGNS_FOR_OTHER, ix, &[q1]);
    let ix = w.payout_ix(&other, &q0.pubkey(), u1, refund());
    let case = "another owner's account";
    m.refused(&mut w, "refund", "player_token", case, ix, &[q0]);
    let ix = w.payout_ix(&other, &q0.pubkey(), &g0, refund());
    m.refused(&mut w, "refund", "player_token", OTHER_MINT, ix, &[q0]);
    let ix = swap(
        w.payout_ix(&other, &q0.pubkey(), u0, refund()),
        other_vault,
        vault,
    );
    m.refused(&mut w, "refund", "vault", OTHER_VAULT, ix, &[q0]);
    let ix = swap(w.payout_ix(&other, &q0.pubkey(), &g0, refund()), mint, fake);
    m.refused(&mut w, "refund", "mint", OTHER_MINT, ix, &[q0]);
    let ix = w.payout_ix(&other, &q0.pubkey(), u0, refund());
    m.control(&mut w, "refund", ix, &[q0]);
    assert_eq!(
        (token_amount(&w.svm, u0), token_amount(&w.svm, &other_vault)),
        (ENTRY_AMOUNT + 1, ENTRY_AMOUNT),
        "one refund, from its own vault"
    );

    // start_battle (battle 1, at the deadline)
    set_time(&mut w.svm, T0 + 100);
    let start = || instruction::StartBattle {}.data();
    let copy = w.foreign_copy(&battle);
    let ix = swap(World::permissionless_ix(&battle, start()), battle, copy);
    m.refused(
        &mut w,
        "start_battle",
        "battle",
        OTHER_PROGRAM,
        ix,
        &[&payer],
    );
    m.control(
        &mut w,
        "start_battle",
        World::permissionless_ix(&battle, start()),
        &[&payer],
    );

    // A round: open, picks, early close, resolve; then halftime and full time.
    let t = T0 + 200;
    set_time(&mut w.svm, t);
    let open = open_round(3, false, 1);
    keeper_rows(
        &mut m,
        &mut w,
        "open_round",
        &battle,
        open,
        &stranger,
        &alien,
    );
    let copy = w.foreign_copy(&battle);
    let ix = swap(World::pick_ix(&battle, &p0.pubkey(), 0, 1), battle, copy);
    m.refused(&mut w, "submit_pick", "battle", OTHER_PROGRAM, ix, &[&p0]);
    let ix = swap(World::pick_ix(&battle, &p0.pubkey(), 0, 1), e0, e1);
    m.refused(&mut w, "submit_pick", "entry", OTHER_ENTRY, ix, &[&p0]);
    let ix = swap(World::pick_ix(&battle, &p1.pubkey(), 0, 1), e1, e0);
    m.refused(&mut w, "submit_pick", "player", SIGNS_FOR_OTHER, ix, &[&p1]);
    let ix = World::pick_ix(&battle, &p0.pubkey(), 0, 1);
    m.control(&mut w, "submit_pick", ix, &[&p0]);
    w.pick(&battle, &p1, 0, 1).unwrap();
    w.pick(&battle, &p2, 0, 2).unwrap();
    set_time(&mut w.svm, t + 5);
    let close = instruction::CloseWindow { round: 0 }.data();
    keeper_rows(
        &mut m,
        &mut w,
        "close_window",
        &battle,
        close,
        &stranger,
        &alien,
    );
    let ev = t + 120;
    set_time(&mut w.svm, ev);
    let answer = resolve(0, 1, ev, 1);
    keeper_rows(
        &mut m,
        &mut w,
        "resolve_round",
        &battle,
        answer,
        &stranger,
        &alien,
    );
    let half = instruction::Halftime {}.data();
    keeper_rows(&mut m, &mut w, "halftime", &battle, half, &stranger, &alien);
    let end = instruction::EndMatch {}.data();
    keeper_rows(&mut m, &mut w, "end_match", &battle, end, &stranger, &alien);

    // finalize
    let finalize = || instruction::Finalize {}.data();
    let copy = w.foreign_copy(&battle);
    let ix = swap(World::permissionless_ix(&battle, finalize()), battle, copy);
    m.refused(&mut w, "finalize", "battle", OTHER_PROGRAM, ix, &[&payer]);
    m.control(
        &mut w,
        "finalize",
        World::permissionless_ix(&battle, finalize()),
        &[&payer],
    );
    // Player 2 picked wrong with its only life (rule s1_h2) and is out; player 0 holds two
    // tickets.
    let b = w.battle(&battle);
    assert_eq!((b.alive, b.alive_wallets), (3, 2));

    // claim_prize (player 0 survived)
    let claim = || instruction::ClaimPrize {}.data();
    let ix = swap(
        w.payout_ix(&battle, &p0.pubkey(), &t0, claim()),
        battle,
        copy,
    );
    m.refused(&mut w, "claim_prize", "battle", OTHER_PROGRAM, ix, &[&p0]);
    let ix = swap(w.payout_ix(&battle, &p0.pubkey(), &t0, claim()), e0, e1);
    m.refused(&mut w, "claim_prize", "entry", OTHER_ENTRY, ix, &[&p0]);
    let ix = swap(w.payout_ix(&battle, &p1.pubkey(), &t1, claim()), e1, e0);
    m.refused(&mut w, "claim_prize", "player", SIGNS_FOR_OTHER, ix, &[&p1]);
    let ix = w.payout_ix(&battle, &p0.pubkey(), &t1, claim());
    let case = "another owner's account";
    m.refused(&mut w, "claim_prize", "player_token", case, ix, &[&p0]);
    let ix = w.payout_ix(&battle, &p0.pubkey(), &f0, claim());
    m.refused(
        &mut w,
        "claim_prize",
        "player_token",
        OTHER_MINT,
        ix,
        &[&p0],
    );
    let ix = swap(
        w.payout_ix(&battle, &p0.pubkey(), &t0, claim()),
        vault,
        other_vault,
    );
    m.refused(&mut w, "claim_prize", "vault", OTHER_VAULT, ix, &[&p0]);
    let ix = swap(w.payout_ix(&battle, &p0.pubkey(), &f0, claim()), mint, fake);
    m.refused(&mut w, "claim_prize", "mint", OTHER_MINT, ix, &[&p0]);
    let ix = w.payout_ix(&battle, &p0.pubkey(), &t0, claim());
    m.control(&mut w, "claim_prize", ix, &[&p0]);

    // withdraw_fee
    let ix = swap(w.withdraw_fee_ix(&battle, &treasury, &a), config, alien);
    m.refused(
        &mut w,
        "withdraw_fee",
        "config",
        TOKEN_ACCOUNT,
        ix,
        &[&payer, &admin],
    );
    let ix = w.withdraw_fee_ix(&battle, &treasury, &s);
    m.refused(
        &mut w,
        "withdraw_fee",
        "admin",
        STRANGER,
        ix,
        &[&payer, &stranger],
    );
    let ix = swap(w.withdraw_fee_ix(&battle, &treasury, &a), battle, copy);
    m.refused(
        &mut w,
        "withdraw_fee",
        "battle",
        OTHER_PROGRAM,
        ix,
        &[&payer, &admin],
    );
    let case = "a player's token account";
    let ix = swap(w.withdraw_fee_ix(&battle, &treasury, &a), vault, t1);
    m.refused(&mut w, "withdraw_fee", "vault", case, ix, &[&payer, &admin]);
    let ix = swap(w.withdraw_fee_ix(&battle, &treasury, &a), mint, fake);
    m.refused(
        &mut w,
        "withdraw_fee",
        "mint",
        OTHER_MINT,
        ix,
        &[&payer, &admin],
    );
    let ix = w.withdraw_fee_ix(&battle, &t1, &a);
    m.refused(
        &mut w,
        "withdraw_fee",
        "treasury",
        case,
        ix,
        &[&payer, &admin],
    );
    let ix = w.withdraw_fee_ix(&battle, &treasury, &a);
    m.control(&mut w, "withdraw_fee", ix, &[&payer, &admin]);

    m.finish();
}

// ---------------------------------------------------------------- money and rule flows

#[test]
fn config_inits_once() {
    let mut w = World::new();
    w.init_config();
    // A second init cannot replace the config. Anchor's `init` over the existing account fails
    // in the System program with `AccountAlreadyInUse` (Custom 0), the code the CLI's
    // init-config treats as benign before it re-reads the Config.
    let config = w.config();
    let before = w.svm.get_account(&config).expect("config account");
    let ix = w.init_config_ix(&w.upgrader.pubkey());
    let (payer, up) = (w.payer.insecure_clone(), w.upgrader.insecure_clone());
    match send(&mut w.svm, &[&payer, &up], ix) {
        Err(f) => assert_eq!(
            f.err,
            TransactionError::InstructionError(PROGRAM_IX, InstructionError::Custom(0)),
            "a second init must fail with AccountAlreadyInUse; logs: {:#?}",
            f.meta.logs
        ),
        Ok(m) => panic!("a second init succeeded; logs: {:#?}", m.logs),
    }
    assert_eq!(
        w.svm.get_account(&config),
        Some(before),
        "the Config is unchanged"
    );
}

#[test]
fn admin_hand_over_needs_the_new_admin() {
    let mut w = World::new();
    w.init_config();
    let payer = w.payer.insecure_clone();
    let admin = w.admin.insecure_clone();
    let next = w.key();
    let new_keeper = w.key();
    let new_treasury = w.token_account(&Pubkey::new_unique(), 0);
    // The current and the next admin both sign; keeper and treasury move with them.
    let ix = w.set_config_ix(
        &admin.pubkey(),
        &next.pubkey(),
        next.pubkey(),
        new_keeper.pubkey(),
        &new_treasury,
    );
    send(&mut w.svm, &[&payer, &admin, &next], ix).unwrap();
    let c = w.config_account();
    assert_eq!(
        (c.admin, c.keeper, c.treasury),
        (next.pubkey(), new_keeper.pubkey(), new_treasury)
    );
    // The old admin and the old keeper are refused from now on.
    let ix = w.set_config_ix(
        &admin.pubkey(),
        &admin.pubkey(),
        admin.pubkey(),
        w.keeper.pubkey(),
        &w.treasury,
    );
    assert_custom(
        send(&mut w.svm, &[&payer, &admin], ix),
        BattleError::NotAdmin,
    );
    set_time(&mut w.svm, T0);
    let old = w.keeper.insecure_clone();
    let ix = w.create_battle_ix(1, 2, &old.pubkey());
    assert_custom(send(&mut w.svm, &[&old], ix), BattleError::NotKeeper);
    w.svm.airdrop(&new_keeper.pubkey(), 10_000_000_000).unwrap();
    let ix = w.create_battle_ix(1, 2, &new_keeper.pubkey());
    send(&mut w.svm, &[&new_keeper], ix).unwrap();
}

#[test]
fn full_battle_pays_survivors_and_treasury_exactly() {
    let mut w = World::new();
    w.init_config();
    set_time(&mut w.svm, T0);
    let battle = w.create_battle(1, 2);
    let ps = w.players(&battle, 8);
    let vault = World::vault_key(&battle);
    assert_eq!(token_amount(&w.svm, &vault), 8 * ENTRY_AMOUNT);
    assert_eq!(
        w.entry(&battle, &ps[0].0.pubkey()).lives,
        1,
        "one life (rule s1_h2)"
    );

    // One entry per wallet; no entries after the deadline.
    let ix = w.join_ix(&battle, &ps[0].0.pubkey(), &ps[0].1);
    assert!(send(&mut w.svm, &[&ps[0].0], ix).is_err());
    set_time(&mut w.svm, T0 + 100);
    let late = w.key();
    w.svm.airdrop(&late.pubkey(), 1_000_000_000).unwrap();
    let late_token = w.token_account(&late.pubkey(), ENTRY_AMOUNT);
    let ix = w.join_ix(&battle, &late.pubkey(), &late_token);
    assert_custom(send(&mut w.svm, &[&late], ix), BattleError::JoinClosed);

    let payer = w.payer.insecure_clone();
    send(
        &mut w.svm,
        &[&payer],
        World::permissionless_ix(&battle, instruction::StartBattle {}.data()),
    )
    .unwrap();
    assert_eq!(w.battle(&battle).state, battle_state::LIVE);

    // Round 0, first half: players 0-6 pick 1, player 7 skips (majority 1 = right).
    let t = T0 + 200;
    set_time(&mut w.svm, t);
    let m = w.keeper_send(&battle, open_round(3, false, 41)).unwrap();
    assert_eq!(w.battle(&battle).rounds[0].cause_seq, 41);
    let opened: RoundOpened = emitted(&m.logs);
    assert_eq!(
        (
            opened.battle,
            opened.round,
            opened.outcomes,
            opened.cause_seq,
            opened.open_half
        ),
        (battle, 0, 3, 41, 1)
    );
    for (player, _) in &ps[..7] {
        w.pick(&battle, player, 0, 1).unwrap();
    }
    set_time(&mut w.svm, t + WINDOW);
    assert_custom(w.pick(&battle, &ps[7].0, 0, 1), BattleError::WindowClosed);
    let ev = t + 120;
    set_time(&mut w.svm, ev);
    let m = w.keeper_send(&battle, resolve(0, 1, ev, 1)).unwrap();
    println!("cu resolve_round = {}", m.compute_units_consumed);
    let b = w.battle(&battle);
    assert_eq!((b.alive, b.fee_total), (8, 8 * ENTRY_AMOUNT / 50));
    w.keeper_send(&battle, instruction::Halftime {}.data())
        .unwrap();

    // Round 1, opened after halftime: 0 and 1 pick 3, 2-5 pick 1, 6 picks 2, 7 skips. The
    // answer 3 has 2 of 7 picks, fewer than a third: 0 and 1 get a second life; the rest lose
    // their only one (the skipper follows the majority 1).
    let t = ev + 60;
    set_time(&mut w.svm, t);
    let m = w.keeper_send(&battle, open_round(3, false, 42)).unwrap();
    let opened: RoundOpened = emitted(&m.logs);
    assert_eq!((opened.round, opened.open_half), (1, 2));
    for (i, o) in [(0, 3), (1, 3), (2, 1), (3, 1), (4, 1), (5, 1), (6, 2)] {
        w.pick(&battle, &ps[i].0, 1, o).unwrap();
    }
    // Picking in a round you already answered is refused.
    assert_custom(w.pick(&battle, &ps[0].0, 1, 2), BattleError::AlreadyPicked);
    let ev = t + 300;
    set_time(&mut w.svm, ev);
    let m = w.keeper_send(&battle, resolve(1, 3, ev, 2)).unwrap();
    let applied: RoundApplied = emitted(&m.logs);
    assert_eq!(
        (
            applied.round,
            applied.reason,
            applied.bonus,
            applied.knocked_out,
            applied.alive
        ),
        (1, 1, true, 6, 2)
    );
    let r = w.battle(&battle).rounds[1];
    assert_eq!((r.open_half, r.bonus), (2, 1));

    // Round 2: player 0 picks 1, player 1 picks 2, the answer is 1. Player 1 loses the bonus
    // life and stays in; 1 of 2 picks is not fewer than a third, so no bonus.
    let t = ev + 60;
    set_time(&mut w.svm, t);
    w.keeper_send(&battle, open_round(2, false, 43)).unwrap();
    w.pick(&battle, &ps[0].0, 2, 1).unwrap();
    w.pick(&battle, &ps[1].0, 2, 2).unwrap();
    let ev = t + 300;
    set_time(&mut w.svm, ev);
    let m = w.keeper_send(&battle, resolve(2, 1, ev, 2)).unwrap();
    let applied: RoundApplied = emitted(&m.logs);
    assert_eq!((applied.bonus, applied.alive), (false, 2));
    w.keeper_send(&battle, instruction::EndMatch {}.data())
        .unwrap();
    send(
        &mut w.svm,
        &[&payer],
        World::permissionless_ix(&battle, instruction::Finalize {}.data()),
    )
    .unwrap();

    // A stray transfer into the vault does not block payouts.
    let donor = w.key();
    let donor_token = w.token_account(&donor.pubkey(), 3);
    let ix = transfer_checked_ix(&donor_token, &w.mint, &vault, &donor.pubkey(), 3, DECIMALS);
    send(&mut w.svm, &[&payer, &donor], ix).unwrap();

    // A loser cannot claim.
    let ix = w.payout_ix(
        &battle,
        &ps[2].0.pubkey(),
        &ps[2].1,
        instruction::ClaimPrize {}.data(),
    );
    assert_custom(send(&mut w.svm, &[&ps[2].0], ix), BattleError::PlayerOut);

    // Both survivors claim once; the claim replays the entry, the bonus life included.
    let mut prizes = 0;
    for (player, token) in &ps[..2] {
        let before = token_amount(&w.svm, token);
        let ix = w.payout_ix(
            &battle,
            &player.pubkey(),
            token,
            instruction::ClaimPrize {}.data(),
        );
        send(&mut w.svm, &[player], ix.clone()).unwrap();
        prizes += token_amount(&w.svm, token) - before;
        assert_custom(send(&mut w.svm, &[player], ix), BattleError::AlreadyClaimed);
    }
    let lives: Vec<u8> = ps[..2]
        .iter()
        .map(|(p, _)| w.entry(&battle, &p.pubkey()).lives)
        .collect();
    assert_eq!(lives, [2, 1]);

    // The admin moves fees and dust to the treasury, once.
    let admin = w.admin.insecure_clone();
    let ix = w.withdraw_fee_ix(&battle, &w.treasury, &admin.pubkey());
    send(&mut w.svm, &[&payer, &admin], ix.clone()).unwrap();
    assert_custom(
        send(&mut w.svm, &[&payer, &admin], ix),
        BattleError::FeeAlreadyWithdrawn,
    );
    let fees = token_amount(&w.svm, &w.treasury);
    assert_eq!(
        prizes + fees,
        8 * ENTRY_AMOUNT,
        "every entry unit is paid out"
    );
    assert_eq!(
        token_amount(&w.svm, &vault),
        3,
        "only the stray transfer stays"
    );
}

/// Tickets (Royal Battle): picks, the majority, the bonus third and the prize weigh tickets;
/// the lone survivor is one wallet.
#[test]
fn tickets_weigh_picks_and_payouts() {
    let mut w = World::new();
    w.init_config();
    set_time(&mut w.svm, T0);
    let battle = w.create_battle(6, 2);
    let vault = World::vault_key(&battle);
    // A buys 3 tickets and tops up 2; B and C buy one each, D two.
    let (a, ta) = w.fund_with(5 * ENTRY_AMOUNT + 1);
    let ix = w.join_tickets_ix(&battle, &a.pubkey(), &ta, 0);
    assert_custom(send(&mut w.svm, &[&a], ix), BattleError::InvalidTickets);
    let ix = w.join_tickets_ix(&battle, &a.pubkey(), &ta, 3);
    send(&mut w.svm, &[&a], ix).unwrap();
    let ix = w.add_tickets_ix(&battle, &a.pubkey(), &ta, 0);
    assert_custom(send(&mut w.svm, &[&a], ix), BattleError::InvalidTickets);
    // Three more tickets than A can pay for: the token program refuses, nothing moves.
    let ix = w.add_tickets_ix(&battle, &a.pubkey(), &ta, 3);
    assert!(send(&mut w.svm, &[&a], ix).is_err());
    let ix = w.add_tickets_ix(&battle, &a.pubkey(), &ta, 2);
    send(&mut w.svm, &[&a], ix).unwrap();
    assert_eq!(token_amount(&w.svm, &ta), 1);
    let others = w.players(&battle, 2);
    let (pb, pc) = (&others[0].0, &others[1].0);
    let (pd, td) = w.fund_with(2 * ENTRY_AMOUNT + 1);
    let ix = w.join_tickets_ix(&battle, &pd.pubkey(), &td, 2);
    send(&mut w.svm, &[&pd], ix).unwrap();
    assert_eq!(token_amount(&w.svm, &vault), 9 * ENTRY_AMOUNT);
    assert_eq!(w.entry(&battle, &a.pubkey()).tickets, 5);
    let st = w.battle(&battle);
    assert_eq!(
        (st.players, st.tickets, st.alive, st.alive_wallets),
        (4, 9, 9, 4)
    );
    set_time(&mut w.svm, T0 + 100);
    let ix = w.add_tickets_ix(&battle, &a.pubkey(), &ta, 1);
    assert_custom(send(&mut w.svm, &[&a], ix), BattleError::JoinClosed);
    let payer = w.payer.insecure_clone();
    let start = World::permissionless_ix(&battle, instruction::StartBattle {}.data());
    send(&mut w.svm, &[&payer], start).unwrap();
    assert_eq!(w.battle(&battle).pot, 9 * ENTRY_AMOUNT);

    // Round 0 (H1): A picks 1 (5 tickets), B and C pick 2 (2 tickets), D skips. By tickets the
    // majority is 1 (by wallets it would be 2), so D follows 1 and survives; B and C are out.
    let t = T0 + 200;
    set_time(&mut w.svm, t);
    w.keeper_send(&battle, open_round(2, false, 1)).unwrap();
    w.pick(&battle, &a, 0, 1).unwrap();
    w.pick(&battle, pb, 0, 2).unwrap();
    w.pick(&battle, pc, 0, 2).unwrap();
    assert_eq!(w.battle(&battle).rounds[0].tally, [5, 2, 0]);
    let ev = t + 120;
    set_time(&mut w.svm, ev);
    let m = w.keeper_send(&battle, resolve(0, 1, ev, 1)).unwrap();
    let applied: RoundApplied = emitted(&m.logs);
    assert_eq!(
        (
            applied.majority,
            applied.reason,
            applied.knocked_out,
            applied.alive,
            applied.alive_wallets
        ),
        (1, 1, 2, 7, 2)
    );
    w.keeper_send(&battle, instruction::Halftime {}.data())
        .unwrap();

    // Round 1 (H2): D picks 1 (2 tickets), A picks 2 (5 tickets); the answer is 1. Two tickets
    // of seven are fewer than a third (one wallet of two is not): D gets a second life, A is out.
    let t = ev + 60;
    set_time(&mut w.svm, t);
    w.keeper_send(&battle, open_round(2, false, 2)).unwrap();
    w.pick(&battle, &pd, 1, 1).unwrap();
    w.pick(&battle, &a, 1, 2).unwrap();
    let ev = t + 120;
    set_time(&mut w.svm, ev);
    let m = w.keeper_send(&battle, resolve(1, 1, ev, 2)).unwrap();
    let applied: RoundApplied = emitted(&m.logs);
    assert_eq!(
        (
            applied.reason,
            applied.bonus,
            applied.knocked_out,
            applied.alive,
            applied.alive_wallets
        ),
        (1, true, 5, 2, 1)
    );

    // Round 2: D answers right, but D alone is the lone survivor (one wallet, two tickets), so
    // the round does not count and takes no fee; by tickets it would have counted.
    let pot = w.battle(&battle).pot;
    let t = ev + 60;
    set_time(&mut w.svm, t);
    w.keeper_send(&battle, open_round(2, false, 3)).unwrap();
    w.pick(&battle, &pd, 2, 1).unwrap();
    let ev = t + 120;
    set_time(&mut w.svm, ev);
    let m = w.keeper_send(&battle, resolve(2, 1, ev, 2)).unwrap();
    let applied: RoundApplied = emitted(&m.logs);
    assert_eq!((applied.reason, applied.fee, applied.pot), (5, 0, pot));
    w.keeper_send(&battle, instruction::EndMatch {}.data())
        .unwrap();
    let fin = World::permissionless_ix(&battle, instruction::Finalize {}.data());
    send(&mut w.svm, &[&payer], fin).unwrap();
    let b = w.battle(&battle);
    assert_eq!(
        (b.alive, b.alive_wallets, b.prize, b.dust),
        (2, 1, pot / 2, pot % 2)
    );

    // A held five tickets and is out; D's two tickets take a prize each.
    let claim = || instruction::ClaimPrize {}.data();
    let ix = w.payout_ix(&battle, &a.pubkey(), &ta, claim());
    assert_custom(send(&mut w.svm, &[&a], ix), BattleError::PlayerOut);
    let before = token_amount(&w.svm, &td);
    let ix = w.payout_ix(&battle, &pd.pubkey(), &td, claim());
    send(&mut w.svm, &[&pd], ix).unwrap();
    let prize = token_amount(&w.svm, &td) - before;
    assert_eq!(prize, 2 * b.prize);
    assert_eq!(w.entry(&battle, &pd.pubkey()).lives, 2);
    let admin = w.admin.insecure_clone();
    let ix = w.withdraw_fee_ix(&battle, &w.treasury, &admin.pubkey());
    send(&mut w.svm, &[&payer, &admin], ix).unwrap();
    let fees = token_amount(&w.svm, &w.treasury);
    assert_eq!(
        prize + fees,
        9 * ENTRY_AMOUNT,
        "every ticket unit is paid out"
    );
    assert_eq!(token_amount(&w.svm, &vault), 0);
}

#[test]
fn tied_round_breaks_by_the_round_hash() {
    // Three players pick 1, 2 and 3 and a fourth skips: a three-way tie. The battle id is
    // chosen so that the host hash picks outcome 3 (not the lowest), so a constant or a wrong
    // modulus on chain would fail. The skipper follows that majority.
    let k = 0u8;
    let tally = [1, 1, 1];
    let id = (100..)
        .find(|&id| host_tie_majority(&World::battle_key(id), k, tally, &[1, 2, 3]) == 3)
        .unwrap();
    let mut w = World::new();
    w.init_config();
    set_time(&mut w.svm, T0);
    let battle = w.create_battle(id, 2);
    let ps = w.players(&battle, 4);
    set_time(&mut w.svm, T0 + 100);
    let payer = w.payer.insecure_clone();
    send(
        &mut w.svm,
        &[&payer],
        World::permissionless_ix(&battle, instruction::StartBattle {}.data()),
    )
    .unwrap();
    let t = T0 + 200;
    set_time(&mut w.svm, t);
    w.keeper_send(&battle, open_round(3, false, 1)).unwrap();
    for (i, o) in [(0, 1), (1, 2), (2, 3)] {
        w.pick(&battle, &ps[i].0, k, o).unwrap();
    }
    let ev = t + 120;
    set_time(&mut w.svm, ev);
    w.keeper_send(&battle, resolve(k, 3, ev, 1)).unwrap();
    let b = w.battle(&battle);
    let r = b.rounds[usize::from(k)];
    assert_eq!((r.tally, r.majority, r.winner), (tally, 3, 3));
    // One life each (rule s1_h2): players 0 and 1 were wrong and are out; player 2 and the
    // skipper, who followed the majority, were right.
    assert_eq!(b.alive, 2);
    // A pick in the next round replays the entries: the two who are out are refused.
    w.keeper_send(&battle, open_round(2, false, 2)).unwrap();
    for (i, (p, _)) in ps.iter().enumerate() {
        let picked = w.pick(&battle, p, 1, 1);
        if i < 2 {
            assert_custom(picked, BattleError::PlayerOut);
        } else {
            picked.unwrap();
        }
    }
    let lives: Vec<u8> = ps[2..]
        .iter()
        .map(|(p, _)| w.entry(&battle, &p.pubkey()).lives)
        .collect();
    assert_eq!(lives, [1, 1]);
}

#[test]
fn cancelled_battle_refunds_every_entry_once() {
    let mut w = World::new();
    w.init_config();
    set_time(&mut w.svm, T0);
    let battle = w.create_battle(2, 2);
    let mut ps = w.players(&battle, 3);
    // A fourth player holds three tickets (two bought with the entry, one topped up): its
    // refund is three entries.
    let (p3, token3) = w.fund_with(3 * ENTRY_AMOUNT);
    let ix = w.join_tickets_ix(&battle, &p3.pubkey(), &token3, 2);
    send(&mut w.svm, &[&p3], ix).unwrap();
    let ix = w.add_tickets_ix(&battle, &p3.pubkey(), &token3, 1);
    send(&mut w.svm, &[&p3], ix).unwrap();
    assert_eq!(token_amount(&w.svm, &token3), 0);
    ps.push((p3, token3));
    let keeper = w.keeper.insecure_clone();
    let ix = w.cancel_ix(&battle, &keeper.pubkey(), 1);
    send(&mut w.svm, &[&keeper], ix).unwrap();
    let mut refunded = 0;
    for (p, token) in &ps {
        let before = token_amount(&w.svm, token);
        let ix = w.payout_ix(&battle, &p.pubkey(), token, instruction::Refund {}.data());
        send(&mut w.svm, &[p], ix.clone()).unwrap();
        assert_custom(send(&mut w.svm, &[p], ix), BattleError::AlreadyRefunded);
        refunded += token_amount(&w.svm, token) - before;
    }
    assert_eq!(refunded, 6 * ENTRY_AMOUNT);
    assert_eq!(token_amount(&w.svm, &ps[3].1), 3 * ENTRY_AMOUNT);
    let b = w.battle(&battle);
    assert_eq!((b.refunded, b.tickets), (6, 6));
    assert_eq!(token_amount(&w.svm, &World::vault_key(&battle)), 0);
}

#[test]
fn too_few_players_cancels_at_start() {
    let mut w = World::new();
    w.init_config();
    set_time(&mut w.svm, T0);
    let battle = w.create_battle(3, 3);
    let ps = w.players(&battle, 2);
    set_time(&mut w.svm, T0 + 100);
    let payer = w.payer.insecure_clone();
    send(
        &mut w.svm,
        &[&payer],
        World::permissionless_ix(&battle, instruction::StartBattle {}.data()),
    )
    .unwrap();
    assert_eq!(w.battle(&battle).state, battle_state::CANCELLED);
    let (p, token) = &ps[0];
    let ix = w.payout_ix(&battle, &p.pubkey(), token, instruction::Refund {}.data());
    send(&mut w.svm, &[p], ix).unwrap();
    assert_eq!(token_amount(&w.svm, token), ENTRY_AMOUNT + 1);
}

// ---------------------------------------------------------------- compute-unit profile

/// Upper bound for any single limit (the market profile's probe limit).
const PROBE_LIMIT: u32 = 1_400_000;

#[derive(Default)]
struct Profile {
    /// Worst measured CU per shape and the scenario that produced it.
    worst: Vec<(&'static str, &'static str, u64)>,
    /// Every join: (canonical entry bump, CU).
    joins: Vec<(u8, u64)>,
    /// The candidate worst cases of `resolve_round` (step 2b review): (scenario, CU).
    resolve_candidates: Vec<(&'static str, u64)>,
}

impl Profile {
    /// Send `ix` with the shape's limit from `flashpoint_battle::cu` (an unknown shape panics)
    /// and keep the worst CU per shape.
    fn measure(
        &mut self,
        w: &mut World,
        shape: &'static str,
        scenario: &'static str,
        ix: Instruction,
        signers: &[&Keypair],
    ) -> u64 {
        let limit =
            cu::requested_limit(shape).unwrap_or_else(|| panic!("unmeasured CU shape {shape}"));
        let checked = build_legacy_transaction(&w.svm, signers[0], &signers[1..], &[ix], limit, 0)
            .expect("profile transaction must fit and be signed");
        let used = match send_legacy_transaction(&mut w.svm, checked) {
            Ok(m) => m.compute_units_consumed,
            Err(f) => panic!("{shape} ({scenario}) failed; logs: {:#?}", f.meta.logs),
        };
        w.svm.expire_blockhash();
        assert!(
            used <= u64::from(limit),
            "{shape} used {used} > limit {limit}"
        );
        match self.worst.iter_mut().find(|(s, _, _)| *s == shape) {
            Some(row) if row.2 >= used => {}
            Some(row) => *row = (shape, scenario, used),
            None => self.worst.push((shape, scenario, used)),
        }
        used
    }

    fn report(&self, elf: &[u8]) -> serde_json::Value {
        let mut rows = self.worst.clone();
        rows.sort_unstable_by_key(|(shape, _, _)| *shape);
        let (bump_min, cu_at_min) = *self.joins.iter().min().unwrap();
        let (bump_max, cu_at_max) = *self.joins.iter().max().unwrap();
        serde_json::json!({
            "schema": 1,
            "evidence_class": "simulated",
            "n": 1,
            "harness": "LiteSVM 0.12.0, fixed keys (fixed_key), scenarios in cu_profile_covers_every_instruction",
            "battle_elf_sha256": format!("{:x}", Sha256::digest(elf)),
            "probe_limit": PROBE_LIMIT,
            "margin": "limit >= 1.25 * (worst measured CU + real_token_cu), rounded up to 1,000; battle_create_ata_idempotent: limit >= 1.25 * max(worst measured CU, real_ata_create_cu); a shape that searches a PDA bump: limit >= that real base + 16 tries of 1,500 CU per searched PDA",
            "real_token_source": "crates/local-harness/tests/battle_localhost.rs: SPL Token calls of each instruction on Agave 3.1.10 solana-test-validator (the SPL Token program of its genesis), largest per shape, rounded up to 100",
            "real_ata_create_cu": cu::REAL_ATA_CREATE_CU,
            "rows": rows.iter().map(|(shape, scenario, used)| serde_json::json!({
                "shape": shape,
                "scenario": scenario,
                "cu": used,
                "real_token_cu": cu::real_token_cu(shape),
                "limit": cu::requested_limit(shape).unwrap(),
            })).collect::<Vec<_>>(),
            "resolve_round_candidates": self.resolve_candidates.iter().map(|(scenario, used)| serde_json::json!({
                "scenario": scenario,
                "cu": used,
            })).collect::<Vec<_>>(),
            "join_entry_bump": {
                "keys": self.joins.len(),
                "lowest_bump": bump_min,
                "cu_at_lowest_bump": cu_at_min,
                "highest_bump": bump_max,
                "cu_at_highest_bump": cu_at_max,
            },
        })
    }

    /// Every instruction measured, every limit with a quarter margin over its LiteSVM worst plus
    /// the real validator's SPL Token cost (`cu::real_token_cu`, measured by battle_localhost;
    /// LiteSVM's token program is far cheaper) and under the probe limit, and the report equal to
    /// the committed `reports/battle/cu_profile.json` (rewritten with `FP065_WRITE_CU_PROFILE=1`).
    fn finish(self) {
        for name in INSTRUCTIONS.iter().chain(&["create_ata_idempotent"]) {
            let shape = format!("battle_{name}");
            assert!(
                self.worst.iter().any(|(s, _, _)| *s == shape),
                "{shape} was not measured"
            );
        }
        for (shape, scenario, used) in &self.worst {
            let limit = cu::requested_limit(shape).unwrap();
            // The associated-token create runs no Battle code: its real total replaces the
            // LiteSVM one when larger. Every other shape adds its real token calls.
            let need = if *shape == "battle_create_ata_idempotent" {
                (*used).max(u64::from(cu::REAL_ATA_CREATE_CU))
            } else {
                used + u64::from(cu::real_token_cu(shape))
            };
            assert!(
                u64::from(limit) * 4 >= need * 5 && limit < PROBE_LIMIT,
                "{shape} ({scenario}): limit {limit} needs 25% over {need} (LiteSVM {used} with the real token term) and < {PROBE_LIMIT}"
            );
        }
        // Shapes that search a PDA bump on chain with seeds that vary in use also need room for
        // 16 more bump tries per searched PDA (about 1,500 CU each, measured on `join`), over the
        // real base: the LiteSVM worst plus the real token calls (the ATA create: the larger of
        // its LiteSVM worst and its real total).
        const BUMP_TRY_CU: u64 = 1_500;
        for (shape, searched) in [
            ("battle_init_config", 2u64),
            ("battle_create_battle", 2),
            ("battle_join", 1),
            ("battle_create_ata_idempotent", 1),
        ] {
            let (_, scenario, used) = self.worst.iter().find(|(s, _, _)| *s == shape).unwrap();
            let limit = u64::from(cu::requested_limit(shape).unwrap());
            let base = if shape == "battle_create_ata_idempotent" {
                (*used).max(u64::from(cu::REAL_ATA_CREATE_CU))
            } else {
                used + u64::from(cu::real_token_cu(shape))
            };
            assert!(
                limit >= base + searched * 16 * BUMP_TRY_CU,
                "{shape} ({scenario}): limit {limit} needs {base} (real base) + 16 bump tries per searched PDA"
            );
        }
        let report = self.report(&battle_elf());
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reports/battle/cu_profile.json");
        let text = serde_json::to_string_pretty(&report).unwrap() + "\n";
        if std::env::var("FP065_WRITE_CU_PROFILE").as_deref() == Ok("1") {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &text).unwrap();
            println!("wrote {}", path.display());
        } else {
            let committed = std::fs::read_to_string(&path).unwrap_or_default();
            assert_eq!(
                committed, text,
                "CU profile drift: rerun with FP065_WRITE_CU_PROFILE=1 and update docs/battle/CU.md"
            );
        }
        println!("{text}");
    }
}

/// The associated-token `CreateIdempotent` instruction that clients prepend to claim and refund.
fn create_ata_idempotent_ix(payer: &Pubkey, owner: &Pubkey, mint: &Pubkey) -> Instruction {
    let ata = Pubkey::find_program_address(
        &[owner.as_ref(), TOKEN.as_ref(), mint.as_ref()],
        &ASSOCIATED_TOKEN,
    )
    .0;
    Instruction {
        program_id: ASSOCIATED_TOKEN,
        accounts: vec![
            AccountMeta::new(*payer, true),
            AccountMeta::new(ata, false),
            AccountMeta::new_readonly(*owner, false),
            AccountMeta::new_readonly(*mint, false),
            AccountMeta::new_readonly(SYSTEM, false),
            AccountMeta::new_readonly(TOKEN, false),
        ],
        data: vec![1],
    }
}

fn occupied_cells(w: &World, battle: &Pubkey) -> usize {
    w.battle(battle).hist.iter().filter(|&&n| n > 0).count()
}

/// Measure every instruction, each in its forced worst case: crowded battles over four open
/// rounds (256 one-life cells; halftime with all four rounds crossing it; a second-half battle
/// whose bonus rounds fill the lives-2 cells, then a counted bonus round whose right picks sit
/// only in the top cells, so `reason` scans almost all of them before the counted pass), a long
/// battle of 24 rounds and halftime (a pick and a claim whose entry replays 24 and 25 steps),
/// and a cancelled battle.
#[test]
fn cu_profile_covers_every_instruction() {
    let mut p = Profile::default();
    let mut w = World::new();
    let payer = w.payer.insecure_clone();
    let up = w.upgrader.insecure_clone();
    let admin = w.admin.insecure_clone();
    let keeper = w.keeper.insecure_clone();
    let (a, k, treasury) = (admin.pubkey(), keeper.pubkey(), w.treasury);

    let ix = w.init_config_ix(&up.pubkey());
    p.measure(
        &mut w,
        "battle_init_config",
        "first init",
        ix,
        &[&payer, &up],
    );
    let ix = w.set_config_ix(&a, &a, a, k, &treasury);
    p.measure(
        &mut w,
        "battle_set_config",
        "unchanged admin",
        ix,
        &[&payer, &admin],
    );
    // The admin hand-over, which the next admin co-signs, and back, so the Config ends as it
    // began. `fixed_key(7)` is outside `World::key`'s sequence, so no later key moves.
    let next = fixed_key(7);
    let n = next.pubkey();
    let ix = w.set_config_ix(&a, &n, n, k, &treasury);
    let scenario = "hands the admin over";
    p.measure(
        &mut w,
        "battle_set_config",
        scenario,
        ix,
        &[&payer, &admin, &next],
    );
    let ix = w.set_config_ix(&n, &a, a, k, &treasury);
    p.measure(
        &mut w,
        "battle_set_config",
        scenario,
        ix,
        &[&payer, &next, &admin],
    );
    assert_eq!(w.config_account().admin, a);

    set_time(&mut w.svm, T0);
    let [wide, cross, long, cancelled, bonus] = [1u64, 2, 3, 4, 5].map(World::battle_key);
    for id in 1..=5 {
        let ix = w.create_battle_ix(id, 2, &k);
        p.measure(
            &mut w,
            "battle_create_battle",
            "battle and vault",
            ix,
            &[&keeper],
        );
    }
    let crowd: Vec<(Keypair, Pubkey)> = (0..256).map(|_| w.fund_with(2 * ENTRY_AMOUNT)).collect();
    let trio: Vec<(Keypair, Pubkey)> = (0..3).map(|_| w.fund_with(2 * ENTRY_AMOUNT + 1)).collect();
    let pair: Vec<(Keypair, Pubkey)> = (0..2).map(|_| w.fund()).collect();
    let bonus_crowd: Vec<(Keypair, Pubkey)> = (0..448 + 897).map(|_| w.fund()).collect();
    // The rival resolve_round worst cases (step 2b review) get their own battles and crowds,
    // funded after every key above and joined and started unmeasured, so the join and start
    // rows keep their samples. Their creates are measured, so the bump rule of
    // `Profile::finish` covers every battle this test creates. Battle 65 (one try of the vault
    // bump search) replaces 6: its 13 tries would push the bump rule to about 89,600, above
    // CREATE_BATTLE = 86,000, although on chain battle 6 needs only about 41k. With 65 the rule's
    // deepest sample stays among ids 1-5. "all 512": 258 keepers (lives 2 at the end; two extra
    // ones set the tally), 256 droppers (lives 1), two heavy players whose 600 tickets each make
    // the setup bonus round's answer a minority.
    // "everyone wrong": 192 and 192, and two heavy players of 400 tickets.
    let (all_cells, everyone_wrong) = (World::battle_key(65), World::battle_key(7));
    let crowd_a: Vec<(Keypair, Pubkey)> = (0..258 + 256).map(|_| w.fund()).collect();
    let heavy_a: Vec<(Keypair, Pubkey)> = (0..2).map(|_| w.fund_with(600 * ENTRY_AMOUNT)).collect();
    let crowd_b: Vec<(Keypair, Pubkey)> = (0..192 + 192).map(|_| w.fund()).collect();
    let heavy_b: Vec<(Keypair, Pubkey)> = (0..2).map(|_| w.fund_with(400 * ENTRY_AMOUNT)).collect();
    for (battle, crowd, heavy, tickets) in [
        (all_cells, &crowd_a, &heavy_a, 600),
        (everyone_wrong, &crowd_b, &heavy_b, 400),
    ] {
        let id = if battle == all_cells { 65 } else { 7 };
        let ix = w.create_battle_ix(id, 2, &k);
        let used = p.measure(
            &mut w,
            "battle_create_battle",
            "battle and vault",
            ix,
            &[&keeper],
        );
        let b = w.battle(&battle);
        println!(
            "rival battle {id}: create_battle {used} CU, battle bump {}, vault bump {}",
            b.bump, b.vault_bump
        );
        for (player, token) in crowd.iter() {
            let ix = w.join_ix(&battle, &player.pubkey(), token);
            send(&mut w.svm, &[player], ix).unwrap();
        }
        for (player, token) in heavy.iter() {
            let ix = w.join_tickets_ix(&battle, &player.pubkey(), token, tickets);
            send(&mut w.svm, &[player], ix).unwrap();
        }
    }
    let mut joins: Vec<(Pubkey, &(Keypair, Pubkey))> = Vec::new();
    for player in &crowd {
        joins.push((wide, player));
        joins.push((cross, player));
    }
    joins.extend(trio.iter().map(|player| (long, player)));
    joins.extend(pair.iter().map(|player| (cancelled, player)));
    joins.extend(bonus_crowd.iter().map(|player| (bonus, player)));
    for (battle, (player, token)) in joins {
        let entry = Pubkey::find_program_address(
            &[seeds::ENTRY, battle.as_ref(), player.pubkey().as_ref()],
            &ID,
        );
        let ix = w.join_ix(&battle, &player.pubkey(), token);
        let used = p.measure(
            &mut w,
            "battle_join",
            "worst of 1862 entries (fixed keys)",
            ix,
            &[player],
        );
        p.joins.push((entry.1, used));
    }
    // Player 0 of the long battle buys a second ticket (the entry bump is stored, not searched).
    let ix = w.add_tickets_ix(&long, &trio[0].0.pubkey(), &trio[0].1, 1);
    let scenario = "one more ticket before the deadline";
    p.measure(&mut w, "battle_add_tickets", scenario, ix, &[&trio[0].0]);

    let ix = w.cancel_ix(&cancelled, &k, 1);
    p.measure(
        &mut w,
        "battle_cancel",
        "keeper, while joining",
        ix,
        &[&keeper],
    );
    for (player, token) in &pair {
        let ix = w.payout_ix(
            &cancelled,
            &player.pubkey(),
            token,
            instruction::Refund {}.data(),
        );
        p.measure(
            &mut w,
            "battle_refund",
            "after a keeper cancel",
            ix,
            &[player],
        );
    }

    set_time(&mut w.svm, T0 + 100);
    for battle in [wide, cross, long, bonus] {
        let ix = World::permissionless_ix(&battle, instruction::StartBattle {}.data());
        p.measure(
            &mut w,
            "battle_start_battle",
            "after the deadline",
            ix,
            &[&payer],
        );
    }
    for battle in [all_cells, everyone_wrong] {
        let ix = World::permissionless_ix(&battle, instruction::StartBattle {}.data());
        send(&mut w.svm, &[&payer], ix).unwrap();
    }

    // Crowded battles: player i picks digit r of i (base 4, 0 = skip) in round r.
    let mut t = T0 + 200;
    set_time(&mut w.svm, t);
    for (battle, crossing) in [(wide, false), (cross, true)] {
        for r in 0..4u16 {
            let ix = w.keeper_ix(&battle, open_round(3, crossing, r), &k);
            p.measure(
                &mut w,
                "battle_open_round",
                "up to four open rounds",
                ix,
                &[&keeper],
            );
        }
        for (i, (player, _)) in crowd.iter().enumerate() {
            for round in 0..4u8 {
                let pick = u8::try_from((i >> (2 * round)) & 3).unwrap();
                if pick > 0 {
                    let ix = World::pick_ix(&battle, &player.pubkey(), round, pick);
                    p.measure(
                        &mut w,
                        "battle_submit_pick",
                        "entry up to date",
                        ix,
                        &[player],
                    );
                }
            }
        }
        assert_eq!(occupied_cells(&w, &battle), 256);
    }
    t += 120;
    set_time(&mut w.svm, t);
    let ix = w.keeper_ix(&wide, resolve(0, 1, t, 1), &k);
    let scenario = "four open rounds, 256 occupied cells";
    p.measure(&mut w, "battle_resolve_round", scenario, ix, &[&keeper]);
    let ix = w.keeper_ix(&cross, instruction::Halftime {}.data(), &k);
    let scenario = "four crossing rounds open, 256 occupied cells";
    p.measure(&mut w, "battle_halftime", scenario, ix, &[&keeper]);

    // Long battle: player 0 always picks the answer, player 1 picks only in the last round,
    // player 2 never acts and follows the majority every time.
    let (p0, p1, p2) = (&trio[0].0, &trio[1].0, &trio[2].0);
    t += 100;
    for r in 0..24u8 {
        set_time(&mut w.svm, t);
        let ix = w.keeper_ix(&long, open_round(2, false, u16::from(r)), &k);
        p.measure(
            &mut w,
            "battle_open_round",
            "up to four open rounds",
            ix,
            &[&keeper],
        );
        w.pick(&long, p0, r, 1).unwrap();
        if r == 0 {
            set_time(&mut w.svm, t + 2);
            let ix = w.keeper_ix(&long, instruction::CloseWindow { round: 0 }.data(), &k);
            p.measure(&mut w, "battle_close_window", "early close", ix, &[&keeper]);
        }
        if r == 23 {
            let ix = World::pick_ix(&long, &p1.pubkey(), r, 1);
            let scenario = "entry 24 steps behind (23 rounds and halftime)";
            p.measure(&mut w, "battle_submit_pick", scenario, ix, &[p1]);
        }
        let ev = t + 60;
        set_time(&mut w.svm, ev);
        let ix = w.keeper_ix(&long, resolve(r, 1, ev, if r < 12 { 1 } else { 2 }), &k);
        p.measure(
            &mut w,
            "battle_resolve_round",
            "one open round",
            ix,
            &[&keeper],
        );
        if r == 11 {
            let ix = w.keeper_ix(&long, instruction::Halftime {}.data(), &k);
            p.measure(&mut w, "battle_halftime", "no open rounds", ix, &[&keeper]);
        }
        t += 100;
    }
    set_time(&mut w.svm, t);
    let ix = w.keeper_ix(&long, instruction::EndMatch {}.data(), &k);
    p.measure(
        &mut w,
        "battle_end_match",
        "after 24 rounds",
        ix,
        &[&keeper],
    );
    let ix = World::permissionless_ix(&long, instruction::Finalize {}.data());
    let scenario = "three survivors (four tickets) after 24 counted rounds";
    p.measure(&mut w, "battle_finalize", scenario, ix, &[&payer]);
    let b = w.battle(&long);
    assert_eq!((b.alive, b.alive_wallets), (4, 3));
    let claim = || instruction::ClaimPrize {}.data();
    // Clients prepend an idempotent associated-token create to claim and refund.
    let mint = w.mint;
    let ix = create_ata_idempotent_ix(&p2.pubkey(), &p2.pubkey(), &mint);
    let scenario = "creates the player's associated token account";
    p.measure(&mut w, "battle_create_ata_idempotent", scenario, ix, &[p2]);
    let ix = create_ata_idempotent_ix(&p2.pubkey(), &p2.pubkey(), &mint);
    let scenario = "account already exists";
    p.measure(&mut w, "battle_create_ata_idempotent", scenario, ix, &[p2]);
    let ix = w.payout_ix(&long, &p2.pubkey(), &trio[2].1, claim());
    let scenario = "entry 25 steps behind (24 rounds and halftime)";
    p.measure(&mut w, "battle_claim_prize", scenario, ix, &[p2]);
    for (player, token) in &trio[..2] {
        let ix = w.payout_ix(&long, &player.pubkey(), token, claim());
        p.measure(
            &mut w,
            "battle_claim_prize",
            "entry up to date",
            ix,
            &[player],
        );
    }
    let ix = w.withdraw_fee_ix(&long, &treasury, &a);
    let scenario = "fees of 24 counted rounds and dust";
    p.measure(
        &mut w,
        "battle_withdraw_fee",
        scenario,
        ix,
        &[&payer, &admin],
    );

    // Rule s1_h2 gives a second life only through a bonus in the second half, so the costliest
    // counted resolve fills the lives-2 cells that way. "bonus": 448 targets and 897 others.
    // After halftime, round 0: the targets pick 1, the others 2, the answer is 1 (448 of 1,345
    // picks, fewer than a third): every target gets a second life, the others are out. Round
    // 1: the first 256 targets pick 1, the other 192 pick 2, the answer is 1: the 192 drop to
    // one life. Then four 3-outcome rounds open and target i picks the base-4 digits of c
    // (c = i for the first 256, i - 256 for the rest, whose slot-3 digit stays below 3): all
    // 256 lives-2 cells and the 192 lives-1 cells without a 3 in slot 3. Answer 3 in slot 3
    // (round 5) with the majority not 3 (1 and 2 tie, so the tie hash runs): `engine::reason`
    // passes 448 cells before the first right one (cell 448), then the counted pass moves all
    // 448 occupied cells, and the round gives its bonus (64 of 320 picks).
    let (targets, others) = bonus_crowd.split_at(448);
    let half = 256;
    t += 100;
    set_time(&mut w.svm, t);
    w.keeper_send(&bonus, instruction::Halftime {}.data())
        .unwrap();
    let ix = w.keeper_ix(&bonus, open_round(2, false, 90), &k);
    p.measure(
        &mut w,
        "battle_open_round",
        "up to four open rounds",
        ix,
        &[&keeper],
    );
    for (player, _) in targets {
        w.pick(&bonus, player, 0, 1).unwrap();
    }
    for (player, _) in others {
        w.pick(&bonus, player, 0, 2).unwrap();
    }
    let ev = t + 60;
    set_time(&mut w.svm, ev);
    w.keeper_send(&bonus, resolve(0, 1, ev, 2)).unwrap();
    let b = w.battle(&bonus);
    assert_eq!((b.rounds[0].bonus, b.alive), (1, 448));
    w.keeper_send(&bonus, open_round(2, false, 91)).unwrap();
    for (i, (player, _)) in targets.iter().enumerate() {
        w.pick(&bonus, player, 1, if i < half { 1 } else { 2 })
            .unwrap();
    }
    let ev = ev + 60;
    set_time(&mut w.svm, ev);
    w.keeper_send(&bonus, resolve(1, 1, ev, 2)).unwrap();
    let b = w.battle(&bonus);
    assert_eq!((b.rounds[1].bonus, b.alive), (0, 448));
    for r in 0..4u16 {
        let ix = w.keeper_ix(&bonus, open_round(3, false, 92 + r), &k);
        p.measure(
            &mut w,
            "battle_open_round",
            "up to four open rounds",
            ix,
            &[&keeper],
        );
    }
    for (i, (player, _)) in targets.iter().enumerate() {
        let c = if i < half { i } else { i - half };
        for slot in 0..4u8 {
            let pick = u8::try_from((c >> (2 * slot)) & 3).unwrap();
            if pick > 0 {
                w.pick(&bonus, player, 2 + slot, pick).unwrap();
            }
        }
    }
    let before = w.battle(&bonus);
    assert_eq!(occupied_cells(&w, &bonus), 448);
    assert!(
        before.hist[192..256].iter().all(|&n| n == 0),
        "lives-1 cells with a 3 in slot 3 stay empty"
    );
    assert_eq!(before.rounds[5].slot, 3);
    assert_eq!(before.rounds[5].tally, [128, 128, 64]);
    t = ev + 100;
    set_time(&mut w.svm, t);
    let ix = w.keeper_ix(&bonus, resolve(5, 3, t, 2), &k);
    let scenario = "counted bonus round, right picks only in the top cells: 448 occupied, first right cell 448";
    let used = p.measure(&mut w, "battle_resolve_round", scenario, ix, &[&keeper]);
    p.resolve_candidates.push((scenario, used));
    let after = w.battle(&bonus);
    let r = after.rounds[5];
    assert_eq!((r.reason, r.bonus), (1, 1), "Counted, with the bonus");
    assert_ne!(r.majority, 3, "the majority must stay wrong");
    // 192 lives-1 players are out, 192 lives-2 players drop to one life, 64 keep two.
    assert_eq!(after.alive, 256);

    // Rival (a): every cell occupied and the most bonus moves. Keeper i (lives 2) and dropper
    // j (lives 1) pick the base-4 digits of i and j, so all 256 lives-1 and 256 lives-2 cells
    // are occupied; the two extra keepers sit in cells 64 and 128 (slot-3 digit 1 and 2). Answer
    // 3 in slot 3: the tally is [129, 129, 128], so 3 is picked by fewer than a third (a bonus)
    // and the majority is a 1/2 tie (the tie hash runs). `reason` passes 192 cells before the
    // first right one (cell 192); the counted pass then moves every one of the 512 cells: the
    // 64 lives-1 cells of pickers of 3 up to lives 2, every other lives-1 cell out, every other
    // lives-2 cell down to lives 1.
    let (keepers, droppers) = crowd_a.split_at(258);
    let mut cells: Vec<usize> = (0..256).collect();
    cells.extend([64, 128]);
    cells.extend(0..256);
    rival_layout(
        &mut w, &all_cells, &mut t, keepers, droppers, &heavy_a, &cells,
    );
    let before = w.battle(&all_cells);
    assert_eq!(occupied_cells(&w, &all_cells), 512);
    assert_eq!(before.rounds[5].slot, 3);
    assert_eq!(before.rounds[5].tally, [129, 129, 128]);
    let ix = w.keeper_ix(&all_cells, resolve(5, 3, t, 2), &k);
    let scenario = "counted bonus round over all 512 occupied cells: first right cell 192, every lives-1 picker of the answer moves to lives 2";
    let used = p.measure(&mut w, "battle_resolve_round", scenario, ix, &[&keeper]);
    p.resolve_candidates.push((scenario, used));
    let after = w.battle(&all_cells);
    let r = after.rounds[5];
    assert_eq!((r.reason, r.bonus), (1, 1), "Counted, with the bonus");
    assert_ne!(r.majority, 3, "the majority must stay wrong");
    // 64 lives-1 pickers of 3 rise to two lives, 64 lives-2 ones keep two, the other 194
    // keepers drop to one, the other 192 droppers are out.
    assert_eq!(after.alive, 64 + 64 + 194);

    // Rival (b): EveryoneWrong over the most occupied cells. Nobody picked the answer and the
    // majority is wrong, so the cells of pickers of the answer (slot-3 digit 3) are empty: 384
    // cells, keeper i and dropper j picking the digits of i and j below 192. `reason` passes all
    // 512 cells without finding a right one (and the 1/2 tie runs the tie hash), then the pass
    // frees the slot of every occupied cell: the 256 cells with a pick in slot 3 move.
    let (keepers, droppers) = crowd_b.split_at(192);
    let cells: Vec<usize> = (0..192).chain(0..192).collect();
    rival_layout(
        &mut w,
        &everyone_wrong,
        &mut t,
        keepers,
        droppers,
        &heavy_b,
        &cells,
    );
    let before = w.battle(&everyone_wrong);
    assert_eq!(occupied_cells(&w, &everyone_wrong), 384);
    assert_eq!(before.rounds[5].slot, 3);
    assert_eq!(before.rounds[5].tally, [128, 128, 0]);
    let ix = w.keeper_ix(&everyone_wrong, resolve(5, 3, t, 2), &k);
    let scenario = "EveryoneWrong over 384 occupied cells: the scan passes all 512, 256 cells move";
    let used = p.measure(&mut w, "battle_resolve_round", scenario, ix, &[&keeper]);
    p.resolve_candidates.push((scenario, used));
    let after = w.battle(&everyone_wrong);
    let r = after.rounds[5];
    assert_eq!((r.reason, r.bonus, r.fee), (4, 0, 0), "EveryoneWrong");
    assert_eq!(after.alive, 384, "nobody loses a life");

    p.finish();
}

/// The second-half layout of a rival resolve_round worst case on started battle `battle`:
/// halftime; a bonus round that `keepers` and `droppers` win (fewer than a third of the
/// tickets, against `heavy`), which gives them a second life and knocks `heavy` out; a round
/// that takes the droppers' second life again; then four 3-outcome rounds (slots 0 to 3) in
/// which player n (keepers first) picks the base-4 digits of `cells[n]` (digit 0 = no pick).
/// Leaves the clock past every window, ready for round 5's resolve at `t`.
fn rival_layout(
    w: &mut World,
    battle: &Pubkey,
    t: &mut i64,
    keepers: &[(Keypair, Pubkey)],
    droppers: &[(Keypair, Pubkey)],
    heavy: &[(Keypair, Pubkey)],
    cells: &[usize],
) {
    let alive = u32::try_from(keepers.len() + droppers.len()).unwrap();
    *t += 100;
    set_time(&mut w.svm, *t);
    w.keeper_send(battle, instruction::Halftime {}.data())
        .unwrap();
    w.keeper_send(battle, open_round(2, false, 300)).unwrap();
    for (player, _) in keepers.iter().chain(droppers) {
        w.pick(battle, player, 0, 1).unwrap();
    }
    for (player, _) in heavy {
        w.pick(battle, player, 0, 2).unwrap();
    }
    let mut ev = *t + 60;
    set_time(&mut w.svm, ev);
    w.keeper_send(battle, resolve(0, 1, ev, 2)).unwrap();
    let b = w.battle(battle);
    assert_eq!((b.rounds[0].bonus, b.alive), (1, alive));
    w.keeper_send(battle, open_round(2, false, 301)).unwrap();
    for (player, _) in keepers {
        w.pick(battle, player, 1, 1).unwrap();
    }
    for (player, _) in droppers {
        w.pick(battle, player, 1, 2).unwrap();
    }
    ev += 60;
    set_time(&mut w.svm, ev);
    w.keeper_send(battle, resolve(1, 1, ev, 2)).unwrap();
    let b = w.battle(battle);
    assert_eq!((b.rounds[1].bonus, b.alive), (0, alive));
    for r in 0..4u16 {
        w.keeper_send(battle, open_round(3, false, 302 + r))
            .unwrap();
    }
    for ((player, _), &c) in keepers.iter().chain(droppers).zip(cells) {
        for slot in 0..4u8 {
            let pick = u8::try_from((c >> (2 * slot)) & 3).unwrap();
            if pick > 0 {
                w.pick(battle, player, 2 + slot, pick).unwrap();
            }
        }
    }
    *t = ev + 100;
    set_time(&mut w.svm, *t);
}

/// The first event of type `E` in the program's `Program data:` logs (plain `emit!`).
fn emitted<E: AnchorDeserialize + Discriminator>(logs: &[String]) -> E {
    for line in logs {
        let Some(data) = line.strip_prefix("Program data: ") else {
            continue;
        };
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .expect("event base64");
        if let Some(body) = bytes.strip_prefix(E::DISCRIMINATOR) {
            return E::deserialize(&mut &body[..]).expect("event body");
        }
    }
    panic!("event not emitted; logs: {logs:#?}");
}

// ---------------------------------------------------------------- TS account vectors

/// Deterministic non-zero bytes (xorshift), so every zero-copy field gets a distinct value.
fn pattern(len: usize) -> Vec<u8> {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            u8::try_from(x % 255).unwrap() + 1
        })
        .collect()
}

fn key_bytes(first: u8) -> Pubkey {
    Pubkey::new_from_array(core::array::from_fn(|i| first + u8::try_from(i).unwrap()))
}

/// 32-byte arrays go out as `{"$bytes": hex}` (the abi-vectors convention): a literal list of
/// 32 numbers reads as a keypair to the secret scan.
fn bytes32(bytes: &[u8; 32]) -> serde_json::Value {
    let hex: String = bytes.iter().map(|x| format!("{x:02x}")).collect();
    serde_json::json!({ "$bytes": hex })
}

fn round_json(r: &Round) -> serde_json::Value {
    serde_json::json!({
        "open_ts": r.open_ts.to_string(), "window_end": r.window_end.to_string(),
        "event_ts": r.event_ts.to_string(), "fee": r.fee.to_string(), "tally": r.tally,
        "kind": r.kind, "team": r.team, "outcomes": r.outcomes, "crosses_half": r.crosses_half,
        "slot": r.slot, "status": r.status, "majority": r.majority, "winner": r.winner,
        "reason": r.reason, "answer_half": r.answer_half, "_pad": r._pad,
        "cause_seq": r.cause_seq, "open_half": r.open_half, "bonus": r.bonus,
        "_reserved": r._reserved,
    })
}

fn battle_json(b: &Battle) -> serde_json::Value {
    serde_json::json!({
        "battle_id": b.battle_id.to_string(), "entry_amount": b.entry_amount.to_string(),
        "pot": b.pot.to_string(), "fee_total": b.fee_total.to_string(),
        "prize": b.prize.to_string(), "dust": b.dust.to_string(),
        "join_deadline": b.join_deadline.to_string(), "started_at": b.started_at.to_string(),
        "ended_at": b.ended_at.to_string(), "last_event_ts": b.last_event_ts.to_string(),
        "window_secs": b.window_secs.to_string(), "delta_secs": b.delta_secs.to_string(),
        "mint": b.mint.to_string(), "vault": b.vault.to_string(),
        "match_id": bytes32(&b.match_id), "rules_hash": bytes32(&b.rules_hash),
        "players": b.players, "alive": b.alive, "min_players": b.min_players,
        "claimed": b.claimed, "refunded": b.refunded, "alive_wallets": b.alive_wallets,
        "tickets": b.tickets, "_pad32": b._pad32,
        "state": b.state, "phase": b.phase, "rounds_len": b.rounds_len, "steps_len": b.steps_len,
        "open_count": b.open_count, "bump": b.bump, "vault_bump": b.vault_bump,
        "fee_withdrawn": b.fee_withdrawn, "steps": bytes32(&b.steps), "slots": b.slots,
        "cancel_reason": b.cancel_reason, "last_round_plus_one": b.last_round_plus_one,
        "_pad8": b._pad8, "rounds": b.rounds.iter().map(round_json).collect::<Vec<_>>(),
        "hist": b.hist.to_vec(), "hist_wallets": b.hist_wallets.to_vec(),
    })
}

/// Golden vectors for the TS client: every Battle (zero-copy), Entry and Config field and one
/// RoundOpened event, filled with distinct non-zero values, as account bytes plus the expected
/// field values. Rewritten with `FP065_WRITE_TS_VECTORS=1`, otherwise compared exactly; the TS
/// test (`clients/ts/tests/battle-chain-accounts.test.ts`) decodes the bytes and compares
/// every field. Also the pinned Battle ELF identity (`battle_pin`; `battle_elf()` admits only the
/// pinned build, so this test needs `SBF_OUT_DIR`) and the Battle ProgramData address, which
/// `clients/ts/tests/battle-chain-admission.test.ts` compares with `BATTLE_ELF` and the TS PDA.
#[test]
fn ts_account_vectors_match_the_program_layout() {
    let elf = battle_artifact_identity(&battle_elf()).expect("the pinned Battle ELF");
    let mut battle = bytemuck::Zeroable::zeroed();
    bytemuck::bytes_of_mut::<Battle>(&mut battle)
        .copy_from_slice(&pattern(std::mem::size_of::<Battle>()));
    let battle_data = [Battle::DISCRIMINATOR, bytemuck::bytes_of(&battle)].concat();
    let entry = Entry {
        battle: key_bytes(1),
        player: key_bytes(40),
        lives: 3,
        cursor: 4,
        claimed: true,
        refunded: true,
        bump: 5,
        picks: core::array::from_fn(|i| 6 + u8::try_from(i).unwrap()),
        tickets: 0x0A0B_0C0D,
    };
    let mut entry_data = Vec::new();
    entry.try_serialize(&mut entry_data).unwrap();
    let config = Config {
        admin: key_bytes(80),
        keeper: key_bytes(120),
        treasury: key_bytes(160),
        mint: key_bytes(200),
        bump: 7,
    };
    let mut config_data = Vec::new();
    config.try_serialize(&mut config_data).unwrap();
    let event = RoundOpened {
        battle: key_bytes(9),
        round: 11,
        kind: 2,
        team: 1,
        outcomes: 3,
        cause_seq: 0xBEEF,
        open_ts: 1_800_000_123,
        window_end: 1_800_000_183,
        open_half: 2,
    };
    let mut event_data = RoundOpened::DISCRIMINATOR.to_vec();
    event.serialize(&mut event_data).unwrap();
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
    let vectors = serde_json::json!({
        "schema": 1,
        "source": "crates/local-harness/tests/battle_cycle.rs ts_account_vectors_match_the_program_layout",
        "battle": {"hex": hex(&battle_data), "fields": battle_json(&battle)},
        "entry": {"hex": hex(&entry_data), "fields": {
            "battle": entry.battle.to_string(), "player": entry.player.to_string(),
            "lives": entry.lives, "cursor": entry.cursor, "claimed": entry.claimed,
            "refunded": entry.refunded, "bump": entry.bump, "picks": entry.picks,
            "tickets": entry.tickets,
        }},
        "config": {"hex": hex(&config_data), "fields": {
            "admin": config.admin.to_string(), "keeper": config.keeper.to_string(),
            "treasury": config.treasury.to_string(), "mint": config.mint.to_string(),
            "bump": config.bump,
        }},
        // The Battle PDA the TS keeper derives (`findBattlePda`): seeds "battle" and the id LE.
        "battle_pda": {"battle_id": "7", "address": World::battle_key(7).to_string()},
        "elf": {"sha256": elf.sha256(), "bytes": elf.bytes()},
        "program_data": program_data_address(&ID).to_string(),
        "round_opened": {"hex": hex(&event_data), "fields": {
            "battle": event.battle.to_string(), "round": event.round, "kind": event.kind,
            "team": event.team, "outcomes": event.outcomes, "cause_seq": event.cause_seq,
            "open_ts": event.open_ts.to_string(), "window_end": event.window_end.to_string(),
            "open_half": event.open_half,
        }},
    });
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../clients/ts/tests/fixtures/battle-accounts.json");
    let text = serde_json::to_string_pretty(&vectors).unwrap() + "\n";
    if std::env::var("FP065_WRITE_TS_VECTORS").as_deref() == Ok("1") {
        std::fs::write(&path, &text).unwrap();
    } else {
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(
            committed, text,
            "TS vectors drift: rerun with FP065_WRITE_TS_VECTORS=1"
        );
    }
}
