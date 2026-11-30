use base64::{engine::general_purpose::STANDARD, Engine};
use market_client::{
    cu,
    transaction::{
        build_legacy_transaction, build_measured_legacy_transaction, restore_legacy_transaction,
        LegacyBuildError,
    },
};
use solana_compute_budget_interface::ComputeBudgetInstruction;
use solana_hash::Hash;
use solana_instruction::{AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_message::{v0, Address, Message, VersionedMessage};
use solana_signature::Signature;
use solana_signer::{Signer, SignerError};
use solana_transaction::{versioned::VersionedTransaction, Transaction};

fn instruction(data_len: usize) -> Instruction {
    Instruction {
        program_id: Address::new_from_array([7; 32]),
        accounts: vec![AccountMeta::new(Address::new_from_array([8; 32]), false)],
        data: vec![0x5a; data_len],
    }
}

fn expected_message(
    blockhash: Hash,
    payer: &dyn Signer,
    instructions: &[Instruction],
    limit: u32,
    price: u64,
) -> Message {
    let mut budgeted = vec![
        ComputeBudgetInstruction::set_compute_unit_limit(limit),
        ComputeBudgetInstruction::set_compute_unit_price(price),
    ];
    budgeted.extend_from_slice(instructions);
    Message::new_with_blockhash(&budgeted, Some(&payer.pubkey()), &blockhash)
}

#[test]
fn explicit_blockhash_builder_matches_legacy_wire_bytes() {
    let payer = Keypair::new();
    let hash = Hash::new_from_array([9; 32]);
    let instructions = [instruction(12)];
    let checked = build_legacy_transaction(hash, &payer, &[], &instructions, 321_000, 7).unwrap();
    let message = expected_message(hash, &payer, &instructions, 321_000, 7);
    let mut expected = Transaction::new_unsigned(message.clone());
    expected.try_sign(&[&payer], hash).unwrap();
    assert_eq!(checked.transaction(), &expected);
    assert_eq!(checked.transaction().message, message);
    assert_eq!(
        checked.packet_bytes(),
        bincode::serialize(&expected).unwrap()
    );
    assert_eq!(checked.signature(), &expected.signatures[0]);
    assert_eq!(
        STANDARD.decode(checked.packet_base64()).unwrap(),
        checked.packet_bytes()
    );
    let compiled = &checked.transaction().message.instructions;
    assert_eq!(
        compiled[0].data,
        [vec![2], 321_000u32.to_le_bytes().to_vec()].concat()
    );
    assert_eq!(
        compiled[1].data,
        [vec![3], 7u64.to_le_bytes().to_vec()].concat()
    );
    checked.transaction().verify().unwrap();
}

#[test]
fn caller_blockhash_is_used_without_ambient_state() {
    let payer = Keypair::new();
    let a = build_legacy_transaction(Hash::new_from_array([1; 32]), &payer, &[], &[], 30_000, 0)
        .unwrap();
    let b = build_legacy_transaction(Hash::new_from_array([2; 32]), &payer, &[], &[], 30_000, 0)
        .unwrap();
    assert_ne!(a.packet_bytes(), b.packet_bytes());
    assert_ne!(a.signature(), b.signature());
    let mut same = a.transaction().message.clone();
    same.recent_blockhash = b.transaction().message.recent_blockhash;
    assert_eq!(same, b.transaction().message);
}

#[test]
fn dyn_signers_are_deduplicated_and_required_signatures_remain_required() {
    let payer = Keypair::new();
    let authority = Keypair::new();
    let payer_dyn: &dyn Signer = &payer;
    let authority_dyn: &dyn Signer = &authority;
    let mut ix = instruction(0);
    ix.accounts
        .push(AccountMeta::new_readonly(authority.pubkey(), true));
    let hash = Hash::new_from_array([3; 32]);
    assert!(matches!(
        build_legacy_transaction(hash, payer_dyn, &[], std::slice::from_ref(&ix), 30_000, 0),
        Err(LegacyBuildError::Signing(_))
    ));
    let checked = build_legacy_transaction(
        hash,
        payer_dyn,
        &[payer_dyn, authority_dyn, authority_dyn],
        &[ix],
        30_000,
        0,
    )
    .unwrap();
    assert_eq!(checked.transaction().signatures.len(), 2);
    checked.transaction().verify().unwrap();
}

struct BadSigner(Address);

impl Signer for BadSigner {
    fn try_pubkey(&self) -> Result<Address, SignerError> {
        Ok(self.0)
    }
    fn try_sign_message(&self, _: &[u8]) -> Result<Signature, SignerError> {
        Ok(Signature::from([1; 64]))
    }
    fn is_interactive(&self) -> bool {
        false
    }
}

#[test]
fn builder_rejects_a_signer_returning_an_invalid_signature() {
    let payer = Keypair::new();
    let bad = BadSigner(payer.pubkey());
    assert!(matches!(
        build_legacy_transaction(Hash::new_from_array([1; 32]), &bad, &[], &[], 30_000, 0),
        Err(LegacyBuildError::SignatureVerification(_))
    ));
}

#[test]
fn measured_limits_and_unknown_shape_remain_explicit() {
    let payer = Keypair::new();
    let hash = Hash::new_from_array([4; 32]);
    for (shape, limit) in [
        ("create_market", 105_000),
        ("pause_batch_capacity", 300_000),
        ("settle_win", 50_000),
    ] {
        assert_eq!(cu::requested_limit(shape), Some(limit));
        let checked = build_measured_legacy_transaction(hash, &payer, &[], &[], shape, 9).unwrap();
        assert_eq!(
            checked.transaction().message,
            expected_message(hash, &payer, &[], limit, 9)
        );
    }
    assert!(matches!(
        build_measured_legacy_transaction(hash, &payer, &[], &[], "unknown", 0),
        Err(LegacyBuildError::UnknownCuShape(shape)) if shape == "unknown"
    ));
}

#[test]
fn builder_and_restore_enforce_exact_1232_byte_boundary() {
    let payer = Keypair::new();
    let hash = Hash::new_from_array([5; 32]);
    let baseline =
        build_legacy_transaction(hash, &payer, &[], &[instruction(900)], 30_000, 0).unwrap();
    let boundary_data = 900 + (1232 - baseline.packet_bytes().len());
    let exact =
        build_legacy_transaction(hash, &payer, &[], &[instruction(boundary_data)], 30_000, 0)
            .unwrap();
    assert_eq!(exact.packet_bytes().len(), 1232);
    restore_legacy_transaction(exact.packet_bytes(), &exact.transaction().message).unwrap();
    assert!(matches!(
        build_legacy_transaction(hash, &payer, &[], &[instruction(boundary_data + 1)], 30_000, 0),
        Err(LegacyBuildError::PacketTooLarge(packet)) if packet.actual_bytes == 1233 && packet.max_bytes == 1232
    ));
    assert!(matches!(
        restore_legacy_transaction(&vec![0xff; 1233], &exact.transaction().message),
        Err(LegacyBuildError::PacketTooLarge(packet)) if packet.actual_bytes == 1233
    ));
}

#[test]
fn restore_roundtrip_preserves_packet_and_checked_consume() {
    let payer = Keypair::new();
    let built = build_legacy_transaction(
        Hash::new_from_array([6; 32]),
        &payer,
        &[],
        &[instruction(3)],
        30_000,
        0,
    )
    .unwrap();
    let restored =
        restore_legacy_transaction(built.packet_bytes(), &built.transaction().message).unwrap();
    assert_eq!(restored.packet_bytes(), built.packet_bytes());
    assert_eq!(restored.signature(), built.signature());
    assert_eq!(restored.into_transaction(), *built.transaction());
}

#[test]
fn restored_packet_rejects_bad_signature_or_changed_message() {
    let payer = Keypair::new();
    let hash = Hash::new_from_array([10; 32]);
    let built = build_legacy_transaction(hash, &payer, &[], &[instruction(4)], 30_000, 0).unwrap();
    let mut bad_signature = built.transaction().clone();
    bad_signature.signatures[0] = Signature::default();
    assert!(matches!(
        restore_legacy_transaction(
            &bincode::serialize(&bad_signature).unwrap(),
            &built.transaction().message
        ),
        Err(LegacyBuildError::SignatureVerification(_))
    ));
    let mut changed = built.transaction().clone();
    changed.message.instructions[2].data[0] ^= 1;
    changed.try_sign(&[&payer], hash).unwrap();
    changed.verify().unwrap();
    assert!(matches!(
        restore_legacy_transaction(
            &bincode::serialize(&changed).unwrap(),
            &built.transaction().message
        ),
        Err(LegacyBuildError::MessageMismatch)
    ));
    let mut changed_expected = built.transaction().message.clone();
    changed_expected.recent_blockhash = Hash::new_from_array([11; 32]);
    assert!(matches!(
        restore_legacy_transaction(built.packet_bytes(), &changed_expected),
        Err(LegacyBuildError::MessageMismatch)
    ));
}

#[test]
fn restore_rejects_trailing_truncated_and_nonminimal_or_excessive_lengths() {
    let payer = Keypair::new();
    let built =
        build_legacy_transaction(Hash::new_from_array([12; 32]), &payer, &[], &[], 30_000, 0)
            .unwrap();
    let expected = &built.transaction().message;
    let bytes = built.packet_bytes();
    let mut trailing = bytes.to_vec();
    trailing.push(0);
    let mut nonminimal = vec![0x81, 0x00];
    nonminimal.extend_from_slice(&bytes[1..]);
    for malformed in [
        &[][..],
        &bytes[..bytes.len() - 1],
        &trailing,
        &nonminimal,
        &[0xff, 0xff, 0x03][..],
    ] {
        assert!(matches!(
            restore_legacy_transaction(malformed, expected),
            Err(LegacyBuildError::InvalidPacketLayout)
        ));
    }
}

#[test]
fn malformed_vector_counts_are_rejected_before_sdk_allocation() {
    let payer = Keypair::new();
    let built = build_legacy_transaction(
        Hash::new_from_array([16; 32]),
        &payer,
        &[],
        &[instruction(1)],
        30_000,
        0,
    )
    .unwrap();
    let expected = &built.transaction().message;
    let keys_offset = 1 + 64 + 3;
    let instructions_offset = keys_offset + 1 + expected.account_keys.len() * 32 + 32;
    let first_accounts_offset = instructions_offset + 1 + 1;
    let first_data_offset = first_accounts_offset + 1; // CU limit has no accounts.
    for offset in [
        0,
        keys_offset,
        instructions_offset,
        first_accounts_offset,
        first_data_offset,
    ] {
        for bad_count in [
            &[0xff, 0xff, 0x03][..],
            &[0x80, 0x00],
            &[0x80, 0x80, 0x04],
            &[0x80, 0x80, 0x80],
        ] {
            let mut bytes = built.packet_bytes().to_vec();
            bytes.splice(offset..offset + 1, bad_count.iter().copied());
            assert!(
                matches!(
                    restore_legacy_transaction(&bytes, expected),
                    Err(LegacyBuildError::InvalidPacketLayout)
                ),
                "vector at {offset} must be refused before SDK decode"
            );
        }
    }
}

#[test]
fn restore_rejects_zero_missing_or_extra_signatures_before_vacuous_verify() {
    let payer = Keypair::new();
    let built =
        build_legacy_transaction(Hash::new_from_array([13; 32]), &payer, &[], &[], 30_000, 0)
            .unwrap();
    for signature_count in [0, 2] {
        let mut tx = built.transaction().clone();
        tx.signatures.resize(signature_count, tx.signatures[0]);
        assert!(matches!(
            restore_legacy_transaction(
                &bincode::serialize(&tx).unwrap(),
                &built.transaction().message
            ),
            Err(LegacyBuildError::InvalidMessage)
        ));
    }
    let mut zero = built.transaction().clone();
    zero.message.header.num_required_signatures = 0;
    zero.signatures.clear();
    zero.verify().unwrap(); // The SDK alone considers zero signatures vacuously valid.
    assert!(matches!(
        restore_legacy_transaction(&bincode::serialize(&zero).unwrap(), &zero.message),
        Err(LegacyBuildError::InvalidMessage)
    ));
}

#[test]
fn restore_sanitizes_headers_and_instruction_account_indices_before_verify() {
    let payer = Keypair::new();
    let built = build_legacy_transaction(
        Hash::new_from_array([14; 32]),
        &payer,
        &[],
        &[instruction(0)],
        30_000,
        0,
    )
    .unwrap();
    let mut bad_messages = vec![built.transaction().message.clone(); 4];
    bad_messages[0].header.num_readonly_signed_accounts = 1;
    bad_messages[1].header.num_readonly_unsigned_accounts = 255;
    bad_messages[2].instructions[2].program_id_index = 255;
    bad_messages[3].instructions[2].accounts[0] = 255;
    for message in bad_messages {
        let signature = payer.try_sign_message(&message.serialize()).unwrap();
        let tx = Transaction {
            message: message.clone(),
            signatures: vec![signature],
        };
        tx.verify().unwrap(); // Signatures do not prove the message is structurally valid.
        assert!(matches!(
            restore_legacy_transaction(&bincode::serialize(&tx).unwrap(), &message),
            Err(LegacyBuildError::InvalidMessage)
        ));
    }
}

#[test]
fn versioned_messages_are_not_admitted_as_legacy_packets() {
    let payer = Keypair::new();
    let built =
        build_legacy_transaction(Hash::new_from_array([15; 32]), &payer, &[], &[], 30_000, 0)
            .unwrap();
    let legacy = &built.transaction().message;
    let message = VersionedMessage::V0(v0::Message {
        header: legacy.header,
        account_keys: legacy.account_keys.clone(),
        recent_blockhash: legacy.recent_blockhash,
        instructions: legacy.instructions.clone(),
        address_table_lookups: vec![],
    });
    let signature = payer.try_sign_message(&message.serialize()).unwrap();
    let versioned = VersionedTransaction {
        message,
        signatures: vec![signature],
    };
    assert!(restore_legacy_transaction(&bincode::serialize(&versioned).unwrap(), legacy).is_err());
    let mut future = built.packet_bytes().to_vec();
    future[65] = 0x81;
    assert!(restore_legacy_transaction(&future, legacy).is_err());
}

fn fence_context(pauser: &dyn Signer) -> market_client::transaction::FenceContext {
    market_client::transaction::FenceContext {
        config: Address::new_from_array([31; 32]),
        market: Address::new_from_array([32; 32]),
        pauser_authority: pauser.pubkey(),
        expected_lifecycle_seq: 7,
    }
}

#[test]
fn fence_cannot_split_or_include_buy() {
    use market_client::transaction::{build_fence_transaction, validate_fence_transaction};
    let payer = Keypair::new();
    let pauser = Keypair::new();
    let context = fence_context(&pauser);
    let hash = Hash::new_from_array([30; 32]);
    let built = build_fence_transaction(hash, &payer, &pauser, &context, 0).unwrap();
    validate_fence_transaction(&built, &context, 0).unwrap();
    assert!(built.packet_bytes().len() <= 1232);
    assert_eq!(built.transaction().signatures.len(), 2);
    let [resume, pause] = context.instructions();
    let mut bad_market = pause.clone();
    bad_market.accounts[1].pubkey = Address::new_from_array([33; 32]);
    let mut bad_role = resume.clone();
    bad_role.accounts[2].pubkey = payer.pubkey();
    let mut bad_data = resume.clone();
    bad_data.data.push(0);
    let mut bad_privileges = pause.clone();
    bad_privileges.accounts[0].is_writable = true;
    let buy = Instruction {
        program_id: market_client::ID,
        accounts: vec![],
        data: anchor_lang::InstructionData::data(&market_client::instruction::Buy {
            outcome: 0,
            gross: 1,
            min_shares: 1,
            expected_epoch: 0,
            client_intent_id: [0; 16],
            referrer: None,
        }),
    };
    for actions in [
        vec![resume.clone()],
        vec![pause.clone()],
        vec![pause.clone(), resume.clone()],
        vec![resume.clone(), pause.clone(), buy],
        vec![resume.clone(), bad_market],
        vec![bad_role, pause.clone()],
        vec![bad_data, pause.clone()],
        vec![resume, bad_privileges],
    ] {
        let packet =
            build_legacy_transaction(hash, &payer, &[&pauser], &actions, 60_000, 0).unwrap();
        assert!(validate_fence_transaction(&packet, &context, 0).is_err());
    }
}

#[test]
fn fence_restore_checks_exact_context_and_immutable_packet() {
    use market_client::transaction::{build_fence_transaction, validate_fence_transaction};
    let payer = Keypair::new();
    let pauser = Keypair::new();
    let context = fence_context(&pauser);
    let built =
        build_fence_transaction(Hash::new_from_array([34; 32]), &payer, &pauser, &context, 9)
            .unwrap();
    let restored =
        restore_legacy_transaction(built.packet_bytes(), &built.transaction().message).unwrap();
    validate_fence_transaction(&restored, &context, 9).unwrap();
    let mut stale = context;
    stale.expected_lifecycle_seq += 1;
    assert!(validate_fence_transaction(&restored, &stale, 9).is_err());
    assert!(validate_fence_transaction(&restored, &stale, 0).is_err());
    let wrong_role = Keypair::new();
    assert!(build_fence_transaction(
        Hash::new_from_array([34; 32]),
        &payer,
        &wrong_role,
        &stale,
        0
    )
    .is_err());
    assert_eq!(restored.packet_bytes(), built.packet_bytes());
}

#[test]
fn shared_expected_message_preserves_builder_budget_order_payer_and_blockhash() {
    let payer = Keypair::new();
    let other = Keypair::new();
    let hash = Hash::new_from_array([61; 32]);
    let actions = [Instruction {
        program_id: market_client::ID,
        accounts: vec![AccountMeta::new_readonly(other.pubkey(), true)],
        data: vec![1, 2, 3],
    }];
    let expected =
        market_client::transaction::expected_message(hash, &payer.pubkey(), &actions, 135_000, 19);
    assert_eq!(
        expected,
        expected_message(hash, &payer, &actions, 135_000, 19)
    );
    let signed = build_legacy_transaction(hash, &payer, &[&other], &actions, 135_000, 19).unwrap();
    assert_eq!(signed.transaction().message, expected);
    restore_legacy_transaction(signed.packet_bytes(), &expected).unwrap();
    for altered in [
        market_client::transaction::expected_message(hash, &other.pubkey(), &actions, 135_000, 19),
        market_client::transaction::expected_message(hash, &payer.pubkey(), &actions, 105_000, 19),
        market_client::transaction::expected_message(hash, &payer.pubkey(), &actions, 135_000, 20),
        market_client::transaction::expected_message(
            Hash::new_from_array([62; 32]),
            &payer.pubkey(),
            &actions,
            135_000,
            19,
        ),
    ] {
        assert!(matches!(
            restore_legacy_transaction(signed.packet_bytes(), &altered),
            Err(LegacyBuildError::MessageMismatch)
        ));
    }
}

#[test]
fn provisional_composites_request_both_actions_compute_budget() {
    let payer = Keypair::new();
    let hash = Hash::new_from_array([63; 32]);
    for (shape, limit) in [
        ("create_then_pause", 135_000),
        ("extend_then_resume", 60_000),
    ] {
        let signed = build_measured_legacy_transaction(hash, &payer, &[], &[], shape, 3).unwrap();
        assert_eq!(
            signed.transaction().message,
            expected_message(hash, &payer, &[], limit, 3)
        );
    }
}

// E10 source controls: execute only after the coordinator admits a runtime window.
fn unsigned_fixture(data_len: usize) -> (Address, Transaction, Vec<u8>) {
    let payer = Address::new_from_array([81; 32]);
    let message = Message::new_with_blockhash(
        &[instruction(data_len)],
        Some(&payer),
        &Hash::new_from_array([82; 32]),
    );
    let transaction = Transaction::new_unsigned(message);
    let bytes = bincode::serialize(&transaction).unwrap();
    (payer, transaction, bytes)
}

fn check_unsigned(
    bytes: &[u8],
    payer: &Address,
) -> Result<market_client::transaction::CheckedUnsignedLegacyTransaction, LegacyBuildError> {
    market_client::transaction::check_unsigned_legacy_transaction(bytes, payer)
}

#[test]
fn unsigned_canonical_no_cu_and_cu_preserve_original_message_and_bytes() {
    let (payer, no_cu, _) = unsigned_fixture(3);
    let with_cu = Transaction::new_unsigned(market_client::transaction::expected_message(
        no_cu.message.recent_blockhash,
        &payer,
        &[instruction(3)],
        135_000,
        19,
    ));
    for transaction in [no_cu, with_cu] {
        let bytes = bincode::serialize(&transaction).unwrap();
        let checked: market_client::transaction::CheckedUnsignedLegacyTransaction =
            check_unsigned(&bytes, &payer).unwrap();
        assert_eq!(checked.transaction(), &transaction);
        assert_eq!(checked.packet_bytes(), bytes);
        assert_eq!(checked.transaction().signatures, [Signature::default()]);
    }
}

#[test]
fn unsigned_unusual_key_and_instruction_order_is_preserved() {
    let payer = Address::new_from_array([83; 32]);
    let a = Address::new_from_array([84; 32]);
    let b = Address::new_from_array([85; 32]);
    let arbitrary = Instruction {
        program_id: Address::new_from_array([86; 32]),
        accounts: vec![AccountMeta::new(a, false), AccountMeta::new(b, false)],
        data: vec![0xff, 0x00, 0xa5],
    };
    let mut message = Message::new_with_blockhash(
        &[
            ComputeBudgetInstruction::set_compute_unit_price(7),
            arbitrary,
            ComputeBudgetInstruction::set_compute_unit_limit(30_000),
        ],
        Some(&payer),
        &Hash::new_from_array([87; 32]),
    );
    let a_index = message
        .account_keys
        .iter()
        .position(|key| key == &a)
        .unwrap();
    let b_index = message
        .account_keys
        .iter()
        .position(|key| key == &b)
        .unwrap();
    message.account_keys.swap(a_index, b_index);
    for compiled in &mut message.instructions {
        for index in &mut compiled.accounts {
            if usize::from(*index) == a_index {
                *index = b_index as u8;
            } else if usize::from(*index) == b_index {
                *index = a_index as u8;
            }
        }
    }
    let transaction = Transaction::new_unsigned(message);
    let bytes = bincode::serialize(&transaction).unwrap();
    let checked = check_unsigned(&bytes, &payer).unwrap();
    assert_eq!(checked.transaction(), &transaction);
    assert_eq!(checked.packet_bytes(), bytes);
}

#[test]
fn unsigned_arbitrary_program_instruction_and_unused_key_are_structural_inputs() {
    let (payer, mut transaction, _) = unsigned_fixture(3);
    transaction.message.instructions[0].data = vec![0xff, 0xfe, 0xfd];
    transaction
        .message
        .account_keys
        .push(Address::new_from_array([88; 32]));
    transaction.message.header.num_readonly_unsigned_accounts += 1;
    let bytes = bincode::serialize(&transaction).unwrap();
    let checked = check_unsigned(&bytes, &payer).unwrap();
    assert_eq!(checked.transaction(), &transaction);
    assert_eq!(checked.packet_bytes(), bytes);
}

#[test]
fn unsigned_snapshot_is_owned_after_input_mutation() {
    let (payer, transaction, mut bytes) = unsigned_fixture(4);
    let original = bytes.clone();
    let checked = check_unsigned(&bytes, &payer).unwrap();
    bytes.fill(0xff);
    assert_eq!(checked.transaction(), &transaction);
    assert_eq!(checked.packet_bytes(), original);
}

#[test]
fn unsigned_exact_1232_byte_boundary_is_accepted_and_1233_is_rejected() {
    let (payer, _, baseline) = unsigned_fixture(900);
    let data_len = 900 + (1232 - baseline.len());
    let (_, exact, bytes) = unsigned_fixture(data_len);
    assert_eq!(bytes.len(), 1232);
    assert_eq!(
        check_unsigned(&bytes, &payer).unwrap().transaction(),
        &exact
    );
    let (_, _, oversize) = unsigned_fixture(data_len + 1);
    assert_eq!(oversize.len(), 1233);
    assert!(matches!(
        check_unsigned(&oversize, &payer),
        Err(LegacyBuildError::PacketTooLarge(packet))
            if packet.actual_bytes == 1233 && packet.max_bytes == 1232
    ));
}

#[test]
fn unsigned_valid_signed_and_presigned_packets_are_rejected_without_crypto_admission() {
    let payer = Keypair::new();
    let signed = build_legacy_transaction(
        Hash::new_from_array([89; 32]),
        &payer,
        &[],
        &[instruction(1)],
        30_000,
        0,
    )
    .unwrap();
    signed.transaction().verify().unwrap();
    assert!(matches!(
        check_unsigned(signed.packet_bytes(), &payer.pubkey()),
        Err(LegacyBuildError::InvalidMessage)
    ));
    let (expected_payer, mut unsigned, _) = unsigned_fixture(1);
    unsigned.signatures[0] = Signature::from([1; 64]);
    assert!(matches!(
        check_unsigned(&bincode::serialize(&unsigned).unwrap(), &expected_payer),
        Err(LegacyBuildError::InvalidMessage)
    ));
}

#[test]
fn unsigned_canonical_foreign_expected_fee_payer_is_rejected() {
    let (_, _, bytes) = unsigned_fixture(1);
    let foreign = Address::new_from_array([90; 32]);
    assert!(matches!(
        check_unsigned(&bytes, &foreign),
        Err(LegacyBuildError::InvalidMessage | LegacyBuildError::MessageMismatch)
    ));
}

#[test]
fn unsigned_zero_missing_extra_and_multisigner_packets_are_rejected() {
    let (payer, original, _) = unsigned_fixture(1);
    let mut zero = original.clone();
    zero.message.header.num_required_signatures = 0;
    zero.signatures.clear();
    let mut missing = original.clone();
    missing.signatures.clear();
    let mut extra = original.clone();
    extra.signatures.push(Signature::default());
    let mut multisigner_action = instruction(1);
    multisigner_action.accounts.push(AccountMeta::new_readonly(
        Address::new_from_array([91; 32]),
        true,
    ));
    let multisigner = Transaction::new_unsigned(Message::new_with_blockhash(
        &[multisigner_action],
        Some(&payer),
        &original.message.recent_blockhash,
    ));
    assert_eq!(multisigner.message.header.num_required_signatures, 2);
    assert_eq!(multisigner.signatures.len(), 2);
    for transaction in [zero, missing, extra, multisigner] {
        assert!(matches!(
            check_unsigned(&bincode::serialize(&transaction).unwrap(), &payer),
            Err(LegacyBuildError::InvalidMessage)
        ));
    }
}

#[test]
fn unsigned_readonly_payer_and_invalid_headers_are_rejected() {
    let (payer, original, _) = unsigned_fixture(1);
    let mut readonly_payer = original.clone();
    readonly_payer.message.header.num_readonly_signed_accounts = 1;
    let mut too_many_readonly_signed = original.clone();
    too_many_readonly_signed
        .message
        .header
        .num_readonly_signed_accounts = 2;
    let mut too_many_readonly_unsigned = original.clone();
    too_many_readonly_unsigned
        .message
        .header
        .num_readonly_unsigned_accounts = 255;
    let mut too_many_required = original.clone();
    too_many_required.message.header.num_required_signatures = 4;
    too_many_required.signatures.resize(4, Signature::default());
    let mut missing_payer = original;
    missing_payer.message.account_keys.clear();
    for transaction in [
        readonly_payer,
        too_many_readonly_signed,
        too_many_readonly_unsigned,
        too_many_required,
        missing_payer,
    ] {
        assert!(matches!(
            check_unsigned(&bincode::serialize(&transaction).unwrap(), &payer),
            Err(LegacyBuildError::InvalidMessage)
        ));
    }
}

#[test]
fn unsigned_invalid_instruction_indices_are_rejected() {
    let (payer, original, _) = unsigned_fixture(1);
    let mut program_out_of_bounds = original.clone();
    program_out_of_bounds.message.instructions[0].program_id_index = 255;
    let mut payer_as_program = original.clone();
    payer_as_program.message.instructions[0].program_id_index = 0;
    let mut account_out_of_bounds = original;
    account_out_of_bounds.message.instructions[0].accounts[0] = 255;
    for transaction in [
        program_out_of_bounds,
        payer_as_program,
        account_out_of_bounds,
    ] {
        assert!(matches!(
            check_unsigned(&bincode::serialize(&transaction).unwrap(), &payer),
            Err(LegacyBuildError::InvalidMessage)
        ));
    }
}

#[test]
fn unsigned_duplicate_static_keys_are_rejected() {
    let (payer, mut transaction, _) = unsigned_fixture(1);
    transaction
        .message
        .account_keys
        .push(transaction.message.account_keys[1]);
    transaction.message.header.num_readonly_unsigned_accounts += 1;
    assert!(transaction.message.has_duplicates());
    assert!(matches!(
        check_unsigned(&bincode::serialize(&transaction).unwrap(), &payer),
        Err(LegacyBuildError::InvalidMessage)
    ));
}

#[test]
fn unsigned_five_short_vector_positions_reject_alias_overflow_excess_and_truncation() {
    let (payer, transaction, bytes) = unsigned_fixture(1);
    let keys_offset = 1 + 64 + 3;
    let instructions_offset = keys_offset + 1 + transaction.message.account_keys.len() * 32 + 32;
    let accounts_offset = instructions_offset + 1 + 1;
    let data_offset = accounts_offset + 1 + transaction.message.instructions[0].accounts.len();
    for offset in [
        0,
        keys_offset,
        instructions_offset,
        accounts_offset,
        data_offset,
    ] {
        assert!(bytes[offset] < 128);
        let alias = [bytes[offset] | 0x80, 0x00];
        for bad_count in [
            &alias[..],
            &[0x80, 0x00],
            &[0x80, 0x80, 0x04],
            &[0x80, 0x80, 0x80],
            &[0xff, 0xff, 0x03],
        ] {
            let mut malformed = bytes.clone();
            malformed.splice(offset..offset + 1, bad_count.iter().copied());
            assert!(
                matches!(
                    check_unsigned(&malformed, &payer),
                    Err(LegacyBuildError::InvalidPacketLayout)
                ),
                "short vector at {offset}, bytes {bad_count:?}"
            );
        }
        for continuation in [&[0x80][..], &[0x80, 0x80]] {
            let mut truncated = bytes[..offset].to_vec();
            truncated.extend_from_slice(continuation);
            assert!(
                matches!(
                    check_unsigned(&truncated, &payer),
                    Err(LegacyBuildError::InvalidPacketLayout)
                ),
                "truncated short vector at {offset}"
            );
        }
    }
}

#[test]
fn unsigned_trailing_bytes_and_every_truncated_prefix_are_rejected() {
    let (payer, _, bytes) = unsigned_fixture(1);
    for end in 0..bytes.len() {
        assert!(
            matches!(
                check_unsigned(&bytes[..end], &payer),
                Err(LegacyBuildError::InvalidPacketLayout)
            ),
            "truncated prefix {end}"
        );
    }
    let mut trailing = bytes;
    trailing.push(0);
    assert!(matches!(
        check_unsigned(&trailing, &payer),
        Err(LegacyBuildError::InvalidPacketLayout)
    ));
}

#[test]
fn unsigned_v0_alt_and_future_version_packets_are_rejected() {
    let (payer, transaction, bytes) = unsigned_fixture(1);
    for lookups in [
        vec![],
        vec![v0::MessageAddressTableLookup {
            account_key: Address::new_from_array([92; 32]),
            writable_indexes: vec![0],
            readonly_indexes: vec![1],
        }],
    ] {
        let versioned = VersionedTransaction {
            message: VersionedMessage::V0(v0::Message {
                header: transaction.message.header,
                account_keys: transaction.message.account_keys.clone(),
                recent_blockhash: transaction.message.recent_blockhash,
                instructions: transaction.message.instructions.clone(),
                address_table_lookups: lookups,
            }),
            signatures: vec![Signature::default()],
        };
        assert!(matches!(
            check_unsigned(&bincode::serialize(&versioned).unwrap(), &payer),
            Err(LegacyBuildError::InvalidPacketLayout)
        ));
    }
    for version in [0x80, 0x81, 0xff] {
        let mut future = bytes.clone();
        future[1 + 64] = version;
        assert!(matches!(
            check_unsigned(&future, &payer),
            Err(LegacyBuildError::InvalidPacketLayout)
        ));
    }
}

#[test]
fn signed_restore_still_rejects_original_unsigned_zero_signature() {
    let (_, transaction, bytes) = unsigned_fixture(1);
    assert!(matches!(
        restore_legacy_transaction(&bytes, &transaction.message),
        Err(LegacyBuildError::SignatureVerification(_))
    ));
}

#[test]
fn signed_restore_real_two_signer_roundtrip_preserves_complete_crypto_and_wire() {
    let payer = Keypair::new();
    let authority = Keypair::new();
    let mut action = instruction(2);
    action
        .accounts
        .push(AccountMeta::new_readonly(authority.pubkey(), true));
    let built = build_legacy_transaction(
        Hash::new_from_array([93; 32]),
        &payer,
        &[&authority],
        &[action],
        30_000,
        7,
    )
    .unwrap();
    assert_eq!(
        built.transaction().message.header.num_required_signatures,
        2
    );
    assert_eq!(built.transaction().signatures.len(), 2);
    built.transaction().verify().unwrap();
    let restored =
        restore_legacy_transaction(built.packet_bytes(), &built.transaction().message).unwrap();
    assert_eq!(restored.transaction(), built.transaction());
    assert_eq!(restored.packet_bytes(), built.packet_bytes());
    restored.transaction().verify().unwrap();
}

#[test]
fn signed_restore_signature_failure_precedes_expected_message_mismatch_after_decode() {
    let (_, transaction, bytes) = unsigned_fixture(1);
    let mut foreign_expected = transaction.message;
    foreign_expected.recent_blockhash = Hash::new_from_array([94; 32]);
    assert!(matches!(
        restore_legacy_transaction(&bytes, &foreign_expected),
        Err(LegacyBuildError::SignatureVerification(_))
    ));
}
