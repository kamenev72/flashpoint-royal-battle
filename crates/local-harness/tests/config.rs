//! CP4 Config controls against an explicit in-process LiteSVM program.

use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction, instructions::config::ConfigError, state::Config, MarketError, ID,
};
use litesvm::{types::FailedTransactionMetadata, LiteSVM};
use local_harness::{build_legacy_transaction, send_legacy_transaction};
use solana_account::Account;
use solana_instruction::{AccountMeta, Instruction};
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const TOKEN: Pubkey = pubkey!("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const TOKEN_2022: Pubkey = pubkey!("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
const LOADER_V3: Pubkey = pubkey!("BPFLoaderUpgradeab1e11111111111111111111111");

fn market_elf() -> Vec<u8> {
    let path = PathBuf::from(std::env::var("SBF_OUT_DIR").expect("source scripts/env.sh"))
        .join("flashpoint_market.so");
    std::fs::read(path).expect("built local market ELF")
}

#[allow(clippy::result_large_err)]
fn send(
    svm: &mut LiteSVM,
    signers: &[&Keypair],
    ix: Instruction,
) -> Result<litesvm::types::TransactionMetadata, FailedTransactionMetadata> {
    let checked = build_legacy_transaction(svm, signers[0], &signers[1..], &[ix], 400_000, 0)
        .expect("config test transaction must fit the packet and be signed");
    send_legacy_transaction(svm, checked)
}

#[test]
fn config_send_rejects_oversize_before_vm() {
    let mut svm = LiteSVM::new();
    let payer = Keypair::new();
    svm.airdrop(&payer.pubkey(), 10_000_000_000).unwrap();
    let oversized = Instruction {
        program_id: ID,
        accounts: vec![],
        data: vec![0; 1_233],
    };
    let refusal =
        std::panic::catch_unwind(AssertUnwindSafe(|| send(&mut svm, &[&payer], oversized)))
            .expect_err("oversized config transaction must fail before LiteSVM");
    let message = refusal
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| refusal.downcast_ref::<&str>().copied())
        .expect("packet refusal panic text");
    assert!(message.contains("PacketTooLarge"), "{message}");
}

fn custom(err: &FailedTransactionMetadata, code: u32) {
    assert_eq!(
        err.err,
        TransactionError::InstructionError(2, InstructionError::Custom(code)),
        "exact error required: {err:?}"
    );
}

fn config_changed_subject_seq(meta: &litesvm::types::TransactionMetadata, subject: Pubkey) -> u64 {
    let instruction = meta
        .inner_instructions
        .iter()
        .flatten()
        .find(|inner| {
            inner
                .instruction
                .data
                .starts_with(anchor_lang::event::EVENT_IX_TAG_LE)
        })
        .expect("ConfigChanged self-CPI");
    let data = &instruction.instruction.data;
    assert!(data.len() >= 73, "short ConfigChanged event");
    assert_eq!(data[16], 1, "GlobalEnvelope schema version");
    assert_eq!(&data[17..49], subject.as_ref(), "ConfigChanged subject");
    u64::from_le_bytes(data[49..57].try_into().unwrap())
}

fn create_account_ix(payer: Pubkey, new_account: Pubkey, owner: Pubkey, space: u64) -> Instruction {
    let mut data = vec![0u8; 4];
    data.extend_from_slice(&3_000_000u64.to_le_bytes());
    data.extend_from_slice(&space.to_le_bytes());
    data.extend_from_slice(owner.as_ref());
    Instruction {
        program_id: SYSTEM,
        accounts: vec![
            AccountMeta::new(payer, true),
            AccountMeta::new(new_account, true),
        ],
        data,
    }
}

fn mint_ix(mint: Pubkey, authority: Pubkey, decimals: u8) -> Instruction {
    let mut data = vec![20, decimals]; // InitializeMint2
    data.extend_from_slice(authority.as_ref());
    data.push(0); // no freeze authority
    Instruction {
        program_id: TOKEN,
        accounts: vec![AccountMeta::new(mint, false)],
        data,
    }
}

fn token_account_ix(account: Pubkey, mint: Pubkey, owner: Pubkey) -> Instruction {
    let mut data = vec![18]; // InitializeAccount3
    data.extend_from_slice(owner.as_ref());
    Instruction {
        program_id: TOKEN,
        accounts: vec![
            AccountMeta::new(account, false),
            AccountMeta::new_readonly(mint, false),
        ],
        data,
    }
}

