//! CP6 LiteSVM transaction-shape measurements. The JSON is diagnostic input
//! for choosing limits, never a substitute for the fourth invalidation test.

use anchor_lang::{
    prelude::Clock, AccountDeserialize, AccountSerialize, InstructionData, Space, ToAccountMetas,
};
use flashpoint_market::{
    accounts,
    bonus::{self, BuyRecord, Frozen, MarketBonus},
    instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, Config, Market, Position},
    ID,
};
use litesvm::{types::TransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction, build_measured_legacy_transaction, cu,
    program_fixture::{load_market, program_data_address, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{
        create_classic_token_accounts_with, transfer_checked_ix, ClassicTokenKeys, TOKEN,
    },
    RoleKeys,
};
use proptest::prelude::*;
use proptest::test_runner::FileFailurePersistence;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use solana_account::Account;
use solana_compute_budget_interface::ComputeBudgetInstruction;
use solana_instruction::Instruction;
use solana_keypair::Keypair;
use solana_message::Message;
use solana_packet::PACKET_DATA_SIZE;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction::Transaction;
use std::{fs, path::PathBuf, process::Command};

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const PROBE_LIMIT: u32 = 1_400_000;
const FORCED_ID: &str = "reachable/alpha2/high-reserve/fresh-outcome/L24";
const FORCED_K8_ID: &str = "reachable/alpha2/k8/high-reserve/fresh-outcome-7/L24";
const FORCED_BOOTSTRAP_GROSS: u64 = 5_102_040_816_326_530_613;
const FORCED_TARGET_GROSS: u64 = 6_288_737_447_276_980_183;
/// Unix time a rule-1 profile enables the bonus at; its buys come later.
const RULE1_START: i64 = 1_800_000_000;
/// Small winning buys against large losing ones: every winning record is a
/// profitable buy, the costliest record kind of a batch and a claim.
const RULE1_WIN_GROSS: u64 = 10_000;
const RULE1_LOSE_GROSS: u64 = 3_000_000;
/// Winning gross, losing gross and buyer funds of the rule-1 batch and claim
/// profiles: a small market, and a whale market whose claim floors take the
/// wide division path (`s_winner` above one share, `R * shares` above 2^128).
/// Compute units depend on the keys: open_position, open_accrual and buy derive the position,
/// referral-accrual and referrer-ledger PDAs from the buyer's and referrer's keys with an
/// on-chain bump search (`seeds = [...], bump`), one extra try (about 1.5k CU) per failed bump,
/// repeated in each instruction. Random keys made the forced composite first buys range over
/// tens of thousands of CU, so a run could fall under the 25% headroom rule. The profile
/// therefore uses fixed keys. Seed 29 gave the highest CU of the forced composite first buys
/// (and of the split and repeat-with-referrer buys) in a sample of `SPREAD_SEEDS` = 32 seeds
/// (`cu_seed_spread`, 2026-11-17): the limits are checked against the worst sampled keys, not a
/// lucky draw.
const PROFILE_SEED: u32 = 29;
/// Seeds sampled by `cu_seed_spread`.
const SPREAD_SEEDS: u32 = 32;

thread_local! {
    /// Seed of the `Profile` keys; `cu_seed_spread` varies it on its own test thread.
    static SEED: std::cell::Cell<u32> = const { std::cell::Cell::new(PROFILE_SEED) };
}

/// A fixed keypair per (seed, role), so every run derives the same PDA bumps.
fn seeded_key(seed: u32, role: u8) -> Keypair {
    let mut seed_bytes = [0u8; 32];
    seed_bytes[..4].copy_from_slice(&seed.to_le_bytes());
    seed_bytes[4] = role;
    seed_bytes[5..10].copy_from_slice(b"FPCU1");
    Keypair::new_from_array(seed_bytes)
}

/// Roles and buyer of one seed (the mint and token accounts take roles 7-9).
fn seeded_roles(seed: u32) -> (RoleKeys, Keypair) {
    let roles = RoleKeys {
        admin: seeded_key(seed, 0),
        creator: seeded_key(seed, 1),
        resolver: seeded_key(seed, 2),
        pauser: seeded_key(seed, 3),
        payer: seeded_key(seed, 4),
        random: seeded_key(seed, 5),
    };
    (roles, seeded_key(seed, 6))
}

const RULE1_SCALES: [(u64, u64, u64); 2] = [
    (RULE1_WIN_GROSS, RULE1_LOSE_GROSS, 20_000_000),
    (
        1_000_000_000_000,
        1_000_000_000_000_000,
        4_000_000_000_000_000,
    ),
];

#[derive(Clone, Copy)]
enum Role {
    Payer,
    Admin,
    Creator,
    Pauser,
    Resolver,
    Buyer,
    Loser,
}

#[derive(Clone)]
struct Row {
    shape: &'static str,
    cu: u64,
    requested_limit: u32,
    bytes: usize,
}

impl Row {
    fn as_json(&self) -> Value {
        json!({
            "shape": self.shape,
            "cu": self.cu,
            "requested_limit": self.requested_limit,
            "bytes": self.bytes,
        })
    }
}

struct BatchCapacity {
    bytes: usize,
    byte_capacity_markets: usize,
    trace: usize,
    locks: usize,
    selected: usize,
}

struct Profile {
    svm: LiteSVM,
    roles: RoleKeys,
    buyer: Keypair,
    mint: Pubkey,
    source: Pubkey,
    treasury: Pubkey,
    config: Pubkey,
    referral_vault: Pubkey,
    program_data: Pubkey,
    market: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
    position: Pubkey,
    loser_position: Pubkey,
    accrual: Pubkey,
    ledger: Pubkey,
    args: CreateMarketArgs,
    next_intent: u8,
    nonce: u64,
    created: bool,
    late_bonus: bool,
    records: Vec<(Pubkey, BuyRecord)>,
    rows: Vec<Row>,
    market_elf_sha256: String,
    token_elf_sha256: String,
    token_elf_source: &'static str,
    features_sha256: String,
    active_features: usize,
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl Profile {
    fn new(k: u8) -> Self {
        Self::with_balance(k, 10_000_000)
    }

    fn with_balance(k: u8, initial_balance: u64) -> Self {
        let (mut svm, market_elf) = load_market();
        let seed = SEED.with(|seed| seed.get());
        let (roles, buyer) = seeded_roles(seed);
        for key in [
            roles.payer.pubkey(),
            roles.admin.pubkey(),
            roles.creator.pubkey(),
            roles.pauser.pubkey(),
            roles.resolver.pubkey(),
            roles.random.pubkey(),
            buyer.pubkey(),
        ] {
            svm.airdrop(&key, 10_000_000_000)
                .expect("local test funding");
        }
        let token = create_classic_token_accounts_with(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &buyer,
            Some(&roles.payer.pubkey()),
            &roles.random.pubkey(),
            initial_balance,
            ClassicTokenKeys {
                mint: seeded_key(seed, 7),
                source: seeded_key(seed, 8),
                destination: seeded_key(seed, 9),
            },
        );
        let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
        let config = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID).0;
        let referral_vault = Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID).0;
        let args = CreateMarketArgs {
            source_id: 1,
            fixture_id: 77,
            template_id: 2,
            template_version: 1,
            question_key: [3; 32],
            birth_ref: [4; 32],
            terms_hash: [5; 32],
            k,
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
        let market = Pubkey::find_program_address(&[state::seeds::MARKET, &id], &ID).0;
        let active_slot = Pubkey::find_program_address(
            &[
                state::seeds::ACTIVE_SLOT,
                &[args.source_id],
                &args.fixture_id.to_le_bytes(),
                &args.template_id.to_le_bytes(),
                &args.question_key,
            ],
            &ID,
        )
        .0;
        let vault = Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID).0;
        let position = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                buyer.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
        let loser_position = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                roles.random.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
        let accrual = Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                market.as_ref(),
                roles.admin.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
        let ledger = Pubkey::find_program_address(
            &[state::seeds::REFERRER_LEDGER, roles.admin.pubkey().as_ref()],
            &ID,
        )
        .0;
        let token_account = svm
            .get_account(&TOKEN)
            .expect("loaded classic token program");
        let (token_elf_sha256, token_elf_source) = if token_account.data.starts_with(b"\x7fELF") {
            (sha256(&token_account.data), "program account ELF")
        } else {
            let program_data = svm
                .get_account(&program_data_address(&TOKEN))
                .expect("upgradeable token ProgramData");
            assert!(
                program_data.data.len() > 45,
                "token ProgramData includes ELF"
            );
            assert!(program_data.data[45..].starts_with(b"\x7fELF"));
            (sha256(&program_data.data[45..]), "ProgramData ELF")
        };
        // LiteSVM::new() installs this public mainnet snapshot; the instance
        // getter is compiled only with LiteSVM's internal-test feature.
        let mut features = LiteSVM::mainnet_feature_set()
            .active()
            .keys()
            .map(ToString::to_string)
            .collect::<Vec<_>>();
        features.sort();
        let active_features = features.len();
        let features_sha256 = sha256(features.join("\n").as_bytes());
        let mut profile = Self {
            svm,
            roles,
            buyer,
            mint: token.mint,
            source: token.source,
            treasury: token.destination,
            config,
            referral_vault,
            program_data,
            market,
            active_slot,
            vault,
            position,
            loser_position,
            accrual,
            ledger,
            args,
            next_intent: 1,
            nonce: 0,
            created: false,
            late_bonus: false,
            records: Vec::new(),
            rows: Vec::new(),
            market_elf_sha256: sha256(&market_elf),
            token_elf_sha256,
            token_elf_source,
            features_sha256,
            active_features,
        };
        let init = profile.init_config_ix();
        profile.send_unmeasured(&[Role::Admin], &[init]);
        let fund_loser = transfer_checked_ix(
            &profile.source,
            &profile.mint,
            &profile.treasury,
            &profile.buyer.pubkey(),
            500_000,
            6,
        );
        profile.send_unmeasured(&[Role::Buyer], &[fund_loser]);
        profile
    }

    fn signer(&self, role: Role) -> &Keypair {
        match role {
            Role::Payer => &self.roles.payer,
            Role::Admin => &self.roles.admin,
            Role::Creator => &self.roles.creator,
            Role::Pauser => &self.roles.pauser,
            Role::Resolver => &self.roles.resolver,
            Role::Buyer => &self.buyer,
            Role::Loser => &self.roles.random,
        }
    }

    fn send_unmeasured(&mut self, roles: &[Role], instructions: &[Instruction]) {
        self.measure("setup", roles, instructions);
        self.rows.pop();
    }

    fn measure(&mut self, shape: &'static str, roles: &[Role], instructions: &[Instruction]) {
        self.measure_paid(shape, Role::Payer, roles, instructions);
    }

    /// `measure` with `payer` as the fee payer: rule-1 crankers and claimants pay
    /// for their own packets, which keeps 27 and 21 records inside 1232 bytes.
    fn measure_paid(
        &mut self,
        shape: &'static str,
        payer: Role,
        roles: &[Role],
        instructions: &[Instruction],
    ) {
        self.nonce += 1;
        let requested_limit = if shape == "setup" {
            PROBE_LIMIT
        } else {
            cu::requested_limit(shape).unwrap_or_else(|| panic!("unmeasured CU shape {shape}"))
        };
        let signers = roles
            .iter()
            .map(|role| match role {
                Role::Payer => &self.roles.payer,
                Role::Admin => &self.roles.admin,
                Role::Creator => &self.roles.creator,
                Role::Pauser => &self.roles.pauser,
                Role::Resolver => &self.roles.resolver,
                Role::Buyer => &self.buyer,
                Role::Loser => &self.roles.random,
            })
            .collect::<Vec<_>>();
        let fee_payer = self.signer(payer);
        let checked = if shape == "setup" {
            build_legacy_transaction(
                &self.svm,
                fee_payer,
                &signers,
                instructions,
                requested_limit,
                self.nonce,
            )
        } else {
            build_measured_legacy_transaction(
                &self.svm,
                fee_payer,
                &signers,
                instructions,
                shape,
                self.nonce,
            )
        }
        .unwrap_or_else(|error| panic!("{shape} legacy packet: {error:?}"));
        let bytes = checked.packet_bytes().len();
        let result: TransactionMetadata = send_legacy_transaction(&mut self.svm, checked)
            .unwrap_or_else(|error| panic!("{shape} local SBF execution: {error:?}"));
        assert!(result.compute_units_consumed <= u64::from(requested_limit));
        self.rows.push(Row {
            shape,
            cu: result.compute_units_consumed,
            requested_limit,
            bytes,
        });
    }

    fn row(&self, shape: &str) -> &Row {
        self.rows
            .iter()
            .find(|row| row.shape == shape)
            .unwrap_or_else(|| panic!("missing measured shape {shape}"))
    }

    fn market_state(&self) -> Market {
        let account = self.svm.get_account(&self.market).expect("Market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("Market state")
    }

    fn init_config_ix(&self) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::InitConfig {
                config: self.config,
                referral_vault: self.referral_vault,
                payer: self.roles.payer.pubkey(),
                upgrade_authority: self.roles.admin.pubkey(),
                program_data: self.program_data,
                usdc_mint: self.mint,
                treasury_destination: self.treasury,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::InitConfig {
                authorities: InitAuthorities {
                    admin: self.roles.admin.pubkey(),
                    creator_authority: self.roles.creator.pubkey(),
                    resolver_authority: self.roles.resolver.pubkey(),
                    pauser_authority: self.roles.pauser.pubkey(),
                },
            }
            .data(),
        }
    }

    fn create_ix(&self) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::CreateMarket {
                config: self.config,
                creator: self.roles.creator.pubkey(),
                payer: self.roles.payer.pubkey(),
                usdc_mint: self.mint,
                market: self.market,
                active_slot: self.active_slot,
                vault: self.vault,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket {
                args: self.args.clone(),
            }
            .data(),
        }
    }

    fn ensure_created(&mut self) {
        if !self.created {
            let ix = self.create_ix();
            self.measure("create_market", &[Role::Creator], &[ix]);
            self.created = true;
            if self.late_bonus {
                // Enable runs only on a paused market; the resume opens it again.
                let pause = self.pause_ix(self.market);
                self.send_unmeasured(&[Role::Pauser], &[pause]);
                let ix = self.enable_ix();
                self.measure("enable_late_bonus", &[Role::Creator], &[ix]);
                let resume = self.resume_ix();
                self.send_unmeasured(&[Role::Pauser], &[resume]);
            }
        }
    }

    fn open_position_ix(&self) -> Instruction {
        self.open_position_ix_for(self.buyer.pubkey(), self.position)
    }

    fn open_position_ix_for(&self, authority: Pubkey, position: Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: self.roles.payer.pubkey(),
                market: self.market,
                authority,
                position,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        }
    }

    fn open_accrual_ix(&self) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: self.roles.payer.pubkey(),
                market: self.market,
                referrer: self.roles.admin.pubkey(),
                referral_accrual: self.accrual,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        }
    }

    fn open_ledger_ix(&self) -> Instruction {
        market_client::open_referrer_ledger(accounts::OpenReferrerLedger {
            payer: self.roles.payer.pubkey(),
            referrer: self.roles.admin.pubkey(),
            referrer_ledger: self.ledger,
            system_program: SYSTEM,
        })
    }

    fn sweep_ix(&self) -> Instruction {
        market_client::sweep_referral(accounts::SweepReferral {
            config: self.config,
            market: self.market,
            referrer: self.roles.admin.pubkey(),
            referral_accrual: self.accrual,
            referrer_ledger: self.ledger,
            vault: self.vault,
            referral_vault: self.referral_vault,
            usdc_mint: self.mint,
            token_program: TOKEN,
            event_authority: event_authority(),
            program: ID,
        })
    }

    fn claim_ix(&self, amount: u64) -> Instruction {
        market_client::claim_referral(
            accounts::ClaimReferral {
                config: self.config,
                referrer_ledger: self.ledger,
                referrer: self.roles.admin.pubkey(),
                referral_vault: self.referral_vault,
                recipient: self.treasury,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            },
            amount,
        )
    }

    fn referral_rows() -> Vec<Row> {
        let mut profile = Self::with_balance(2, 3_000_000_000);
        profile.ensure_created();
        let open_ledger = profile.open_ledger_ix();
        profile.measure("open_referrer_ledger", &[Role::Payer], &[open_ledger]);
        let open_position = profile.open_position_ix();
        let open_accrual = profile.open_accrual_ix();
        profile.send_unmeasured(&[Role::Payer], &[open_position, open_accrual]);
        let buy = profile.buy_ix(2_400_000_000, true, profile.next_intent);
        profile.next_intent += 1;
        profile.send_unmeasured(&[Role::Buyer], &[buy]);
        let pause = profile.pause_ix(profile.market);
        profile.send_unmeasured(&[Role::Pauser], &[pause]);
        let resolve = profile.resolve_ix(0, profile.market_state().lifecycle_seq);
        profile.send_unmeasured(&[Role::Resolver], &[resolve]);
        let sweep = profile.sweep_ix();
        profile.measure("sweep_referral", &[Role::Payer], &[sweep]);
        let claim = profile.claim_ix(10_000_000);
        profile.measure("claim_referral", &[Role::Admin], &[claim]);
        profile
            .rows
            .into_iter()
            .filter(|row| row.shape != "create_market")
            .collect()
    }

    fn buy_ix(&self, gross: u64, referrer: bool, intent: u8) -> Instruction {
        self.buy_ix_for(
            self.buyer.pubkey(),
            self.source,
            self.position,
            0,
            gross,
            referrer,
            intent,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn buy_ix_for(
        &self,
        authority: Pubkey,
        source: Pubkey,
        position: Pubkey,
        outcome: u8,
        gross: u64,
        referrer: bool,
        intent: u8,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: self.market,
                position,
                buyer: authority,
                buyer_token: source,
                vault: self.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: referrer.then_some(self.accrual),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome,
                gross,
                min_shares: 1,
                expected_epoch: if self.created {
                    self.market_state().epoch
                } else {
                    0
                },
                client_intent_id: [intent; 16],
                referrer: referrer.then_some(self.roles.admin.pubkey()),
            }
            .data(),
        }
    }

    fn pause_ix(&self, market: Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        }
    }

    fn resume_ix(&self) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Resume {
                config: self.config,
                market: self.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resume {
                expected_lifecycle_seq: self.market_state().lifecycle_seq,
            }
            .data(),
        }
    }

    fn extend_ix(&self, deadline: u64) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::ExtendAdmission {
                config: self.config,
                market: self.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::ExtendAdmission {
                new_deadline_slot: deadline,
            }
            .data(),
        }
    }

    fn resolve_ix(&self, winner: u8, expected_seq: u64) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Resolve {
                config: self.config,
                market: self.market,
                active_slot: self.active_slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resolve {
                expected_lifecycle_seq: expected_seq,
                outcome: winner,
                resolution_ref: [7; 32],
            }
            .data(),
        }
    }

    fn void_ix(&self, expected_seq: u64) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Void {
                config: self.config,
                market: self.market,
                active_slot: self.active_slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Void {
                expected_lifecycle_seq: expected_seq,
                reason: state::void_reason::FALSE_PREMISE,
                resolution_ref: [8; 32],
            }
            .data(),
        }
    }

    fn settle_ix(&self) -> Instruction {
        self.settle_ix_for(self.buyer.pubkey(), self.position, self.source)
    }

    fn settle_ix_for(
        &self,
        authority: Pubkey,
        position: Pubkey,
        destination: Pubkey,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: self.market,
                position,
                authority,
                vault: self.vault,
                destination,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SettlePosition {}.data(),
        }
    }

    fn treasury_ix(&self) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::WithdrawTreasury {
                config: self.config,
                market: self.market,
                admin: self.roles.admin.pubkey(),
                vault: self.vault,
                destination: self.treasury,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::WithdrawTreasury { amount: 1 }.data(),
        }
    }

    fn measure_first_buy_composite(&mut self) {
        self.ensure_created();
        let instructions = [
            self.open_position_ix(),
            self.open_accrual_ix(),
            self.buy_ix(400_001, true, self.next_intent),
        ];
        self.next_intent += 1;
        self.measure(
            "first_buy_composite_referrer",
            &[Role::Buyer],
            &instructions,
        );
    }

    /// The forced worst buys on a rule-0 market, then the same buys on a rule-1
    /// market, which must fit today's buy limits with the same headroom.
    fn forced_worst_rows() -> Vec<Row> {
        let mut rows = Self::forced_worst_rows_for(false);
        rows.extend(Self::forced_worst_rows_for(true));
        rows
    }

    fn forced_worst_rows_for(late_bonus: bool) -> Vec<Row> {
        let cases = [
            (
                "forced_worst_first_buy_composite_referrer",
                "rule1_forced_worst_first_buy_composite_referrer",
                false,
                false,
                true,
                2,
            ),
            (
                "forced_worst_repeat_buy_referrer",
                "rule1_forced_worst_repeat_buy_referrer",
                true,
                true,
                true,
                2,
            ),
            (
                "forced_worst_repeat_buy_no_referrer",
                "rule1_forced_worst_repeat_buy_no_referrer",
                true,
                false,
                false,
                2,
            ),
            (
                "forced_worst_first_buy_split_buy",
                "rule1_forced_worst_first_buy_split_buy",
                true,
                true,
                true,
                2,
            ),
            (
                "forced_k8_first_buy_composite_referrer",
                "rule1_forced_k8_first_buy_composite_referrer",
                false,
                false,
                true,
                8,
            ),
        ];
        let mut rows = Vec::new();
        for (rule0_shape, rule1_shape, preopen_position, preopen_accrual, with_referrer, k) in cases
        {
            let shape = if late_bonus { rule1_shape } else { rule0_shape };
            // A prior real Buy by the other wallet reaches this reserve; the
            // measured fresh-outcome Buy then crosses the cap at L=24.
            let mut forced = if late_bonus {
                Profile::rule1(k, 12_000_000_000_000_000_000)
            } else {
                Profile::with_balance(k, 12_000_000_000_000_000_000)
            };
            let seed_outcome = if k == 8 { 0 } else { 1 };
            let target_outcome = if k == 8 { 7 } else { 0 };
            forced.ensure_created();
            // Rule 1: both buys add an open segment to their record's time.
            forced.advance_rule1_clock(60);
            let seed_funding = transfer_checked_ix(
                &forced.source,
                &forced.mint,
                &forced.treasury,
                &forced.buyer.pubkey(),
                FORCED_BOOTSTRAP_GROSS - 500_000,
                6,
            );
            forced.send_unmeasured(&[Role::Buyer], &[seed_funding]);
            let open_seed =
                forced.open_position_ix_for(forced.roles.random.pubkey(), forced.loser_position);
            forced.send_unmeasured(&[Role::Payer], &[open_seed]);
            let seed_buy = forced.buy_ix_for(
                forced.roles.random.pubkey(),
                forced.treasury,
                forced.loser_position,
                seed_outcome,
                FORCED_BOOTSTRAP_GROSS,
                false,
                forced.next_intent,
            );
            forced.next_intent += 1;
            forced.send_unmeasured(&[Role::Loser], &[seed_buy]);
            let seeded = forced.market_state();
            assert_eq!(seeded.reserve_r, 5_000_000_000_000_000_000);
            assert_eq!(seeded.total_gross, FORCED_BOOTSTRAP_GROSS);
            assert_eq!(seeded.k, k);
            assert_eq!(seeded.outcomes[usize::from(target_outcome)].r, 0);
            assert_eq!(seeded.outcomes[usize::from(target_outcome)].s, 0);
            assert_eq!(
                seeded.outcomes[usize::from(target_outcome)].p,
                curve_math::Q / 2
            );
            let (fee, net) = curve_math::fee_ceil(FORCED_TARGET_GROSS);
            assert_eq!(fee, 125_774_748_945_539_604);
            let input = curve_math::QuoteInput {
                total_micro: seeded.reserve_r,
                own_micro: seeded.outcomes[usize::from(target_outcome)].r,
                supply_q64: seeded.outcomes[usize::from(target_outcome)].s,
                price_q64: seeded.outcomes[usize::from(target_outcome)].p,
                net_micro: net,
                alpha_q64: seeded.alpha_q64,
            };
            let (quote, iterations) = curve_math::quote_with_iterations(input).unwrap();
            assert_eq!(iterations, 24, "forced scenario must exercise allowed L");
            assert_eq!(quote.branch, 3);

            let mut instructions = Vec::new();
            let mut opens = Vec::new();
            if preopen_position {
                opens.push(forced.open_position_ix());
            } else {
                instructions.push(forced.open_position_ix());
            }
            if with_referrer {
                if preopen_accrual {
                    opens.push(forced.open_accrual_ix());
                } else {
                    instructions.push(forced.open_accrual_ix());
                }
            }
            if !opens.is_empty() {
                forced.send_unmeasured(&[Role::Payer], &opens);
            }
            forced.advance_rule1_clock(120);
            instructions.push(forced.buy_ix_for(
                forced.buyer.pubkey(),
                forced.source,
                forced.position,
                target_outcome,
                FORCED_TARGET_GROSS,
                with_referrer,
                forced.next_intent,
            ));
            forced.measure(shape, &[Role::Buyer], &instructions);
            let row = forced.row(shape).clone();
            let bought = forced.market_state();
            assert_eq!(
                bought.outcomes[usize::from(target_outcome)].s,
                quote.quantity_q64
            );
            assert_eq!(
                bought.outcomes[usize::from(target_outcome)].p,
                quote.price_q64
            );
            assert_eq!(bought.reserve_r, seeded.reserve_r + net);
            assert!(row.cu < u64::from(PROBE_LIMIT), "fourth invalidates_if");
            if late_bonus {
                let fields = forced.bonus_state();
                assert_eq!(
                    fields.open_secs, 0,
                    "an open market's segment is not closed yet"
                );
                assert_ne!(
                    fields.buy_chain,
                    bonus::EMPTY_CHAIN,
                    "rule-1 buys chain records"
                );
            }
            rows.push(row);
        }
        rows
    }

    fn measure_split_first_buy(&mut self) {
        self.ensure_created();
        let opens = [self.open_position_ix(), self.open_accrual_ix()];
        self.measure("first_buy_split_open", &[Role::Payer], &opens);
        // A retry after an unknown send outcome must leave both open accounts
        // usable by the second transaction.
        self.send_unmeasured(&[Role::Payer], &opens);
        let buy = self.buy_ix(400_001, true, self.next_intent);
        self.next_intent += 1;
        self.measure("first_buy_split_buy", &[Role::Buyer], &[buy]);
    }

    /// A profile whose market switches to rule 1 right after it is created.
    fn rule1(k: u8, initial_balance: u64) -> Self {
        let mut profile = Self::with_balance(k, initial_balance);
        profile.late_bonus = true;
        profile.set_time(RULE1_START);
        profile
    }

    fn set_time(&mut self, unix_timestamp: i64) {
        let mut clock = self.svm.get_sysvar::<Clock>();
        clock.unix_timestamp = unix_timestamp;
        self.svm.set_sysvar(&clock);
    }

    /// Moves a rule-1 profile's clock `seconds` past the enable time; a no-op
    /// on rule 0.
    fn advance_rule1_clock(&mut self, seconds: i64) {
        if self.late_bonus {
            self.set_time(RULE1_START + seconds);
        }
    }

    fn bonus_state(&self) -> MarketBonus {
        MarketBonus::decode(&self.market_state()._reserved).expect("rule-1 market layout")
    }

    fn position_state(&self, position: Pubkey) -> Position {
        let account = self.svm.get_account(&position).expect("Position exists");
        Position::try_deserialize(&mut account.data.as_slice()).expect("Position state")
    }

    fn wallet(&self, role: Role) -> (Pubkey, Pubkey, Pubkey) {
        match role {
            Role::Buyer => (self.buyer.pubkey(), self.source, self.position),
            Role::Loser => (
                self.roles.random.pubkey(),
                self.treasury,
                self.loser_position,
            ),
            _ => panic!("only the buyer and the loser hold positions"),
        }
    }

    /// Moves `amount` of the buyer's tokens to the losing wallet.
    fn fund_loser(&mut self, amount: u64) {
        let ix = transfer_checked_ix(
            &self.source,
            &self.mint,
            &self.treasury,
            &self.buyer.pubkey(),
            amount,
            6,
        );
        self.send_unmeasured(&[Role::Buyer], &[ix]);
    }

    /// Creates the market and opens both positions.
    fn open_rule1_market(&mut self) {
        self.ensure_created();
        let opens = [
            self.open_position_ix(),
            self.open_position_ix_for(self.roles.random.pubkey(), self.loser_position),
        ];
        self.send_unmeasured(&[Role::Payer], &opens);
    }

    /// One unmeasured rule-1 buy at `at`, keeping the record the program chains.
    fn recorded_buy(&mut self, wallet: Role, outcome: u8, gross: u64, at: i64) {
        let (authority, source, position) = self.wallet(wallet);
        self.set_time(at);
        let before = self.bonus_state();
        let shares_before = self.position_state(position).shares[usize::from(outcome)];
        let ix = self.buy_ix_for(
            authority,
            source,
            position,
            outcome,
            gross,
            false,
            self.next_intent,
        );
        self.next_intent += 1;
        self.send_unmeasured(&[wallet], &[ix]);
        let record = BuyRecord {
            outcome,
            since: bonus::open_secs_at(before.open_secs, before.last_resume_ts, at)
                .expect("open seconds"),
            shares: self.position_state(position).shares[usize::from(outcome)] - shares_before,
            gross,
        };
        self.records.push((authority, record));
        let chain = self
            .records
            .iter()
            .fold(bonus::EMPTY_CHAIN, |chain, (_, record)| {
                bonus::chain_step(&chain, record)
            });
        assert_eq!(
            self.bonus_state().buy_chain,
            chain,
            "market chain of the records"
        );
    }

    fn market_records(&self) -> Vec<BuyRecord> {
        self.records.iter().map(|(_, record)| *record).collect()
    }

    fn records_of(&self, authority: Pubkey) -> Vec<BuyRecord> {
        self.records
            .iter()
            .filter(|(owner, _)| *owner == authority)
            .map(|(_, record)| *record)
            .collect()
    }

    /// Pauses at `at` and resolves for outcome 0.
    fn pause_and_resolve(&mut self, at: i64) {
        self.set_time(at);
        let pause = self.pause_ix(self.market);
        self.send_unmeasured(&[Role::Pauser], &[pause]);
        let resolve = self.resolve_ix(0, self.market_state().lifecycle_seq);
        self.send_unmeasured(&[Role::Resolver], &[resolve]);
        assert_eq!(self.market_state().status, state::status::RESOLVED);
    }

    fn frozen(&self) -> Frozen {
        let market = self.market_state();
        Frozen {
            winning_outcome: market.winning_outcome,
            r_final: market.r_final,
            s_winner: market.s_winner,
            answer_since: self.bonus_state().open_secs,
        }
    }

    /// Every winning record is a profitable buy inside the hold.
    fn assert_costliest_records(&self) {
        let frozen = self.frozen();
        for record in self.market_records() {
            if record.outcome != frozen.winning_outcome {
                continue;
            }
            let base = curve_math::claim_floor(frozen.r_final, record.shares, frozen.s_winner)
                .expect("claim floor");
            assert!(base > record.gross, "winning record must be profitable");
            assert!(
                u64::from(record.since) + u64::from(bonus::HOLD_SECS)
                    < u64::from(frozen.answer_since),
                "winning record must be inside the hold"
            );
        }
    }

    fn pass_address(&self) -> Pubkey {
        Pubkey::find_program_address(
            &[
                state::seeds::BONUS_PASS,
                self.market.as_ref(),
                self.roles.payer.pubkey().as_ref(),
            ],
            &ID,
        )
        .0
    }

    fn cursor_address(&self) -> Pubkey {
        Pubkey::find_program_address(&[state::seeds::CLAIM_CURSOR, self.position.as_ref()], &ID).0
    }

    fn enable_ix(&self) -> Instruction {
        market_client::enable_late_bonus(accounts::EnableLateBonus {
            config: self.config,
            market: self.market,
            creator: self.roles.creator.pubkey(),
            event_authority: event_authority(),
            program: ID,
        })
    }

    /// A batch of the payer's pass.
    fn batch_ix(&self, lam: u128, expected_count: u64, records: &[BuyRecord]) -> Instruction {
        market_client::bonus_batch(
            accounts::BonusBatch {
                market: self.market,
                pass: self.pass_address(),
                cranker: self.roles.payer.pubkey(),
                system_program: SYSTEM,
                event_authority: event_authority(),
                program: ID,
            },
            lam,
            expected_count,
            records.to_vec(),
        )
    }

    fn close_pass_ix(&self) -> Instruction {
        market_client::close_bonus_pass(accounts::CloseBonusPass {
            market: self.market,
            pass: self.pass_address(),
            cranker: self.roles.payer.pubkey(),
            event_authority: event_authority(),
            program: ID,
        })
    }

    fn fallback_ix(&self) -> Instruction {
        market_client::bonus_fallback(accounts::BonusFallbackAccounts {
            market: self.market,
            event_authority: event_authority(),
            program: ID,
        })
    }

    fn feed_ix(&self, expected_count: u32, records: &[BuyRecord]) -> Instruction {
        market_client::feed_claim_cursor(
            accounts::FeedClaimCursor {
                market: self.market,
                position: self.position,
                authority: self.buyer.pubkey(),
                claim_cursor: self.cursor_address(),
                system_program: SYSTEM,
                event_authority: event_authority(),
                program: ID,
            },
            expected_count,
            records.to_vec(),
        )
    }

    fn close_cursor_ix(&self) -> Instruction {
        market_client::close_claim_cursor(accounts::CloseClaimCursor {
            market: self.market,
            position: self.position,
            authority: self.buyer.pubkey(),
            claim_cursor: self.cursor_address(),
            event_authority: event_authority(),
            program: ID,
        })
    }

    fn settle_bonus_ix(&self, records: &[BuyRecord], cursor: bool) -> Instruction {
        market_client::settle_bonus(
            accounts::SettleBonus {
                config: self.config,
                market: self.market,
                position: self.position,
                authority: self.buyer.pubkey(),
                vault: self.vault,
                destination: self.source,
                usdc_mint: self.mint,
                token_program: TOKEN,
                claim_cursor: cursor.then(|| self.cursor_address()),
                event_authority: event_authority(),
                program: ID,
            },
            records.to_vec(),
        )
    }

    fn valve_ix(&self) -> Instruction {
        market_client::settle_bonus_valve(accounts::SettlePosition {
            config: self.config,
            market: self.market,
            position: self.position,
            authority: self.buyer.pubkey(),
            vault: self.vault,
            destination: self.source,
            usdc_mint: self.mint,
            token_program: TOKEN,
            event_authority: event_authority(),
            program: ID,
        })
    }

    /// Crank the whole pass unmeasured in batches of `batch` records.
    fn crank_unmeasured(&mut self, batch: usize) {
        let records = self.market_records();
        let lam = bonus::find_lam(&records, &self.frozen()).expect("level");
        let mut fed = 0_u64;
        for chunk in records.chunks(batch) {
            let ix = self.batch_ix(lam, fed, chunk);
            self.send_unmeasured(&[], &[ix]);
            fed += chunk.len() as u64;
        }
        assert_eq!(self.bonus_state().final_state, bonus::FINAL_PASS);
    }

    fn rule1_rows(self) -> Vec<Row> {
        self.rows
            .into_iter()
            .filter(|row| row.shape != "create_market" && row.shape != "enable_late_bonus")
            .collect()
    }

    /// Rule-1 buys under today's buy limits: the record and both chains are
    /// the only extra work. Also measures `enable_late_bonus`.
    fn rule1_buy_rows() -> Vec<Row> {
        let mut profile = Profile::rule1(8, 10_000_000);
        profile.ensure_created();
        profile.set_time(RULE1_START + 60);
        let first = [
            profile.open_position_ix(),
            profile.open_accrual_ix(),
            profile.buy_ix(400_001, true, profile.next_intent),
        ];
        profile.next_intent += 1;
        profile.measure("rule1_first_buy_composite_referrer", &[Role::Buyer], &first);
        for (shape, gross, referrer, at) in [
            ("rule1_repeat_buy_referrer", 400_001, true, 120),
            ("rule1_repeat_buy_no_referrer", 400_001, false, 180),
            ("rule1_tiny_buy", 51, false, 240),
        ] {
            profile.set_time(RULE1_START + at);
            let buy = profile.buy_ix(gross, referrer, profile.next_intent);
            profile.next_intent += 1;
            profile.measure(shape, &[Role::Buyer], &[buy]);
        }
        assert_eq!(profile.market_state().buy_count, 4);
        assert_ne!(profile.bonus_state().buy_chain, bonus::EMPTY_CHAIN);
        // Pause, resume and resolve also keep the open-time clock of a rule-1
        // market.
        profile.set_time(RULE1_START + 300);
        let pause = profile.pause_ix(profile.market);
        profile.measure("rule1_pause", &[Role::Pauser], &[pause]);
        profile.set_time(RULE1_START + 400);
        let resume = profile.resume_ix();
        profile.measure("rule1_resume", &[Role::Pauser], &[resume]);
        profile.set_time(RULE1_START + 500);
        let pause = profile.pause_ix(profile.market);
        profile.send_unmeasured(&[Role::Pauser], &[pause]);
        assert_eq!(profile.bonus_state().open_secs, 300 + 100);
        profile.set_time(RULE1_START + 600);
        let resolve = profile.resolve_ix(0, profile.market_state().lifecycle_seq);
        profile.measure("rule1_resolve_resolved", &[Role::Resolver], &[resolve]);
        assert_eq!(profile.bonus_state().resolved_ts, RULE1_START + 600);
        let mut batch = Profile::new(2);
        batch.set_time(RULE1_START + 100);
        batch.ensure_created();
        batch.measure_pause_batch(true);
        profile
            .rows
            .into_iter()
            .chain(batch.rows)
            .filter(|row| row.shape != "create_market")
            .collect()
    }

    /// The scale's records are the size its profile claims.
    fn assert_scale(&self, win: u64) {
        if win == RULE1_WIN_GROSS {
            return;
        }
        let market = self.market_state();
        let largest = self
            .market_records()
            .iter()
            .filter(|record| record.outcome == market.winning_outcome)
            .map(|record| record.shares)
            .max()
            .expect("winning records");
        assert!(market.s_winner > bonus::ONE, "more than one winning share");
        assert!(
            u128::from(market.r_final).checked_mul(largest).is_none(),
            "R * shares above 2^128"
        );
    }

    /// Batches of 27 records: one that opens a pass, one that finishes it and
    /// one that does both (every market with at most 27 buys), at each scale.
    fn rule1_batch_rows() -> Vec<Row> {
        let mut rows = Vec::new();
        for (win, lose, funds) in RULE1_SCALES {
            rows.extend(Self::rule1_batch_rows_at(win, lose, funds));
            rows.extend(Self::rule1_single_batch_row_at(win, lose, funds));
        }
        rows
    }

    /// 27 winning buys, 3 losing buys, 27 winning buys: the first batch opens
    /// the pass with 27 records, the last one finishes it with 27.
    fn rule1_batch_rows_at(win: u64, lose: u64, funds: u64) -> Vec<Row> {
        let mut profile = Profile::rule1(2, funds);
        profile.fund_loser(3 * lose);
        profile.open_rule1_market();
        let mut at = RULE1_START + 100;
        for (wallet, outcome, gross, count) in [
            (Role::Buyer, 0, win, 27),
            (Role::Loser, 1, lose, 3),
            (Role::Buyer, 0, win, 27),
        ] {
            for _ in 0..count {
                profile.recorded_buy(wallet, outcome, gross, at);
                at += 10;
            }
        }
        profile.pause_and_resolve(at + 400);
        profile.assert_costliest_records();
        profile.assert_scale(win);
        let records = profile.market_records();
        let lam = bonus::find_lam(&records, &profile.frozen()).expect("level");
        assert!(lam > 0, "late buyers get a bonus");
        let open = profile.batch_ix(lam, 0, &records[..27]);
        profile.measure("bonus_batch_open_27", &[], &[open]);
        let middle = profile.batch_ix(lam, 27, &records[27..30]);
        profile.send_unmeasured(&[], &[middle]);
        let last = profile.batch_ix(lam, 30, &records[30..]);
        profile.measure("bonus_batch_final_27", &[], &[last]);
        assert_eq!(profile.bonus_state().final_state, bonus::FINAL_PASS);
        let close = profile.close_pass_ix();
        profile.measure("close_bonus_pass", &[], &[close]);
        assert!(profile.svm.get_account(&profile.pass_address()).is_none());
        profile.rule1_rows()
    }

    /// One losing buy and 26 winning buys: a single batch opens and finishes
    /// the pass.
    fn rule1_single_batch_row_at(win: u64, lose: u64, funds: u64) -> Vec<Row> {
        let mut profile = Profile::rule1(2, funds);
        profile.fund_loser(lose);
        profile.open_rule1_market();
        profile.recorded_buy(Role::Loser, 1, lose, RULE1_START + 100);
        let mut at = RULE1_START + 110;
        for _ in 0..26 {
            profile.recorded_buy(Role::Buyer, 0, win, at);
            at += 10;
        }
        profile.pause_and_resolve(at + 400);
        profile.assert_costliest_records();
        profile.assert_scale(win);
        let records = profile.market_records();
        assert_eq!(records.len(), market_client::BONUS_BATCH_RECORDS);
        let lam = bonus::find_lam(&records, &profile.frozen()).expect("level");
        let only = profile.batch_ix(lam, 0, &records);
        profile.measure("bonus_batch_open_final_27", &[], &[only]);
        assert_eq!(profile.bonus_state().final_state, bonus::FINAL_PASS);
        profile.rule1_rows()
    }

    /// A position with 21 winning buys settles in one transaction; one with 42
    /// feeds a cursor with 21 (closed and fed again), then settles the other 21;
    /// at each scale.
    fn rule1_claim_rows() -> Vec<Row> {
        let mut rows = Vec::new();
        for ((win, lose, funds), (winning_buys, cursor)) in RULE1_SCALES
            .into_iter()
            .flat_map(|scale| [(scale, (21, false)), (scale, (42, true))])
        {
            let mut profile = Profile::rule1(2, funds);
            profile.fund_loser(2 * lose);
            profile.open_rule1_market();
            let mut at = RULE1_START + 100;
            for _ in 0..2 {
                profile.recorded_buy(Role::Loser, 1, lose, at);
                at += 10;
            }
            for _ in 0..winning_buys {
                profile.recorded_buy(Role::Buyer, 0, win, at);
                at += 10;
            }
            profile.pause_and_resolve(at + 400);
            profile.assert_costliest_records();
            profile.assert_scale(win);
            profile.crank_unmeasured(market_client::BONUS_BATCH_RECORDS);
            let mine = profile.records_of(profile.buyer.pubkey());
            assert_eq!(mine.len(), winning_buys);
            if cursor {
                let feed = profile.feed_ix(0, &mine[..21]);
                profile.measure_paid("feed_claim_cursor_21", Role::Buyer, &[], &[feed]);
                let close = profile.close_cursor_ix();
                profile.measure_paid("close_claim_cursor", Role::Buyer, &[], &[close]);
                let feed = profile.feed_ix(0, &mine[..21]);
                profile.send_unmeasured(&[Role::Buyer], &[feed]);
                let settle = profile.settle_bonus_ix(&mine[21..], true);
                profile.measure_paid("settle_bonus_cursor_21", Role::Buyer, &[], &[settle]);
                assert!(profile.svm.get_account(&profile.cursor_address()).is_none());
            } else {
                let settle = profile.settle_bonus_ix(&mine, false);
                profile.measure_paid("settle_bonus_21", Role::Buyer, &[], &[settle]);
            }
            assert!(profile.position_state(profile.position).settled);
            rows.extend(profile.rule1_rows());
        }
        rows
    }

    /// The fallback after 7 days and the valve after 30.
    fn rule1_fallback_rows() -> Vec<Row> {
        let mut profile = Profile::rule1(2, 20_000_000);
        profile.fund_loser(RULE1_LOSE_GROSS);
        profile.open_rule1_market();
        profile.recorded_buy(Role::Buyer, 0, RULE1_WIN_GROSS, RULE1_START + 100);
        profile.recorded_buy(Role::Loser, 1, RULE1_LOSE_GROSS, RULE1_START + 110);
        profile.pause_and_resolve(RULE1_START + 600);
        let resolved_ts = profile.bonus_state().resolved_ts;
        profile.set_time(resolved_ts + bonus::FALLBACK_SECS);
        let fallback = profile.fallback_ix();
        profile.measure("bonus_fallback", &[], &[fallback]);
        assert_eq!(profile.bonus_state().final_state, bonus::FINAL_FALLBACK);
        profile.set_time(resolved_ts + bonus::VALVE_SECS);
        let valve = profile.valve_ix();
        profile.measure_paid("settle_bonus_valve", Role::Buyer, &[], &[valve]);
        assert!(profile.position_state(profile.position).settled);
        profile.rule1_rows()
    }

    fn measure_all_shapes(&mut self) {
        self.measure_first_buy_composite();
        let buy_ref = self.buy_ix(400_001, true, self.next_intent);
        self.next_intent += 1;
        self.measure("repeat_buy_referrer", &[Role::Buyer], &[buy_ref]);
        let buy_no_ref = self.buy_ix(400_001, false, self.next_intent);
        self.next_intent += 1;
        self.measure("repeat_buy_no_referrer", &[Role::Buyer], &[buy_no_ref]);
        let tiny = self.buy_ix(51, false, self.next_intent);
        self.next_intent += 1;
        self.measure("tiny_buy", &[Role::Buyer], &[tiny]);

        let loser_open = self.open_position_ix_for(self.roles.random.pubkey(), self.loser_position);
        self.send_unmeasured(&[Role::Payer], &[loser_open]);
        let loser_buy = self.buy_ix_for(
            self.roles.random.pubkey(),
            self.treasury,
            self.loser_position,
            1,
            400_001,
            false,
            self.next_intent,
        );
        self.next_intent += 1;
        self.send_unmeasured(&[Role::Loser], &[loser_buy]);

        let pause = self.pause_ix(self.market);
        self.measure("pause", &[Role::Pauser], &[pause]);
        let resume = self.resume_ix();
        self.measure("resume", &[Role::Pauser], &[resume]);
        let extend = self.extend_ix(1_000_000);
        self.measure("extend_admission", &[Role::Pauser], &[extend]);
        let pause_again = self.pause_ix(self.market);
        self.send_unmeasured(&[Role::Pauser], &[pause_again]);
        let resolve = self.resolve_ix(0, self.market_state().lifecycle_seq);
        self.measure("resolve_resolved", &[Role::Resolver], &[resolve]);
        assert_eq!(self.market_state().status, state::status::RESOLVED);
        let settle_win = self.settle_ix();
        self.measure("settle_win", &[Role::Buyer], &[settle_win]);
        let settle_cashback = self.settle_ix_for(
            self.roles.random.pubkey(),
            self.loser_position,
            self.treasury,
        );
        self.measure("settle_cashback", &[Role::Loser], &[settle_cashback]);
        let treasury = self.treasury_ix();
        self.measure("treasury", &[Role::Admin], &[treasury]);

        let mut void1 = Profile::new(2);
        void1.ensure_created();
        let open = void1.open_position_ix();
        void1.send_unmeasured(&[Role::Payer], &[open]);
        let buy = void1.buy_ix(400_001, false, void1.next_intent);
        void1.send_unmeasured(&[Role::Buyer], &[buy]);
        let pause = void1.pause_ix(void1.market);
        void1.send_unmeasured(&[Role::Pauser], &[pause]);
        let resolve = void1.resolve_ix(1, void1.market_state().lifecycle_seq);
        void1.measure("resolve_void1", &[Role::Resolver], &[resolve]);
        assert_eq!(
            void1.market_state().void_reason,
            state::void_reason::WINNER_NO_SHARES
        );
        let refund = void1.settle_ix();
        void1.measure("settle_refund", &[Role::Buyer], &[refund]);
        self.rows.extend(
            void1
                .rows
                .into_iter()
                .filter(|row| row.shape != "create_market"),
        );

        let mut explicit_void = Profile::new(2);
        explicit_void.ensure_created();
        let pause = explicit_void.pause_ix(explicit_void.market);
        explicit_void.send_unmeasured(&[Role::Pauser], &[pause]);
        let ix = explicit_void.void_ix(explicit_void.market_state().lifecycle_seq);
        explicit_void.measure("void", &[Role::Resolver], &[ix]);
        self.rows.extend(
            explicit_void
                .rows
                .into_iter()
                .filter(|row| row.shape != "create_market"),
        );

        let mut atomic = Profile::new(2);
        atomic.ensure_created();
        let open = atomic.open_position_ix();
        atomic.send_unmeasured(&[Role::Payer], &[open]);
        let buy = atomic.buy_ix(400_001, false, atomic.next_intent);
        atomic.send_unmeasured(&[Role::Buyer], &[buy]);
        let pause = atomic.pause_ix(atomic.market);
        let resolve = atomic.resolve_ix(0, atomic.market_state().lifecycle_seq + 1);
        atomic.measure(
            "pause_resolve",
            &[Role::Pauser, Role::Resolver],
            &[pause, resolve],
        );
        self.rows.extend(
            atomic
                .rows
                .into_iter()
                .filter(|row| row.shape != "create_market"),
        );

        let mut batch = Profile::new(2);
        batch.ensure_created();
        batch.measure_pause_batch(false);
        self.rows.extend(
            batch
                .rows
                .into_iter()
                .filter(|row| row.shape != "create_market"),
        );

        let mut tiny = Profile::new(2);
        tiny.ensure_created();
        let open = tiny.open_position_ix();
        tiny.send_unmeasured(&[Role::Payer], &[open]);
        let buy = tiny.buy_ix(51, false, tiny.next_intent);
        tiny.send_unmeasured(&[Role::Buyer], &[buy]);
        let pause = tiny.pause_ix(tiny.market);
        tiny.send_unmeasured(&[Role::Pauser], &[pause]);
        let resolve = tiny.resolve_ix(0, tiny.market_state().lifecycle_seq);
        tiny.send_unmeasured(&[Role::Resolver], &[resolve]);
        let settle = tiny.settle_ix();
        tiny.measure("tiny_settle", &[Role::Buyer], &[settle]);
        self.rows.extend(
            tiny.rows
                .into_iter()
                .filter(|row| row.shape != "create_market"),
        );

        let mut split = Profile::new(8);
        split.measure_split_first_buy();
        self.rows.extend(
            split
                .rows
                .into_iter()
                .filter(|row| row.shape != "create_market"),
        );
        self.rows.extend(Self::forced_worst_rows());
        self.rows.extend(Self::referral_rows());
        self.rows.extend(Self::rule1_buy_rows());
        self.rows.extend(Self::rule1_batch_rows());
        self.rows.extend(Self::rule1_claim_rows());
        self.rows.extend(Self::rule1_fallback_rows());
    }

    fn assert_complete(&self) {
        let required = [
            "create_market",
            "first_buy_composite_referrer",
            "forced_worst_first_buy_composite_referrer",
            "forced_k8_first_buy_composite_referrer",
            "forced_worst_repeat_buy_referrer",
            "forced_worst_repeat_buy_no_referrer",
            "forced_worst_first_buy_split_buy",
            "first_buy_split_open",
            "first_buy_split_buy",
            "repeat_buy_referrer",
            "repeat_buy_no_referrer",
            "tiny_buy",
            "settle_win",
            "settle_cashback",
            "settle_refund",
            "treasury",
            "tiny_settle",
            "pause",
            "resume",
            "extend_admission",
            "resolve_resolved",
            "resolve_void1",
            "void",
            "pause_resolve",
            "pause_batch_capacity",
            "open_referrer_ledger",
            "sweep_referral",
            "claim_referral",
            "enable_late_bonus",
            "rule1_first_buy_composite_referrer",
            "rule1_repeat_buy_referrer",
            "rule1_repeat_buy_no_referrer",
            "rule1_tiny_buy",
            "rule1_forced_worst_first_buy_composite_referrer",
            "rule1_forced_worst_repeat_buy_referrer",
            "rule1_forced_worst_repeat_buy_no_referrer",
            "rule1_forced_worst_first_buy_split_buy",
            "rule1_forced_k8_first_buy_composite_referrer",
            "bonus_batch_open_27",
            "bonus_batch_final_27",
            "close_bonus_pass",
            "settle_bonus_21",
            "feed_claim_cursor_21",
            "close_claim_cursor",
            "settle_bonus_cursor_21",
            "bonus_fallback",
            "settle_bonus_valve",
            "bonus_batch_open_final_27",
            "rule1_pause",
            "rule1_resume",
            "rule1_resolve_resolved",
            "rule1_pause_batch_capacity",
        ];
        for shape in required {
            let row = self.row(shape);
            assert!(row.cu > 0, "{shape} CU not measured");
            assert!(row.bytes <= PACKET_DATA_SIZE, "{shape} packet too large");
        }
    }

    fn write_json(&self) {
        let rustc = Command::new("rustc")
            .arg("--version")
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned());
        let rent = [
            ("Config", 8 + Config::INIT_SPACE),
            ("Market", 8 + Market::INIT_SPACE),
            ("ActiveSlot", 8 + state::ActiveSlot::INIT_SPACE),
            ("Position", 8 + Position::INIT_SPACE),
            ("ReferralAccrual", 8 + state::ReferralAccrual::INIT_SPACE),
            ("ReferrerLedger", 8 + state::ReferrerLedger::INIT_SPACE),
            ("BonusPass", 8 + state::BonusPass::INIT_SPACE),
            ("ClaimCursor", 8 + state::ClaimCursor::INIT_SPACE),
            ("classic_SPL_vault", 165),
            ("classic_SPL_mint", 82),
        ]
        .into_iter()
        .map(|(name, bytes)| {
            (
                name.to_owned(),
                json!({
                    "account_bytes": bytes,
                    "rent_exempt_lamports": self.svm.minimum_balance_for_rent_exemption(bytes),
                }),
            )
        })
        .collect::<serde_json::Map<_, _>>();
        let batch = self.pause_batch_capacity();
        let profile = json!({
            "evidence_class": "simulated",
            "runtime": "LiteSVM 0.12.0",
            "market_elf_sha256": self.market_elf_sha256,
            "token_program": TOKEN.to_string(),
            "token_elf_sha256": self.token_elf_sha256,
            "token_elf_source": self.token_elf_source,
            "rustc": rustc,
            "feature_set": {
                "active_count": self.active_features,
                "sorted_active_ids_sha256": self.features_sha256,
            },
            "probe_limit": PROBE_LIMIT,
            "rows": self.rows.iter().map(Row::as_json).collect::<Vec<_>>(),
            "rent": rent,
            "pause_batch_capacity": {
                "packet_bytes": batch.bytes,
                "byte_capacity_markets": batch.byte_capacity_markets,
                "trace_entries": batch.trace,
                "account_locks": batch.locks,
                "selected": batch.selected,
            },
            "forced_worst": {
                "scenario_id": FORCED_ID,
                "bootstrap_gross_micro": FORCED_BOOTSTRAP_GROSS,
                "target_gross_micro": FORCED_TARGET_GROSS,
                "solver_iterations": 24,
                "margin_to_1_400_000_cu": 1_400_000_u64 - self.row("forced_worst_first_buy_composite_referrer").cu,
            },
            "forced_k8": {
                "scenario_id": FORCED_K8_ID,
                "bootstrap_gross_micro": FORCED_BOOTSTRAP_GROSS,
                "target_gross_micro": FORCED_TARGET_GROSS,
                "solver_iterations": 24,
                "margin_to_1_400_000_cu": 1_400_000_u64 - self.row("forced_k8_first_buy_composite_referrer").cu,
            },
        });
        let path = if std::env::var("FP001_WRITE_CU_PROFILE").as_deref() == Ok("1") {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../reports/fp001/cu_profile.json")
        } else {
            std::env::temp_dir().join(format!("fp001-cu-profile-{}.json", std::process::id()))
        };
        fs::write(
            &path,
            format!("{}\n", serde_json::to_string_pretty(&profile).unwrap()),
        )
        .expect("write CU profile");
        println!("CU profile: {}", path.display());
    }

    fn serialized_size(&self, instructions: &[Instruction], roles: &[Role]) -> usize {
        let mut all = vec![
            ComputeBudgetInstruction::set_compute_unit_limit(PROBE_LIMIT),
            ComputeBudgetInstruction::set_compute_unit_price(1),
        ];
        all.extend_from_slice(instructions);
        let message = Message::new(&all, Some(&self.roles.payer.pubkey()));
        let mut tx = Transaction::new_unsigned(message);
        let mut signers = vec![&self.roles.payer];
        for role in roles {
            let signer = self.signer(*role);
            if !signers
                .iter()
                .any(|known| known.pubkey() == signer.pubkey())
            {
                signers.push(signer);
            }
        }
        tx.try_sign(&signers, self.svm.latest_blockhash())
            .expect("synthetic size transaction signs");
        bincode::serialize(&tx)
            .expect("signed transaction serializes")
            .len()
    }

    fn shape_instructions_for_size(
        &self,
        gross: u64,
        with_referrer: bool,
    ) -> Vec<(&'static str, Vec<Instruction>, Vec<Role>)> {
        vec![
            ("create_market", vec![self.create_ix()], vec![Role::Creator]),
            (
                "first_buy_composite",
                vec![
                    self.open_position_ix(),
                    self.open_accrual_ix(),
                    self.buy_ix(gross, true, 1),
                ],
                vec![Role::Buyer],
            ),
            (
                "first_buy_split_open",
                vec![self.open_position_ix(), self.open_accrual_ix()],
                vec![Role::Payer],
            ),
            (
                "first_buy_split_buy",
                vec![self.buy_ix(gross, true, 1)],
                vec![Role::Buyer],
            ),
            (
                "repeat_buy",
                vec![self.buy_ix(gross, with_referrer, 2)],
                vec![Role::Buyer],
            ),
            ("settle", vec![self.settle_ix()], vec![Role::Buyer]),
            ("treasury", vec![self.treasury_ix()], vec![Role::Admin]),
            (
                "pause",
                vec![self.pause_ix(self.market)],
                vec![Role::Pauser],
            ),
            (
                "resume",
                vec![self.resume_ix_for_size()],
                vec![Role::Pauser],
            ),
            (
                "extend",
                vec![self.extend_ix(1_000_000)],
                vec![Role::Pauser],
            ),
            ("resolve", vec![self.resolve_ix(0, 1)], vec![Role::Resolver]),
            ("void", vec![self.void_ix(1)], vec![Role::Resolver]),
            (
                "pause_resolve",
                vec![self.pause_ix(self.market), self.resolve_ix(0, 1)],
                vec![Role::Pauser, Role::Resolver],
            ),
        ]
    }

    fn resume_ix_for_size(&self) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Resume {
                config: self.config,
                market: self.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resume {
                expected_lifecycle_seq: 1,
            }
            .data(),
        }
    }

    fn pause_batch_ixs(&self, count: usize) -> Vec<Instruction> {
        (0..count)
            .map(|i| {
                let market_id = [u8::try_from(i + 1).expect("at most 64 pause markets"); 32];
                let market =
                    Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID).0;
                self.pause_ix(market)
            })
            .collect()
    }

    fn pause_batch_capacity(&self) -> BatchCapacity {
        let mut byte_capacity = 0;
        let mut lock_capacity = 0;
        for count in 1..=64 {
            let instructions = self.pause_batch_ixs(count);
            let bytes = self.serialized_size(&instructions, &[Role::Pauser]);
            if bytes <= PACKET_DATA_SIZE {
                byte_capacity = count;
            }
            let message = Message::new(&instructions, Some(&self.roles.payer.pubkey()));
            // Two ComputeBudget instructions add their shared program id.
            let locks = message.account_keys.len() + 1;
            if locks <= 64 {
                lock_capacity = count;
            }
        }
        // The send helper prepends two top-level ComputeBudget instructions.
        let trace_capacity = (64 - 2) / 2; // pause plus emit_cpi per market
        let selected = byte_capacity.min(trace_capacity).min(lock_capacity);
        let bytes = self.serialized_size(&self.pause_batch_ixs(selected), &[Role::Pauser]);
        BatchCapacity {
            bytes,
            byte_capacity_markets: byte_capacity,
            trace: trace_capacity,
            locks: lock_capacity,
            selected,
        }
    }

    /// The pause packet at capacity; with `late_bonus` its markets are rule-1
    /// markets whose pause closes an open segment.
    fn measure_pause_batch(&mut self, late_bonus: bool) {
        let count = self.pause_batch_capacity().selected;
        let instructions = self.pause_batch_ixs(count);
        for i in 0..count {
            let market_id = [u8::try_from(i + 1).expect("bounded batch"); 32];
            let (market, bump) =
                Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID);
            let value = Market {
                version: state::ACCOUNT_VERSION,
                bump,
                market_id,
                status: state::status::OPEN,
                event_seq: 1,
                k: 2,
                alpha_q64: state::ALPHA_Q64,
                _reserved: if late_bonus {
                    MarketBonus {
                        rule: bonus::RULE_LATE_BONUS,
                        last_resume_ts: RULE1_START,
                        ..MarketBonus::default()
                    }
                    .encode()
                } else {
                    [0; 128]
                },
                ..Market::default()
            };
            let mut data = Vec::new();
            value
                .try_serialize(&mut data)
                .expect("synthetic batch Market");
            self.svm
                .set_account(
                    market,
                    Account {
                        lamports: self.svm.minimum_balance_for_rent_exemption(data.len()),
                        data,
                        owner: ID,
                        executable: false,
                        rent_epoch: 0,
                    },
                )
                .expect("seed batch Market");
        }
        let shape = if late_bonus {
            "rule1_pause_batch_capacity"
        } else {
            "pause_batch_capacity"
        };
        self.measure(shape, &[Role::Pauser], &instructions);
        if late_bonus {
            let market_id = [1; 32];
            let market = Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID).0;
            let account = self.svm.get_account(&market).expect("batch Market");
            let paused = Market::try_deserialize(&mut account.data.as_slice()).expect("Market");
            let fields = MarketBonus::decode(&paused._reserved).expect("rule-1 layout");
            assert!(fields.open_secs > 0, "the pause closed an open segment");
        }
    }
}

