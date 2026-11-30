//! CP4 lifecycle transitions against the local SBF program, including CPI events.

use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    state::{self, status, ActiveSlot, Config, Market},
    ID,
};
use litesvm::{types::FailedTransactionMetadata, types::TransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction, program_fixture::load_market, send_legacy_transaction, RoleKeys,
};
use solana_account::Account;
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::Pubkey;
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

fn seed<T: AccountSerialize>(svm: &mut LiteSVM, key: Pubkey, state: &T) {
    let mut data = Vec::new();
    state.try_serialize(&mut data).expect("serialize account");
    svm.set_account(
        key,
        Account {
            lamports: 5_000_000,
            data,
            owner: ID,
            executable: false,
            rent_epoch: 0,
        },
    )
    .expect("seed program account");
}

fn event_count(meta: &TransactionMetadata) -> usize {
    meta.inner_instructions
        .iter()
        .flatten()
        .filter(|inner| {
            inner
                .instruction
                .data
                .starts_with(anchor_lang::event::EVENT_IX_TAG_LE)
        })
        .count()
}

fn assert_code(failure: FailedTransactionMetadata, code: u32) {
    assert_eq!(
        failure.err,
        TransactionError::InstructionError(2, InstructionError::Custom(code)),
        "exact program error after two ComputeBudget instructions: {failure:?}"
    );
}

#[derive(Clone, Copy)]
enum Role {
    Admin,
    Creator,
    Resolver,
    Pauser,
    Payer,
    Random,
}

#[derive(Clone, Copy)]
struct MarketKeys {
    market: Pubkey,
    slot: Pubkey,
}

struct Fixture {
    svm: LiteSVM,
    roles: RoleKeys,
    config: Pubkey,
    first: MarketKeys,
    nonce: u64,
}

impl Fixture {
    fn new(initial_status: u8) -> Self {
        let (mut svm, _) = load_market();
        let roles = RoleKeys::new();
        svm.airdrop(&roles.payer.pubkey(), 10_000_000_000)
            .expect("fund local fee payer");
        svm.airdrop(&roles.admin.pubkey(), 10_000_000)
            .expect("fund rent recipient");
        let (config, bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID);
        seed(
            &mut svm,
            config,
            &Config {
                version: state::ACCOUNT_VERSION,
                bump,
                admin: roles.admin.pubkey(),
                creator_authority: roles.creator.pubkey(),
                resolver_authority: roles.resolver.pubkey(),
                pauser_authority: roles.pauser.pubkey(),
                ..Config::default()
            },
        );
        let first = Self::add_market_to(&mut svm, roles.admin.pubkey(), 9, initial_status);
        Self {
            svm,
            roles,
            config,
            first,
            nonce: 0,
        }
    }