fn new_mint(svm: &mut LiteSVM, payer: &Keypair, decimals: u8) -> Pubkey {
    let mint = Keypair::new();
    send(
        svm,
        &[payer, &mint],
        create_account_ix(payer.pubkey(), mint.pubkey(), TOKEN, 82),
    )
    .unwrap();
    send(
        svm,
        &[payer],
        mint_ix(mint.pubkey(), payer.pubkey(), decimals),
    )
    .unwrap();
    mint.pubkey()
}

fn new_token_account(svm: &mut LiteSVM, payer: &Keypair, mint: Pubkey) -> Pubkey {
    let token = Keypair::new();
    send(
        svm,
        &[payer, &token],
        create_account_ix(payer.pubkey(), token.pubkey(), TOKEN, 165),
    )
    .unwrap();
    send(
        svm,
        &[payer],
        token_account_ix(token.pubkey(), mint, Pubkey::new_unique()),
    )
    .unwrap();
    token.pubkey()
}

fn program_data_address(program: Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[program.as_ref()], &LOADER_V3).0
}

fn set_upgrade_authority(svm: &mut LiteSVM, program: Pubkey, authority: Option<Pubkey>) -> Pubkey {
    let address = program_data_address(program);
    let mut account = svm.get_account(&address).expect("loader-v3 ProgramData");
    assert_eq!(&account.data[..4], &3u32.to_le_bytes());
    account.data[12] = u8::from(authority.is_some());
    if let Some(authority) = authority {
        account.data[13..45].copy_from_slice(authority.as_ref());
    }
    svm.set_account(address, account).unwrap();
    address
}

struct Fixture {
    svm: LiteSVM,
    payer: Keypair,
    upgrade: Keypair,
    admin: Keypair,
    creator: Keypair,
    resolver: Keypair,
    pauser: Keypair,
    mint: Pubkey,
    treasury: Pubkey,
    config: Pubkey,
    referral_vault: Pubkey,
    event_authority: Pubkey,
    program_data: Pubkey,
}

impl Fixture {
    fn new() -> Self {
        let mut svm = LiteSVM::new();
        svm.add_program(ID, &market_elf())
            .expect("load local market ELF");
        let payer = Keypair::new();
        let upgrade = Keypair::new();
        let admin = Keypair::new();
        let creator = Keypair::new();
        let resolver = Keypair::new();
        let pauser = Keypair::new();
        svm.airdrop(&payer.pubkey(), 10_000_000_000).unwrap();
        svm.airdrop(&upgrade.pubkey(), 1_000_000_000).unwrap();
        svm.airdrop(&admin.pubkey(), 1_000_000_000).unwrap();
        let mint = new_mint(&mut svm, &payer, 6);
        let treasury = new_token_account(&mut svm, &payer, mint);
        let program_data = set_upgrade_authority(&mut svm, ID, Some(upgrade.pubkey()));
        Self {
            svm,
            payer,
            upgrade,
            admin,
            creator,
            resolver,
            pauser,
            mint,
            treasury,
            config: Pubkey::find_program_address(&[b"config"], &ID).0,
            referral_vault: Pubkey::find_program_address(&[b"ref_vault"], &ID).0,
            event_authority: Pubkey::find_program_address(&[b"__event_authority"], &ID).0,
            program_data,
        }
    }

    fn init_ix(&self, program_data: Pubkey, mint: Pubkey, treasury: Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::InitConfig {
                config: self.config,
                referral_vault: self.referral_vault,
                payer: self.payer.pubkey(),
                upgrade_authority: self.upgrade.pubkey(),
                program_data,
                usdc_mint: mint,
                treasury_destination: treasury,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: self.event_authority,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::InitConfig {
                authorities: flashpoint_market::instructions::config::InitAuthorities {
                    admin: self.admin.pubkey(),
                    creator_authority: self.creator.pubkey(),
                    resolver_authority: self.resolver.pubkey(),
                    pauser_authority: self.pauser.pubkey(),
                },
            }
            .data(),
        }
    }

    fn init(&mut self) -> litesvm::types::TransactionMetadata {
        let ix = self.init_ix(self.program_data, self.mint, self.treasury);
        send(&mut self.svm, &[&self.payer, &self.upgrade], ix).expect("valid init_config")
    }

    fn config(&self) -> Config {
        let account = self.svm.get_account(&self.config).expect("Config account");
        assert_eq!(account.owner, ID);
        Config::try_deserialize(&mut account.data.as_slice()).unwrap()
    }

