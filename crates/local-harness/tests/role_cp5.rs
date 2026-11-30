//! CP5 authority matrix over real local market instructions and SPL balances.
//! The fee payer is also one of six distinct candidate signers; failed fees
//! are excluded from the protected account snapshot.

use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, Market},
    ID,
};
use litesvm::{types::FailedTransactionMetadata, types::TransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction,
    program_fixture::{load_market, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, TOKEN},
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
const GROSS: u64 = 400_001;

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

struct Fixture {
    svm: LiteSVM,
    roles: RoleKeys,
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
    nonce: u64,
}

impl Fixture {
    fn new() -> Self {
        let (mut svm, _) = load_market();
        let roles = RoleKeys::new();
        for role in Role::ALL {
            let key = Self::role_key(&roles, role).pubkey();
            svm.airdrop(&key, 10_000_000_000)
                .expect("fund distinct local signer");
        }
        let tokens = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &roles.payer,
            Some(&roles.admin.pubkey()),
            &roles.admin.pubkey(),
            1_500_000,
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
        let position = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                roles.payer.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
        let mut fixture = Self {
            svm,
            roles,
            mint: tokens.mint,
            source: tokens.source,
            treasury: tokens.destination,
            config,
            referral_vault,
            program_data,
            market,
            active_slot,
            vault,
            position,
            nonce: 0,
        };
        fixture.init_config();
        fixture.create_market();
        fixture.open_position();
        fixture.buy();
        fixture.pause();
        assert_eq!(fixture.market_state().status, state::status::PAUSED);
        assert!(fixture.market_state().outcomes[0].s > 0);
        fixture
    }

    fn role_key(roles: &RoleKeys, role: Role) -> &Keypair {
        match role {
            Role::Admin => &roles.admin,
            Role::Creator => &roles.creator,
            Role::Resolver => &roles.resolver,
            Role::Pauser => &roles.pauser,
            Role::Payer => &roles.payer,
            Role::Random => &roles.random,
        }
    }

    fn key(&self, role: Role) -> Pubkey {
        Self::role_key(&self.roles, role).pubkey()
    }

    fn event_authority() -> Pubkey {
        Pubkey::find_program_address(&[b"__event_authority"], &ID).0
    }

    fn create_args() -> CreateMarketArgs {
        CreateMarketArgs {
            source_id: 4,
            fixture_id: 89,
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
            &[Self::role_key(&self.roles, role)],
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
            .expect("admin initializes Config");
    }

    fn create_market(&mut self) {
        let ix = Instruction {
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
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket {
                args: Self::create_args(),
            }
            .data(),
        };
        self.send(Role::Creator, ix).expect("creator opens market");
    }

    fn open_position(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: self.roles.payer.pubkey(),
                market: self.market,
                authority: self.roles.payer.pubkey(),
                position: self.position,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        };
        self.send(Role::Payer, ix)
            .expect("payer opens own position");
    }

    fn buy(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: self.market,
                position: self.position,
                buyer: self.roles.payer.pubkey(),
                buyer_token: self.source,
                vault: self.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: None,
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome: 0,
                gross: GROSS,
                min_shares: 1,
                expected_epoch: 0,
                client_intent_id: [11; 16],
                referrer: None,
            }
            .data(),
        };
        self.send(Role::Payer, ix)
            .expect("payer buys winner shares");
    }

    fn pause(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market: self.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        };
        self.send(Role::Pauser, ix).expect("pauser freezes market");
    }

    fn market_state(&self) -> Market {
        let account = self.svm.get_account(&self.market).expect("Market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("Market deserializes")
    }

    /// Program accounts, the ActiveSlot, and all SPL balances must roll back.
    fn protected_state(&self) -> Vec<Option<(u64, Pubkey, Vec<u8>)>> {
        [
            self.config,
            self.referral_vault,
            self.source,
            self.treasury,
            self.market,
            self.active_slot,
            self.vault,
            self.position,
        ]
        .into_iter()
        .map(|key| {
            self.svm
                .get_account(&key)
                .map(|account| (account.lamports, account.owner, account.data))
        })
        .collect()
    }

    fn resolve_ix(&self, role: Role) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Resolve {
                config: self.config,
                market: self.market,
                active_slot: self.active_slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.key(role),
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resolve {
                expected_lifecycle_seq: self.market_state().lifecycle_seq,
                outcome: 0,
                resolution_ref: [12; 32],
            }
            .data(),
        }
    }

    fn withdraw_ix(&self, role: Role, amount: u64) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::WithdrawTreasury {
                config: self.config,
                market: self.market,
                admin: self.key(role),
                vault: self.vault,
                destination: self.treasury,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: Self::event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::WithdrawTreasury { amount }.data(),
        }
    }
}

fn assert_wrong_roles(f: &mut Fixture, rightful: Role, resolve: bool, error_code: u32) {
    for role in Role::ALL {
        if role == rightful {
            continue;
        }
        let before = f.protected_state();
        let ix = if resolve {
            f.resolve_ix(role)
        } else {
            f.withdraw_ix(role, 1)
        };
        let failure = f.send(role, ix).expect_err("wrong role must be rejected");
        assert_eq!(
            failure.err,
            TransactionError::InstructionError(2, InstructionError::Custom(error_code)),
            "wrong role {role:?}: {failure:?}"
        );
        assert_eq!(f.protected_state(), before, "wrong role {role:?}");
    }
}

#[test]
fn role_confusion_matrix_cp5() {
    let mut f = Fixture::new();
    let distinct: HashSet<_> = Role::ALL.into_iter().map(|role| f.key(role)).collect();
    assert_eq!(distinct.len(), 6, "six independent role keypairs");
    assert!(f.svm.get_account(&f.active_slot).is_some());

    // Five distinct non-resolvers cannot close the slot or alter money state.
    assert_wrong_roles(&mut f, Role::Resolver, true, 6507);
    let ix = f.resolve_ix(Role::Resolver);
    f.send(Role::Resolver, ix)
        .expect("configured resolver resolves with winner shares");
    assert_eq!(f.market_state().status, state::status::RESOLVED);
    assert!(f.svm.get_account(&f.active_slot).is_none());

    // Five distinct non-admins cannot move the market's available fee.
    assert_wrong_roles(&mut f, Role::Admin, false, 6701);
    let before_market = f.market_state();
    let before_vault = token_amount(&f.svm, &f.vault);
    let before_treasury = token_amount(&f.svm, &f.treasury);
    let ix = f.withdraw_ix(Role::Admin, 1);
    f.send(Role::Admin, ix)
        .expect("configured admin withdraws one fee micro-unit");
    assert_eq!(
        f.market_state().treasury_withdrawn,
        before_market.treasury_withdrawn + 1
    );
    assert_eq!(token_amount(&f.svm, &f.vault), before_vault - 1);
    assert_eq!(token_amount(&f.svm, &f.treasury), before_treasury + 1);
    assert!(f.svm.get_account(&f.active_slot).is_none());
}
