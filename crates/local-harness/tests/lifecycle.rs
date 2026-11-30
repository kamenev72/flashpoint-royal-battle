//! CP4 local VM controls for lifecycle CAS, active-slot closure and VOID refunds.

use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    state::{self, status, ActiveSlot, Config, Market, Position},
    ID,
};
use litesvm::{types::FailedTransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction,
    program_fixture::load_market,
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount},
    RoleKeys,
};
use solana_account::Account;
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::Pubkey;
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

fn account_data<T: AccountSerialize>(state: &T) -> Vec<u8> {
    let mut data = Vec::new();
    state
        .try_serialize(&mut data)
        .expect("Anchor account serializes");
    data
}

fn seed_program_account<T: AccountSerialize>(svm: &mut LiteSVM, key: Pubkey, state: &T) {
    svm.set_account(
        key,
        Account {
            lamports: 5_000_000,
            data: account_data(state),
            owner: ID,
            executable: false,
            rent_epoch: 0,
        },
    )
    .expect("seed local account");
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

struct Fixture {
    svm: LiteSVM,
    keys: RoleKeys,
    authority: Keypair,
    config: Pubkey,
    market: Pubkey,
    active_slot: Pubkey,
    position: Pubkey,
    vault: Pubkey,
    destination: Pubkey,
    mint: Pubkey,
    nonce: u64,
}

enum Role {
    Pauser,
    Resolver,
    Random,
    Authority,
}

impl Fixture {
    fn new(initial_status: u8, gross_paid: u64, cashback: u64) -> Self {
        let (mut svm, _) = load_market();
        let keys = RoleKeys::new();
        let authority = Keypair::new();
        svm.airdrop(&keys.payer.pubkey(), 10_000_000_000)
            .expect("fund payer");
        svm.airdrop(&keys.admin.pubkey(), 1_000_000_000)
            .expect("fund rent recipient");
        let token = create_classic_token_accounts(
            &mut svm,
            &keys.payer,
            &keys.payer,
            &keys.payer,
            Some(&keys.payer.pubkey()),
            &authority.pubkey(),
            1_500_000,
        );

        let (config, config_bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID);
        let market_id = [9; 32];
        let (market, market_bump) =
            Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID);
        let source_id = 1_u8;
        let fixture_id = 77_u64;
        let template_id = 2_u16;
        let question_key = [3; 32];
        let (active_slot, slot_bump) = Pubkey::find_program_address(
            &[
                state::seeds::ACTIVE_SLOT,
                &[source_id],
                &fixture_id.to_le_bytes(),
                &template_id.to_le_bytes(),
                &question_key,
            ],
            &ID,
        );
        let (position, position_bump) = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                authority.pubkey().as_ref(),
            ],
            &ID,
        );
        let (vault, vault_bump) =
            Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID);

        seed_program_account(
            &mut svm,
            config,
            &Config {
                version: state::ACCOUNT_VERSION,
                bump: config_bump,
                admin: keys.admin.pubkey(),
                pauser_authority: keys.pauser.pubkey(),
                resolver_authority: keys.resolver.pubkey(),
                usdc_mint: token.mint,
                ..Config::default()
            },
        );
        seed_program_account(
            &mut svm,
            market,
            &Market {
                version: state::ACCOUNT_VERSION,
                bump: market_bump,
                vault_bump,
                market_id,
                status: initial_status,
                event_seq: 1,
                source_id,
                fixture_id,
                template_id,
                question_key,
                ..Market::default()
            },
        );
        seed_program_account(
            &mut svm,
            active_slot,
            &ActiveSlot {
                version: state::ACCOUNT_VERSION,
                bump: slot_bump,
                market,
                rent_refund_to: keys.admin.pubkey(),
                ..ActiveSlot::default()
            },
        );
        seed_program_account(
            &mut svm,
            position,
            &Position {
                version: state::ACCOUNT_VERSION,
                bump: position_bump,
                market,
                authority: authority.pubkey(),
                rent_refund_to: authority.pubkey(),
                gross_paid,
                cashback_accrued: cashback,
                ..Position::default()
            },
        );

        let mut vault_account = svm.get_account(&token.source).expect("SPL source");
        vault_account.data[32..64].copy_from_slice(market.as_ref());
        vault_account.data[64..72].copy_from_slice(&gross_paid.to_le_bytes());
        svm.set_account(vault, vault_account)
            .expect("seed PDA token vault");

        Self {
            svm,
            keys,
            authority,
            config,
            market,
            active_slot,
            position,
            vault,
            destination: token.destination,
            mint: token.mint,
            nonce: 0,
        }
    }

    #[allow(clippy::result_large_err)]
    fn send(
        &mut self,
        role: Role,
        ix: Instruction,
    ) -> Result<litesvm::types::TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let signer = match role {
            Role::Pauser => &self.keys.pauser,
            Role::Resolver => &self.keys.resolver,
            Role::Random => &self.keys.random,
            Role::Authority => &self.authority,
        };
        let checked = build_legacy_transaction(
            &self.svm,
            &self.keys.payer,
            &[signer],
            &[ix],
            1_400_000,
            self.nonce,
        )
        .expect("lifecycle transaction signed and under packet limit");
        send_legacy_transaction(&mut self.svm, checked)
    }

    fn read_market(&self) -> Market {
        let account = self.svm.get_account(&self.market).expect("market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("market account")
    }

    fn set_deadline(&mut self, deadline: u64) {
        let mut market = self.read_market();
        market.admission_deadline_slot = deadline;
        seed_program_account(&mut self.svm, self.market, &market);
    }

    fn read_position(&self) -> Position {
        let account = self
            .svm
            .get_account(&self.position)
            .expect("position exists");
        Position::try_deserialize(&mut account.data.as_slice()).expect("position account")
    }

    fn pause_ix(&self, signer: Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market: self.market,
                pauser: signer,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        }
    }

    fn resume_ix(&self, signer: Pubkey, expected_lifecycle_seq: u64) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Resume {
                config: self.config,
                market: self.market,
                pauser: signer,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resume {
                expected_lifecycle_seq,
            }
            .data(),
        }
    }

    fn extend_ix(&self, signer: Pubkey, new_deadline_slot: u64) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::ExtendAdmission {
                config: self.config,
                market: self.market,
                pauser: signer,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::ExtendAdmission { new_deadline_slot }.data(),
        }
    }

    fn void_ix(&self, signer: Pubkey, expected_lifecycle_seq: u64, reason: u8) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Void {
                config: self.config,
                market: self.market,
                active_slot: self.active_slot,
                rent_refund_to: self.keys.admin.pubkey(),
                resolver: signer,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Void {
                expected_lifecycle_seq,
                reason,
                resolution_ref: [4; 32],
            }
            .data(),
        }
    }

    fn settle_ix(&self, signer: Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: self.market,
                position: self.position,
                authority: signer,
                vault: self.vault,
                destination: self.destination,
                usdc_mint: self.mint,
                token_program: local_harness::token_fixture::TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SettlePosition {}.data(),
        }
    }
}