    fn add_market_to(
        svm: &mut LiteSVM,
        rent_refund_to: Pubkey,
        id: u8,
        initial_status: u8,
    ) -> MarketKeys {
        let market_id = [id; 32];
        let question_key = [id; 32];
        let (market, bump) = Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID);
        let (slot, slot_bump) = Pubkey::find_program_address(
            &[
                state::seeds::ACTIVE_SLOT,
                &[1],
                &77_u64.to_le_bytes(),
                &2_u16.to_le_bytes(),
                &question_key,
            ],
            &ID,
        );
        let (lifecycle_seq, event_seq) = match initial_status {
            status::OPEN => (0, 1),
            status::PAUSED => (1, 2),
            _ => (2, 3),
        };
        seed(
            svm,
            market,
            &Market {
                version: state::ACCOUNT_VERSION,
                bump,
                market_id,
                status: initial_status,
                lifecycle_seq,
                event_seq,
                source_id: 1,
                fixture_id: 77,
                template_id: 2,
                question_key,
                ..Market::default()
            },
        );
        seed(
            svm,
            slot,
            &ActiveSlot {
                version: state::ACCOUNT_VERSION,
                bump: slot_bump,
                market,
                rent_refund_to,
                ..ActiveSlot::default()
            },
        );
        MarketKeys { market, slot }
    }

    fn add_market(&mut self, id: u8, initial_status: u8) -> MarketKeys {
        Self::add_market_to(&mut self.svm, self.roles.admin.pubkey(), id, initial_status)
    }

    fn key(&self, role: Role) -> Pubkey {
        match role {
            Role::Admin => self.roles.admin.pubkey(),
            Role::Creator => self.roles.creator.pubkey(),
            Role::Resolver => self.roles.resolver.pubkey(),
            Role::Pauser => self.roles.pauser.pubkey(),
            Role::Payer => self.roles.payer.pubkey(),
            Role::Random => self.roles.random.pubkey(),
        }
    }

    #[allow(clippy::result_large_err)]
    fn send(
        &mut self,
        role: Role,
        instructions: &[Instruction],
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let signer: &Keypair = match role {
            Role::Admin => &self.roles.admin,
            Role::Creator => &self.roles.creator,
            Role::Resolver => &self.roles.resolver,
            Role::Pauser => &self.roles.pauser,
            Role::Payer => &self.roles.payer,
            Role::Random => &self.roles.random,
        };
        let checked = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[signer],
            instructions,
            1_400_000,
            self.nonce,
        )
        .expect("signed local packet under 1232 bytes");
        send_legacy_transaction(&mut self.svm, checked)
    }

    fn read(&self, keys: MarketKeys) -> Market {
        let account = self.svm.get_account(&keys.market).expect("market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("market account")
    }

    fn write(&mut self, keys: MarketKeys, market: &Market) {
        seed(&mut self.svm, keys.market, market);
    }

    fn pause(&self, keys: MarketKeys, role: Role) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market: keys.market,
                pauser: self.key(role),
                event_authority: Pubkey::find_program_address(&[b"__event_authority"], &ID).0,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        }
    }

    fn resume(&self, keys: MarketKeys, role: Role, expected_lifecycle_seq: u64) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Resume {
                config: self.config,
                market: keys.market,
                pauser: self.key(role),
                event_authority: Pubkey::find_program_address(&[b"__event_authority"], &ID).0,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resume {
                expected_lifecycle_seq,
            }
            .data(),
        }
    }

    fn extend(&self, keys: MarketKeys, role: Role, new_deadline_slot: u64) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::ExtendAdmission {
                config: self.config,
                market: keys.market,
                pauser: self.key(role),
                event_authority: Pubkey::find_program_address(&[b"__event_authority"], &ID).0,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::ExtendAdmission { new_deadline_slot }.data(),
        }
    }

    fn void(
        &self,
        keys: MarketKeys,
        role: Role,
        expected_lifecycle_seq: u64,
        reason: u8,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Void {
                config: self.config,
                market: keys.market,
                active_slot: keys.slot,
                rent_refund_to: self.roles.admin.pubkey(),
                resolver: self.key(role),
                event_authority: Pubkey::find_program_address(&[b"__event_authority"], &ID).0,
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

#[test]
fn pause_resume_unauthorized() {
    // All statuses check the signer before deciding whether pause is a no-op.
    for initial in [status::OPEN, status::PAUSED, status::RESOLVED, status::VOID] {
        let mut f = Fixture::new(initial);
        let before = f.read(f.first);
        for role in [
            Role::Admin,
            Role::Creator,
            Role::Resolver,
            Role::Payer,
            Role::Random,
        ] {
            let ix = f.pause(f.first, role);
            assert_code(f.send(role, &[ix]).unwrap_err(), 6506);
            let after = f.read(f.first);
            assert_eq!(
                (after.status, after.lifecycle_seq, after.event_seq),
                (before.status, before.lifecycle_seq, before.event_seq)
            );
        }
        let ix = f.pause(f.first, Role::Pauser);
        f.send(Role::Pauser, &[ix])
            .expect("same instruction with valid pauser");
    }

    for initial in [status::OPEN, status::PAUSED, status::RESOLVED, status::VOID] {
        let mut f = Fixture::new(initial);
        for role in [
            Role::Admin,
            Role::Creator,
            Role::Resolver,
            Role::Payer,
            Role::Random,
        ] {
            let ix = f.resume(f.first, role, f.read(f.first).lifecycle_seq);
            assert_code(f.send(role, &[ix]).unwrap_err(), 6506);
        }
        if initial == status::PAUSED {
            let ix = f.resume(f.first, Role::Pauser, 1);
            f.send(Role::Pauser, &[ix])
                .expect("valid pauser resumes PAUSED");
        }
    }
}

// inventory: positive
#[test]
fn pause_idempotent_on_paused_or_terminal() {
    for initial in [status::PAUSED, status::RESOLVED, status::VOID] {
        let mut f = Fixture::new(initial);
        let before = f.read(f.first);
        let ix = f.pause(f.first, Role::Pauser);
        let meta = f.send(Role::Pauser, &[ix]).expect("idempotent pause");
        let after = f.read(f.first);
        assert_eq!(event_count(&meta), 0, "no emit_cpi for status {initial}");
        assert_eq!(
            (
                after.status,
                after.epoch,
                after.lifecycle_seq,
                after.event_seq
            ),
            (
                before.status,
                before.epoch,
                before.lifecycle_seq,
                before.event_seq
            )
        );
    }
    let mut f = Fixture::new(status::OPEN);
    let ix = f.pause(f.first, Role::Pauser);
    let meta = f.send(Role::Pauser, &[ix]).expect("OPEN pauses");
    assert_eq!(event_count(&meta), 1, "transition emits one Paused");
    assert_eq!(
        (f.read(f.first).lifecycle_seq, f.read(f.first).event_seq),
        (1, 2)
    );
    let ix = f.pause(f.first, Role::Pauser);
    let meta = f.send(Role::Pauser, &[ix]).expect("repeat pause");
    assert_eq!(event_count(&meta), 0, "repeat emits no event");
    assert_eq!(
        (f.read(f.first).lifecycle_seq, f.read(f.first).event_seq),
        (1, 2)
    );
}

#[test]
fn resume_from_open_rejected() {
    let mut f = Fixture::new(status::OPEN);
    let ix = f.resume(f.first, Role::Pauser, 0);
    assert_code(f.send(Role::Pauser, &[ix]).unwrap_err(), 6500);
    assert_eq!(f.read(f.first).epoch, 0);
    let ix = f.pause(f.first, Role::Pauser);
    f.send(Role::Pauser, &[ix]).expect("positive pause");
    let ix = f.resume(f.first, Role::Pauser, 1);
    f.send(Role::Pauser, &[ix])
        .expect("positive resume from PAUSED");
    assert_eq!(
        (f.read(f.first).status, f.read(f.first).epoch),
        (status::OPEN, 1)
    );
}

#[test]
fn resume_from_terminal_rejected() {
    for initial in [status::RESOLVED, status::VOID] {
        let mut f = Fixture::new(initial);
        let before = f.read(f.first);
        let ix = f.resume(f.first, Role::Pauser, before.lifecycle_seq);
        assert_code(f.send(Role::Pauser, &[ix]).unwrap_err(), 6500);
        let after = f.read(f.first);
        assert_eq!(
            (
                after.status,
                after.epoch,
                after.lifecycle_seq,
                after.event_seq
            ),
            (
                before.status,
                before.epoch,
                before.lifecycle_seq,
                before.event_seq
            )
        );
    }
    let mut f = Fixture::new(status::PAUSED);
    let ix = f.resume(f.first, Role::Pauser, 1);
    f.send(Role::Pauser, &[ix])
        .expect("same builder succeeds in PAUSED");
}

#[test]
fn void_rejects_non_resolver() {
    let mut f = Fixture::new(status::PAUSED);
    let before = f.read(f.first);
    let rent_before = f.svm.get_account(&f.roles.admin.pubkey()).unwrap().lamports;
    for role in [
        Role::Admin,
        Role::Creator,
        Role::Pauser,
        Role::Payer,
        Role::Random,
    ] {
        let ix = f.void(f.first, role, 1, 2);
        assert_code(f.send(role, &[ix]).unwrap_err(), 6507);
        let after = f.read(f.first);
        assert_eq!(
            (after.status, after.lifecycle_seq, after.event_seq),
            (before.status, before.lifecycle_seq, before.event_seq)
        );
        assert!(f.svm.get_account(&f.first.slot).is_some());
        assert_eq!(
            f.svm.get_account(&f.roles.admin.pubkey()).unwrap().lamports,
            rent_before
        );
    }
    let ix = f.void(f.first, Role::Resolver, 1, 2);
    let meta = f
        .send(Role::Resolver, &[ix])
        .expect("resolver positive control");
    assert_eq!(event_count(&meta), 1);
    assert_eq!(f.read(f.first).status, status::VOID);
    assert!(f.svm.get_account(&f.first.slot).is_none());
}

#[test]
fn lifecycle_cas_stale_seq_rejected() {
    let mut f = Fixture::new(status::PAUSED);
    for stale in [0, 2] {
        let ix = f.resume(f.first, Role::Pauser, stale);
        assert_code(f.send(Role::Pauser, &[ix]).unwrap_err(), 6501);
        let ix = f.void(f.first, Role::Resolver, stale, 2);
        assert_code(f.send(Role::Resolver, &[ix]).unwrap_err(), 6501);
        assert_eq!(
            (f.read(f.first).status, f.read(f.first).lifecycle_seq),
            (status::PAUSED, 1)
        );
        assert!(f.svm.get_account(&f.first.slot).is_some());
    }
    let ix = f.resume(f.first, Role::Pauser, 1);
    f.send(Role::Pauser, &[ix]).expect("current CAS succeeds");
    assert_eq!(
        (f.read(f.first).epoch, f.read(f.first).lifecycle_seq),
        (1, 2)
    );
    let mut v = Fixture::new(status::PAUSED);
    let ix = v.void(v.first, Role::Resolver, 1, 2);
    v.send(Role::Resolver, &[ix])
        .expect("current VOID CAS succeeds");
    assert_eq!(v.read(v.first).lifecycle_seq, 2);
}

#[test]
fn stale_resume_after_pause_resume_pause_rejected() {
    let mut f = Fixture::new(status::OPEN);
    let ix = f.pause(f.first, Role::Pauser);
    f.send(Role::Pauser, &[ix]).expect("first pause");
    let ix = f.resume(f.first, Role::Pauser, 1);
    f.send(Role::Pauser, &[ix]).expect("first resume");
    let ix = f.pause(f.first, Role::Pauser);
    f.send(Role::Pauser, &[ix]).expect("second pause");
    assert_eq!(
        (
            f.read(f.first).status,
            f.read(f.first).epoch,
            f.read(f.first).lifecycle_seq
        ),
        (status::PAUSED, 1, 3)
    );
    let ix = f.resume(f.first, Role::Pauser, 1);
    assert_code(f.send(Role::Pauser, &[ix]).unwrap_err(), 6501);
    let ix = f.resume(f.first, Role::Pauser, 3);
    f.send(Role::Pauser, &[ix]).expect("new CAS succeeds");
    assert_eq!(
        (f.read(f.first).epoch, f.read(f.first).lifecycle_seq),
        (2, 4)
    );
}

#[test]
fn extend_admission_monotonic() {
    let mut f = Fixture::new(status::OPEN);
    f.svm.warp_to_slot(100);
    let ix = f.extend(f.first, Role::Pauser, 120);
    let meta = f.send(Role::Pauser, &[ix]).expect("first deadline");
    assert_eq!(event_count(&meta), 1);
    assert_eq!(
        (
            f.read(f.first).admission_deadline_slot,
            f.read(f.first).event_seq
        ),
        (120, 2)
    );
    for invalid in [99, 100, 119] {
        let ix = f.extend(f.first, Role::Pauser, invalid);
        assert_code(f.send(Role::Pauser, &[ix]).unwrap_err(), 6502);
        assert_eq!(
            (
                f.read(f.first).admission_deadline_slot,
                f.read(f.first).event_seq
            ),
            (120, 2)
        );
    }
    let ix = f.extend(f.first, Role::Pauser, 120);
    f.send(Role::Pauser, &[ix])
        .expect("equal deadline allowed while future");
    let ix = f.extend(f.first, Role::Pauser, 121);
    f.send(Role::Pauser, &[ix]).expect("monotonic extension");
    assert_eq!(
        (
            f.read(f.first).admission_deadline_slot,
            f.read(f.first).event_seq
        ),
        (121, 4)
    );
}

#[test]
fn extend_admission_unauthorized() {
    for initial in [status::OPEN, status::PAUSED, status::RESOLVED, status::VOID] {
        let mut f = Fixture::new(initial);
        f.svm.warp_to_slot(100);
        for role in [
            Role::Admin,
            Role::Creator,
            Role::Resolver,
            Role::Payer,
            Role::Random,
        ] {
            let ix = f.extend(f.first, role, 200);
            assert_code(f.send(role, &[ix]).unwrap_err(), 6506);
            assert_eq!(f.read(f.first).admission_deadline_slot, 0);
        }
        if initial == status::OPEN || initial == status::PAUSED {
            let ix = f.extend(f.first, Role::Pauser, 200);
            f.send(Role::Pauser, &[ix])
                .expect("authorized positive control");
            assert_eq!(f.read(f.first).admission_deadline_slot, 200);
        }
    }
}

#[test]
fn extend_admission_after_expiry_on_open_rejected() {
    let mut f = Fixture::new(status::OPEN);
    f.svm.warp_to_slot(100);
    let mut market = f.read(f.first);
    market.admission_deadline_slot = 100;
    f.write(f.first, &market);
    let ix = f.extend(f.first, Role::Pauser, 101);
    f.send(Role::Pauser, &[ix])
        .expect("slot equals deadline is allowed");
    f.svm.warp_to_slot(102);
    let ix = f.extend(f.first, Role::Pauser, 103);
    assert_code(f.send(Role::Pauser, &[ix]).unwrap_err(), 6503);
    assert_eq!(f.read(f.first).admission_deadline_slot, 101);
    let ix = f.pause(f.first, Role::Pauser);
    f.send(Role::Pauser, &[ix]).expect("pause after expiry");
    let ix = f.extend(f.first, Role::Pauser, 103);
    f.send(Role::Pauser, &[ix]).expect("paused may extend");
    let ix = f.resume(f.first, Role::Pauser, 1);
    f.send(Role::Pauser, &[ix])
        .expect("resume with fresh epoch");
    assert_eq!(
        (f.read(f.first).status, f.read(f.first).epoch),
        (status::OPEN, 1)
    );
}

#[test]
fn extend_admission_from_terminal_rejected() {
    for initial in [status::RESOLVED, status::VOID] {
        let mut f = Fixture::new(initial);
        f.svm.warp_to_slot(100);
        let before = f.read(f.first);
        let ix = f.extend(f.first, Role::Pauser, 200);
        assert_code(f.send(Role::Pauser, &[ix]).unwrap_err(), 6500);
        let after = f.read(f.first);
        assert_eq!(
            (after.admission_deadline_slot, after.event_seq),
            (before.admission_deadline_slot, before.event_seq)
        );
    }
    let mut f = Fixture::new(status::PAUSED);
    f.svm.warp_to_slot(100);
    let ix = f.extend(f.first, Role::Pauser, 200);
    f.send(Role::Pauser, &[ix])
        .expect("PAUSED positive control");
}

// inventory: positive
#[test]
fn multi_market_pause_one_already_paused_still_pauses_others() {
    let mut f = Fixture::new(status::PAUSED);
    let second = f.add_market(10, status::OPEN);
    let first_before = f.read(f.first);
    let instructions = [
        f.pause(f.first, Role::Pauser),
        f.pause(second, Role::Pauser),
    ];
    let meta = f
        .send(Role::Pauser, &instructions)
        .expect("one already paused must not roll back batch");
    assert_eq!(event_count(&meta), 1, "only the OPEN market emits Paused");
    let first_after = f.read(f.first);
    let second_after = f.read(second);
    assert_eq!(
        (
            first_after.status,
            first_after.lifecycle_seq,
            first_after.event_seq
        ),
        (
            first_before.status,
            first_before.lifecycle_seq,
            first_before.event_seq
        )
    );
    assert_eq!(
        (
            second_after.status,
            second_after.lifecycle_seq,
            second_after.event_seq
        ),
        (status::PAUSED, 1, 2)
    );
    let third = f.add_market(11, status::OPEN);
    let ix = f.pause(third, Role::Pauser);
    f.send(Role::Pauser, &[ix])
        .expect("single-market positive control");
    assert_eq!(f.read(third).status, status::PAUSED);
}

// inventory: positive
#[test]
fn multi_market_pause_single_tx() {
    let mut f = Fixture::new(status::OPEN);
    let second = f.add_market(10, status::OPEN);
    let instructions = [
        f.pause(f.first, Role::Pauser),
        f.pause(second, Role::Pauser),
    ];
    let meta = f
        .send(Role::Pauser, &instructions)
        .expect("two OPEN markets pause in one transaction");
    assert_eq!(event_count(&meta), 2, "one Paused event per market");
    for keys in [f.first, second] {
        let market = f.read(keys);
        assert_eq!(
            (market.status, market.lifecycle_seq, market.event_seq),
            (status::PAUSED, 1, 2)
        );
    }
}

#[test]
fn void_only_from_paused() {
    let mut f = Fixture::new(status::OPEN);
    let ix = f.void(f.first, Role::Resolver, 0, 2);
    assert_code(f.send(Role::Resolver, &[ix]).unwrap_err(), 6500);
    assert!(f.svm.get_account(&f.first.slot).is_some());
    let ix = f.pause(f.first, Role::Pauser);
    f.send(Role::Pauser, &[ix]).expect("pause positive control");
    let ix = f.void(f.first, Role::Resolver, 1, 2);
    f.send(Role::Resolver, &[ix]).expect("VOID from PAUSED");
    assert_eq!(f.read(f.first).status, status::VOID);
}

#[test]
fn void_invalid_reason_rejected() {
    for reason in [0, 1, 5, u8::MAX] {
        let mut f = Fixture::new(status::PAUSED);
        let ix = f.void(f.first, Role::Resolver, 1, reason);
        assert_code(f.send(Role::Resolver, &[ix]).unwrap_err(), 6504);
        assert_eq!(f.read(f.first).status, status::PAUSED);
        assert!(f.svm.get_account(&f.first.slot).is_some());
        let ix = f.void(f.first, Role::Resolver, 1, 2);
        f.send(Role::Resolver, &[ix])
            .expect("valid reason positive control");
    }
}
