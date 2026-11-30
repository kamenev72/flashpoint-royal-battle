use litesvm::LiteSVM;
use local_harness::{
    build_legacy_transaction, build_measured_legacy_transaction, cu, send_legacy_transaction,
    LegacyBuildError, RoleKeys,
};
use market_client::{accounts, claim_referral, open_referrer_ledger, sweep_referral, ID};
use solana_instruction::{AccountMeta, Instruction};
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const COMPUTE_BUDGET: Pubkey = pubkey!("ComputeBudget111111111111111111111111111111");

fn transfer(from: Pubkey, to: Pubkey, amount: u64) -> Instruction {
    let mut data = 2u32.to_le_bytes().to_vec(); // SystemInstruction::Transfer
    data.extend_from_slice(&amount.to_le_bytes());
    Instruction {
        program_id: SYSTEM,
        accounts: vec![AccountMeta::new(from, true), AccountMeta::new(to, false)],
        data,
    }
}

// inventory: positive
#[test]
fn builders_emit_no_compute_budget_ix() {
    let key = |n| Pubkey::new_from_array([n; 32]);
    let open = open_referrer_ledger(accounts::OpenReferrerLedger {
        payer: key(1),
        referrer: key(2),
        referrer_ledger: key(3),
        system_program: SYSTEM,
    });
    let sweep = sweep_referral(accounts::SweepReferral {
        config: key(1),
        market: key(2),
        referrer: key(3),
        referral_accrual: key(4),
        referrer_ledger: key(5),
        vault: key(6),
        referral_vault: key(7),
        usdc_mint: key(8),
        token_program: key(9),
        event_authority: key(10),
        program: ID,
    });
    let claim = claim_referral(
        accounts::ClaimReferral {
            config: key(1),
            referrer_ledger: key(2),
            referrer: key(3),
            referral_vault: key(4),
            recipient: key(5),
            usdc_mint: key(6),
            token_program: key(7),
            event_authority: key(8),
            program: ID,
        },
        10_000_000,
    );
    let instructions = [open, sweep, claim];
    assert_eq!(instructions.len(), 3);
    assert!(instructions.iter().all(|ix| ix.program_id == ID));
    assert!(instructions
        .iter()
        .all(|ix| ix.program_id != COMPUTE_BUDGET));
    assert!(instructions.iter().all(|ix| ix.data.len() >= 8));
    assert_eq!(instructions[0].accounts[0].pubkey, key(1));
    assert!(instructions[0].accounts[0].is_signer);
    assert_eq!(instructions[2].accounts[2].pubkey, key(3));
    assert!(instructions[2].accounts[2].is_signer);
}

#[test]
fn harness_roles_are_distinct() {
    let roles = RoleKeys::new();
    let keys = [
        roles.admin.pubkey(),
        roles.creator.pubkey(),
        roles.resolver.pubkey(),
        roles.pauser.pubkey(),
        roles.payer.pubkey(),
        roles.random.pubkey(),
    ];
    for (i, left) in keys.iter().enumerate() {
        for right in keys.iter().skip(i + 1) {
            assert_ne!(left, right, "role keys must not mask authority bugs");
        }
    }
}

#[test]
fn send_helper_rejects_oversized_tx() {
    let svm = LiteSVM::new();
    let payer = solana_keypair::Keypair::new();
    let oversized = Instruction {
        program_id: Pubkey::new_unique(),
        accounts: vec![],
        data: vec![0x5a; 1_200],
    };
    let error = build_legacy_transaction(&svm, &payer, &[], &[oversized], 200_000, 0)
        .expect_err("fully signed packet must be rejected before VM send");
    match error {
        LegacyBuildError::PacketTooLarge(packet) => {
            assert!(packet.actual_bytes > packet.max_bytes);
            assert_eq!(packet.max_bytes, 1232);
        }
        other => panic!("expected typed PacketTooLarge, got {other:?}"),
    }
}

#[test]
fn send_helper_accepts_1232_bytes_and_rejects_1233() {
    let svm = LiteSVM::new();
    let payer = solana_keypair::Keypair::new();
    let program_id = Pubkey::new_unique();
    let ix = |data_len| Instruction {
        program_id,
        accounts: vec![],
        data: vec![0x5a; data_len],
    };
    let baseline = build_legacy_transaction(&svm, &payer, &[], &[ix(1_000)], 200_000, 0)
        .expect("baseline packet fits")
        .packet_bytes()
        .len();
    let boundary_data_len = 1_000 + (1232 - baseline);
    let exact = build_legacy_transaction(&svm, &payer, &[], &[ix(boundary_data_len)], 200_000, 0)
        .expect("a 1232-byte packet is valid");
    assert_eq!(exact.packet_bytes().len(), 1232);
    let one_over =
        build_legacy_transaction(&svm, &payer, &[], &[ix(boundary_data_len + 1)], 200_000, 0)
            .expect_err("a 1233-byte packet must be rejected");
    assert!(
        matches!(one_over, LegacyBuildError::PacketTooLarge(packet) if packet.actual_bytes == 1233)
    );
}