fn assert_code(failure: FailedTransactionMetadata, code: u32) {
    assert!(
        matches!(failure.err, TransactionError::InstructionError(2, InstructionError::Custom(found)) if found == code),
        "expected exact program error {code} after ComputeBudget: {failure:?}"
    );
}

#[test]
fn pause_idempotent_cas_and_void_close_in_local_vm() {
    let mut f = Fixture::new(status::OPEN, 0, 0);
    let pause = f.pause_ix(f.keys.pauser.pubkey());
    f.send(Role::Pauser, pause).expect("pauser pauses OPEN");
    assert_eq!(
        (
            f.read_market().status,
            f.read_market().lifecycle_seq,
            f.read_market().event_seq
        ),
        (status::PAUSED, 1, 2)
    );
    f.send(Role::Pauser, f.pause_ix(f.keys.pauser.pubkey()))
        .expect("second pause succeeds");
    assert_eq!(
        (f.read_market().lifecycle_seq, f.read_market().event_seq),
        (1, 2)
    );

    assert_code(
        f.send(Role::Random, f.pause_ix(f.keys.random.pubkey()))
            .unwrap_err(),
        6506,
    );
    assert_eq!(f.read_market().lifecycle_seq, 1);
    assert_code(
        f.send(Role::Pauser, f.resume_ix(f.keys.pauser.pubkey(), 0))
            .unwrap_err(),
        6501,
    );
    f.send(Role::Pauser, f.resume_ix(f.keys.pauser.pubkey(), 1))
        .expect("current CAS resumes");
    assert_eq!(
        (
            f.read_market().status,
            f.read_market().epoch,
            f.read_market().lifecycle_seq
        ),
        (status::OPEN, 1, 2)
    );
    f.send(Role::Pauser, f.pause_ix(f.keys.pauser.pubkey()))
        .expect("pause again");
    assert_code(
        f.send(Role::Resolver, f.void_ix(f.keys.resolver.pubkey(), 3, 1))
            .unwrap_err(),
        6504,
    );
    assert_code(
        f.send(Role::Resolver, f.void_ix(f.keys.resolver.pubkey(), 2, 2))
            .unwrap_err(),
        6501,
    );
    let refund_to_before = f.svm.get_account(&f.keys.admin.pubkey()).unwrap().lamports;
    f.send(Role::Resolver, f.void_ix(f.keys.resolver.pubkey(), 3, 2))
        .expect("resolver voids PAUSED");
    assert_eq!(
        (f.read_market().status, f.read_market().lifecycle_seq),
        (status::VOID, 4)
    );
    assert!(
        f.svm.get_account(&f.active_slot).is_none(),
        "Anchor close removes ActiveSlot"
    );
    assert_eq!(
        f.svm.get_account(&f.keys.admin.pubkey()).unwrap().lamports,
        refund_to_before + 5_000_000
    );
    let seq = f.read_market().lifecycle_seq;
    f.send(Role::Pauser, f.pause_ix(f.keys.pauser.pubkey()))
        .expect("terminal pause remains idempotent");
    assert_eq!(f.read_market().lifecycle_seq, seq);
    assert_code(
        f.send(Role::Pauser, f.resume_ix(f.keys.pauser.pubkey(), seq))
            .unwrap_err(),
        6500,
    );
}

