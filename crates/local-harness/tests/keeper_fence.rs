//! CP6 atomic revocation races against the actual market SBF artifact.

use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    state::{self, status, ActiveSlot, Config, Market},
    ID,
};
use litesvm::{types::FailedTransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction, program_fixture::load_market, send_legacy_transaction,
    token_fixture::create_classic_token_accounts, RoleKeys,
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
    config: Pubkey,
    market: Pubkey,
    active_slot: Pubkey,
    elf_sha256: String,
    nonce: u64,
}

enum Role {
    Pauser,
    Resolver,
}

impl Fixture {
    fn new(initial_status: u8) -> Self {
        let (mut svm, elf) = load_market();
        let elf_sha256 = format!("{:x}", <sha2::Sha256 as sha2::Digest>::digest(&elf));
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
        let (_vault, vault_bump) =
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
        Self {
            svm,
            keys,
            config,
            market,
            active_slot,
            elf_sha256,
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
}

fn assert_code(failure: FailedTransactionMetadata, code: u32) {
    assert!(
        matches!(failure.err, TransactionError::InstructionError(2, InstructionError::Custom(found)) if found == code),
        "expected exact program error {code} after ComputeBudget: {failure:?}"
    );
}

impl Fixture {
    fn context(&self) -> market_client::transaction::FenceContext {
        market_client::transaction::FenceContext {
            config: self.config,
            market: self.market,
            pauser_authority: self.keys.pauser.pubkey(),
            expected_lifecycle_seq: 0,
        }
    }
    fn fence(&self) -> market_client::transaction::CheckedLegacyTransaction {
        market_client::transaction::build_fence_transaction(
            self.svm.latest_blockhash(),
            &self.keys.payer,
            &self.keys.pauser,
            &self.context(),
            99,
        )
        .unwrap()
    }
    fn resolve_ix(&self) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Resolve {
                config: self.config,
                market: self.market,
                active_slot: self.active_slot,
                rent_refund_to: self.keys.admin.pubkey(),
                resolver: self.keys.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resolve {
                expected_lifecycle_seq: 0,
                outcome: 0,
                resolution_ref: [5; 32],
            }
            .data(),
        }
    }
}

#[test]
fn fence_first_invalidates_old_resume_resolve_void() {
    for action in 0..3 {
        let mut f = Fixture::new(status::PAUSED);
        let old = match action {
            0 => f.resume_ix(f.keys.pauser.pubkey(), 0),
            1 => f.resolve_ix(),
            _ => f.void_ix(f.keys.resolver.pubkey(), 0, 2),
        };
        let signer = if action == 0 {
            &f.keys.pauser
        } else {
            &f.keys.resolver
        };
        // Both competing packets are signed before either executes.
        let old_packet =
            build_legacy_transaction(&f.svm, &f.keys.payer, &[signer], &[old], 60_000, 17).unwrap();
        let fence = f.fence();
        let bytes = fence.packet_bytes().len();
        let signatures = fence.transaction().signatures.len();
        let metadata = f.svm.send_transaction(fence.into_transaction()).unwrap();
        println!(
            "FENCE simulated CU={} bytes={} signatures={} ELF={}",
            metadata.compute_units_consumed, bytes, signatures, f.elf_sha256
        );
        assert_eq!(
            (
                f.read_market().status,
                f.read_market().lifecycle_seq,
                f.read_market().epoch
            ),
            (status::PAUSED, 2, 1)
        );
        assert_code(
            f.svm
                .send_transaction(old_packet.into_transaction())
                .unwrap_err(),
            6501,
        );
        assert_eq!(f.read_market().lifecycle_seq, 2);
    }
}

#[test]
fn old_resume_first_is_reconciled_then_paused() {
    let mut f = Fixture::new(status::PAUSED);
    let fence = f.fence();
    f.send(Role::Pauser, f.resume_ix(f.keys.pauser.pubkey(), 0))
        .unwrap();
    let before = f.svm.get_account(&f.market).unwrap().data;
    assert_code(
        f.svm
            .send_transaction(fence.into_transaction())
            .unwrap_err(),
        6500,
    );
    assert_eq!(f.svm.get_account(&f.market).unwrap().data, before);
    assert_eq!(f.read_market().status, status::OPEN);
    f.send(Role::Pauser, f.pause_ix(f.keys.pauser.pubkey()))
        .unwrap();
    assert_eq!(
        (f.read_market().status, f.read_market().lifecycle_seq),
        (status::PAUSED, 2)
    );
}

#[test]
fn old_terminal_first_remains_incident() {
    for resolved in [false, true] {
        let mut f = Fixture::new(status::PAUSED);
        let mut market = f.read_market();
        market.k = 2;
        market.outcomes[0].s = 1;
        seed_program_account(&mut f.svm, f.market, &market);
        let fence = f.fence();
        let old = if resolved {
            f.resolve_ix()
        } else {
            f.void_ix(f.keys.resolver.pubkey(), 0, 2)
        };
        f.send(Role::Resolver, old).unwrap();
        let terminal = f.svm.get_account(&f.market).unwrap().data;
        let expected = if resolved {
            status::RESOLVED
        } else {
            status::VOID
        };
        assert_eq!(f.read_market().status, expected);
        assert_code(
            f.svm
                .send_transaction(fence.into_transaction())
                .unwrap_err(),
            6500,
        );
        assert_eq!(
            f.svm.get_account(&f.market).unwrap().data,
            terminal,
            "terminal conflict must remain evidence for keeper incident/STOP"
        );
        assert!(f.svm.get_account(&f.active_slot).is_none());
    }
}

#[test]
fn extend_race_does_not_reopen_paused() {
    for extend_first in [false, true] {
        let mut f = Fixture::new(status::PAUSED);
        let fence = f.fence();
        let ix = f.extend_ix(f.keys.pauser.pubkey(), 100);
        let old =
            build_legacy_transaction(&f.svm, &f.keys.payer, &[&f.keys.pauser], &[ix], 60_000, 18)
                .unwrap();
        if extend_first {
            f.svm.send_transaction(old.into_transaction()).unwrap();
            f.svm.send_transaction(fence.into_transaction()).unwrap();
        } else {
            f.svm.send_transaction(fence.into_transaction()).unwrap();
            f.svm.send_transaction(old.into_transaction()).unwrap();
        }
        assert_eq!(
            (
                f.read_market().status,
                f.read_market().lifecycle_seq,
                f.read_market().epoch,
                f.read_market().admission_deadline_slot
            ),
            (status::PAUSED, 2, 1, 100)
        );
    }
}