#[test]
fn send_helper_requires_every_signer() {
    let svm = LiteSVM::new();
    let payer = solana_keypair::Keypair::new();
    let authority = solana_keypair::Keypair::new();
    let ix = Instruction {
        program_id: Pubkey::new_unique(),
        accounts: vec![AccountMeta::new_readonly(authority.pubkey(), true)],
        data: vec![],
    };
    let missing =
        build_legacy_transaction(&svm, &payer, &[], std::slice::from_ref(&ix), 200_000, 0)
            .expect_err("missing authority signature must be rejected");
    assert!(matches!(missing, LegacyBuildError::Signing(_)));
    let signed = build_legacy_transaction(&svm, &payer, &[&authority], &[ix], 200_000, 0)
        .expect("both signers are present");
    assert_eq!(signed.transaction().signatures.len(), 2);
    signed
        .transaction()
        .verify()
        .expect("all required signatures verify");
}

// inventory: positive
#[test]
fn send_helper_sets_compute_unit_limit() {
    let svm = LiteSVM::new();
    let payer = solana_keypair::Keypair::new();
    let checked =
        build_legacy_transaction(&svm, &payer, &[], &[], 321_000, 7).expect("small signed packet");
    let tx = checked.transaction();
    assert_eq!(tx.message.instructions.len(), 2);
    let limit = &tx.message.instructions[0];
    let price = &tx.message.instructions[1];
    assert_eq!(
        tx.message.account_keys[usize::from(limit.program_id_index)],
        COMPUTE_BUDGET
    );
    assert_eq!(
        limit.data,
        [vec![2], 321_000u32.to_le_bytes().to_vec()].concat()
    );
    assert_eq!(
        tx.message.account_keys[usize::from(price.program_id_index)],
        COMPUTE_BUDGET
    );
    assert_eq!(price.data, [vec![3], 7u64.to_le_bytes().to_vec()].concat());
    assert_eq!(tx.signatures.len(), 1);
    tx.verify().expect("builder must fully sign its message");
    assert_eq!(checked.packet_bytes(), bincode::serialize(tx).unwrap());
    assert!(checked.packet_bytes().len() <= 1232);
}

// inventory: positive
#[test]
fn send_helper_uses_measured_compute_unit_limit() {
    let svm = LiteSVM::new();
    let payer = solana_keypair::Keypair::new();
    for shape in [
        "create_market",
        "first_buy_composite_referrer",
        "repeat_buy_no_referrer",
        "pause_batch_capacity",
        "settle_win",
    ] {
        let measured = cu::requested_limit(shape).expect("profiled transaction shape");
        assert!(measured < 1_400_000, "{shape} must use a measured limit");
        let checked = build_measured_legacy_transaction(&svm, &payer, &[], &[], shape, 7)
            .expect("measured shape must produce a signed packet");
        let tx = checked.transaction();
        assert_eq!(tx.message.instructions.len(), 2);
        let limit = &tx.message.instructions[0];
        assert_eq!(
            tx.message.account_keys[usize::from(limit.program_id_index)],
            COMPUTE_BUDGET
        );
        assert_eq!(
            limit.data,
            [vec![2], measured.to_le_bytes().to_vec()].concat()
        );
        let price = &tx.message.instructions[1];
        assert_eq!(price.data, [vec![3], 7u64.to_le_bytes().to_vec()].concat());
        tx.verify().expect("measured packet is signed");
        assert_eq!(checked.packet_bytes(), bincode::serialize(tx).unwrap());
    }
    let unknown = build_measured_legacy_transaction(&svm, &payer, &[], &[], "unknown", 0)
        .expect_err("unknown shape has no measured limit");
    assert!(matches!(
        unknown,
        LegacyBuildError::UnknownCuShape(shape) if shape == "unknown"
    ));
}

#[test]
fn send_helper_preserves_vm_metadata() {
    let mut svm = LiteSVM::new();
    let payer = solana_keypair::Keypair::new();
    let recipient = Pubkey::new_unique();
    svm.airdrop(&payer.pubkey(), 1_000_000)
        .expect("fund local payer");
    svm.airdrop(&recipient, 1_000_000)
        .expect("fund rent-exempt recipient");
    let checked = build_legacy_transaction(
        &svm,
        &payer,
        &[],
        &[transfer(payer.pubkey(), recipient, 123)],
        200_000,
        0,
    )
    .expect("signed transfer fits packet");
    let signature = checked.transaction().signatures[0];
    let success = send_legacy_transaction(&mut svm, checked).expect("local transfer succeeds");
    assert_eq!(success.signature, signature);
    assert!(success.compute_units_consumed > 0);
    assert_eq!(
        svm.get_account(&recipient)
            .expect("recipient account")
            .lamports,
        1_000_123
    );
}