    fn assert_uninitialized(&self) {
        assert!(
            self.svm.get_account(&self.config).is_none(),
            "Config changed on failure"
        );
        assert!(
            self.svm.get_account(&self.referral_vault).is_none(),
            "ReferralVault changed on failure"
        );
    }

    fn set_ix(&self, admin: Pubkey, new_admin: Pubkey, treasury: Pubkey) -> Instruction {
        let mut metas = accounts::SetAuthorities {
            config: self.config,
            admin,
            new_admin,
            treasury_destination: treasury,
            token_program: TOKEN,
            event_authority: self.event_authority,
            program: ID,
        }
        .to_account_metas(None);
        if new_admin != admin {
            metas
                .iter_mut()
                .find(|meta| meta.pubkey == new_admin)
                .unwrap()
                .is_signer = true;
        }
        Instruction {
            program_id: ID,
            accounts: metas,
            data: instruction::SetAuthorities {
                args: flashpoint_market::instructions::config::SetAuthoritiesArgs {
                    admin: new_admin,
                    creator_authority: self.creator.pubkey(),
                    resolver_authority: self.resolver.pubkey(),
                    pauser_authority: self.pauser.pubkey(),
                },
            }
            .data(),
        }
    }
}

#[test]
fn config_init_rejects_foreign_program_data() {
    let mut f = Fixture::new();
    let foreign = Pubkey::new_unique();
    f.svm.add_program(foreign, &market_elf()).unwrap();
    let foreign_data = set_upgrade_authority(&mut f.svm, foreign, Some(f.upgrade.pubkey()));
    let ix = f.init_ix(foreign_data, f.mint, f.treasury);
    let failure = send(&mut f.svm, &[&f.payer, &f.upgrade], ix).unwrap_err();
    custom(&failure, 6000);
    f.assert_uninitialized();

    let fake = Pubkey::new_unique();
    f.svm
        .set_account(
            fake,
            Account {
                lamports: 1_000_000,
                data: vec![0; 45],
                owner: SYSTEM,
                executable: false,
                rent_epoch: 0,
            },
        )
        .unwrap();
    let ix = f.init_ix(fake, f.mint, f.treasury);
    let failure = send(&mut f.svm, &[&f.payer, &f.upgrade], ix).unwrap_err();
    custom(&failure, 3007);
    f.assert_uninitialized();

    f.init(); // true ProgramData positive control
    assert_eq!(f.config().seq, 1);
}

#[test]
fn config_init_rejects_non_upgrade_authority() {
    let mut f = Fixture::new();
    let wrong = Keypair::new();
    f.svm.airdrop(&wrong.pubkey(), 1_000_000_000).unwrap();
    let ix = f.init_ix(f.program_data, f.mint, f.treasury);
    let mut ix = ix;
    let upgrade_meta = ix
        .accounts
        .iter_mut()
        .find(|a| a.pubkey == f.upgrade.pubkey())
        .unwrap();
    upgrade_meta.pubkey = wrong.pubkey();
    let failure = send(&mut f.svm, &[&f.payer, &wrong], ix).unwrap_err();
    custom(&failure, 6001);
    f.assert_uninitialized();

    f.init(); // authorized signer positive control
    assert_eq!(f.config().seq, 1);
}

// inventory: positive
#[test]
fn error_codes_stable() {
    assert_eq!(u32::from(MarketError::ForeignProgramData), 6000);
    assert_eq!(u32::from(MarketError::WrongUpgradeAuthority), 6001);
    assert_eq!(u32::from(ConfigError::InvalidUsdcDecimals), 6100);
    assert_eq!(u32::from(ConfigError::InvalidTreasuryMint), 6101);
    assert_eq!(u32::from(ConfigError::TreasuryIsReferralVault), 6102);
    assert_eq!(u32::from(ConfigError::UnauthorizedAdmin), 6103);
    assert_eq!(u32::from(ConfigError::NewAdminMismatch), 6104);
    assert_eq!(u32::from(ConfigError::NewAdminSignatureRequired), 6105);
    assert_eq!(u32::from(ConfigError::SequenceOverflow), 6106);
}

