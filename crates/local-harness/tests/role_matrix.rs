//! CP4 signer-role matrix exercised against the same local SBF program.
//! Every wrong signer is a real, distinct keypair and every action has a
//! successful control using its configured authority.

use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    instructions::{config::InitAuthorities, config::SetAuthoritiesArgs, create::CreateMarketArgs},
    state::{self, Config, Market},
    ID,
};
use litesvm::{types::FailedTransactionMetadata, types::TransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction,
    program_fixture::{load_market, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, TOKEN},
    RoleKeys,
};
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;
use std::collections::HashSet;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Role {
    Admin,
    Creator,
    Resolver,
    Pauser,
    Payer,
    Random,
}

impl Role {
    const ALL: [Self; 6] = [
        Self::Admin,
        Self::Creator,
        Self::Resolver,
        Self::Pauser,
        Self::Payer,
        Self::Random,
    ];
}

#[derive(Clone, Copy, Debug)]
enum Action {
    SetAuthorities,
    CreateMarket,
    Pause,
    Resume,
    ExtendAdmission,
    Void,
}

struct Fixture {
    svm: LiteSVM,
    roles: RoleKeys,
    mint: Pubkey,
    treasury: Pubkey,
    config: Pubkey,
    referral_vault: Pubkey,
    program_data: Pubkey,
    market: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
    nonce: u64,
}

impl Fixture {
    fn new() -> Self {
        let (mut svm, _) = load_market();
        let roles = RoleKeys::new();
        for role in Role::ALL {
            let key = match role {
                Role::Admin => roles.admin.pubkey(),
                Role::Creator => roles.creator.pubkey(),
                Role::Resolver => roles.resolver.pubkey(),
                Role::Pauser => roles.pauser.pubkey(),
                Role::Payer => roles.payer.pubkey(),
                Role::Random => roles.random.pubkey(),
            };
            svm.airdrop(&key, 10_000_000_000)
                .expect("fund local signer role");
        }
        let tokens = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &roles.payer,
            Some(&roles.admin.pubkey()),
            &roles.admin.pubkey(),
            0,
        );
        let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
        let config = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID).0;
        let referral_vault = Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID).0;
        let args = Self::create_args();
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
        Self {
            svm,
            roles,
            mint: tokens.mint,
            treasury: tokens.destination,
            config,
            referral_vault,
            program_data,
            market,
            active_slot,
            vault,
            nonce: 0,
        }
    }

    fn key(&self, role: Role) -> Pubkey {
        self.signer(role).pubkey()
    }

    fn signer(&self, role: Role) -> &Keypair {
        match role {
            Role::Admin => &self.roles.admin,
            Role::Creator => &self.roles.creator,
            Role::Resolver => &self.roles.resolver,
            Role::Pauser => &self.roles.pauser,
            Role::Payer => &self.roles.payer,
            Role::Random => &self.roles.random,
        }
    }

    fn event_authority() -> Pubkey {
        Pubkey::find_program_address(&[b"__event_authority"], &ID).0
    }

    fn create_args() -> CreateMarketArgs {
        CreateMarketArgs {
            source_id: 4,
            fixture_id: 88,
            template_id: 3,
            template_version: 1,
            question_key: [7; 32],
            birth_ref: [8; 32],
            terms_hash: [9; 32],
            k: 2,
            admission_deadline_slot: 0,
        }
    }

    #[allow(clippy::result_large_err)]
    fn send(
        &mut self,
        role: Role,
        ix: Instruction,
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let checked = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[self.signer(role)],
            &[ix],
            1_400_000,
            self.nonce,
        )
        .expect("signed local packet within 1232 bytes");
        send_legacy_transaction(&mut self.svm, checked)
    }

    fn init_config(&mut self) {
        let ix = Instruction {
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
                event_authority: Self::event_authority(),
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
        };
        self.send(Role::Admin, ix)
            .expect("ProgramData authority initializes Config");
    }

    fn config_state(&self) -> Config {
        let account = self.svm.get_account(&self.config).expect("Config exists");
        Config::try_deserialize(&mut account.data.as_slice()).expect("Config deserializes")
    }

    fn market_state(&self) -> Market {
        let account = self.svm.get_account(&self.market).expect("Market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("Market deserializes")
    }

    /// Fee payer lamports change on failed transactions; these are the program
    /// and token accounts whose state a wrong-role attempt must not change.
    fn protected_state(&self) -> Vec<Option<(u64, Pubkey, Vec<u8>)>> {
        [
            self.config,
            self.referral_vault,
            self.treasury,
            self.market,
            self.active_slot,
            self.vault,
        ]
        .into_iter()
        .map(|key| {
            self.svm
                .get_account(&key)
                .map(|account| (account.lamports, account.owner, account.data))
        })
        .collect()
    }

    fn instruction(&self, action: Action, role: Role) -> Instruction {
        let signer = self.key(role);
        match action {
            Action::SetAuthorities => Instruction {
                program_id: ID,
                accounts: accounts::SetAuthorities {
                    config: self.config,
                    admin: signer,
                    new_admin: signer,
                    treasury_destination: self.treasury,
                    token_program: TOKEN,
                    event_authority: Self::event_authority(),
                    program: ID,
                }
                .to_account_metas(None),
                data: instruction::SetAuthorities {
                    args: SetAuthoritiesArgs {
                        admin: self.roles.admin.pubkey(),
                        creator_authority: self.roles.creator.pubkey(),
                        resolver_authority: self.roles.resolver.pubkey(),
                        pauser_authority: self.roles.pauser.pubkey(),
                    },
                }
                .data(),
            },
            Action::CreateMarket => Instruction {
                program_id: ID,
                accounts: accounts::CreateMarket {
                    config: self.config,
                    creator: signer,
                    payer: self.roles.payer.pubkey(),
                    usdc_mint: self.mint,
                    market: self.market,
                    active_slot: self.active_slot,
                    vault: self.vault,
                    token_program: TOKEN,
                    system_program: SYSTEM,
                    event_authority: Self::event_authority(),
                    program: ID,
                }
                .to_account_metas(None),
                data: instruction::CreateMarket {
                    args: Self::create_args(),
                }
                .data(),
            },
            Action::Pause => Instruction {
                program_id: ID,
                accounts: accounts::Pause {
                    config: self.config,
                    market: self.market,
                    pauser: signer,
                    event_authority: Self::event_authority(),
                    program: ID,
                }
                .to_account_metas(None),
                data: instruction::Pause {}.data(),
            },
            Action::Resume => Instruction {
                program_id: ID,
                accounts: accounts::Resume {
                    config: self.config,
                    market: self.market,
                    pauser: signer,
                    event_authority: Self::event_authority(),
                    program: ID,
                }
                .to_account_metas(None),
                data: instruction::Resume {
                    expected_lifecycle_seq: self.market_state().lifecycle_seq,
                }
                .data(),
            },
            Action::ExtendAdmission => Instruction {
                program_id: ID,
                accounts: accounts::ExtendAdmission {
                    config: self.config,
                    market: self.market,
                    pauser: signer,
                    event_authority: Self::event_authority(),
                    program: ID,
                }
                .to_account_metas(None),
                data: instruction::ExtendAdmission {
                    new_deadline_slot: u64::MAX - 1,
                }
                .data(),
            },
            Action::Void => Instruction {
                program_id: ID,
                accounts: accounts::Void {
                    config: self.config,
                    market: self.market,
                    active_slot: self.active_slot,
                    rent_refund_to: self.roles.payer.pubkey(),
                    resolver: signer,
                    event_authority: Self::event_authority(),
                    program: ID,
                }
                .to_account_metas(None),
                data: instruction::Void {
                    expected_lifecycle_seq: self.market_state().lifecycle_seq,
                    reason: state::void_reason::FALSE_PREMISE,
                    resolution_ref: [10; 32],
                }
                .data(),
            },
        }
    }
}