// inventory: positive
#[test]
fn cu_per_shape() {
    let mut profile = Profile::new(8);
    profile.measure_all_shapes();
    profile.assert_complete();
    profile.write_json();
}

// inventory: positive
#[test]
fn cu_forced_worst_case() {
    for row in Profile::forced_worst_rows() {
        assert!(row.cu < u64::from(PROBE_LIMIT), "fourth invalidates_if");
        assert!(
            u64::from(row.requested_limit) >= row.cu * 5 / 4,
            "{} lacks 25% headroom at L=24",
            row.shape
        );
        assert!(row.bytes <= PACKET_DATA_SIZE);
    }
}

/// Diagnostic, run on demand: CU of the forced shapes (L=24 composite first buys, repeat buys,
/// split buys; rule 0 and rule 1) over `SPREAD_SEEDS` seeds, with min, median and max per shape
/// and each limit's headroom over 1.25 x max, and the seed with the least headroom, which is
/// the `PROFILE_SEED` choice.
#[test]
#[ignore = "diagnostic: cargo test -p local-harness --test cu_profile cu_seed_spread -- --ignored --nocapture"]
fn cu_seed_spread() {
    let mut by_shape: std::collections::BTreeMap<&'static str, Vec<(u64, u32)>> =
        std::collections::BTreeMap::new();
    let mut tightest = (0u64, 0u32, "");
    for seed in 0..SPREAD_SEEDS {
        SEED.with(|s| s.set(seed));
        for row in Profile::forced_worst_rows() {
            let limit = u64::from(cu::requested_limit(row.shape).unwrap());
            // Headroom ratio as parts per million of the limit used by 1.25 x CU.
            let used_ppm = row.cu * 5 / 4 * 1_000_000 / limit;
            if used_ppm > tightest.0 {
                tightest = (used_ppm, seed, row.shape);
            }
            by_shape.entry(row.shape).or_default().push((row.cu, seed));
        }
    }
    SEED.with(|s| s.set(PROFILE_SEED));
    for (shape, mut runs) in by_shape {
        runs.sort_unstable();
        let limit = u64::from(cu::requested_limit(shape).unwrap());
        let (max, max_seed) = runs[runs.len() - 1];
        println!(
            "SPREAD {shape}: n={} min={} median={} max={max} (seed {max_seed}) limit={limit} 1.25*max={} headroom={}",
            runs.len(),
            runs[0].0,
            runs[runs.len() / 2].0,
            max * 5 / 4,
            limit as i64 - (max * 5 / 4) as i64
        );
    }
    println!(
        "SPREAD tightest: seed {} on {} (1.25 x CU = {} ppm of the limit)",
        tightest.1, tightest.2, tightest.0
    );
}