#[test]
fn config_init_rejects_when_upgrade_authority_none() {
    let mut f = Fixture::new();
    set_upgrade_authority(&mut f.svm, ID, None);
    let ix = f.init_ix(f.program_data, f.mint, f.treasury);
    let failure = send(&mut f.svm, &[&f.payer, &f.upgrade], ix).unwrap_err();
    custom(&failure, 6001);
    f.assert_uninitialized();

    set_upgrade_authority(&mut f.svm, ID, Some(f.upgrade.pubkey()));
    f.svm.expire_blockhash(); // the earlier None attempt had identical instruction bytes
    f.init();
    assert_eq!(f.config().seq, 1);
}

#[test]
fn config_rejects_token2022_or_decimals_ne_6() {
    let mut f = Fixture::new();
    let seven = new_mint(&mut f.svm, &f.payer, 7);
    let treasury_seven = new_token_account(&mut f.svm, &f.payer, seven);
    let ix = f.init_ix(f.program_data, seven, treasury_seven);
    let failure = send(&mut f.svm, &[&f.payer, &f.upgrade], ix).unwrap_err();
    custom(&failure, 6100);
    f.assert_uninitialized();

    let fake2022 = Pubkey::new_unique();
    let mut account = f.svm.get_account(&f.mint).unwrap();
    account.owner = TOKEN_2022;
    f.svm.set_account(fake2022, account).unwrap();
    let ix = f.init_ix(f.program_data, fake2022, f.treasury);
    let failure = send(&mut f.svm, &[&f.payer, &f.upgrade], ix).unwrap_err();
    custom(&failure, 3007);
    f.assert_uninitialized();

    let fake_treasury_2022 = Pubkey::new_unique();
    let mut account = f.svm.get_account(&f.treasury).unwrap();
    account.owner = TOKEN_2022;
    f.svm.set_account(fake_treasury_2022, account).unwrap();
    let ix = f.init_ix(f.program_data, f.mint, fake_treasury_2022);
    let failure = send(&mut f.svm, &[&f.payer, &f.upgrade], ix).unwrap_err();
    custom(&failure, 3007);
    f.assert_uninitialized();

    f.init();
    let config = f.config();
    assert_eq!(config.usdc_mint, f.mint);
    assert_eq!(config.treasury_destination, f.treasury);
    assert_eq!(f.svm.get_account(&f.referral_vault).unwrap().owner, TOKEN);
}

#[test]
fn config_init_treasury_destination_wrong_mint_rejected() {
    let mut f = Fixture::new();
    let wrong_mint = new_mint(&mut f.svm, &f.payer, 6);
    let wrong_treasury = new_token_account(&mut f.svm, &f.payer, wrong_mint);
    let ix = f.init_ix(f.program_data, f.mint, wrong_treasury);
    let failure = send(&mut f.svm, &[&f.payer, &f.upgrade], ix).unwrap_err();
    custom(&failure, 6101);
    f.assert_uninitialized();

    f.init();
    assert_eq!(f.config().treasury_destination, f.treasury);
}

// inventory: positive
#[test]
fn config_init_emits_config_changed_seq1() {
    let mut f = Fixture::new();
    let meta = f.init();
    assert_eq!(f.config().seq, 1);
    assert_eq!(config_changed_subject_seq(&meta, f.config), 1);
}

#[test]
fn config_init_treasury_destination_is_referral_vault_rejected() {
    let mut f = Fixture::new();
    let ix = f.init_ix(f.program_data, f.mint, f.referral_vault);
    let failure = send(&mut f.svm, &[&f.payer, &f.upgrade], ix).unwrap_err();
    custom(&failure, 6102);
    f.assert_uninitialized();
    f.init();
    assert_eq!(f.config().seq, 1);
}

// inventory: positive
#[test]
fn config_init_prefunded_pdas_ok() {
    let mut f = Fixture::new();
    for (address, lamports) in [(f.config, 1), (f.referral_vault, 1_000_000_000)] {
        f.svm
            .set_account(
                address,
                Account {
                    lamports,
                    data: vec![],
                    owner: SYSTEM,
                    executable: false,
                    rent_epoch: 0,
                },
            )
            .unwrap();
    }
    f.init();
    assert_eq!(f.config().seq, 1);
    let vault = f.svm.get_account(&f.referral_vault).unwrap();
    assert_eq!(vault.owner, TOKEN);
    assert_eq!(vault.lamports, 1_000_000_000);
}