fn assert_wrong_roles(f: &mut Fixture, action: Action, rightful: Role, code: u32) {
    for role in Role::ALL {
        if role == rightful {
            continue;
        }
        let before = f.protected_state();
        let ix = f.instruction(action, role);
        let failure = f
            .send(role, ix)
            .expect_err("wrong signer must not authorize action");
        assert_eq!(
            failure.err,
            TransactionError::InstructionError(2, InstructionError::Custom(code)),
            "{action:?} by {role:?}: {failure:?}"
        );
        assert_eq!(f.protected_state(), before, "{action:?} by {role:?}");
    }
}

fn assert_authorized(f: &mut Fixture, action: Action, rightful: Role) {
    let ix = f.instruction(action, rightful);
    f.send(rightful, ix)
        .unwrap_or_else(|failure| panic!("{action:?} by {rightful:?}: {failure:?}"));
}

#[test]
fn role_confusion_matrix_cp4() {
    let mut f = Fixture::new();
    let distinct: HashSet<_> = Role::ALL.into_iter().map(|role| f.key(role)).collect();
    assert_eq!(distinct.len(), 6, "each role needs an independent keypair");
    f.init_config();
    assert_eq!(f.config_state().seq, 1);

    assert_wrong_roles(&mut f, Action::SetAuthorities, Role::Admin, 6103);
    assert_authorized(&mut f, Action::SetAuthorities, Role::Admin);
    assert_eq!(f.config_state().seq, 2);

    assert!(f.svm.get_account(&f.market).is_none());
    assert_wrong_roles(&mut f, Action::CreateMarket, Role::Creator, 6200);
    assert_authorized(&mut f, Action::CreateMarket, Role::Creator);
    assert_eq!(f.market_state().status, state::status::OPEN);
    assert_eq!(f.market_state().event_seq, 1);
    assert!(f.svm.get_account(&f.active_slot).is_some());
    assert!(f.svm.get_account(&f.vault).is_some());

    assert_wrong_roles(&mut f, Action::ExtendAdmission, Role::Pauser, 6506);
    assert_authorized(&mut f, Action::ExtendAdmission, Role::Pauser);
    assert_eq!(f.market_state().admission_deadline_slot, u64::MAX - 1);

    assert_wrong_roles(&mut f, Action::Pause, Role::Pauser, 6506);
    assert_authorized(&mut f, Action::Pause, Role::Pauser);
    assert_eq!(f.market_state().status, state::status::PAUSED);
    assert_eq!(f.market_state().lifecycle_seq, 1);

    assert_wrong_roles(&mut f, Action::Resume, Role::Pauser, 6506);
    assert_authorized(&mut f, Action::Resume, Role::Pauser);
    assert_eq!(f.market_state().status, state::status::OPEN);
    assert_eq!(f.market_state().epoch, 1);
    assert_eq!(f.market_state().lifecycle_seq, 2);

    // VOID requires PAUSED; this second authorized pause prepares its valid
    // control without changing the six-by-six role matrix above.
    assert_authorized(&mut f, Action::Pause, Role::Pauser);
    assert_eq!(f.market_state().lifecycle_seq, 3);
    assert_wrong_roles(&mut f, Action::Void, Role::Resolver, 6507);
    assert_authorized(&mut f, Action::Void, Role::Resolver);
    assert_eq!(f.market_state().status, state::status::VOID);
    assert_eq!(f.market_state().lifecycle_seq, 4);
    assert!(f.svm.get_account(&f.active_slot).is_none());
}