// inventory: positive
#[test]
fn cu_limits_measured_not_provisional() {
    let mut profile = Profile::new(8);
    profile.measure_all_shapes();
    profile.assert_complete();
    for row in &profile.rows {
        let limit = cu::requested_limit(row.shape).expect("every profile shape has a CU limit");
        assert_eq!(row.requested_limit, limit, "{} request", row.shape);
        assert!(
            limit < PROBE_LIMIT,
            "{} retained provisional limit",
            row.shape
        );
        assert!(
            u64::from(limit) >= row.cu * 5 / 4,
            "{} lacks 25% measured headroom: used {}, limit {}",
            row.shape,
            row.cu,
            limit
        );
    }
}

// inventory: positive
#[test]
fn pressure_full_transaction() {
    let mut profile = Profile::new(8);
    profile.measure_first_buy_composite();
    let row = profile.row("first_buy_composite_referrer");
    assert!(row.bytes <= PACKET_DATA_SIZE);
    assert!(row.cu < u64::from(PROBE_LIMIT));
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 32,
        failure_persistence: Some(Box::new(FileFailurePersistence::Direct(concat!(
            env!("CARGO_MANIFEST_DIR"), "/proptest-regressions/cu_profile.txt"
        )))),
        ..ProptestConfig::default()
    })]
    // inventory: positive
    #[test]
    fn tx_size_le_1232_all_shapes(k in 2u8..=8, gross in prop_oneof![Just(1_u64), Just(u64::MAX), any::<u64>()], with_referrer in any::<bool>()) {
        let fixture = Profile::new(k);
        let shapes = fixture.shape_instructions_for_size(gross, with_referrer);
        for (name, instructions, signer) in shapes {
            let bytes = fixture.serialized_size(&instructions, &signer);
            prop_assert!(bytes <= PACKET_DATA_SIZE, "{name}: {bytes} bytes");
        }
    }
}

// inventory: positive
#[test]
fn pause_batch_capacity_min_of_three() {
    let profile = Profile::new(2);
    let capacity = profile.pause_batch_capacity();
    assert_eq!(
        capacity.selected,
        capacity
            .byte_capacity_markets
            .min(capacity.trace)
            .min(capacity.locks)
    );
    assert!(capacity.selected > 0);
    assert!(capacity.selected < 64);
    let selected = profile.pause_batch_ixs(capacity.selected);
    assert_eq!(
        capacity.bytes,
        profile.serialized_size(&selected, &[Role::Pauser])
    );
    assert!(capacity.bytes <= PACKET_DATA_SIZE);
    let next = capacity.selected + 1;
    assert!(
        next > capacity.byte_capacity_markets || next > capacity.trace || next > capacity.locks
    );
}

// inventory: positive
#[test]
fn first_buy_split_open_then_buy_retry() {
    let mut profile = Profile::new(8);
    profile.measure_split_first_buy();
    assert!(profile.row("first_buy_split_open").bytes <= PACKET_DATA_SIZE);
    assert!(profile.row("first_buy_split_buy").bytes <= PACKET_DATA_SIZE);
}