#[test]
fn config_set_authorities_rejects_unknown_version() {
    let mut f = Fixture::new();
    f.init();
    let ix = f.set_ix(f.admin.pubkey(), f.admin.pubkey(), f.treasury);
    send(&mut f.svm, &[&f.admin], ix).expect("v1 Config positive control");
    assert_eq!(f.config().seq, 2);

    let mut account = f.svm.get_account(&f.config).unwrap();
    account.data[8] = 2; // first byte after the account discriminator is Config.version
    f.svm.set_account(f.config, account).unwrap();
    f.svm.expire_blockhash();
    let ix = f.set_ix(f.admin.pubkey(), f.admin.pubkey(), f.treasury);
    let failure = send(&mut f.svm, &[&f.admin], ix).expect_err("unknown version must fail");
    custom(&failure, 6107);
    assert_eq!(f.config().version, 2);
    assert_eq!(f.config().seq, 2);
}

#[test]
fn config_reinit_rejected() {
    let mut f = Fixture::new();
    f.init(); // positive control for the first initialization
    let before = f.config().seq;
    f.svm.expire_blockhash(); // exercise program reinit, not LiteSVM AlreadyProcessed
    let ix = f.init_ix(f.program_data, f.mint, f.treasury);
    let failure = send(&mut f.svm, &[&f.payer, &f.upgrade], ix).expect_err("second init must fail");
    custom(&failure, 0); // System Program AccountAlreadyInUse during Anchor init
    assert_eq!(f.config().seq, before);
}

#[test]
fn set_authorities_requires_admin() {
    let mut f = Fixture::new();
    f.init();
    let before = f.config();
    let random = Keypair::new();
    for wrong in [&f.creator, &f.resolver, &f.pauser, &f.payer, &random] {
        f.svm.airdrop(&wrong.pubkey(), 1_000_000_000).unwrap();
        let ix = f.set_ix(wrong.pubkey(), wrong.pubkey(), f.treasury);
        let failure = send(&mut f.svm, &[wrong], ix).unwrap_err();
        custom(&failure, 6103);
        assert_eq!(f.config().seq, before.seq);
        assert_eq!(f.config().admin, before.admin);
    }

    let ix = f.set_ix(f.admin.pubkey(), f.admin.pubkey(), f.treasury);
    send(&mut f.svm, &[&f.admin], ix).expect("current admin positive control");
    assert_eq!(f.config().seq, before.seq + 1);
}

#[test]
fn set_admin_requires_new_admin_signature() {
    let mut f = Fixture::new();
    f.init();
    let before = f.config();
    let new_admin = Keypair::new();
    f.svm.airdrop(&new_admin.pubkey(), 1_000_000_000).unwrap();
    let mut ix = f.set_ix(f.admin.pubkey(), new_admin.pubkey(), f.treasury);
    ix.accounts
        .iter_mut()
        .find(|meta| meta.pubkey == new_admin.pubkey())
        .unwrap()
        .is_signer = false;
    let failure = send(&mut f.svm, &[&f.admin], ix).unwrap_err();
    custom(&failure, 6105);
    assert_eq!(f.config().seq, before.seq);

    let mut ix = f.set_ix(f.admin.pubkey(), new_admin.pubkey(), f.treasury);
    let new_admin_meta = ix
        .accounts
        .iter_mut()
        .find(|meta| meta.pubkey == new_admin.pubkey())
        .unwrap();
    new_admin_meta.pubkey = f.payer.pubkey();
    new_admin_meta.is_signer = false;
    let failure = send(&mut f.svm, &[&f.admin], ix).unwrap_err();
    custom(&failure, 6104);
    assert_eq!(f.config().seq, before.seq);

    let ix = f.set_ix(f.admin.pubkey(), new_admin.pubkey(), f.treasury);
    let meta = send(&mut f.svm, &[&f.admin, &new_admin], ix).expect("dual-signed rotation");
    let after = f.config();
    assert_eq!(after.admin, new_admin.pubkey());
    assert_eq!(after.seq, before.seq + 1);
    assert_eq!(after.usdc_mint, before.usdc_mint);
    assert_eq!(after.referral_vault, before.referral_vault);
    assert_eq!(config_changed_subject_seq(&meta, f.config), 2);
}