#[test]
fn void_refunds_gross_once_without_cashback_in_local_vm() {
    let mut f = Fixture::new(status::PAUSED, 200, 1);
    assert_code(
        f.send(Role::Authority, f.settle_ix(f.authority.pubkey()))
            .unwrap_err(),
        6600,
    );
    assert_code(
        f.send(Role::Random, f.void_ix(f.keys.random.pubkey(), 0, 2))
            .unwrap_err(),
        6507,
    );
    f.send(Role::Resolver, f.void_ix(f.keys.resolver.pubkey(), 0, 2))
        .expect("resolver voids");
    assert_eq!(token_amount(&f.svm, &f.vault), 200);
    assert_eq!(token_amount(&f.svm, &f.destination), 0);
    f.send(Role::Authority, f.settle_ix(f.authority.pubkey()))
        .expect("owner refunds gross");
    assert_eq!(token_amount(&f.svm, &f.vault), 0);
    assert_eq!(token_amount(&f.svm, &f.destination), 200);
    assert_eq!(
        (f.read_market().paid_refunds, f.read_market().paid_cashback),
        (200, 0)
    );
    assert!(f.read_position().settled);
    assert_code(
        f.send(Role::Authority, f.settle_ix(f.authority.pubkey()))
            .unwrap_err(),
        6601,
    );
    assert_eq!(token_amount(&f.svm, &f.destination), 200);
}

#[test]
fn extend_admission_requires_pauser_and_expired_open_needs_pause() {
    let mut f = Fixture::new(status::OPEN, 0, 0);
    f.svm.warp_to_slot(100);
    f.set_deadline(101);
    assert_code(
        f.send(Role::Random, f.extend_ix(f.keys.random.pubkey(), 102))
            .unwrap_err(),
        6506,
    );
    f.send(Role::Pauser, f.extend_ix(f.keys.pauser.pubkey(), 101))
        .expect("deadline unchanged at slot before D");
    assert_eq!(
        (
            f.read_market().admission_deadline_slot,
            f.read_market().event_seq
        ),
        (101, 2)
    );
    assert_code(
        f.send(Role::Pauser, f.extend_ix(f.keys.pauser.pubkey(), 100))
            .unwrap_err(),
        6502,
    );

    f.svm.warp_to_slot(102);
    assert_code(
        f.send(Role::Pauser, f.extend_ix(f.keys.pauser.pubkey(), 103))
            .unwrap_err(),
        6503,
    );
    f.send(Role::Pauser, f.pause_ix(f.keys.pauser.pubkey()))
        .expect("pause after admission expires");
    f.send(Role::Pauser, f.extend_ix(f.keys.pauser.pubkey(), 103))
        .expect("paused market can extend");
    assert_eq!(f.read_market().admission_deadline_slot, 103);
    let seq = f.read_market().lifecycle_seq;
    f.send(Role::Pauser, f.resume_ix(f.keys.pauser.pubkey(), seq))
        .expect("resume advances epoch");
    assert_eq!(
        (f.read_market().status, f.read_market().epoch),
        (status::OPEN, 1)
    );
}