#[test]
fn rotated_authority_old_key_rejected() {
    let mut f = Fixture::new();
    f.init();
    let new_admin = Keypair::new();
    f.svm.airdrop(&new_admin.pubkey(), 1_000_000_000).unwrap();
    let ix = f.set_ix(f.admin.pubkey(), new_admin.pubkey(), f.treasury);
    send(&mut f.svm, &[&f.admin, &new_admin], ix).expect("dual-signed rotation");
    let after = f.config();
    assert_eq!(after.admin, new_admin.pubkey());
    let ix = f.set_ix(f.admin.pubkey(), f.admin.pubkey(), f.treasury);
    let failure = send(&mut f.svm, &[&f.admin], ix).unwrap_err();
    custom(&failure, 6103);
    assert_eq!(f.config().seq, after.seq);

    let ix = f.set_ix(new_admin.pubkey(), new_admin.pubkey(), f.treasury);
    send(&mut f.svm, &[&new_admin], ix).expect("new admin positive control");
    assert_eq!(f.config().seq, after.seq + 1);
}

#[test]
fn set_treasury_destination_wrong_mint_rejected() {
    let mut f = Fixture::new();
    f.init();
    let wrong_mint = new_mint(&mut f.svm, &f.payer, 6);
    let wrong_treasury = new_token_account(&mut f.svm, &f.payer, wrong_mint);
    let before = f.config();
    let ix = f.set_ix(f.admin.pubkey(), f.admin.pubkey(), wrong_treasury);
    let failure = send(&mut f.svm, &[&f.admin], ix).unwrap_err();
    custom(&failure, 6101);
    assert_eq!(f.config().seq, before.seq);
    assert_eq!(f.config().treasury_destination, before.treasury_destination);

    let fake_treasury_2022 = Pubkey::new_unique();
    let mut account = f.svm.get_account(&f.treasury).unwrap();
    account.owner = TOKEN_2022;
    f.svm.set_account(fake_treasury_2022, account).unwrap();
    let ix = f.set_ix(f.admin.pubkey(), f.admin.pubkey(), fake_treasury_2022);
    let failure = send(&mut f.svm, &[&f.admin], ix).unwrap_err();
    custom(&failure, 3007);
    assert_eq!(f.config().seq, before.seq);

    let ix = f.set_ix(f.admin.pubkey(), f.admin.pubkey(), f.treasury);
    send(&mut f.svm, &[&f.admin], ix).expect("valid treasury positive control");
    assert_eq!(f.config().seq, before.seq + 1);
}

#[test]
fn set_treasury_destination_is_referral_vault_rejected() {
    let mut f = Fixture::new();
    f.init();
    let before = f.config();
    let ix = f.set_ix(f.admin.pubkey(), f.admin.pubkey(), f.referral_vault);
    let failure = send(&mut f.svm, &[&f.admin], ix).unwrap_err();
    custom(&failure, 6102);
    assert_eq!(f.config().seq, before.seq);
    assert_eq!(f.config().treasury_destination, before.treasury_destination);

    let ix = f.set_ix(f.admin.pubkey(), f.admin.pubkey(), f.treasury);
    send(&mut f.svm, &[&f.admin], ix).expect("valid treasury positive control");
    assert_eq!(f.config().seq, before.seq + 1);
}

// inventory: positive
#[test]
fn set_authorities_cannot_change_mint_or_referral_vault() {
    let mut f = Fixture::new();
    f.init();
    let before = f.config();
    let new_creator = Pubkey::new_unique();
    let new_resolver = Pubkey::new_unique();
    let new_pauser = Pubkey::new_unique();
    let mut ix = f.set_ix(f.admin.pubkey(), f.admin.pubkey(), f.treasury);
    ix.data = instruction::SetAuthorities {
        args: flashpoint_market::instructions::config::SetAuthoritiesArgs {
            admin: f.admin.pubkey(),
            creator_authority: new_creator,
            resolver_authority: new_resolver,
            pauser_authority: new_pauser,
        },
    }
    .data();
    send(&mut f.svm, &[&f.admin], ix).expect("same-admin role rotation");
    let after = f.config();
    assert_eq!(after.admin, before.admin);
    assert_eq!(after.creator_authority, new_creator);
    assert_eq!(after.resolver_authority, new_resolver);
    assert_eq!(after.pauser_authority, new_pauser);
    assert_eq!(after.usdc_mint, before.usdc_mint);
    assert_eq!(after.referral_vault, before.referral_vault);
    assert_eq!(
        after.kora_payment_destination,
        before.kora_payment_destination
    );
    assert_eq!(after.max_network_fee_micro, before.max_network_fee_micro);
    assert_eq!(after._reserved, before._reserved);
    assert_eq!(after.seq, before.seq + 1);
}
