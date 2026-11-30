//! FP-005 CP6 acceptance begins with a new native localhost ledger.
//! A warp is a diagnostic hypothesis until Clock, state and history agree.
#[path = "common/fp005_fixture.rs"]
mod fp005_fixture;

use fp005_fixture::{checked_warp_slot, temporal_fit, Bootstrap};

// Source preparation only: positive controls must reach behavioral RED against
// the callable NonAdmitted scaffold before the private kernel is implemented.
mod n2l_controls {
    use super::fp005_fixture::{
        ram_signer::{
            KnownWallet, PublicPins, RamSignerKernel, RamSignerRefusal, UncharacterizedOperation,
        },
        BootstrapRoles,
    };
    use flashpoint_keeper::{
        planner::{
            CommandActionV1, CommandBasisV1, CommandV1, MarketStatusV1, ObservedMarketV1,
            VoidReasonV1,
        },
        sender::{command_message, PublicContext},
    };
    use market_client::{
        templates::{FullTermsV1, QuestionSpecV1},
        transaction::restore_legacy_transaction,
        ID,
    };
    use solana_message::{Message, VersionedMessage};
    use solana_signer::Signer;
    use solana_transaction::{versioned::VersionedTransaction, Signature, Transaction};

    fn pins(roles: &BootstrapRoles) -> PublicPins {
        PublicPins {
            candidate: [11; 32],
            elf: [12; 32],
            genesis: [1; 32],
            program: ID.to_bytes(),
            instance: [13; 32],
            admin: roles.admin.pubkey().to_bytes(),
            buyer: roles.buyer.pubkey().to_bytes(),
        }
    }
    // Same public typed corpus as sender_recovery::command_constructor_controls;
    // no copied account ordering, ABI encoder, auth issuer or unsigned decoder.
    fn native_case(
        roles: &BootstrapRoles,
        action: CommandActionV1,
    ) -> (CommandV1, PublicContext, Message) {
        let terms = FullTermsV1::new(
            7,
            91,
            QuestionSpecV1::equalizer(2, 1).unwrap(),
            104,
            4,
            4000,
            [1, 0],
        )
        .unwrap();
        let expected = if matches!(action, CommandActionV1::CreateThenPause { .. }) {
            None
        } else {
            Some(ObservedMarketV1 {
                account_version: 1,
                status: if matches!(action, CommandActionV1::Pause) {
                    MarketStatusV1::Open
                } else {
                    MarketStatusV1::Paused
                },
                epoch: 3,
                lifecycle_seq: 7,
                event_seq: 9,
                admission_deadline_slot: 50,
                winning_outcome: 0,
                void_reason: VoidReasonV1::None,
                resolution_ref: [0; 32],
                winning_shares: 0,
                outcome_shares: vec![0, 0],
                paid_winnings: 0,
                paid_cashback: 0,
                paid_refunds: 0,
            })
        };
        let command = CommandV1 {
            version: 1,
            basis: CommandBasisV1 {
                genesis: [1; 32],
                program: ID.to_bytes(),
                source: 7,
                fixture: 91,
                seq: 4,
                projection_digest: [2; 32],
                context_slot: 100,
            },
            original_terms: terms.canonical_bytes().unwrap().to_vec(),
            expected,
            action,
        };
        let admin = roles.admin.pubkey().to_bytes();
        let context = PublicContext {
            fee_payer: admin,
            creation_payer: admin,
            creator: admin,
            resolver: admin,
            pauser: admin,
            usdc_mint: [71; 32],
            rent_refund_to: roles.treasury.pubkey().to_bytes(),
            admin,
            compute_unit_price_micro_lamports: 17,
        };
        let message = command_message(&command, &context, [33; 32]).unwrap();
        (command, context, message)
    }
    fn unsigned(message: &Message) -> Vec<u8> {
        bincode::serialize(&Transaction::new_unsigned(message.clone())).unwrap()
    }
    fn wallet(roles: &BootstrapRoles, selected: KnownWallet) -> [u8; 32] {
        match selected {
            KnownWallet::Admin => roles.admin.pubkey().to_bytes(),
            KnownWallet::Buyer => roles.buyer.pubkey().to_bytes(),
        }
    }
    #[test]
    fn n2l_auth_both_ram_wallets_sign_exact_captured_bytes() {
        let roles = BootstrapRoles::new();
        let pins = pins(&roles);
        let captured = b"synthetic opaque captured auth bytes\nnonce=fixture-only";
        for selected in [KnownWallet::Admin, KnownWallet::Buyer] {
            let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
            let mut expected = kernel.expect_auth(selected, captured);
            let signature = kernel
                .sign_auth(&mut expected, &pins, wallet(&roles, selected), captured)
                .expect("exact trusted auth must sign");
            assert!(signature.verify(&wallet(&roles, selected), captured));
            assert_eq!(kernel.signing_calls(), 1);
        }
    }
    #[test]
    fn n2l_auth_maximum_bytes_sign_without_parsing_or_normalization() {
        let roles = BootstrapRoles::new();
        let pins = pins(&roles);
        let captured = vec![0xff; 4096];
        let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
        let mut expected = kernel.expect_auth(KnownWallet::Buyer, &captured);
        let signature = kernel
            .sign_auth(&mut expected, &pins, pins.buyer, &captured)
            .expect("4096 exact opaque bytes");
        assert!(signature.verify(&pins.buyer, &captured));
    }
    #[test]
    fn n2l_auth_rejects_empty_oversize_and_changed_bytes_before_signing() {
        let roles = BootstrapRoles::new();
        let pins = pins(&roles);
        for (trusted, actual, refusal) in [
            (vec![], vec![], RamSignerRefusal::AuthSize),
            (vec![3; 4097], vec![3; 4097], RamSignerRefusal::AuthSize),
            (
                b"exact\n".to_vec(),
                b"exact".to_vec(),
                RamSignerRefusal::MessageMismatch,
            ),
            (
                b"exact".to_vec(),
                b"mutated".to_vec(),
                RamSignerRefusal::MessageMismatch,
            ),
        ] {
            let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
            let mut expected = kernel.expect_auth(KnownWallet::Admin, &trusted);
            assert_eq!(
                kernel
                    .sign_auth(&mut expected, &pins, pins.admin, &actual)
                    .unwrap_err(),
                refusal
            );
            assert_eq!(kernel.signing_calls(), 0);
        }
    }
    #[test]
    fn n2l_returned_auth_signature_rejects_wrong_wallet_message_and_signature() {
        let roles = BootstrapRoles::new();
        let pins = pins(&roles);
        let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
        let mut expected = kernel.expect_auth(KnownWallet::Admin, b"captured");
        let signature = kernel
            .sign_auth(&mut expected, &pins, pins.admin, b"captured")
            .expect("real signature");
        assert!(!signature.verify(&pins.buyer, b"captured"));
        assert!(!signature.verify(&pins.admin, b"Captured"));
        let mut bytes: [u8; 64] = signature.into();
        bytes[31] ^= 1;
        assert!(!Signature::from(bytes).verify(&pins.admin, b"captured"));
    }
    #[test]
    fn n2l_auth_expectation_consumes_once() {
        let roles = BootstrapRoles::new();
        let pins = pins(&roles);
        let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
        let mut expected = kernel.expect_auth(KnownWallet::Admin, b"once");
        assert!(kernel
            .sign_auth(&mut expected, &pins, pins.admin, b"once")
            .is_ok());
        assert_eq!(
            kernel
                .sign_auth(&mut expected, &pins, pins.admin, b"once")
                .unwrap_err(),
            RamSignerRefusal::Consumed
        );
        assert_eq!(kernel.signing_calls(), 1);
    }
    #[test]
    fn n2l_native_lifecycle_signatures_restore_original_message() {
        let roles = BootstrapRoles::new();
        let pins = pins(&roles);
        for (action, limit, instruction_count) in [
            (
                CommandActionV1::CreateThenPause {
                    admission_deadline_slot: 150,
                },
                135_000u32,
                4usize,
            ),
            (
                CommandActionV1::Resolve {
                    index: 1,
                    resolution_ref: [9; 32],
                },
                35_000,
                3,
            ),
            (CommandActionV1::Pause, 30_000, 3),
            (CommandActionV1::Resume, market_client::cu::RESUME, 3),
            (CommandActionV1::ExtendThenResume { admission_deadline_slot: 150 },
                market_client::cu::EXTEND_THEN_RESUME, 4),
        ] {
            let (command, context, message) = native_case(&roles, action);
            assert_eq!(message.header.num_required_signatures, 1);
            assert_eq!(message.header.num_readonly_signed_accounts, 0);
            assert_eq!(message.instructions.len(), instruction_count);
            assert_eq!(
                message.instructions[0].data,
                [vec![2], limit.to_le_bytes().to_vec()].concat()
            );
            let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
            let mut expected = kernel
                .expect_lifecycle(KnownWallet::Admin, &command, &context, [33; 32])
                .unwrap();
            let signed = kernel
                .sign_lifecycle(&mut expected, &pins, pins.admin, &unsigned(&message))
                .expect("native lifecycle must sign");
            assert!(signed.signature.verify(&pins.admin, &message.serialize()));
            let restored = restore_legacy_transaction(&signed.packet, &message).unwrap();
            assert_eq!(restored.transaction().message, message);
            assert_eq!(restored.transaction().signatures, vec![signed.signature]);
            assert_eq!(kernel.signing_calls(), 1);
        }
    }
    #[test]
    fn n2l_changed_lifecycle_account_role_data_budget_blockhash_or_instruction_refuses() {
        let roles = BootstrapRoles::new();
        let pins = pins(&roles);
        let (command, context, original) = native_case(&roles, CommandActionV1::Pause);
        let mut changed = Vec::new();
        let mut message = original.clone();
        message.account_keys[1] = roles.buyer.pubkey();
        changed.push(("account", message));
        let mut message = original.clone();
        message.header.num_readonly_unsigned_accounts ^= 1;
        changed.push(("role", message));
        let mut message = original.clone();
        message.instructions.last_mut().unwrap().data[0] ^= 1;
        changed.push(("data", message));
        let mut message = original.clone();
        message.instructions[0].data[1] ^= 1;
        changed.push(("CU", message));
        let mut message = original.clone();
        message.recent_blockhash = [34; 32].into();
        changed.push(("blockhash", message));
        let mut message = original.clone();
        message
            .instructions
            .push(message.instructions.last().unwrap().clone());
        changed.push(("extra instruction", message));
        let mut message = original.clone();
        message.header.num_required_signatures = 2;
        changed.push(("second signer", message));
        let mut message = original.clone();
        message.header.num_readonly_signed_accounts = 1;
        changed.push(("readonly payer", message));
        for (label, message) in changed {
            let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
            let mut expected = kernel
                .expect_lifecycle(KnownWallet::Admin, &command, &context, [33; 32])
                .unwrap();
            assert_eq!(
                kernel
                    .sign_lifecycle(&mut expected, &pins, pins.admin, &unsigned(&message))
                    .unwrap_err(),
                RamSignerRefusal::MessageMismatch,
                "{label}"
            );
            assert_eq!(kernel.signing_calls(), 0, "{label}");
        }
    }
    #[test]
    fn n2l_lifecycle_presigned_v0_alt_trailing_malformed_and_oversize_refuse() {
        let roles = BootstrapRoles::new();
        let pins = pins(&roles);
        let (command, context, message) = native_case(&roles, CommandActionV1::Pause);
        let original = unsigned(&message);
        let mut presigned = Transaction::new_unsigned(message.clone());
        presigned.signatures[0] = roles.admin.sign_message(&message.serialize());
        let mut missing_signature = Transaction::new_unsigned(message.clone());
        missing_signature.signatures.clear();
        let mut extra_signature = Transaction::new_unsigned(message.clone());
        extra_signature.signatures.push(Signature::default());
        let v0 = VersionedTransaction {
            signatures: vec![Signature::default()],
            message: VersionedMessage::V0(solana_message::v0::Message {
                header: message.header,
                account_keys: message.account_keys.clone(),
                recent_blockhash: message.recent_blockhash,
                instructions: message.instructions.clone(),
                address_table_lookups: vec![],
            }),
        };
        let mut alt = v0.clone();
        if let VersionedMessage::V0(message) = &mut alt.message {
            message
                .address_table_lookups
                .push(solana_message::v0::MessageAddressTableLookup {
                    account_key: roles.buyer.pubkey(),
                    writable_indexes: vec![0],
                    readonly_indexes: vec![],
                });
        }
        let mut trailing = original.clone();
        trailing.push(0);
        for (actual, refusal) in [
            (
                bincode::serialize(&presigned).unwrap(),
                RamSignerRefusal::MessageMismatch,
            ),
            (
                bincode::serialize(&missing_signature).unwrap(),
                RamSignerRefusal::MessageMismatch,
            ),
            (
                bincode::serialize(&extra_signature).unwrap(),
                RamSignerRefusal::MessageMismatch,
            ),
            (
                bincode::serialize(&v0).unwrap(),
                RamSignerRefusal::MessageMismatch,
            ),
            (
                bincode::serialize(&alt).unwrap(),
                RamSignerRefusal::MessageMismatch,
            ),
            (trailing, RamSignerRefusal::MessageMismatch),
            (vec![], RamSignerRefusal::PayloadSize),
            (vec![0; 1233], RamSignerRefusal::PayloadSize),
            (
                original[..original.len() - 1].to_vec(),
                RamSignerRefusal::MessageMismatch,
            ),
        ] {
            let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
            let mut expected = kernel
                .expect_lifecycle(KnownWallet::Admin, &command, &context, [33; 32])
                .unwrap();
            assert_eq!(
                kernel
                    .sign_lifecycle(&mut expected, &pins, pins.admin, &actual)
                    .unwrap_err(),
                refusal
            );
            assert_eq!(kernel.signing_calls(), 0);
        }
    }
    #[test]
    fn n2l_all_public_pin_mismatches_and_unknown_wallet_refuse_before_signing() {
        let roles = BootstrapRoles::new();
        let original = pins(&roles);
        let mut changed = Vec::new();
        for index in 0..7 {
            let mut pin = original;
            match index {
                0 => pin.candidate[0] ^= 1,
                1 => pin.elf[0] ^= 1,
                2 => pin.genesis[0] ^= 1,
                3 => pin.program[0] ^= 1,
                4 => pin.instance[0] ^= 1,
                5 => pin.admin[0] ^= 1,
                _ => pin.buyer[0] ^= 1,
            }
            changed.push(pin);
        }
        for actual in changed {
            let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, original);
            let mut expected = kernel.expect_auth(KnownWallet::Admin, b"exact");
            assert_eq!(
                kernel
                    .sign_auth(&mut expected, &actual, original.admin, b"exact")
                    .unwrap_err(),
                RamSignerRefusal::Pins
            );
            assert_eq!(kernel.signing_calls(), 0);
        }
        for actual in [original.buyer, [99; 32]] {
            let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, original);
            let mut expected = kernel.expect_auth(KnownWallet::Admin, b"exact");
            assert_eq!(
                kernel
                    .sign_auth(&mut expected, &original, actual, b"exact")
                    .unwrap_err(),
                RamSignerRefusal::Wallet
            );
            assert_eq!(kernel.signing_calls(), 0);
        }
    }
    #[test]
    fn n2l_ram_key_binding_and_foreign_instance_expectation_refuse() {
        let roles = BootstrapRoles::new();
        let original = pins(&roles);
        let mut bad_binding = original;
        bad_binding.admin = original.buyer;
        let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, bad_binding);
        let mut expected = kernel.expect_auth(KnownWallet::Admin, b"exact");
        assert_eq!(
            kernel
                .sign_auth(&mut expected, &bad_binding, original.admin, b"exact")
                .unwrap_err(),
            RamSignerRefusal::Pins
        );
        assert_eq!(kernel.signing_calls(), 0);
        let issuer = RamSignerKernel::new(&roles.admin, &roles.buyer, original);
        let mut expected = issuer.expect_auth(KnownWallet::Admin, b"exact");
        let mut another_instance = original;
        another_instance.instance[0] ^= 1;
        let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, another_instance);
        assert_eq!(
            kernel
                .sign_auth(&mut expected, &another_instance, original.admin, b"exact")
                .unwrap_err(),
            RamSignerRefusal::Pins
        );
        assert_eq!(kernel.signing_calls(), 0);
    }
    #[test]
    fn n2l_lifecycle_wrong_wallet_pins_and_trusted_genesis_refuse() {
        let roles = BootstrapRoles::new();
        let original = pins(&roles);
        let (command, context, message) = native_case(&roles, CommandActionV1::Pause);
        for actual_wallet in [original.buyer, [99; 32]] {
            let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, original);
            let mut expected = kernel
                .expect_lifecycle(KnownWallet::Admin, &command, &context, [33; 32])
                .unwrap();
            assert_eq!(
                kernel
                    .sign_lifecycle(&mut expected, &original, actual_wallet, &unsigned(&message))
                    .unwrap_err(),
                RamSignerRefusal::Wallet
            );
            assert_eq!(kernel.signing_calls(), 0);
        }
        let mut wrong_pin = original;
        wrong_pin.elf[0] ^= 1;
        let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, original);
        let mut expected = kernel
            .expect_lifecycle(KnownWallet::Admin, &command, &context, [33; 32])
            .unwrap();
        assert_eq!(
            kernel
                .sign_lifecycle(
                    &mut expected,
                    &wrong_pin,
                    original.admin,
                    &unsigned(&message)
                )
                .unwrap_err(),
            RamSignerRefusal::Pins
        );
        assert_eq!(kernel.signing_calls(), 0);
        let mut wrong_chain = command;
        wrong_chain.basis.genesis[0] ^= 1;
        let mut expected = kernel
            .expect_lifecycle(KnownWallet::Admin, &wrong_chain, &context, [33; 32])
            .unwrap();
        assert_eq!(
            kernel
                .sign_lifecycle(
                    &mut expected,
                    &original,
                    original.admin,
                    &unsigned(&message)
                )
                .unwrap_err(),
            RamSignerRefusal::Pins
        );
        assert_eq!(kernel.signing_calls(), 0);
    }
    #[test]
    fn n2l_trusted_native_multisigner_or_wrong_payer_refuses() {
        let roles = BootstrapRoles::new();
        let pins = pins(&roles);
        let (command, original, _) = native_case(
            &roles,
            CommandActionV1::CreateThenPause {
                admission_deadline_slot: 150,
            },
        );
        for wrong_payer in [false, true] {
            let mut context = original;
            if wrong_payer {
                context.fee_payer = pins.buyer;
            } else {
                context.creator = pins.buyer;
            }
            let message = command_message(&command, &context, [33; 32]).unwrap();
            let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
            let mut expected = kernel
                .expect_lifecycle(KnownWallet::Admin, &command, &context, [33; 32])
                .unwrap();
            assert_eq!(
                kernel
                    .sign_lifecycle(&mut expected, &pins, pins.admin, &unsigned(&message))
                    .unwrap_err(),
                RamSignerRefusal::SignerShape
            );
            assert_eq!(kernel.signing_calls(), 0);
        }
    }
    #[test]
    fn n2l_lifecycle_expectation_consumes_once_and_signature_is_message_bound() {
        let roles = BootstrapRoles::new();
        let pins = pins(&roles);
        let (command, context, message) = native_case(&roles, CommandActionV1::Pause);
        let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
        let mut expected = kernel
            .expect_lifecycle(KnownWallet::Admin, &command, &context, [33; 32])
            .unwrap();
        let signed = kernel
            .sign_lifecycle(&mut expected, &pins, pins.admin, &unsigned(&message))
            .expect("first exact signing");
        assert!(!signed.signature.verify(&pins.buyer, &message.serialize()));
        let mut changed = message.clone();
        changed.recent_blockhash = [34; 32].into();
        assert!(!signed.signature.verify(&pins.admin, &changed.serialize()));
        assert!(restore_legacy_transaction(&signed.packet, &changed).is_err());
        let mut corrupted: [u8; 64] = signed.signature.into();
        corrupted[31] ^= 1;
        assert!(!Signature::from(corrupted).verify(&pins.admin, &message.serialize()));
        let mut corrupted_packet = signed.packet.clone();
        corrupted_packet[32] ^= 1;
        assert!(restore_legacy_transaction(&corrupted_packet, &message).is_err());
        assert_eq!(
            kernel
                .sign_lifecycle(&mut expected, &pins, pins.admin, &unsigned(&message))
                .unwrap_err(),
            RamSignerRefusal::Consumed
        );
        assert_eq!(kernel.signing_calls(), 1);
    }
    #[test]
    fn n2l_resume_requires_exact_native_message_wallet_and_consumes_once() {
        let roles=BootstrapRoles::new();let pins=pins(&roles);
        let (command,context,message)=native_case(&roles,CommandActionV1::Resume);
        let mut kernel=RamSignerKernel::new(&roles.admin,&roles.buyer,pins);
        let mut expected=kernel.expect_lifecycle(KnownWallet::Admin,&command,&context,[33;32]).unwrap();
        let mut replacement=message.clone();replacement.recent_blockhash=[34;32].into();
        assert_eq!(kernel.sign_lifecycle(&mut expected,&pins,pins.admin,&unsigned(&replacement)).unwrap_err(),RamSignerRefusal::MessageMismatch);
        assert_eq!(kernel.signing_calls(),0);
        assert_eq!(kernel.sign_lifecycle(&mut expected,&pins,pins.buyer,&unsigned(&message)).unwrap_err(),RamSignerRefusal::Wallet);
        assert_eq!(kernel.signing_calls(),0);
        let signed=kernel.sign_lifecycle(&mut expected,&pins,pins.admin,&unsigned(&message)).unwrap();
        assert!(signed.signature.verify(&pins.admin,&message.serialize()));
        assert_eq!(kernel.sign_lifecycle(&mut expected,&pins,pins.admin,&unsigned(&message)).unwrap_err(),RamSignerRefusal::Consumed);
        assert_eq!(kernel.signing_calls(),1);
    }
    #[test]
    fn n2l_extend_requires_exact_deadline_cas_wallet_and_consumes_once() {
        use anchor_lang::InstructionData;
        let roles=BootstrapRoles::new();let pins=pins(&roles);
        let (command,context,message)=native_case(&roles,CommandActionV1::ExtendThenResume {admission_deadline_slot:150});
        assert_eq!(message.instructions[2].data,market_client::instruction::ExtendAdmission {new_deadline_slot:150}.data());
        assert_eq!(message.instructions[3].data,market_client::instruction::Resume {expected_lifecycle_seq:7}.data());
        let mut kernel=RamSignerKernel::new(&roles.admin,&roles.buyer,pins);
        let mut expected=kernel.expect_lifecycle(KnownWallet::Admin,&command,&context,[33;32]).unwrap();
        let mut changed=command.clone();changed.action=CommandActionV1::ExtendThenResume {admission_deadline_slot:151};
        let mut changed_cas=command.clone();changed_cas.expected.as_mut().unwrap().lifecycle_seq=8;
        for modified in [command_message(&changed,&context,[33;32]).unwrap(),
            command_message(&changed_cas,&context,[33;32]).unwrap(),
            command_message(&command,&context,[34;32]).unwrap()] {
            assert_eq!(kernel.sign_lifecycle(&mut expected,&pins,pins.admin,&unsigned(&modified)).unwrap_err(),RamSignerRefusal::MessageMismatch);
            assert_eq!(kernel.signing_calls(),0);
        }
        assert_eq!(kernel.sign_lifecycle(&mut expected,&pins,pins.buyer,&unsigned(&message)).unwrap_err(),RamSignerRefusal::Wallet);
        assert_eq!(kernel.signing_calls(),0);
        let signed=kernel.sign_lifecycle(&mut expected,&pins,pins.admin,&unsigned(&message)).expect("exact characterized extension must sign");
        assert!(signed.signature.verify(&pins.admin,&message.serialize()));
        assert_eq!(restore_legacy_transaction(&signed.packet,&message).unwrap().transaction().message,message);
        assert_eq!(kernel.sign_lifecycle(&mut expected,&pins,pins.admin,&unsigned(&message)).unwrap_err(),RamSignerRefusal::Consumed);
        assert_eq!(kernel.signing_calls(),1);
    }
    #[test]
    fn n2l_uncharacterized_fence_keeps_zero_crypto_refusal() {
        let roles=BootstrapRoles::new();let pins=pins(&roles);
        let (command,context,message)=native_case(&roles,CommandActionV1::Fence);
        let mut kernel=RamSignerKernel::new(&roles.admin,&roles.buyer,pins);
        let mut expected=kernel.expect_lifecycle(KnownWallet::Admin,&command,&context,[33;32]).unwrap();
        assert_eq!(kernel.sign_lifecycle(&mut expected,&pins,pins.admin,&unsigned(&message)).unwrap_err(),RamSignerRefusal::NeedsCharacterization);
        assert_eq!(kernel.signing_calls(),0);
    }
    #[test]
    fn n2l_buy_and_claim_have_no_generic_byte_oracle_admission() {
        let roles = BootstrapRoles::new();
        let pins = pins(&roles);
        let mut kernel = RamSignerKernel::new(&roles.admin, &roles.buyer, pins);
        for operation in [
            UncharacterizedOperation::Buy,
            UncharacterizedOperation::Claim,
        ] {
            assert_eq!(
                kernel.sign_uncharacterized(operation).unwrap_err(),
                RamSignerRefusal::NeedsCharacterization
            );
            assert_eq!(kernel.signing_calls(), 0);
        }
    }
}

mod n1_controls {
    use super::fp005_fixture::{
        handoff_owned_writer, native_mode, route_native_acceptance, NativeMode, NativeModeRefusal,
        NormalTiming, WriterHandoffError,
    };
    use flashpoint_keeper::store::Store;
    use std::{
        fs,
        path::PathBuf,
        sync::{Mutex, MutexGuard},
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    // Store scopes serialize; this controls the existing Store lease, not a
    // second database lock or a retry after a failed writer acquisition.
    static STORE_CASE: Mutex<()> = Mutex::new(());
    struct Scratch {
        dir: PathBuf,
        _scope: MutexGuard<'static, ()>,
    }
    impl Scratch {
        fn new() -> Self {
            let scope = STORE_CASE.lock().unwrap_or_else(|error| error.into_inner());
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            for attempt in 0..8 {
                let dir = std::env::temp_dir().join(format!(
                    "fp005-n1-store-{}-{nonce}-{attempt}",
                    std::process::id()
                ));
                match fs::create_dir(&dir) {
                    Ok(()) => return Self { dir, _scope: scope },
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        eprintln!(
                            "FP005_N1_SCRATCH_COLLISION attempt={attempt} path={}",
                            dir.display()
                        );
                    }
                    Err(error) => panic!("owned synthetic Store directory: {error}"),
                }
            }
            panic!("bounded owned synthetic Store allocation exhausted");
        }
        fn db(&self) -> PathBuf {
            self.dir.join("keeper.sqlite")
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn n1_absent_and_normal_select_normal() {
        assert_eq!(native_mode(None), Ok(NativeMode::Normal));
        assert_eq!(native_mode(Some("normal")), Ok(NativeMode::Normal));
    }
    #[test]
    fn n1_unknown_mode_refuses_before_startup() {
        for option in ["", "NORMAL", "diagnostic", " normal", "normal "] {
            let mut calls = 0;
            let result = route_native_acceptance(Some(option), || panic!("unknown cannot start NORMAL"), || {
                calls += 1;
            });
            assert_eq!(result, Err(NativeModeRefusal::UnknownMode));
            assert_eq!(calls, 0);
        }
    }
    #[test]
    fn n1_normal_calls_only_joined_normal() {
        for option in [None,Some("normal")] {
            let mut normal=0;let mut diagnostic=0;
            assert_eq!(route_native_acceptance(option,||{normal+=1;Ok(())},||{diagnostic+=1;}),Ok(()));
            assert_eq!((normal,diagnostic),(1,0));
        }
    }
    #[test]
    fn n1_explicit_warp_diagnostic_keeps_single_callback() {
        let mut calls = 0;
        assert_eq!(
            native_mode(Some("warp-diagnostic")),
            Ok(NativeMode::WarpDiagnostic)
        );
        assert_eq!(
            route_native_acceptance(Some("warp-diagnostic"), || panic!("diagnostic cannot start NORMAL"), || {
                calls += 1;
            }),
            Ok(())
        );
        assert_eq!(calls, 1);
    }
    #[test]
    fn n1_normal_55_min_deadline_uses_production_start() {
        let start = Instant::now();
        let timing =
            NormalTiming::from_production_start(start, 10_000, Duration::from_secs(5701)).unwrap();
        assert!(timing.rpc_success(
            start + Duration::from_secs(3300),
            3_310_000,
            Duration::from_secs(3300),
            true
        ));
    }
    #[test]
    fn n1_normal_requires_due_native_elapsed() {
        let start = Instant::now();
        let timing =
            NormalTiming::from_production_start(start, 10_000, Duration::from_secs(5701)).unwrap();
        assert!(!timing.rpc_success(
            start + Duration::from_millis(1),
            10_001,
            Duration::from_secs(3300),
            true
        ));
    }
    #[test]
    fn n1_normal_rejects_native_time_without_actual_phase_elapsed() {
        let start = Instant::now();
        let timing =
            NormalTiming::from_production_start(start, 10_000, Duration::from_secs(5701)).unwrap();
        assert!(!timing.rpc_success(
            start + Duration::from_millis(1),
            3_310_000,
            Duration::from_secs(3300),
            true
        ));
    }
    #[test]
    fn n1_normal_rejects_late_rpc_success_at_deadline() {
        let start = Instant::now();
        let timing =
            NormalTiming::from_production_start(start, 100, Duration::from_secs(20)).unwrap();
        assert!(timing.rpc_success(
            start + Duration::from_millis(19_999),
            20_099,
            Duration::ZERO,
            true
        ));
        assert!(!timing.rpc_success(
            start + Duration::from_secs(20),
            20_100,
            Duration::ZERO,
            true
        ));
        assert!(!timing.rpc_success(
            start + Duration::from_secs(21),
            21_100,
            Duration::ZERO,
            true
        ));
        assert!(!timing.rpc_success(start, 100, Duration::ZERO, false));
    }
    #[test]
    fn n1_normal_rejects_observed_before_native_start() {
        let start = Instant::now();
        let timing =
            NormalTiming::from_production_start(start, 100, Duration::from_secs(20)).unwrap();
        assert!(!timing.rpc_success(start + Duration::from_secs(1), 99, Duration::ZERO, true));
        assert!(!timing.rpc_success(start - Duration::from_millis(1), 100, Duration::ZERO, true));
    }
    #[test]
    fn n1_normal_refuses_native_elapsed_and_deadline_overflow() {
        let start = Instant::now();
        let timing =
            NormalTiming::from_production_start(start, u64::MAX - 999, Duration::from_secs(20))
                .unwrap();
        assert!(!timing.rpc_success(
            start + Duration::from_secs(1),
            u64::MAX,
            Duration::from_secs(1),
            true
        ));
        assert!(!timing.rpc_success(start, u64::MAX, Duration::MAX, true));
        assert!(NormalTiming::from_production_start(start, 0, Duration::MAX).is_none());
    }
    #[test]
    fn n1_retained_store_refuses_competing_writer() {
        let scratch = Scratch::new();
        let writer = Store::open(scratch.db()).unwrap();
        assert!(Store::open(scratch.db()).is_err());
        drop(writer);
        assert!(Store::open(scratch.db()).is_ok());
    }
    #[test]
    fn n1_handoff_drops_store_before_callback() {
        let scratch = Scratch::new();
        let mut writer = Some(Store::open(scratch.db()).unwrap());
        let mut calls = 0;
        let result = handoff_owned_writer(&mut writer, || {
            calls += 1;
            Store::open(scratch.db())
        });
        assert!(
            result.is_ok(),
            "same-path callback must acquire the existing Store lease"
        );
        assert_eq!(calls, 1);
        assert!(writer.is_none());
        drop(result);
    }
    #[test]
    fn n1_failed_startup_leaves_consumed_writer_none() {
        let scratch = Scratch::new();
        let mut writer = Some(Store::open(scratch.db()).unwrap());
        let mut calls = 0;
        let result = handoff_owned_writer(&mut writer, || {
            calls += 1;
            Err::<(), _>("startup_failed")
        });
        assert_eq!(result, Err(WriterHandoffError::Startup("startup_failed")));
        assert_eq!(calls, 1);
        assert!(
            writer.is_none(),
            "failed callback must not reopen or retain the writer"
        );
        assert!(Store::open(scratch.db()).is_ok());
    }
    #[test]
    fn n1_missing_and_consumed_writer_never_call_startup() {
        let mut writer: Option<String> = None;
        let mut calls = 0;
        let result = handoff_owned_writer(&mut writer, || {
            calls += 1;
            Ok::<_, ()>(())
        });
        assert_eq!(result, Err(WriterHandoffError::MissingWriter));
        assert_eq!(calls, 0);
        writer = Some("owned synthetic writer".into());
        assert_eq!(
            handoff_owned_writer(&mut writer, || {
                calls += 1;
                Ok::<_, ()>(())
            }),
            Ok(())
        );
        assert!(writer.is_none());
        assert_eq!(
            handoff_owned_writer(&mut writer, || {
                calls += 1;
                Ok::<_, ()>(())
            }),
            Err(WriterHandoffError::MissingWriter)
        );
        assert_eq!(calls, 1);
    }
}

#[test]
fn numeric_warp_argument_is_checked_and_never_an_implicit_rpc_lookup() {
    assert_eq!(checked_warp_slot(123), Some(68_523));
    assert_eq!(checked_warp_slot(u64::MAX - 68_400), Some(u64::MAX));
    assert_eq!(checked_warp_slot(u64::MAX - 68_399), None);
}

#[test]
fn native_clock_delta_requires_state_and_history_and_never_slot_arithmetic() {
    for delta in [3300, 3420, 3600] {
        assert!(temporal_fit(100, 100 + delta, true, true));
    }
    for delta in [0, 3299, 3601] {
        assert!(!temporal_fit(100, 100 + delta, true, true));
    }
    assert!(!temporal_fit(100, 99, true, true));
    assert!(!temporal_fit(100, 3520, false, true));
    assert!(!temporal_fit(100, 3520, true, false));
}

#[test]
fn genuine_native_bootstrap_and_same_ledger_acceptance() {
    let option = match std::env::var("FP005_ACCEPTANCE_MODE") {
        Ok(option) => Some(option),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(_)) => panic!("invalid public native acceptance mode"),
    };
    fp005_fixture::run_native_acceptance(option.as_deref(), preserved_warp_diagnostic)
        .expect("genuine NORMAL joined acceptance required; diagnostic must be explicit");
}

fn preserved_warp_diagnostic() {
    let mut fixture = Bootstrap::new();
    fixture.assert_bootstrap();
    // The diagnostic must retain an honest NOT_ADMITTED result on failure;
    // it does not assert the selected reconstruction hero is ready.
    let diagnostic = fixture.same_ledger_probe();
    fixture.save_report(diagnostic);
    fixture.finish();
}

mod r2_controls {
    use super::fp005_fixture::{
        mint_observation, native_clock, post_revoke_mint_matches, setup_receipts_complete,
        treasury_shape, within_native_budget, BootstrapRoles,
    };
    use anchor_lang::solana_program::{bpf_loader_upgradeable, clock::Clock};
    use flashpoint_keeper::{
        indexer::run,
        planner::{CommandActionV1, CommandBasisV1, CommandV1},
        reconcile::{demo_market_roles, DevnetProfile, DevnetProfileBindings},
        rpc::RpcAccount,
        sender::{command_message, PublicContext},
    };
    use local_harness::token_fixture::TOKEN;
    use market_client::{
        state,
        templates::{FullTermsV1, QuestionSpecV1},
        ID,
    };
    use serde_json::json;
    use solana_keypair::Keypair;
    use solana_pubkey::Pubkey;
    use solana_signer::Signer;
    use std::time::Duration;

    fn command() -> CommandV1 {
        let terms = FullTermsV1::new(
            7,
            91,
            QuestionSpecV1::equalizer(2, 1).unwrap(),
            104,
            4,
            4000,
            [1, 0],
        )
        .unwrap();
        CommandV1 {
            version: 1,
            basis: CommandBasisV1 {
                genesis: [1; 32],
                program: ID.to_bytes(),
                source: 7,
                fixture: 91,
                seq: 4,
                projection_digest: [2; 32],
                context_slot: 100,
            },
            original_terms: terms.canonical_bytes().unwrap().to_vec(),
            expected: None,
            action: CommandActionV1::CreateThenPause {
                admission_deadline_slot: 150,
            },
        }
    }
    // A pure configured profile is not native account/ledger admission.
    fn context(identities: &BootstrapRoles) -> PublicContext {
        let mint = Keypair::new().pubkey();
        let profile = DevnetProfile::new(DevnetProfileBindings {
            genesis: [1; 32],
            program: ID.to_bytes(),
            config: Pubkey::find_program_address(&[state::seeds::CONFIG], &ID)
                .0
                .to_bytes(),
            program_data: Pubkey::find_program_address(&[ID.as_ref()], &bpf_loader_upgradeable::ID)
                .0
                .to_bytes(),
            mint: mint.to_bytes(),
            referral_vault: Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID)
                .0
                .to_bytes(),
            upgrade_authority: identities.admin.pubkey().to_bytes(),
            elf_digest: [2; 32],
            elf_byte_length: 64,
            abi_digest: run::abi_digest(),
            roles: identities.expected(mint),
        })
        .unwrap();
        let market_roles = demo_market_roles(&profile);
        assert_eq!(
            profile.bindings().roles.rent_refund_to,
            identities.treasury.pubkey().to_bytes()
        );
        assert_ne!(
            profile.bindings().roles.rent_refund_to,
            market_roles.rent_refund_to
        );
        PublicContext {
            fee_payer: market_roles.admin,
            creation_payer: market_roles.admin,
            creator: market_roles.creator,
            resolver: market_roles.resolver,
            pauser: market_roles.pauser,
            usdc_mint: market_roles.usdc_mint,
            rent_refund_to: market_roles.rent_refund_to,
            admin: market_roles.admin,
            compute_unit_price_micro_lamports: 0,
        }
    }
    #[test]
    fn r2_actual_bootstrap_factory_compiles_one_admin_signer() {
        let identities = BootstrapRoles::new();
        assert_ne!(identities.admin.pubkey(), identities.buyer.pubkey());
        assert_ne!(identities.admin.pubkey(), identities.treasury.pubkey());
        assert_ne!(identities.buyer.pubkey(), identities.treasury.pubkey());
        let context = context(&identities);
        let message = command_message(&command(), &context, [75; 32]).unwrap();
        assert_eq!(message.header.num_required_signatures, 1);
        assert_eq!(&message.account_keys[..1], &[identities.admin.pubkey()]);
        assert_eq!(context.resolver, identities.admin.pubkey().to_bytes());
    }
    #[test]
    fn r2_foreign_creator_or_pauser_requires_multisigner_prefix() {
        let identities = BootstrapRoles::new();
        let foreign = Keypair::new().pubkey();
        for creator in [true, false] {
            let mut context = context(&identities);
            context.creator = identities.admin.pubkey().to_bytes();
            context.pauser = identities.admin.pubkey().to_bytes();
            if creator {
                context.creator = foreign.to_bytes();
            } else {
                context.pauser = foreign.to_bytes();
            }
            let message = command_message(&command(), &context, [75; 32]).unwrap();
            assert_eq!(message.header.num_required_signatures, 2);
            let signers = &message.account_keys[..2];
            assert_eq!(signers[0], identities.admin.pubkey());
            assert!(signers.contains(&foreign));
        }
    }
    fn token() -> RpcAccount {
        let mut data = vec![0; 165];
        data[..32].copy_from_slice(&[11; 32]);
        data[32..64].copy_from_slice(&[12; 32]);
        data[108] = 1;
        RpcAccount {
            owner: TOKEN.to_bytes(),
            data,
            executable: false,
            lamports: 1,
            rent_epoch: 0,
            space: Some(165),
        }
    }
    #[test]
    fn r2_treasury_requires_exact_native_metadata_and_token_fields() {
        let valid = token();
        assert!(treasury_shape(&valid, [11; 32], [12; 32]));
        for mutation in 0..10 {
            let mut row = valid.clone();
            match mutation {
                0 => row.owner = [13; 32],
                1 => row.executable = true,
                2 => row.lamports = 0,
                3 => {
                    row.data.pop();
                }
                4 => row.data.push(0),
                5 => row.data[0] ^= 1,
                6 => row.data[32] ^= 1,
                7 => row.data[108] = 2,
                8 => row.data[64] = 1,
                9 => row.data[108] = 0,
                _ => unreachable!(),
            }
            assert!(
                !treasury_shape(&row, [11; 32], [12; 32]),
                "mutation {mutation}"
            );
        }
    }
    #[test]
    fn r2_treasury_option_tags_are_exact_and_delegated_amount_zero() {
        for offset in [72, 109, 129] {
            for tag in [1u32, 2, 256, u32::MAX] {
                let mut row = token();
                row.data[offset..offset + 4].copy_from_slice(&tag.to_le_bytes());
                assert!(
                    !treasury_shape(&row, [11; 32], [12; 32]),
                    "offset {offset}, tag {tag}"
                );
            }
        }
        let mut row = token();
        row.data[121] = 1;
        assert!(!treasury_shape(&row, [11; 32], [12; 32]));
    }
    #[test]
    fn r2_treasury_retains_ignored_none_payloads_without_normalizing() {
        let mut row = token();
        row.data[76..108].fill(19);
        row.data[113..121].fill(20);
        row.data[133..165].fill(21);
        let before = row.data.clone();
        assert!(treasury_shape(&row, [11; 32], [12; 32]));
        assert_eq!(row.data, before);
    }
    #[test]
    fn r2_budget_is_strict_at_total_and_post_warp_boundaries() {
        let ms = Duration::from_millis;
        assert!(within_native_budget(ms(159_999), None));
        assert!(!within_native_budget(ms(160_000), None));
        assert!(within_native_budget(ms(159_999), Some(ms(34_999))));
        assert!(!within_native_budget(ms(159_999), Some(ms(35_000))));
        assert!(!within_native_budget(ms(160_000), Some(ms(1))));
        // A successful RPC returning at the boundary cannot claim readiness.
        assert!(!within_native_budget(ms(160_001), Some(ms(34_999))));
        assert!(!within_native_budget(ms(100_000), Some(ms(35_001))));
    }
    #[test]
    fn r2_clock_requires_joint_context_exact_sysvar_native_shape() {
        let clock = Clock {
            slot: 100,
            unix_timestamp: 4000,
            ..Clock::default()
        };
        let valid = RpcAccount {
            owner: "Sysvar1111111111111111111111111111111111111"
                .parse::<Pubkey>()
                .unwrap()
                .to_bytes(),
            data: bincode::serialize(&clock).unwrap(),
            executable: false,
            lamports: 1,
            rent_epoch: 0,
            space: Some(40),
        };
        assert!(native_clock(&valid, 100).is_some());
        assert!(native_clock(&valid, 101).is_none());
        for mutation in 0..4 {
            let mut row = valid.clone();
            match mutation {
                0 => row.owner = [1; 32],
                1 => row.executable = true,
                2 => {
                    row.data.pop();
                }
                3 => row.data.push(0),
                _ => unreachable!(),
            }
            assert!(native_clock(&row, 100).is_none(), "mutation {mutation}");
        }
    }
    #[test]
    fn r2_six_setup_receipts_cannot_pass_vacuously_or_with_duplicates() {
        let valid = (1u8..=6)
            .map(|n| ([n; 64], json!({"slot":u64::from(n),"meta":{"err":null}})))
            .collect::<Vec<_>>();
        assert!(setup_receipts_complete(&valid));
        assert!(!setup_receipts_complete(&[]));
        assert!(!setup_receipts_complete(&valid[..5]));
        let mut duplicate = valid.clone();
        duplicate[5] = duplicate[4].clone();
        assert!(!setup_receipts_complete(&duplicate));
        let mut failed = valid.clone();
        failed[0].1["meta"]["err"] = json!("failed");
        assert!(!setup_receipts_complete(&failed));
        let mut missing = valid.clone();
        missing[0].1 = json!({"slot":1});
        assert!(!setup_receipts_complete(&missing));
        let mut zero = valid.clone();
        zero[0].0 = [0; 64];
        assert!(!setup_receipts_complete(&zero));
    }
    #[test]
    fn r2_post_revoke_raw_mint_preserves_native_body_and_fixed_shape() {
        let mut row = RpcAccount {
            owner: TOKEN.to_bytes(),
            data: vec![0; 82],
            executable: false,
            lamports: 1,
            rent_epoch: 0,
            space: Some(82),
        };
        row.data[..4].copy_from_slice(&1u32.to_le_bytes());
        row.data[4..36].fill(12);
        row.data[36..44].copy_from_slice(&1_000_000_000u64.to_le_bytes());
        row.data[44] = 6;
        row.data[45] = 1;
        let pre = mint_observation(&row);
        row.data[..4].fill(0);
        let post = mint_observation(&row);
        assert!(post_revoke_mint_matches(&post, &pre));
        for offset in [0, 4, 36, 44, 45] {
            let mut wrong = row.clone();
            wrong.data[offset] ^= 1;
            assert!(
                !post_revoke_mint_matches(&mint_observation(&wrong), &pre),
                "offset {offset}"
            );
        }
        assert_eq!(row.data[4..36], [12; 32]);
    }
}

mod d1_controls {
    use super::fp005_fixture::{native_snapshot_rows, save_partial};
    use anchor_lang::solana_program::clock::Clock;
    use flashpoint_keeper::rpc::{AccountSnapshot, RpcAccount};
    use local_harness::token_fixture::TOKEN;
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};
    use solana_pubkey::Pubkey;
    use std::{
        fs,
        panic::{catch_unwind, AssertUnwindSafe},
        path::PathBuf,
    };

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
    fn snapshot(context_slot: u64) -> AccountSnapshot {
        let clock = Clock {
            slot: 100,
            epoch_start_timestamp: 2000,
            epoch: 3,
            leader_schedule_epoch: 4,
            unix_timestamp: 4000,
        };
        let row = RpcAccount {
            owner: [0; 32],
            data: vec![],
            executable: false,
            lamports: 19,
            rent_epoch: 7,
            space: None,
        };
        let mut rows = vec![Some(row.clone()); 8];
        let mut treasury = row.clone();
        treasury.owner = TOKEN.to_bytes();
        treasury.data = vec![0; 165];
        treasury.data[..32].fill(11);
        treasury.data[32..64].fill(12);
        treasury.data[108] = 1;
        rows[6] = Some(treasury);
        rows[7] = Some(RpcAccount {
            owner: "Sysvar1111111111111111111111111111111111111"
                .parse::<Pubkey>()
                .unwrap()
                .to_bytes(),
            data: bincode::serialize(&clock).unwrap(),
            executable: false,
            lamports: 19,
            rent_epoch: 7,
            space: Some(40),
        });
        AccountSnapshot {
            context_slot,
            accounts: rows,
        }
    }
    // Synthetic per-process report dir: each test removes it on success, a failure keeps it.
    fn report(name: &str) -> (Value, PathBuf) {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.local/fp005/cp6-clock-d1-unit-20261006")
            .join(format!("synthetic-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let report = json!({"bootstrap":{"admitted":true},"transactions":[{"receipt":"retained"}],
            "controls":{"prior":"retained"},"genesis":"public-genesis", "elf_sha256":"public-elf",
            "abi_sha256":"public-abi", "profile":"public-profile"});
        save_partial(&report, &dir);
        (report, dir)
    }
    fn persisted(dir: &std::path::Path) -> Value {
        serde_json::from_slice(&fs::read(dir.join("bootstrap.json")).unwrap()).unwrap()
    }
    fn panic_text(panic: Box<dyn std::any::Any + Send>) -> String {
        if let Some(s) = panic.downcast_ref::<String>() {
            s.clone()
        } else {
            panic.downcast_ref::<&str>().unwrap().to_string()
        }
    }
    fn preserved(saved: &Value, prior: &Value) {
        for key in [
            "bootstrap",
            "transactions",
            "controls",
            "genesis",
            "elf_sha256",
            "abi_sha256",
            "profile",
        ] {
            assert_eq!(saved[key], prior[key], "prior {key}");
        }
        for key in [
            "temporal_probe",
            "method_admitted",
            "hero_admitted",
            "warp_slot",
            "Burn1",
        ] {
            assert!(saved.get(key).is_none(), "downstream {key}");
        }
        assert!(saved["controls"].get("wrong_supply").is_none());
        assert_eq!(
            saved["compiled_source_sha256"]["crates/local-harness/tests/fp005_demo.rs"],
            hex(&Sha256::digest(include_bytes!("fp005_demo.rs")))
        );
        assert_eq!(
            saved["compiled_source_sha256"]["crates/local-harness/tests/common/fp005_fixture.rs"],
            hex(&Sha256::digest(include_bytes!("common/fp005_fixture.rs")))
        );
    }
    #[test]
    fn d1_context_mismatch_persists_public_clock_before_original_panic() {
        let (mut report, dir) = report("mismatch");
        let prior = report.clone();
        let observed = snapshot(101);
        let panic = catch_unwind(AssertUnwindSafe(|| {
            native_snapshot_rows(
                &mut report,
                &dir,
                "pre-warp",
                97,
                &observed,
                [11; 32],
                [12; 32],
            );
        }))
        .unwrap_err();
        assert_eq!(panic_text(panic), "joint native Clock");
        let saved = persisted(&dir);
        assert!(
            saved["clock_observations"].is_array(),
            "missing persisted Clock observation"
        );
        preserved(&saved, &prior);
        let row = &saved["clock_observations"][0];
        assert_eq!(row["stage"], "pre-warp");
        assert_eq!(row["sequence"], 1);
        assert_eq!(
            row["location"],
            "native_snapshot:after_multiple_accounts_before_all_rows"
        );
        assert_eq!(row["request_floor"], "97");
        assert_eq!(row["response_context_slot"], "101");
        assert_eq!(
            row["requested_clock_pubkey"],
            "SysvarC1ock11111111111111111111111111111111"
        );
        assert_eq!(row["row_present"], true);
        assert_eq!(row["strict_clock_accepted"], false);
        assert_eq!(row["refusal"], "context_mismatch");
        assert_eq!(row["owner"], "Sysvar1111111111111111111111111111111111111");
        assert_eq!(row["executable"], false);
        assert_eq!(row["lamports"], "19");
        assert_eq!(row["rent_epoch"], "7");
        assert_eq!(row["space"], 40);
        assert_eq!(row["data_len"], 40);
        let raw = &observed.accounts[7].as_ref().unwrap().data;
        assert_eq!(row["public_clock_hex"], hex(raw));
        assert_eq!(row["data_sha256"], hex(&Sha256::digest(raw)));
        assert_eq!(
            row["decoded"],
            json!({"slot":"100","epoch_start_timestamp":2000,"epoch":"3","leader_schedule_epoch":"4","unix_timestamp":4000})
        );
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn d1_matching_clock_keeps_fixture_predicate_and_returns_original_rows() {
        let (mut report, dir) = report("matching");
        let prior = report.clone();
        let mut observed = snapshot(100);
        observed.accounts[7].as_mut().unwrap().lamports = 0;
        observed.accounts[7].as_mut().unwrap().space = None;
        let (rows, clock) = native_snapshot_rows(
            &mut report,
            &dir,
            "bootstrap",
            99,
            &observed,
            [11; 32],
            [12; 32],
        );
        assert_eq!(rows.len(), 8);
        assert_eq!(clock.slot, 100);
        assert!(std::ptr::eq(
            rows[7],
            observed.accounts[7].as_ref().unwrap()
        ));
        let saved = persisted(&dir);
        assert!(
            saved["clock_observations"].is_array(),
            "missing persisted Clock observation"
        );
        preserved(&saved, &prior);
        let row = &saved["clock_observations"][0];
        assert_eq!(row["strict_clock_accepted"], true);
        assert!(row["refusal"].is_null());
        assert_eq!(row["lamports"], "0");
        assert!(row["space"].is_null());
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn d1_missing_shape_and_combined_faults_capture_first_refusal_without_arbitrary_raw() {
        for (case, refusal) in [
            (0, "missing_row"),
            (1, "owner"),
            (2, "executable"),
            (3, "length"),
            (4, "length"),
            (5, "owner"),
            (6, "executable"),
            (7, "missing_row"),
        ] {
            let (mut report, dir) = report(&format!("fault{case}"));
            let prior = report.clone();
            let mut observed = snapshot(101);
            match case {
                0 => observed.accounts[7] = None,
                7 => {
                    observed.accounts.pop();
                }
                _ => {
                    let row = observed.accounts[7].as_mut().unwrap();
                    match case {
                        1 => row.owner = [1; 32],
                        2 => row.executable = true,
                        3 => {
                            row.data.pop();
                        }
                        4 => row.data.push(0),
                        5 => {
                            row.owner = [1; 32];
                            row.executable = true;
                            row.data.pop();
                        }
                        6 => {
                            row.executable = true;
                            row.data.pop();
                        }
                        _ => unreachable!(),
                    }
                }
            }
            let panic = catch_unwind(AssertUnwindSafe(|| {
                native_snapshot_rows(
                    &mut report,
                    &dir,
                    "post-warp",
                    90,
                    &observed,
                    [11; 32],
                    [12; 32],
                );
            }))
            .unwrap_err();
            let message = panic_text(panic);
            if case == 0 {
                assert_eq!(message, "native account present");
            } else if case == 7 {
                assert!(message.contains("seven native state rows plus joint Clock"));
            } else {
                assert_eq!(message, "joint native Clock");
            }
            let saved = persisted(&dir);
            assert!(
                saved["clock_observations"].is_array(),
                "missing persisted Clock observation"
            );
            preserved(&saved, &prior);
            let captured = &saved["clock_observations"][0];
            assert_eq!(captured["refusal"], refusal);
            assert_eq!(captured["strict_clock_accepted"], false);
            if let Some(row) = observed.accounts.get(7).and_then(Option::as_ref) {
                assert_eq!(captured["row_present"], true);
                assert_eq!(captured["data_len"], row.data.len());
                assert_eq!(captured["data_sha256"], hex(&Sha256::digest(&row.data)));
                assert_eq!(
                    captured.get("public_clock_hex").is_some(),
                    row.data.len() == 40
                );
            } else {
                assert_eq!(captured["row_present"], false);
                for key in [
                    "owner",
                    "executable",
                    "lamports",
                    "rent_epoch",
                    "space",
                    "data_len",
                    "data_sha256",
                    "public_clock_hex",
                    "decoded",
                ] {
                    assert!(captured.get(key).is_none(), "fabricated {key}");
                }
            }
            let _ = fs::remove_dir_all(&dir);
        }
    }
    #[test]
    fn d1_success_then_refusal_appends_and_preserves_prior_report() {
        let (mut report, dir) = report("append");
        let prior = report.clone();
        let first = snapshot(100);
        native_snapshot_rows(
            &mut report,
            &dir,
            "bootstrap",
            0,
            &first,
            [11; 32],
            [12; 32],
        );
        let first_saved = persisted(&dir);
        let second = snapshot(101);
        assert!(catch_unwind(AssertUnwindSafe(|| {
            native_snapshot_rows(
                &mut report,
                &dir,
                "pre-warp",
                100,
                &second,
                [11; 32],
                [12; 32],
            );
        }))
        .is_err());
        let saved = persisted(&dir);
        assert!(
            saved["clock_observations"].is_array(),
            "missing persisted Clock observation"
        );
        preserved(&saved, &prior);
        assert_eq!(saved["clock_observations"].as_array().unwrap().len(), 2);
        assert_eq!(
            saved["clock_observations"][0],
            first_saved["clock_observations"][0]
        );
        assert_eq!(saved["clock_observations"][1]["sequence"], 2);
        assert_eq!(
            saved["clock_observations"][1]["refusal"],
            "context_mismatch"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

// N3 source controls are deliberately NOT_RUN. Compile and observe behavioral
// RED against the callable NonAdmitted operations before implementing them.
mod n3_controls {
    use super::fp005_fixture::handoff_owned_writer;
    use super::fp005_fixture::main_launch::{
        ChildObservation, LaunchSpec, NonAdmittedMain, OwnedChild, PublicMaterial, Refusal,
    };
    use flashpoint_keeper::{indexer::history, store::Store};
    use sha2::{Digest, Sha256};
    use std::{
        cell::Cell,
        fs,
        os::unix::{
            fs::{symlink, PermissionsExt},
            process::CommandExt,
        },
        path::PathBuf,
        process::{Child, Command, Stdio},
        rc::Rc,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            for attempt in 0..8 {
                let dir = std::env::temp_dir().join(format!(
                    "fp005-n3-public-{}-{nonce}-{attempt}",
                    std::process::id()
                ));
                match fs::create_dir(&dir) {
                    Ok(()) => return Self(dir),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("owned public scratch: {e}"),
                }
            }
            panic!("bounded scratch allocation exhausted");
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn digest(bytes: &[u8]) -> [u8; 32] {
        Sha256::digest(bytes).into()
    }
    fn material(root: &Scratch) -> PublicMaterial {
        let raw_genesis = vec![1, 0, 3, 0, 5, 255];
        PublicMaterial {
            raw_genesis: raw_genesis.clone(),
            raw_catalog: b"{\n  \"public\": true\n}\n".to_vec(),
            raw_reconstructions: vec![(
                "research/fp005/reconstructions/synthetic-2026.json".into(),
                b"{ \"model\": true }\n".to_vec(),
            )],
            raw_config: b"{ \"source_only\": true }\n".to_vec(),
            expected_genesis_sha256: digest(&raw_genesis),
            origin: history::OriginManifest {
                version: 1,
                genesis: [1; 32],
                program: [2; 32],
                usdc_mint: [3; 32],
                abi_digest: [4; 32],
                origin_slot: 0,
                origin_signature: None,
                proof: history::OriginProof::ControlledLocalGenesisArtifact {
                    elf_digest: [5; 32],
                    genesis_config_digest: [1; 32],
                    initial_census_digest: history::initial_census_digest(),
                    public_genesis: history::PublicGenesisArtifact {
                        path: root.0.join("source.public-genesis.bin"),
                        raw_sha256: digest(&raw_genesis),
                        byte_length: raw_genesis.len() as u64,
                    },
                },
            },
            profile_endpoint: "http://127.0.0.1:18899".into(),
            admin: [6; 32],
            treasury: [7; 32],
            fee_payer: [6; 32],
        }
    }
    fn spec(root: &Scratch, body: &str) -> LaunchSpec {
        // This bounded owned executable is a STUB, never the production main.
        let binary = root.0.join("public-stub.sh");
        fs::write(&binary, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
        LaunchSpec {
            candidate_sha256: digest(&fs::read(&binary).unwrap()),
            binary,
            cwd: root.0.clone(),
            owned_root: root.0.clone(),
            db_relative: ".local/fp005/normal.db".into(),
            bind: "127.0.0.1:18080".into(),
            web_origin: "http://127.0.0.1:14173".into(),
            rpc_endpoint: "http://127.0.0.1:18899".into(),
        }
    }
    fn ready_spec(root: &Scratch) -> LaunchSpec {
        spec(
            root,
            "printf 'PUBLIC_STUB_READY\\n' > stub-ready; exec /bin/sleep 2",
        )
    }
    struct Writer(Rc<Cell<bool>>);
    impl Drop for Writer {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    // Future offline RED owns only this exact child/group. All waits are bounded;
    // Drop also closes the child on assertion failure. No child is spawned during
    // this source window, and stub readiness is never production readiness.
    struct StubChild {
        child: Option<Child>,
        group: Option<u32>,
        root: PathBuf,
        dropped: Rc<Cell<bool>>,
        calls: usize,
        started: Instant,
        waited: bool,
        unknown_group: bool,
        fail_start: bool,
    }
    impl StubChild {
        fn new(root: &Scratch, dropped: Rc<Cell<bool>>) -> Self {
            Self {
                child: None,
                group: None,
                root: root.0.clone(),
                dropped,
                calls: 0,
                started: Instant::now(),
                waited: false,
                unknown_group: false,
                fail_start: false,
            }
        }
        fn group_absent(&self) -> Option<bool> {
            if self.unknown_group {
                return None;
            }
            let group = i32::try_from(self.group?).ok()?;
            if group <= 1 {
                return None;
            }
            // Probe only this owned group. Only ESRCH proves absence; all other
            // native errors remain UNKNOWN and must never reopen Store.
            match unsafe { libc::kill(-group, 0) } {
                0 => Some(false),
                -1 if std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) => {
                    Some(true)
                }
                _ => None,
            }
        }
    }
    impl OwnedChild for StubChild {
        fn start(&mut self, launch: &LaunchSpec) -> Result<(), Refusal> {
            self.calls += 1;
            assert!(
                self.dropped.get(),
                "writer must drop before any child startup"
            );
            if self.fail_start {
                return Err(Refusal::Startup);
            }
            self.started = Instant::now();
            // Explicit interpretation belongs only to this public shell stub.
            // A production adapter must execute its actual checked binary.
            let child = Command::new("/bin/sh")
                .arg(&launch.binary)
                .args(launch.public_argv())
                .current_dir(&launch.cwd)
                .env_clear()
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .map_err(|_| Refusal::Startup)?;
            self.group = Some(child.id());
            let observed_group = unsafe { libc::getpgid(child.id() as i32) };
            eprintln!(
                "FP005_N3_STUB_START PID={} PGID={observed_group}",
                child.id()
            );
            self.child = Some(child);
            Ok(())
        }
        fn observe(&mut self) -> ChildObservation {
            let terminal = self
                .child
                .as_mut()
                .and_then(|child| child.try_wait().ok())
                .flatten()
                .is_some();
            ChildObservation {
                ready: self.root.join("stub-ready").is_file(),
                terminal,
                waited: self.waited,
                group_absent: self.group_absent(),
                elapsed: self.started.elapsed(),
            }
        }
        fn close(&mut self, allowance: Duration) -> ChildObservation {
            if let Some(group) = self
                .group
                .and_then(|group| i32::try_from(group).ok())
                .filter(|group| *group > 1)
            {
                let _ = unsafe { libc::kill(-group, libc::SIGKILL) };
            }
            let deadline = Instant::now() + allowance.min(Duration::from_secs(2));
            while Instant::now() < deadline {
                if self
                    .child
                    .as_mut()
                    .is_some_and(|child| child.try_wait().ok().flatten().is_some())
                {
                    self.waited = true;
                    if self.group_absent() == Some(true) {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let observation = self.observe();
            if let Some(group) = self.group {
                eprintln!("FP005_N3_STUB_CLOSE PID={group} PGID={group} TERMINAL={} WAITED={} GROUP_ABSENT={:?} ELAPSED_MS={}",
                    observation.terminal, observation.waited, observation.group_absent, observation.elapsed.as_millis());
            }
            observation
        }
    }
    impl Drop for StubChild {
        fn drop(&mut self) {
            if self.child.is_some() {
                let _ = self.close(Duration::from_secs(2));
            }
        }
    }

    #[test]
    fn n3_stage_preserves_raw_bytes_at_eventual_cli_paths() {
        let root = Scratch::new();
        let launch = ready_spec(&root);
        let public = material(&root);
        let staged =
            NonAdmittedMain::stage(&launch, &public).expect("behavioral RED: public stage");
        assert_eq!(
            fs::read(root.0.join(".local/fp005/public-genesis.bin")).unwrap(),
            public.raw_genesis
        );
        assert_eq!(
            fs::read(root.0.join(".local/fp005/public-config.json")).unwrap(),
            public.raw_config
        );
        assert_eq!(
            fs::read(root.0.join("research/fp005/catalog.json")).unwrap(),
            public.raw_catalog
        );
        for (path, bytes) in &public.raw_reconstructions {
            assert_eq!(&fs::read(root.0.join(path)).unwrap(), bytes);
        }
        assert_eq!(staged.db_path, root.0.join(&launch.db_relative));
        assert_eq!(
            staged.manifest_digest,
            history::manifest_digest(&public.origin)
        );
        assert!(!staged.hero_admitted);
    }
    #[test]
    fn n3_raw_genesis_byte_hash_length_mutations_refuse() {
        for mutation in 0..3 {
            let root = Scratch::new();
            let launch = ready_spec(&root);
            let mut public = material(&root);
            match mutation {
                0 => public.raw_genesis[0] ^= 1,
                1 => public.expected_genesis_sha256[0] ^= 1,
                _ => {
                    if let history::OriginProof::ControlledLocalGenesisArtifact {
                        public_genesis,
                        ..
                    } = &mut public.origin.proof
                    {
                        public_genesis.byte_length += 1;
                    }
                }
            }
            assert_eq!(
                NonAdmittedMain::stage(&launch, &public),
                Err(Refusal::PublicBinding)
            );
        }
    }
    #[test]
    fn n3_native_manifest_binding_ignores_artifact_path_but_covers_raw_and_origin() {
        let root = Scratch::new();
        let public = material(&root);
        let mut changed = public.origin.clone();
        if let history::OriginProof::ControlledLocalGenesisArtifact { public_genesis, .. } =
            &mut changed.proof
        {
            public_genesis.path = root.0.join("other.public-genesis.bin");
        }
        assert_eq!(
            history::manifest_digest(&public.origin),
            history::manifest_digest(&changed)
        );
        for mutation in 0..5 {
            let mut changed = public.origin.clone();
            if let history::OriginProof::ControlledLocalGenesisArtifact {
                public_genesis,
                elf_digest,
                genesis_config_digest,
                initial_census_digest,
            } = &mut changed.proof
            {
                match mutation {
                    0 => public_genesis.raw_sha256[0] ^= 1,
                    1 => public_genesis.byte_length += 1,
                    2 => elf_digest[0] ^= 1,
                    3 => genesis_config_digest[0] ^= 1,
                    _ => initial_census_digest[0] ^= 1,
                }
            }
            assert_ne!(
                history::manifest_digest(&public.origin),
                history::manifest_digest(&changed)
            );
        }
    }
    #[test]
    fn n3_final_endpoint_mismatch_refuses_before_public_export() {
        let root = Scratch::new();
        let mut launch = ready_spec(&root);
        let public = material(&root);
        launch.rpc_endpoint = "http://127.0.0.1:18900".into();
        assert_eq!(
            NonAdmittedMain::stage(&launch, &public),
            Err(Refusal::PublicBinding)
        );
        assert!(!root.0.join(".local").exists());
    }
    #[test]
    fn n3_treasury_is_not_admin_fee_payer() {
        let root = Scratch::new();
        let launch = ready_spec(&root);
        let mut public = material(&root);
        public.fee_payer = public.treasury;
        assert_eq!(
            NonAdmittedMain::stage(&launch, &public),
            Err(Refusal::PublicBinding)
        );
    }
    #[test]
    fn n3_occupied_and_symlink_paths_refuse_without_overwrite() {
        for linked in [false, true] {
            let root = Scratch::new();
            let launch = ready_spec(&root);
            let public = material(&root);
            let dir = root.0.join(".local/fp005");
            fs::create_dir_all(&dir).unwrap();
            let target = root.0.join("foreign-public");
            fs::write(&target, b"keep exact bytes").unwrap();
            let occupied = dir.join("public-genesis.bin");
            if linked {
                symlink(&target, &occupied).unwrap();
            } else {
                fs::write(&occupied, b"keep exact bytes").unwrap();
            }
            assert_eq!(
                NonAdmittedMain::stage(&launch, &public),
                Err(Refusal::OccupiedPath)
            );
            assert_eq!(fs::read(&target).unwrap(), b"keep exact bytes");
            assert_eq!(fs::read(&occupied).unwrap(), b"keep exact bytes");
        }
    }
    #[test]
    fn n3_nonowned_cwd_and_symlink_parent_refuse() {
        let root = Scratch::new();
        let foreign = Scratch::new();
        let mut launch = ready_spec(&root);
        let public = material(&root);
        launch.cwd = foreign.0.clone();
        assert_eq!(
            NonAdmittedMain::stage(&launch, &public),
            Err(Refusal::NonOwnedPath)
        );
        launch.cwd = root.0.clone();
        symlink(&foreign.0, root.0.join(".local")).unwrap();
        assert_eq!(
            NonAdmittedMain::stage(&launch, &public),
            Err(Refusal::NonOwnedPath)
        );
        assert_eq!(fs::read_dir(&foreign.0).unwrap().count(), 0);
    }
    #[test]
    fn n3_exact_main_cli_has_only_five_public_pairs() {
        let root = Scratch::new();
        let launch = ready_spec(&root);
        assert_eq!(
            launch.public_argv(),
            vec![
                "api-local-rehearsal",
                "--db",
                ".local/fp005/normal.db",
                "--bind",
                "127.0.0.1:18080",
                "--web-origin",
                "http://127.0.0.1:14173",
                "--public-config",
                ".local/fp005/public-config.json",
                "--public-genesis",
                ".local/fp005/public-genesis.bin"
            ]
        );
    }
    #[test]
    fn n3_changed_binary_refuses_before_writer_consumption() {
        let root = Scratch::new();
        let launch = ready_spec(&root);
        fs::write(&launch.binary, b"changed public stub").unwrap();
        let dropped = Rc::new(Cell::new(false));
        let mut writer = Some(Writer(dropped.clone()));
        let mut child = StubChild::new(&root, dropped.clone());
        assert_eq!(
            NonAdmittedMain::launch(&launch, &mut writer, &mut child, Duration::from_millis(100)),
            Err(Refusal::Candidate)
        );
        assert!(writer.is_some());
        assert!(!dropped.get());
        assert_eq!(child.calls, 0);
    }
    #[test]
    fn n3_writer_is_consumed_and_dropped_before_owned_start() {
        let root = Scratch::new();
        let launch = ready_spec(&root);
        let dropped = Rc::new(Cell::new(false));
        let mut writer = Some(Writer(dropped.clone()));
        let mut child = StubChild::new(&root, dropped.clone());
        let result =
            NonAdmittedMain::launch(&launch, &mut writer, &mut child, Duration::from_millis(200));
        assert!(result.is_ok(), "behavioral RED: owned launch {result:?}");
        assert!(writer.is_none());
        assert!(dropped.get());
        assert_eq!(child.calls, 1);
        assert!(!result.unwrap().hero_admitted);
        NonAdmittedMain::close(&mut child, Duration::from_secs(2)).unwrap();
    }
    #[test]
    fn n3_failed_startup_never_restores_consumed_writer() {
        let root = Scratch::new();
        let launch = ready_spec(&root);
        let dropped = Rc::new(Cell::new(false));
        let mut writer = Some(Writer(dropped.clone()));
        let mut child = StubChild::new(&root, dropped.clone());
        child.fail_start = true;
        assert_eq!(
            NonAdmittedMain::launch(&launch, &mut writer, &mut child, Duration::from_millis(100)),
            Err(Refusal::Startup)
        );
        assert!(writer.is_none());
        assert!(dropped.get());
        assert_eq!(child.calls, 1);
    }
    #[test]
    fn n3_missing_and_consumed_handoff_do_not_start_child() {
        let root = Scratch::new();
        let launch = ready_spec(&root);
        let dropped = Rc::new(Cell::new(true));
        let mut child = StubChild::new(&root, dropped);
        let mut writer: Option<Writer> = None;
        for _ in 0..2 {
            assert_eq!(
                NonAdmittedMain::launch(
                    &launch,
                    &mut writer,
                    &mut child,
                    Duration::from_millis(100)
                ),
                Err(Refusal::MissingWriter)
            );
        }
        assert_eq!(child.calls, 0);
    }
    #[test]
    fn n3_bounded_startup_hang_late_readiness_and_early_exit_refuse() {
        for (body, expected) in [
            ("exec /bin/sleep 2", Refusal::StartupTimeout),
            (
                "/bin/sleep 0.2; printf ready > stub-ready; exec /bin/sleep 2",
                Refusal::StartupTimeout,
            ),
            ("exit 0", Refusal::EarlyExit),
        ] {
            let root = Scratch::new();
            let launch = spec(&root, body);
            let dropped = Rc::new(Cell::new(false));
            let mut writer = Some(Writer(dropped.clone()));
            let mut child = StubChild::new(&root, dropped);
            let started = Instant::now();
            assert_eq!(
                NonAdmittedMain::launch(
                    &launch,
                    &mut writer,
                    &mut child,
                    Duration::from_millis(50)
                ),
                Err(expected)
            );
            assert!(started.elapsed() < Duration::from_secs(3));
            assert!(writer.is_none());
            assert!(child.observe().terminal);
            assert!(child.waited);
            assert_eq!(child.group_absent(), Some(true));
        }
    }
    #[test]
    fn n3_banner_and_exit_zero_do_not_admit_hero_or_completion() {
        let root = Scratch::new();
        let launch = ready_spec(&root);
        let dropped = Rc::new(Cell::new(false));
        let mut writer = Some(Writer(dropped.clone()));
        let mut child = StubChild::new(&root, dropped);
        let observation =
            NonAdmittedMain::launch(&launch, &mut writer, &mut child, Duration::from_millis(200))
                .unwrap();
        assert!(!observation.hero_admitted);
        assert!(!observation.integrated_ready);
        NonAdmittedMain::close(&mut child, Duration::from_secs(2)).unwrap();
        assert!(!observation.hero_admitted);
        assert!(!observation.integrated_ready);
    }
    #[test]
    fn n3_terminal_wait_and_group_absence_required_before_same_store_reopen() {
        let root = Scratch::new();
        let launch = ready_spec(&root);
        fs::create_dir_all(root.0.join(".local/fp005")).unwrap();
        let db = root.0.join(&launch.db_relative);
        let mut writer = Some(Store::open(&db).unwrap());
        let dropped = Rc::new(Cell::new(true));
        let mut child = StubChild::new(&root, dropped);
        NonAdmittedMain::launch(&launch, &mut writer, &mut child, Duration::from_millis(200))
            .unwrap();
        let calls = Cell::new(0);
        let mut reopen = || {
            calls.set(calls.get() + 1);
            Store::open(&db).map_err(|_| Refusal::Store)
        };
        assert!(matches!(
            NonAdmittedMain::reopen(&mut child, &mut reopen),
            Err(Refusal::ChildNotTerminal)
        ));
        assert_eq!(calls.get(), 0);
        NonAdmittedMain::close(&mut child, Duration::from_secs(2)).unwrap();
        child.unknown_group = true;
        assert!(matches!(
            NonAdmittedMain::reopen(&mut child, &mut reopen),
            Err(Refusal::UnknownCustody)
        ));
        assert_eq!(calls.get(), 0);
        child.unknown_group = false;
        let reopened = NonAdmittedMain::reopen(&mut child, &mut reopen).unwrap();
        assert_eq!(calls.get(), 1);
        drop(reopened);
        assert!(writer.is_none());
    }
    #[test]
    fn n3_unwind_cleanup_leaves_owned_group_absent() {
        let root = Scratch::new();
        let launch = ready_spec(&root);
        let dropped = Rc::new(Cell::new(false));
        let mut writer = Some(Writer(dropped.clone()));
        let mut child = StubChild::new(&root, dropped);
        NonAdmittedMain::launch(&launch, &mut writer, &mut child, Duration::from_millis(200))
            .unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            NonAdmittedMain::with_child(&mut child, Duration::from_secs(2), || {
                panic!("synthetic unwind")
            })
        }));
        assert!(result.is_err());
        assert!(child.observe().terminal);
        assert!(child.waited);
        assert_eq!(child.group_absent(), Some(true));
        assert!(writer.is_none());
    }
    #[test]
    fn n3_first_new_hero_namespace_is_high_bit_even_when_public_run_id_is_one() {
        let root = Scratch::new();
        let db = root.0.join("hero.db");
        let mut store = Store::open(&db).unwrap();
        let hero = store
            .reserve_demo_run("synthetic-2026", [11; 32], 1)
            .unwrap();
        assert_eq!(hero, 1u64 << 63);
        let fault = store
            .reserve_demo_run("synthetic-2026", [11; 32], 2)
            .unwrap();
        assert!(fault > hero);
        assert_eq!(
            store
                .reserve_demo_run("synthetic-2026", [11; 32], 1)
                .unwrap(),
            hero
        );
    }
    #[test]
    fn n3_invalid_public_paths_and_endpoint_literals_refuse_before_writer_drop() {
        for mutation in 0..7 {
            let root = Scratch::new();
            let mut launch = ready_spec(&root);
            match mutation {
                0 => launch.db_relative = "../normal.db".into(),
                1 => launch.db_relative = root.0.join("normal.db"),
                2 => launch.bind = "localhost:18080".into(),
                3 => launch.bind = "127.0.0.1:0".into(),
                4 => launch.web_origin = "http://example.invalid:14173".into(),
                5 => launch.rpc_endpoint = "http://localhost:18899".into(),
                _ => launch.cwd = root.0.join("missing"),
            }
            let dropped = Rc::new(Cell::new(false));
            let mut writer = Some(Writer(dropped.clone()));
            let mut child = StubChild::new(&root, dropped.clone());
            assert!(matches!(
                NonAdmittedMain::launch(
                    &launch,
                    &mut writer,
                    &mut child,
                    Duration::from_millis(100)
                ),
                Err(Refusal::NonOwnedPath | Refusal::PublicBinding)
            ));
            assert_eq!(child.calls, 0);
            assert!(!dropped.get());
            assert!(writer.is_some());
        }
    }
    #[test]
    fn n3_wait_missing_and_surviving_group_refuse_store_callback() {
        let root = Scratch::new();
        // Parent exits while its one bounded descendant remains in owned group.
        let launch = spec(&root, "/bin/sleep 2 & exit 0");
        let dropped = Rc::new(Cell::new(false));
        let mut writer = Some(Writer(dropped.clone()));
        let mut child = StubChild::new(&root, dropped);
        handoff_owned_writer(&mut writer, || child.start(&launch)).unwrap();
        // Root runtime-r1/root-stub-diagnosis.json: bounded parent-exit fixture
        // observation only; startup deadlines and absence assertions unchanged.
        let deadline = Instant::now() + Duration::from_secs(1);
        while !child.observe().terminal && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(child.observe().terminal);
        assert_eq!(child.group_absent(), Some(false));
        let calls = Cell::new(0);
        child.waited = false;
        assert!(matches!(
            NonAdmittedMain::reopen(&mut child, || {
                calls.set(1);
                Ok(())
            }),
            Err(Refusal::ChildNotTerminal)
        ));
        assert_eq!(calls.get(), 0);
        child.waited = true;
        assert!(matches!(
            NonAdmittedMain::reopen(&mut child, || {
                calls.set(1);
                Ok(())
            }),
            Err(Refusal::ChildNotTerminal)
        ));
        assert_eq!(calls.get(), 0);
        child.unknown_group = true;
        assert!(matches!(
            NonAdmittedMain::reopen(&mut child, || {
                calls.set(1);
                Ok(())
            }),
            Err(Refusal::UnknownCustody)
        ));
        assert_eq!(calls.get(), 0);
        child.unknown_group = false;
        NonAdmittedMain::close(&mut child, Duration::from_secs(2)).unwrap();
        assert_eq!(child.group_absent(), Some(true));
    }
}

// C1 controls preceded a compiled behavioral RED on the NON_ADMITTED scaffold.
// Pure streams and RAM crypto do not establish actual stdio-child integration.
mod c1_controls {
    use super::fp005_fixture::{
        ram_signer::{KnownWallet, PublicPins, RamSignerKernel},
        signing_channel::*,
    };
    use base64::{engine::general_purpose::STANDARD, Engine};
    use solana_keypair::Keypair;
    use solana_signer::Signer;

    fn request() -> Request {
        Request {
            fields: [
                "fp005-ram-wallet/v1".into(),
                "11".repeat(32),
                "1".into(),
                "sign_message".into(),
                "22".repeat(32),
                "33".repeat(32),
                "11111111111111111111111111111111".into(),
                market_client::ID.to_string(),
                "11111111111111111111111111111111".into(),
                "1".into(),
                "44".repeat(32),
                "1".into(),
                "AQID".into(),
            ],
        }
    }
    // Independent ordered fixture, not the channel encoder under test.
    fn raw(request: &Request) -> Vec<u8> {
        let mut text = String::from("{");
        for (i, (key, value)) in REQUEST_FIELDS.iter().zip(&request.fields).enumerate() {
            if i > 0 {
                text.push(',');
            }
            text.push_str(&serde_json::to_string(key).unwrap());
            text.push(':');
            text.push_str(&serde_json::to_string(value).unwrap());
        }
        text.push_str("}\n");
        text.into_bytes()
    }
    fn pins(admin: &Keypair, buyer: &Keypair) -> PublicPins {
        PublicPins {
            candidate: [0x22; 32],
            elf: [0x33; 32],
            genesis: [0; 32],
            program: market_client::ID.to_bytes(),
            instance: [0x11; 32],
            admin: admin.pubkey().to_bytes(),
            buyer: buyer.pubkey().to_bytes(),
        }
    }
    #[test]
    fn c1_request_canonical_roundtrip() {
        let row = request();
        assert_eq!(decode_request(&raw(&row)).unwrap(), row);
        assert_eq!(encode_request(&row).unwrap(), raw(&row));
    }
    #[test]
    fn c1_generic_frames_every_split_one_byte_multibyte_and_exact8192() {
        for bytes in [
            b"public\n".to_vec(),
            "é🙂\n".as_bytes().to_vec(),
            [vec![b'x'; 8191], vec![b'\n']].concat(),
        ] {
            for split in 0..=bytes.len() {
                let mut frame = FrameReader::new();
                let mut rows = frame.push(&bytes[..split]).unwrap();
                rows.extend(frame.push(&bytes[split..]).unwrap());
                frame.end().unwrap();
                assert_eq!(rows, vec![bytes.clone()]);
                assert_eq!(frame.retained_bytes(), 0);
            }
            let mut frame = FrameReader::new();
            let mut rows = Vec::new();
            for byte in &bytes {
                rows.extend(frame.push(&[*byte]).unwrap());
            }
            frame.end().unwrap();
            assert_eq!(rows, vec![bytes]);
        }
    }
    #[test]
    fn c1_frame_rejects_invalid_utf8_bom_crlf_trailing_and_truncated() {
        for bytes in [
            vec![255, 10],
            "\u{feff}{}\n".as_bytes().to_vec(),
            b"{}\r\n".to_vec(),
            b"{}\n{}\n".to_vec(),
            b"{}".to_vec(),
            vec![0xf0, 0x9f],
            [vec![b'x'; 8192], vec![10]].concat(),
        ] {
            let mut frame = FrameReader::new();
            assert!(frame.push(&bytes).and_then(|_| frame.end()).is_err());
            assert!(frame.retained_bytes() <= 8192);
            assert_eq!(frame.push(b"{}\n"), Err(Refusal::Poisoned));
        }
    }
    #[test]
    fn c1_bound_before_append_incomplete_chunks() {
        let mut frame = FrameReader::new();
        assert!(frame.push(&vec![b'x'; 8191]).unwrap().is_empty());
        assert_eq!(frame.retained_bytes(), 8191);
        assert_eq!(frame.push(b"xx"), Err(Refusal::Frame));
        assert!(frame.retained_bytes() <= 8192);
    }
    #[test]
    fn c1_raw_json_duplicate_reordered_escape_whitespace_and_type_aliases() {
        let original = String::from_utf8(raw(&request())).unwrap();
        let aliases = [
            original.replacen('{', "{\"schema\":\"other\",", 1),
            original.replacen("\"schema\"", "\"\\u0073chema\"", 1),
            original.replacen('{', "{ ", 1),
            original.replacen("\"request_id\":\"1\"", "\"request_id\":1", 1),
            original.replacen("}\n", ",\"extra\":\"x\"}\n", 1),
            original.replacen("{", "{\"request_id\":\"1\",", 1),
        ];
        for bytes in aliases {
            assert!(decode_request(bytes.as_bytes()).is_err());
        }
        let mut row: serde_json::Value = serde_json::from_slice(&raw(&request())).unwrap();
        row["op"] = serde_json::json!("sign_message");
        assert!(decode_request(format!("{}\n", row).as_bytes()).is_err());
    }
    #[test]
    fn c1_request_schema_op_pins_wallet_u64_base64_and_payload_limits() {
        for (index, value) in [
            (0, "other"),
            (1, "G"),
            (2, "0"),
            (2, "01"),
            (2, "18446744073709551616"),
            (3, "buy"),
            (3, "claim"),
            (4, "X"),
            (5, "X"),
            (6, "0"),
            (7, "0"),
            (8, "0"),
            (9, "01"),
            (10, "X"),
            (11, "0"),
            (12, "AR=="),
            (12, "AQI"),
            (12, "AQ ID"),
            (12, "_w=="),
        ] {
            let mut row = request();
            row.fields[index] = value.into();
            assert!(decode_request(&raw(&row)).is_err());
        }
        for (op, size) in [("sign_message", 4097), ("sign_transaction", 1233)] {
            let mut row = request();
            row.fields[3] = op.into();
            row.fields[12] = STANDARD.encode(vec![0; size]);
            assert!(decode_request(&raw(&row)).is_err());
        }
    }
    fn terminal(kind: bool) -> Terminal {
        Terminal {
            instance: "11".repeat(32),
            request_id: "1".into(),
            op: "sign_message".into(),
            outcome: if kind {
                Outcome::Signed(STANDARD.encode([7; 64]))
            } else {
                Outcome::Refused("needs_characterization".into())
            },
        }
    }
    fn terminal_raw(row: &Terminal) -> Vec<u8> {
        let (kind, key, value) = match &row.outcome {
            Outcome::Signed(s) => ("signed", "signature_base64", s),
            Outcome::Refused(s) => ("refused", "reason", s),
        };
        format!(
            "{{\"instance\":{},\"request_id\":{},\"op\":{},\"kind\":{},{}:{}}}\n",
            serde_json::to_string(&row.instance).unwrap(),
            serde_json::to_string(&row.request_id).unwrap(),
            serde_json::to_string(&row.op).unwrap(),
            serde_json::to_string(kind).unwrap(),
            serde_json::to_string(key).unwrap(),
            serde_json::to_string(value).unwrap()
        )
        .into_bytes()
    }
    #[test]
    fn c1_terminal_signed_and_known_refusal_roundtrip() {
        for kind in [true, false] {
            let row = terminal(kind);
            assert_eq!(
                decode_terminal(&terminal_raw(&row), &request()).unwrap(),
                row
            );
            assert_eq!(encode_terminal(&row).unwrap(), terminal_raw(&row));
        }
    }
    #[test]
    fn c1_terminal_identity_signature_and_static_reason_refusals() {
        for index in 0..8 {
            let mut row = terminal(true);
            match index {
                0 => row.instance = "99".repeat(32),
                1 => row.request_id = "2".into(),
                2 => row.op = "sign_transaction".into(),
                3 => row.outcome = Outcome::Signed("AQID".into()),
                4 => {
                    row.outcome =
                        Outcome::Signed(STANDARD.encode([7; 64]).trim_end_matches('=').into())
                }
                5 => row.outcome = Outcome::Refused("x".repeat(257)),
                6 => row.outcome = Outcome::Refused("exception with body".into()),
                _ => row.op = "buy".into(),
            }
            assert!(decode_terminal(&terminal_raw(&row), &request()).is_err());
        }
    }
    #[test]
    fn c1_terminal_raw_aliases_refused() {
        let raw = String::from_utf8(terminal_raw(&terminal(true))).unwrap();
        for altered in [
            raw.replacen('{', "{\"instance\":\"other\",", 1),
            raw.replacen("instance", "\\u0069nstance", 1),
            format!(" {raw}"),
            raw.replacen("}\n", ",\"extra\":\"x\"}\n", 1),
            raw.replacen('{', "{\"kind\":\"signed\",", 1),
        ] {
            assert!(decode_terminal(altered.as_bytes(), &request()).is_err());
        }
    }
    #[test]
    fn c1_root_auth_out_of_band_consumed_before_native_crypto() {
        let admin = Keypair::new();
        let buyer = Keypair::new();
        let p = pins(&admin, &buyer);
        let mut signer = RamSignerKernel::new(&admin, &buyer, p);
        let mut channel = Channel::new(p);
        let expectation = signer.expect_auth(KnownWallet::Buyer, &[1, 2, 3]);
        channel
            .install_root(RootExpectation::Auth(expectation))
            .unwrap();
        let mut row = request();
        row.fields[8] = buyer.pubkey().to_string();
        let result = channel.dispatch(&row, &mut signer).unwrap();
        assert!(matches!(result.outcome, Outcome::Signed(_)));
        assert_eq!(signer.signing_calls(), 1);
        assert!(!channel.has_expectation());
        assert_eq!(channel.next_id(), 2);
        assert!(channel.dispatch(&row, &mut signer).is_err());
        assert_eq!(signer.signing_calls(), 1);
    }
    #[test]
    fn c1_root_auth_wrong_bytes_and_wallet_consumes_without_signing() {
        for wrong_wallet in [false, true] {
            let admin = Keypair::new();
            let buyer = Keypair::new();
            let p = pins(&admin, &buyer);
            let mut signer = RamSignerKernel::new(&admin, &buyer, p);
            let mut channel = Channel::new(p);
            channel
                .install_root(RootExpectation::Auth(
                    signer.expect_auth(KnownWallet::Buyer, &[1, 2, 3]),
                ))
                .unwrap();
            let mut row = request();
            row.fields[8] = if wrong_wallet {
                admin.pubkey().to_string()
            } else {
                buyer.pubkey().to_string()
            };
            if !wrong_wallet {
                row.fields[12] = "AQIE".into();
            }
            assert!(matches!(
                channel.dispatch(&row, &mut signer).unwrap().outcome,
                Outcome::Refused(_)
            ));
            assert!(!channel.has_expectation());
            assert_eq!(signer.signing_calls(), 0);
            assert_eq!(channel.next_id(), 2);
        }
    }
    #[test]
    fn c1_unknown_buy_claim_no_expectation_cannot_sign() {
        for op in ["buy", "claim", "sign_transaction"] {
            let admin = Keypair::new();
            let buyer = Keypair::new();
            let p = pins(&admin, &buyer);
            let mut signer = RamSignerKernel::new(&admin, &buyer, p);
            let mut channel = Channel::new(p);
            let mut row = request();
            row.fields[3] = op.into();
            assert!(channel.dispatch(&row, &mut signer).is_err());
            assert_eq!(signer.signing_calls(), 0);
        }
    }
    #[test]
    fn c1_root_expectation_cannot_be_overwritten() {
        let admin = Keypair::new();
        let buyer = Keypair::new();
        let p = pins(&admin, &buyer);
        let signer = RamSignerKernel::new(&admin, &buyer, p);
        let mut channel = Channel::new(p);
        channel
            .install_root(RootExpectation::Auth(
                signer.expect_auth(KnownWallet::Buyer, b"one"),
            ))
            .unwrap();
        assert!(channel
            .install_root(RootExpectation::Auth(
                signer.expect_auth(KnownWallet::Buyer, b"two")
            ))
            .is_err());
        assert!(channel.has_expectation());
    }
    #[test]
    fn c1_child_channel_order_rejects_skipped_duplicate_and_wrong_instance() {
        for (index, value) in [(2, "2"), (2, "0"), (1, "wrong")] {
            let admin = Keypair::new();
            let buyer = Keypair::new();
            let p = pins(&admin, &buyer);
            let mut signer = RamSignerKernel::new(&admin, &buyer, p);
            let mut channel = Channel::new(p);
            channel
                .install_root(RootExpectation::Auth(
                    signer.expect_auth(KnownWallet::Buyer, &[1, 2, 3]),
                ))
                .unwrap();
            let mut row = request();
            row.fields[index] = value.into();
            assert!(channel.dispatch(&row, &mut signer).is_err());
            assert_eq!(signer.signing_calls(), 0);
            assert_eq!(channel.next_id(), 1);
        }
    }
    #[test]
    fn c1_transport_uncertainty_never_resets_or_claims_child_closure() {
        for event in [
            Uncertainty::Write,
            Uncertainty::Cancel,
            Uncertainty::Eof,
            Uncertainty::Timeout,
            Uncertainty::Malformed,
            Uncertainty::Unsolicited,
            Uncertainty::Duplicate,
            Uncertainty::Late,
        ] {
            let admin = Keypair::new();
            let buyer = Keypair::new();
            let p = pins(&admin, &buyer);
            let mut signer = RamSignerKernel::new(&admin, &buyer, p);
            let mut channel = Channel::new(p);
            channel.uncertain(event);
            assert!(channel.poisoned());
            assert_eq!(
                channel.dispatch(&request(), &mut signer),
                Err(Refusal::Poisoned)
            );
            assert_eq!(signer.signing_calls(), 0);
        }
    }
    #[test]
    fn c1_auth_native_signature_verifies_exact_bytes_not_changed_message() {
        let admin = Keypair::new();
        let buyer = Keypair::new();
        let p = pins(&admin, &buyer);
        let mut signer = RamSignerKernel::new(&admin, &buyer, p);
        let mut channel = Channel::new(p);
        channel
            .install_root(RootExpectation::Auth(
                signer.expect_auth(KnownWallet::Buyer, &[1, 2, 3]),
            ))
            .unwrap();
        let mut row = request();
        row.fields[8] = buyer.pubkey().to_string();
        let terminal = channel.dispatch(&row, &mut signer).unwrap();
        let Outcome::Signed(encoded) = terminal.outcome else {
            panic!("auth signature expected")
        };
        let bytes = STANDARD.decode(encoded).unwrap();
        let signature = solana_transaction::Signature::try_from(bytes.as_slice()).unwrap();
        assert!(signature.verify(&p.buyer, &[1, 2, 3]));
        assert!(!signature.verify(&p.buyer, &[1, 2, 4]));
        assert!(!signature.verify(&p.admin, &[1, 2, 3]));
    }
    fn lifecycle_case() -> (
        super::fp005_fixture::BootstrapRoles,
        flashpoint_keeper::planner::CommandV1,
        flashpoint_keeper::sender::PublicContext,
        solana_message::Message,
    ) {
        use flashpoint_keeper::planner::{
            CommandActionV1, CommandBasisV1, CommandV1, MarketStatusV1, ObservedMarketV1,
            VoidReasonV1,
        };
        use flashpoint_keeper::sender::{command_message, PublicContext};
        use market_client::templates::{FullTermsV1, QuestionSpecV1};
        let roles = super::fp005_fixture::BootstrapRoles::new();
        let admin = roles.admin.pubkey().to_bytes();
        // Typed public fixture: existing native constructor alone owns ABI,
        // account ordering, CU budgets and unsigned transaction bytes.
        let terms = FullTermsV1::new(
            7,
            91,
            QuestionSpecV1::equalizer(2, 1).unwrap(),
            104,
            4,
            4000,
            [1, 0],
        )
        .unwrap();
        let command = CommandV1 {
            version: 1,
            basis: CommandBasisV1 {
                genesis: [0; 32],
                program: market_client::ID.to_bytes(),
                source: 7,
                fixture: 91,
                seq: 4,
                projection_digest: [2; 32],
                context_slot: 100,
            },
            original_terms: terms.canonical_bytes().unwrap().to_vec(),
            expected: Some(ObservedMarketV1 {
                account_version: 1,
                status: MarketStatusV1::Open,
                epoch: 3,
                lifecycle_seq: 7,
                event_seq: 9,
                admission_deadline_slot: 50,
                winning_outcome: 0,
                void_reason: VoidReasonV1::None,
                resolution_ref: [0; 32],
                winning_shares: 0,
                outcome_shares: vec![0, 0],
                paid_winnings: 0,
                paid_cashback: 0,
                paid_refunds: 0,
            }),
            action: CommandActionV1::Pause,
        };
        let context = PublicContext {
            fee_payer: admin,
            creation_payer: admin,
            creator: admin,
            resolver: admin,
            pauser: admin,
            usdc_mint: [71; 32],
            rent_refund_to: roles.treasury.pubkey().to_bytes(),
            admin,
            compute_unit_price_micro_lamports: 17,
        };
        let message = command_message(&command, &context, [33; 32]).unwrap();
        (roles, command, context, message)
    }
    #[test]
    fn c1_root_native_lifecycle_delegates_existing_message_crypto() {
        let (roles, command, context, message) = lifecycle_case();
        let p = pins(&roles.admin, &roles.buyer);
        let mut signer = RamSignerKernel::new(&roles.admin, &roles.buyer, p);
        let mut channel = Channel::new(p);
        let token = signer
            .expect_lifecycle(KnownWallet::Admin, &command, &context, [33; 32])
            .unwrap();
        channel
            .install_root(RootExpectation::Lifecycle(token))
            .unwrap();
        let unsigned = bincode::serialize(&solana_transaction::Transaction::new_unsigned(
            message.clone(),
        ))
        .unwrap();
        let mut row = request();
        row.fields[3] = "sign_transaction".into();
        row.fields[8] = roles.admin.pubkey().to_string();
        row.fields[12] = STANDARD.encode(unsigned);
        let terminal = channel.dispatch(&row, &mut signer).unwrap();
        let Outcome::Signed(encoded) = terminal.outcome else {
            panic!("lifecycle signature expected")
        };
        let bytes = STANDARD.decode(encoded).unwrap();
        let signature = solana_transaction::Signature::try_from(bytes.as_slice()).unwrap();
        assert!(signature.verify(&p.admin, &message.serialize()));
        assert!(!channel.has_expectation());
        assert_eq!(signer.signing_calls(), 1);
        assert_eq!(channel.next_id(), 2);
    }
    #[test]
    fn c1_native_lifecycle_wrong_bytes_and_wallet_refuse_without_crypto() {
        for wrong_wallet in [false, true] {
            let (roles, command, context, message) = lifecycle_case();
            let p = pins(&roles.admin, &roles.buyer);
            let mut signer = RamSignerKernel::new(&roles.admin, &roles.buyer, p);
            let mut channel = Channel::new(p);
            channel
                .install_root(RootExpectation::Lifecycle(
                    signer
                        .expect_lifecycle(KnownWallet::Admin, &command, &context, [33; 32])
                        .unwrap(),
                ))
                .unwrap();
            let mut bytes =
                bincode::serialize(&solana_transaction::Transaction::new_unsigned(message))
                    .unwrap();
            if !wrong_wallet {
                let last = bytes.len() - 1;
                bytes[last] ^= 1;
            }
            let mut row = request();
            row.fields[3] = "sign_transaction".into();
            row.fields[8] = if wrong_wallet {
                roles.buyer.pubkey().to_string()
            } else {
                roles.admin.pubkey().to_string()
            };
            row.fields[12] = STANDARD.encode(bytes);
            assert!(matches!(
                channel.dispatch(&row, &mut signer).unwrap().outcome,
                Outcome::Refused(_)
            ));
            assert_eq!(signer.signing_calls(), 0);
            assert!(!channel.has_expectation());
            assert_eq!(channel.next_id(), 2);
        }
    }
    #[test]
    fn c1_request_valid_payload_limits_and_u64_maximum() {
        for (op, size) in [("sign_message", 4096), ("sign_transaction", 1232)] {
            let mut row = request();
            row.fields[3] = op.into();
            row.fields[12] = STANDARD.encode(vec![0; size]);
            row.fields[2] = "18446744073709551615".into();
            row.fields[9] = row.fields[2].clone();
            row.fields[11] = row.fields[2].clone();
            assert_eq!(decode_request(&raw(&row)).unwrap(), row);
        }
    }
    #[test]
    fn c1_channel_independent_pins_mismatch_never_signs() {
        for index in [1, 4, 5, 6, 7] {
            let admin = Keypair::new();
            let buyer = Keypair::new();
            let p = pins(&admin, &buyer);
            let mut signer = RamSignerKernel::new(&admin, &buyer, p);
            let mut channel = Channel::new(p);
            channel
                .install_root(RootExpectation::Auth(
                    signer.expect_auth(KnownWallet::Buyer, &[1, 2, 3]),
                ))
                .unwrap();
            let mut row = request();
            row.fields[8] = buyer.pubkey().to_string();
            row.fields[index] = if index == 6 || index == 7 {
                admin.pubkey().to_string()
            } else {
                "99".repeat(32)
            };
            assert!(channel.dispatch(&row, &mut signer).is_err());
            assert_eq!(signer.signing_calls(), 0);
            assert_eq!(channel.next_id(), 1);
        }
    }
    #[test]
    fn c1_invalid_frames_every_chunk_boundary() {
        for bytes in [
            vec![255, 10],
            vec![0xf0, 0x9f],
            "\u{feff}{}\n".as_bytes().to_vec(),
            b"{}\r\n".to_vec(),
            b"{}\n{}\n".to_vec(),
        ] {
            for split in 0..=bytes.len() {
                let mut frame = FrameReader::new();
                assert!(frame
                    .push(&bytes[..split])
                    .and_then(|_| frame.push(&bytes[split..]))
                    .and_then(|_| frame.end())
                    .is_err());
                assert!(frame.retained_bytes() <= FRAME_LIMIT);
            }
        }
    }
}


// SOURCE-only N2B controls. Positive admissions deliberately require behavioral
// RED from the callable NonAdmitted scaffold before any enforcement is written.
// All observations below are synthetic public inputs, never authentic bank proof.
mod n2b_controls {
    use super::fp005_fixture::{n2b_intent::*, ram_signer::PublicPins};
    use anchor_lang::{InstructionData, ToAccountMetas};
    use market_client::{accounts, instruction, state, ID};
    use solana_instruction::{AccountMeta, Instruction};
    use solana_message::Message;
    use solana_pubkey::Pubkey;
    use solana_transaction::Transaction;

    const QUANTITY: u128 = 36_893_488_147_419;
    // Existing SDK minimumShares(36893488147419n, 1000) frozen public vector.
    // No second Rust slippage implementation; future producer supplies this value.
    const SDK_MINIMUM: u128 = 33_204_139_332_678;
    fn key(n: u8) -> Pubkey { Pubkey::new_from_array([n; 32]) }
    fn wallet() -> Pubkey { key(90) }
    fn fences() -> Fences {
        Fences {
            pins: PublicPins { candidate: [1;32], elf: [2;32], genesis: [3;32],
                program: ID.to_bytes(), instance: [4;32], admin: [5;32],
                buyer: wallet().to_bytes() },
            run: 1, wallet: 2, replay: 3, draft: 4, lifecycle: 5,
        }
    }
    fn context() -> ObservationContext {
        ObservationContext { slot: 100, bank_height: 80, blockhash: [6;32],
            last_valid_height: 120, source_revision: [7;32],
            snapshot_digest: [8;32], custody: [9;32] }
    }
    fn market() -> state::Market {
        let mut m=state::Market::default();
        m.version=state::ACCOUNT_VERSION; m.market_id=[21;32];
        m.status=state::status::OPEN; m.epoch=7; m.k=2;
        m.bump=Pubkey::find_program_address(&[state::seeds::MARKET,&m.market_id],&ID).1;
        m.vault_bump=Pubkey::find_program_address(
            &[state::seeds::VAULT,market_key().as_ref()],&ID).1;
        m.alpha_q64=state::ALPHA_Q64;
        m.outcomes[0].p=state::P0_Q64; m.outcomes[1].p=state::P0_Q64;
        m.source_id=1; m.fixture_id=91; m.question_key=[22;32];
        m.birth_ref=[23;32]; m.terms_hash=[24;32]; m.admission_deadline_slot=150;
        m
    }
    fn market_key() -> Pubkey {
        Pubkey::find_program_address(&[state::seeds::MARKET, &[21;32]], &ID).0
    }
    fn position_key() -> Pubkey {
        Pubkey::find_program_address(&[state::seeds::POSITION,
            market_key().as_ref(), wallet().as_ref()], &ID).0
    }
    fn vault_key() -> Pubkey {
        Pubkey::find_program_address(&[state::seeds::VAULT, market_key().as_ref()], &ID).0
    }
    fn capture(claim: bool) -> NativeCapture {
        let mut m=market();
        let mut p=state::Position::default();
        p.version=state::ACCOUNT_VERSION; p.market=market_key();
        p.authority=wallet(); p.rent_refund_to=wallet();
        p.bump=Pubkey::find_program_address(&[state::seeds::POSITION,
            market_key().as_ref(),wallet().as_ref()],&ID).1;
        if claim {
            m.status=state::status::RESOLVED; m.r_final=100;
            m.s_winner=100; m.winning_outcome=0; m.cashback_accrued=3;
            m.reserve_r=100; m.fee_locked=3; m.total_gross=103;
            m.outcomes[0].s=100; m.outcomes[0].r=100; m.resolution_ref=[25;32];
            p.shares[0]=25; p.cashback_accrued=3;
        }
        NativeCapture { market_key:market_key(), market:m,
            position_key:position_key(), position:Some(p),
            source:SourceBinding { source_id:1, fixture_id:91,
                question_key:[22;32], birth_ref:[23;32], terms_hash:[24;32],
                resolution_ref:if claim {[25;32]} else {[0;32]} },
            context:context(),
            debit:DebitSnapshot { wallet_lamports:1_000_000, fee_lamports:5000,
                rent_lamports:0, buyer_token:TokenSnapshot { address:key(91),
                    mint:key(92), authority:wallet(), amount:1000 },
                vault:TokenSnapshot { address:vault_key(), mint:key(92),
                    authority:market_key(), amount:200 },
                other_owned_money_writes:0 },
        }
    }
    fn draft() -> BuyDraft {
        BuyDraft { wallet:wallet(), market:market_key(), position:position_key(),
            destination:key(91), outcome:0, gross:2, bps:1000, epoch:7,
            intent:[17;16], referrer:None, open_position:false,
            open_referral:false, fences:fences() }
    }
    fn buy_abi(d: &BuyDraft, min_shares:u128) -> Vec<Instruction> {
        let mut out=Vec::new();
        if d.open_position {
            out.push(Instruction { program_id:ID,
                accounts:accounts::OpenPosition { payer:d.wallet, market:d.market,
                    authority:d.wallet, position:d.position,
                    system_program:Pubkey::default() }.to_account_metas(None),
                data:instruction::OpenPosition {}.data() });
        }
        if d.open_referral {
            let referrer=d.referrer.expect("synthetic root referrer");
            let accrual=Pubkey::find_program_address(&[state::seeds::REFERRAL_ACCRUAL,
                d.market.as_ref(), referrer.as_ref()], &ID).0;
            out.push(Instruction { program_id:ID,
                accounts:accounts::OpenReferralAccrual { payer:d.wallet, market:d.market,
                    referrer, referral_accrual:accrual,
                    system_program:Pubkey::default() }.to_account_metas(None),
                data:instruction::OpenReferralAccrual {}.data() });
        }
        out.push(Instruction { program_id:ID,
            accounts:accounts::Buy { config:Pubkey::find_program_address(
                    &[state::seeds::CONFIG], &ID).0,
                market:d.market, position:d.position, buyer:d.wallet,
                buyer_token:d.destination, vault:vault_key(), usdc_mint:key(92),
                token_program:local_harness::token_fixture::TOKEN,
                referral_accrual:d.referrer.map(|r| Pubkey::find_program_address(
                    &[state::seeds::REFERRAL_ACCRUAL,d.market.as_ref(),r.as_ref()],&ID).0),
                event_authority:Pubkey::find_program_address(&[b"__event_authority"],&ID).0,
                program:ID }.to_account_metas(None),
            data:instruction::Buy { outcome:d.outcome,gross:d.gross,min_shares,
                expected_epoch:d.epoch,client_intent_id:d.intent,referrer:d.referrer }.data() });
        out
    }
    fn claim_abi(d:&ClaimDraft) -> Vec<Instruction> {
        vec![Instruction { program_id:ID,
            accounts:accounts::SettlePosition {
                config:Pubkey::find_program_address(&[state::seeds::CONFIG],&ID).0,
                market:d.market,position:d.position,authority:d.wallet,vault:vault_key(),
                destination:d.destination,usdc_mint:key(92),
                token_program:local_harness::token_fixture::TOKEN,
                event_authority:Pubkey::find_program_address(&[b"__event_authority"],&ID).0,
                program:ID }.to_account_metas(None),
            data:instruction::SettlePosition {}.data() }]
    }
    fn packet(m:Message) -> Vec<u8> {
        bincode::serialize(&Transaction::new_unsigned(m)).unwrap()
    }
    fn message(abi:&[Instruction]) -> Message {
        Message::new_with_blockhash(abi,Some(&wallet()),&[6;32].into())
    }
    fn simulation(stage:SimulationStage, intent:[u8;16], abi:&[Instruction], claim:bool)
        -> ObservedSimulation {
        let bytes=packet(message(abi));
        let mut post=capture(claim);
        post.debit.rent_lamports=if abi.len()>1 {100} else {0};
        post.debit.wallet_lamports=1_000_000-5000-post.debit.rent_lamports;
        let quote=if claim { None } else {
            Some(curve_math::quote(curve_math::QuoteInput { total_micro:0,own_micro:0,
                supply_q64:0,price_q64:state::P0_Q64,net_micro:1,
                alpha_q64:state::ALPHA_Q64 }).unwrap())
        };
        if claim {
            post.position.as_mut().unwrap().settled=true;
            post.market.paid_winnings=25; post.market.paid_cashback=3;
            post.market.event_seq=1;
            post.debit.buyer_token.amount=1028; post.debit.vault.amount=172;
        } else {
            post.position.as_mut().unwrap().shares[0]=QUANTITY;
            post.position.as_mut().unwrap().gross_paid=2;
            post.position.as_mut().unwrap().buy_count=1;
            post.market.reserve_r=1; post.market.fee_locked=1;
            post.market.total_gross=2; post.market.buy_count=1;
            post.market.outcomes[0].r=1;post.market.outcomes[0].s=QUANTITY;
            post.market.event_seq=1;
            post.debit.buyer_token.amount=998;post.debit.vault.amount=202;
        }
        ObservedSimulation { stage,intent,context:context(),
            packet:bytes.clone(),packet_digest:wire_digest(&bytes),
            fee_message_digest:wire_digest(&message(abi).serialize()),
            native_quote:quote,poststate:post }
    }
    fn incoming(bytes:Vec<u8>,echo:DraftEcho) -> IncomingPacket {
        IncomingPacket { wallet:wallet(),intent:[17;16],draft:echo,
            fee_message_digest:[0;32],journal_wire_digest:Some(wire_digest(&bytes)),
            final_simulation_digest:wire_digest(&bytes),packet:bytes,fences:fences() }
    }
    fn buy_case(opens:bool) -> (BuyRoot,IncomingPacket,SubmissionObservation) {
        let mut d=draft();
        if opens {d.open_position=true;d.open_referral=true;d.referrer=Some(key(94));}
        let final_abi=buy_abi(&d,SDK_MINIMUM);
        let quote_abi=buy_abi(&d,1);
        let oracle=message(&final_abi);
        let mut i=incoming(packet(oracle.clone()),DraftEcho::Buy(d));
        i.fee_message_digest=wire_digest(&oracle.serialize());
        let mut original=capture(false);
        if opens {original.position=None;original.debit.rent_lamports=100;}
        let mut fresh=capture(false);
        if opens {fresh.position=None;fresh.debit.rent_lamports=100;}
        fresh.context.slot=101;fresh.context.bank_height=81;
        let root=BuyRoot { draft:d,original,
            sdk_minimum:SdkMinimum { native_quantity:QUANTITY,root_bps:1000,
                minimum_shares:SDK_MINIMUM },expected_abi:final_abi.clone(),
            expected_message:oracle,
            simulations:vec![simulation(SimulationStage::InitialQuote,d.intent,&quote_abi,false),
                simulation(SimulationStage::RepeatQuote,d.intent,&quote_abi,false),
                simulation(SimulationStage::FinalMinimum,d.intent,&final_abi,false)] };
        let submit=SubmissionObservation { fresh,fences:fences(),current_height:81,
            reserved_journal_wire:Some(i.packet.clone()) };
        (root,i,submit)
    }
    fn claim_case() -> (ClaimRoot,IncomingPacket,SubmissionObservation) {
        let d=ClaimDraft { wallet:wallet(),market:market_key(),position:position_key(),
            destination:key(91),intent:[17;16],fences:fences() };
        let abi=claim_abi(&d);let oracle=message(&abi);
        let mut i=incoming(packet(oracle.clone()),DraftEcho::Claim(d));
        i.fee_message_digest=wire_digest(&oracle.serialize());
        let root=ClaimRoot { draft:d,original:capture(true),expected_abi:abi.clone(),
            expected_message:oracle,simulation:simulation(SimulationStage::Claim,d.intent,&abi,true) };
        let mut fresh=capture(true);fresh.context.slot=101;fresh.context.bank_height=81;
        let submit=SubmissionObservation { fresh,fences:fences(),current_height:81,
            reserved_journal_wire:Some(i.packet.clone()) };
        (root,i,submit)
    }
    // Malicious packets can be observed and hashed correctly. Keep the independent
    // root draft/ABI/oracle unchanged while replacing only observed packet bindings.
    fn replace_buy_packet(r:&mut BuyRoot,i:&mut IncomingPacket,s:&mut SubmissionObservation,m:Message) {
        i.packet=packet(m.clone());i.fee_message_digest=wire_digest(&m.serialize());
        i.final_simulation_digest=wire_digest(&i.packet);
        i.journal_wire_digest=Some(wire_digest(&i.packet));
        let last=r.simulations.last_mut().unwrap();
        last.packet=i.packet.clone();last.packet_digest=i.final_simulation_digest;
        last.fee_message_digest=i.fee_message_digest;
        s.reserved_journal_wire=Some(i.packet.clone());
    }
    fn reject_buy(f:impl FnOnce(&mut BuyRoot,&mut IncomingPacket,&mut SubmissionObservation),why:Refusal) {
        let (mut r,mut i,mut s)=buy_case(true);f(&mut r,&mut i,&mut s);
        let mut e=Kernel::expect_buy(r);
        assert_eq!(Kernel::admit(&mut e,&i,&s).err(),Some(why));
    }
    fn reject_claim(f:impl FnOnce(&mut ClaimRoot,&mut IncomingPacket,&mut SubmissionObservation),why:Refusal) {
        let (mut r,mut i,mut s)=claim_case();f(&mut r,&mut i,&mut s);
        let mut e=Kernel::expect_claim(r);
        assert_eq!(Kernel::admit(&mut e,&i,&s).err(),Some(why));
    }
    #[test]
    fn n2b_positive_generated_buy_without_opens() {
        let (r,i,s)=buy_case(false);
        let checked=market_client::transaction::check_unsigned_legacy_transaction(&i.packet,&i.wallet).unwrap();
        assert_eq!(checked.packet_bytes(),i.packet);
        let mut e=Kernel::expect_buy(r);
        assert!(Kernel::admit(&mut e,&i,&s).is_ok(),"SOURCE scaffold must reach behavioral RED");
    }
    #[test]
    fn n2b_positive_generated_optional_opens_then_buy() {
        let (r,i,s)=buy_case(true);assert_eq!(r.expected_abi.len(),3);
        let mut e=Kernel::expect_buy(r);assert!(Kernel::admit(&mut e,&i,&s).is_ok());
    }
    #[test]
    fn n2b_positive_resolved_claim_native_entitlement() {
        let (r,i,s)=claim_case();let p=r.original.position.as_ref().unwrap();
        assert_eq!(curve_math::claim_floor(r.original.market.r_final,p.shares[0],
            r.original.market.s_winner).unwrap().checked_add(p.cashback_accrued),Some(28));
        assert_eq!(r.expected_abi.len(),1);
        let mut e=Kernel::expect_claim(r);assert!(Kernel::admit(&mut e,&i,&s).is_ok());
    }
    #[test]
    fn n2b_positive_native_fee_quote_and_sdk_minimum_vector() {
        assert_eq!(curve_math::fee_ceil(2),(1,1));
        let (r,i,s)=buy_case(false);
        assert_eq!(r.simulations[0].native_quote.unwrap().quantity_q64,QUANTITY);
        assert_eq!(r.sdk_minimum.minimum_shares,SDK_MINIMUM);
        let mut e=Kernel::expect_buy(r);assert!(Kernel::admit(&mut e,&i,&s).is_ok());
    }
    #[test]
    fn n2b_positive_semantic_readonly_permutation_preserves_original_message() {
        let (mut r,mut i,mut s)=buy_case(false);let mut m=r.expected_message.clone();
        // Reindex a synthetic message, never normalize an incoming runtime packet.
        let n=m.account_keys.len();m.account_keys.swap(n-1,n-2);
        for ix in &mut m.instructions {
            let swap=|x:u8| if usize::from(x)==n-1 {u8::try_from(n-2).unwrap()}
                else if usize::from(x)==n-2 {u8::try_from(n-1).unwrap()} else {x};
            ix.program_id_index=swap(ix.program_id_index);
            for a in &mut ix.accounts {*a=swap(*a);}
        }
        let original=m.serialize();replace_buy_packet(&mut r,&mut i,&mut s,m);
        let mut e=Kernel::expect_buy(r);let mut a=Kernel::admit(&mut e,&i,&s).unwrap();
        let ready=Kernel::consume_before_crypto(&mut a,&s.fences).unwrap();
        assert_eq!(ready.message_bytes(),original);assert_eq!(ready.packet_bytes(),i.packet);
    }
    #[test]
    fn n2b_one_use_consumes_before_synthetic_crypto_failure() {
        let (r,i,s)=buy_case(false);let mut e=Kernel::expect_buy(r);
        let mut a=Kernel::admit(&mut e,&i,&s).unwrap();
        let _original=Kernel::consume_before_crypto(&mut a,&s.fences).unwrap();
        // A failed future existing-owner crypto call must not restore the token.
        let synthetic_crypto_result:Result<(),()>=Err(());assert!(synthetic_crypto_result.is_err());
        assert_eq!(Kernel::consume_before_crypto(&mut a,&s.fences).err(),Some(Refusal::Consumed));
        assert_eq!(Kernel::admit(&mut e,&i,&s).err(),Some(Refusal::Consumed));
    }
    #[test]
    fn n2b_root_draft_mismatch() {reject_buy(|_,i,_|if let DraftEcho::Buy(d)=&mut i.draft {d.gross+=1;},Refusal::Draft);}
    #[test]
    fn n2b_changed_callback_intent() {reject_buy(|_,i,_|i.intent[0]^=1,Refusal::Intent);}
    #[test]
    fn n2b_changed_observed_intent() {reject_buy(|r,_,_|r.simulations[1].intent[0]^=1,Refusal::Intent);}
    #[test]
    fn n2b_missing_simulation() {reject_buy(|r,_,_|{r.simulations.remove(1);},Refusal::SimulationSequence);}
    #[test]
    fn n2b_reordered_simulation_stages() {reject_buy(|r,_,_|r.simulations.swap(0,1),Refusal::SimulationSequence);}
    #[test]
    fn n2b_extra_simulation_stage() {reject_buy(|r,_,_|r.simulations.push(simulation(SimulationStage::InitialQuote,r.draft.intent,&r.expected_abi,false)),Refusal::SimulationSequence);}
    #[test]
    fn n2b_wrong_stage_label() {reject_buy(|r,_,_|r.simulations[2].stage=SimulationStage::RepeatQuote,Refusal::SimulationSequence);}
    #[test]
    fn n2b_missing_quote() {reject_buy(|r,_,_|r.simulations[1].native_quote=None,Refusal::NativeQuote);}
    #[test]
    fn n2b_wrong_native_quote() {reject_buy(|r,_,_|r.simulations[1].native_quote.as_mut().unwrap().quantity_q64+=1,Refusal::NativeQuote);}
    #[test]
    fn n2b_wrong_sdk_minimum() {reject_buy(|r,_,_|r.sdk_minimum.minimum_shares+=1,Refusal::MinimumShares);}
    #[test]
    fn n2b_sdk_minimum_wrong_root_bps() {reject_buy(|r,_,_|r.sdk_minimum.root_bps=999,Refusal::MinimumShares);}
    #[test]
    fn n2b_sdk_minimum_wrong_native_quantity() {reject_buy(|r,_,_|r.sdk_minimum.native_quantity+=1,Refusal::MinimumShares);}
    #[test]
    fn n2b_wrong_destination() {reject_buy(|_,i,_|if let DraftEcho::Buy(d)=&mut i.draft {d.destination=key(99);},Refusal::Draft);}
    #[test]
    fn n2b_wrong_epoch() {reject_buy(|_,_,s|s.fresh.market.epoch+=1,Refusal::NativeSnapshot);}
    #[test]
    fn n2b_wrong_source() {reject_buy(|_,_,s|s.fresh.source.birth_ref[0]^=1,Refusal::Source);}
    #[test]
    fn n2b_wrong_context() {reject_buy(|r,_,_|r.simulations[1].context.custody[0]^=1,Refusal::Context);}
    #[test]
    fn n2b_stale_submit_height() {reject_buy(|_,_,s|s.current_height=121,Refusal::Expired);}
    #[test]
    fn n2b_submit_snapshot_changed() {reject_buy(|_,_,s|s.fresh.context.snapshot_digest[0]^=1,Refusal::Context);}
    #[test]
    fn n2b_insufficient_token_debit() {reject_buy(|_,_,s|s.fresh.debit.buyer_token.amount=1,Refusal::Debits);}
    #[test]
    fn n2b_insufficient_fee_and_rent_debit() {reject_buy(|_,_,s|s.fresh.debit.wallet_lamports=5000,Refusal::Debits);}
    #[test]
    fn n2b_other_owned_money_write() {reject_buy(|_,_,s|s.fresh.debit.other_owned_money_writes=1,Refusal::Debits);}
    #[test]
    fn n2b_wrong_final_simulation_digest() {reject_buy(|_,i,_|i.final_simulation_digest[0]^=1,Refusal::FinalSimulation);}
    #[test]
    fn n2b_wrong_final_simulation_packet() {reject_buy(|r,_,_|r.simulations[2].packet[0]^=1,Refusal::FinalSimulation);}
    #[test]
    fn n2b_wrong_fee_message_digest() {reject_buy(|_,i,_|i.fee_message_digest[0]^=1,Refusal::FeeMessage);}
    #[test]
    fn n2b_null_journal_digest() {reject_buy(|_,i,_|i.journal_wire_digest=None,Refusal::Journal);}
    #[test]
    fn n2b_wrong_journal_digest() {reject_buy(|_,i,_|i.journal_wire_digest=Some([99;32]),Refusal::Journal);}
    #[test]
    fn n2b_missing_reserved_journal_wire() {reject_buy(|_,_,s|s.reserved_journal_wire=None,Refusal::Journal);}
    #[test]
    fn n2b_changed_reserved_journal_wire() {reject_buy(|_,_,s|s.reserved_journal_wire.as_mut().unwrap()[0]^=1,Refusal::Journal);}
    #[test]
    fn n2b_changed_wallet_fence() {reject_buy(|_,i,_|i.fences.wallet+=1,Refusal::Fences);}
    #[test]
    fn n2b_late_root_fence() {reject_buy(|_,_,s|s.fences.replay+=1,Refusal::Fences);}
    #[test]
    fn n2b_late_fence_before_crypto() {
        let (r,i,s)=buy_case(false);let mut e=Kernel::expect_buy(r);
        let mut a=Kernel::admit(&mut e,&i,&s).unwrap();let mut late=s.fences;late.lifecycle+=1;
        assert_eq!(Kernel::consume_before_crypto(&mut a,&late).err(),Some(Refusal::Fences));
    }
    #[test]
    fn n2b_reordered_abi() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();m.instructions.swap(0,1);replace_buy_packet(r,i,s,m);},Refusal::SemanticMessage);}
    #[test]
    fn n2b_missing_abi() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();m.instructions.remove(0);replace_buy_packet(r,i,s,m);},Refusal::SemanticMessage);}
    #[test]
    fn n2b_extra_abi() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();m.instructions.push(m.instructions[0].clone());replace_buy_packet(r,i,s,m);},Refusal::SemanticMessage);}
    #[test]
    fn n2b_changed_abi_data() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();m.instructions.last_mut().unwrap().data[8]^=1;replace_buy_packet(r,i,s,m);},Refusal::SemanticMessage);}
    #[test]
    fn n2b_missing_account() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();m.instructions.last_mut().unwrap().accounts.pop();replace_buy_packet(r,i,s,m);},Refusal::SemanticMessage);}
    #[test]
    fn n2b_reordered_accounts() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();m.instructions.last_mut().unwrap().accounts.swap(1,2);replace_buy_packet(r,i,s,m);},Refusal::SemanticMessage);}
    #[test]
    fn n2b_extra_account() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();m.instructions.last_mut().unwrap().accounts.push(0);replace_buy_packet(r,i,s,m);},Refusal::SemanticMessage);}
    #[test]
    fn n2b_wrong_program() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();let x=usize::from(m.instructions[0].program_id_index);m.account_keys[x]=key(99);replace_buy_packet(r,i,s,m);},Refusal::SemanticMessage);}
    #[test]
    fn n2b_global_writable_escalation() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();m.header.num_readonly_unsigned_accounts-=1;replace_buy_packet(r,i,s,m);},Refusal::SemanticMessage);}
    #[test]
    fn n2b_global_signer_escalation() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();m.header.num_required_signatures=2;replace_buy_packet(r,i,s,m);},Refusal::Packet);}
    #[test]
    fn n2b_program_demotion_is_global() {
        let (mut r,mut i,mut s)=buy_case(false);
        let mut abi=r.expected_abi.clone();abi[0].accounts.push(AccountMeta::new(ID,false));
        let m=message(&abi);replace_buy_packet(&mut r,&mut i,&mut s,m);
        let mut e=Kernel::expect_buy(r);
        // Program IDs are demoted by the SDK, yet this extra account is forbidden.
        assert_eq!(Kernel::admit(&mut e,&i,&s).err(),Some(Refusal::SemanticMessage));
    }
    #[test]
    fn n2b_unused_static_key() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();m.account_keys.push(key(99));m.header.num_readonly_unsigned_accounts+=1;replace_buy_packet(r,i,s,m);},Refusal::KeyUsage);}
    #[test]
    fn n2b_duplicate_static_key() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();m.account_keys.push(m.account_keys[1]);m.header.num_readonly_unsigned_accounts+=1;replace_buy_packet(r,i,s,m);},Refusal::Packet);}
    #[test]
    fn n2b_extra_used_static_key() {reject_buy(|r,i,s|{let mut m=r.expected_message.clone();let x=u8::try_from(m.account_keys.len()).unwrap();m.account_keys.push(key(99));m.header.num_readonly_unsigned_accounts+=1;m.instructions[0].accounts.push(x);replace_buy_packet(r,i,s,m);},Refusal::SemanticMessage);}
    #[test]
    fn n2b_claim_original_market_not_resolved() {reject_claim(|r,_,_|r.original.market.status=state::status::OPEN,Refusal::NativeSnapshot);}
    #[test]
    fn n2b_claim_original_position_settled() {reject_claim(|r,_,_|r.original.position.as_mut().unwrap().settled=true,Refusal::NativeSnapshot);}
    #[test]
    fn n2b_claim_wrong_position_authority() {reject_claim(|r,_,_|r.original.position.as_mut().unwrap().authority=key(99),Refusal::NativeSnapshot);}
    #[test]
    fn n2b_claim_wrong_canonical_vault() {reject_claim(|r,_,_|r.original.debit.vault.address=key(99),Refusal::NativeSnapshot);}
    #[test]
    fn n2b_claim_wrong_destination_owner() {reject_claim(|r,_,_|r.original.debit.buyer_token.authority=key(99),Refusal::NativeSnapshot);}
    #[test]
    fn n2b_claim_wrong_spl_delta() {reject_claim(|r,_,_|r.simulation.poststate.debit.buyer_token.amount+=1,Refusal::Entitlement);}
    #[test]
    fn n2b_claim_wrong_native_cashback_delta() {reject_claim(|r,_,_|r.simulation.poststate.market.paid_cashback+=1,Refusal::Entitlement);}
    #[test]
    fn n2b_claim_cashback_overflow() {reject_claim(|r,_,_|r.original.position.as_mut().unwrap().cashback_accrued=u64::MAX,Refusal::Entitlement);}
    #[test]
    fn n2b_claim_late_bank_not_original() {reject_claim(|_,_,s|s.fresh.position.as_mut().unwrap().shares[0]+=1,Refusal::NativeSnapshot);}
    #[test]
    fn n2b_claim_missing_original_position() {reject_claim(|r,_,_|r.original.position=None,Refusal::NativeSnapshot);}

    #[test]
    fn n2b_positive_global_privilege_union_program_demotion_and_full_key_use() {
        let (r,i,s)=buy_case(true);let m=&r.expected_message;
        assert_eq!(m.header.num_required_signatures,1);
        assert_eq!(m.header.num_readonly_signed_accounts,0);
        let market_index=m.account_keys.iter().position(|k|*k==market_key()).unwrap();
        let writable_end=m.account_keys.len()-usize::from(m.header.num_readonly_unsigned_accounts);
        assert!(market_index<writable_end,"read-only OpenPosition market becomes globally writable Buy market");
        let program_index=m.account_keys.iter().position(|k|*k==ID).unwrap();
        assert!(program_index>=writable_end,"invoked program is globally demoted");
        let mut used=vec![false;m.account_keys.len()];used[0]=true;
        for ix in &m.instructions {
            used[usize::from(ix.program_id_index)]=true;
            for index in &ix.accounts {used[usize::from(*index)]=true;}
        }
        assert!(used.into_iter().all(|x|x),"full static key usage");
        let mut e=Kernel::expect_buy(r);assert!(Kernel::admit(&mut e,&i,&s).is_ok());
    }
    #[test]
    fn n2b_wrong_native_market_identity() {reject_buy(|r,_,_|r.original.market.market_id[0]^=1,Refusal::NativeSnapshot);}
    #[test]
    fn n2b_wrong_native_source_binding() {reject_buy(|r,_,_|r.original.market.terms_hash[0]^=1,Refusal::Source);}
    #[test]
    fn n2b_wrong_token_mint() {reject_buy(|_,_,s|s.fresh.debit.buyer_token.mint=key(99),Refusal::NativeSnapshot);}
    #[test]
    fn n2b_submit_context_regressed() {reject_buy(|_,_,s|s.fresh.context.bank_height=79,Refusal::Context);}
    #[test]
    fn n2b_submit_admission_slot_expired() {reject_buy(|_,_,s|s.fresh.context.slot=151,Refusal::Expired);}
    #[test]
    fn n2b_wrong_buy_simulated_spl_delta() {reject_buy(|r,_,_|r.simulations[2].poststate.debit.vault.amount+=1,Refusal::NativeQuote);}
    #[test]
    fn n2b_claim_wrong_resolution_source() {reject_claim(|r,_,_|r.original.source.resolution_ref[0]^=1,Refusal::Source);}
    #[test]
    fn n2b_claim_fresh_submit_has_other_money_write() {reject_claim(|_,_,s|s.fresh.debit.other_owned_money_writes=1,Refusal::Debits);}

    fn replace_claim_packet(r:&mut ClaimRoot,i:&mut IncomingPacket,s:&mut SubmissionObservation,m:Message) {
        i.packet=packet(m.clone());i.fee_message_digest=wire_digest(&m.serialize());
        i.final_simulation_digest=wire_digest(&i.packet);
        i.journal_wire_digest=Some(wire_digest(&i.packet));
        r.simulation.packet=i.packet.clone();r.simulation.packet_digest=i.final_simulation_digest;
        r.simulation.fee_message_digest=i.fee_message_digest;
        s.reserved_journal_wire=Some(i.packet.clone());
    }
    #[test]
    fn n2b_claim_rejects_extra_operation_even_when_all_wire_bindings_match() {
        reject_claim(|r,i,s|{let mut m=r.expected_message.clone();m.instructions.push(m.instructions[0].clone());replace_claim_packet(r,i,s,m);},Refusal::SemanticMessage);
    }
    #[test]
    fn n2b_claim_rejects_wrong_abi_destination_even_when_observed() {
        reject_claim(|r,i,s|{let mut d=r.draft;d.destination=key(99);replace_claim_packet(r,i,s,message(&claim_abi(&d)));},Refusal::SemanticMessage);
    }
    #[test]
    fn n2b_claim_wrong_simulation_stage() {reject_claim(|r,_,_|r.simulation.stage=SimulationStage::FinalMinimum,Refusal::SimulationSequence);}
    #[test]
    fn n2b_claim_wrong_callback_intent() {reject_claim(|_,i,_|i.intent[0]^=1,Refusal::Intent);}
    #[test]
    fn n2b_claim_wrong_fresh_submit_source() {reject_claim(|_,_,s|s.fresh.source.terms_hash[0]^=1,Refusal::Source);}
    #[test]
    fn n2b_all_public_pins_and_b1_fences_remain_bound() {
        for field in 0..12 {
            reject_buy(|_,i,_|match field {
                0=>i.fences.pins.candidate[0]^=1,1=>i.fences.pins.elf[0]^=1,
                2=>i.fences.pins.genesis[0]^=1,3=>i.fences.pins.program[0]^=1,
                4=>i.fences.pins.instance[0]^=1,5=>i.fences.pins.admin[0]^=1,
                6=>i.fences.pins.buyer[0]^=1,7=>i.fences.run+=1,
                8=>i.fences.wallet+=1,9=>i.fences.replay+=1,
                10=>i.fences.draft+=1,_=>i.fences.lifecycle+=1,
            },Refusal::Fences);
        }
    }
    // Confirmed successive banks retain real response contexts; no synthetic
    // observation in these compiled controls issues native provenance.
    #[test]
    fn n2b_confirmed_successive_simulation_contexts_are_not_exact_banks() {
        let (mut r,i,mut s)=buy_case(false);
        for (index,sim) in r.simulations.iter_mut().enumerate() {
            sim.context.slot=101+index as u64;sim.context.bank_height=81+index as u64;
            sim.poststate.context=sim.context;
        }
        s.fresh.context.slot=104;s.fresh.context.bank_height=84;s.current_height=84;
        let mut expected=Kernel::expect_buy(r);
        assert!(Kernel::admit(&mut expected,&i,&s).is_ok(),"ACTUAL_SUCCESSIVE_CONTEXTS_REQUIRED");
    }
    #[test]
    fn n2b_confirmed_original_floor_and_expiry_are_preserved() {
        reject_buy(|r,_,_|{r.simulations[1].context.slot=99;
            r.simulations[1].poststate.context=r.simulations[1].context;},Refusal::Context);
        reject_buy(|r,_,_|{r.simulations[1].context.bank_height=121;
            r.simulations[1].poststate.context=r.simulations[1].context;},Refusal::Expired);
    }
    #[test]
    fn n2b_confirmed_poststate_context_must_match_actual_simulation() {
        reject_buy(|r,_,_|r.simulations[1].poststate.context.slot+=1,Refusal::Context);
    }
    #[test]
    fn n2b_actual_signature_owner_api_is_typed_and_original_message_only() {
        use super::fp005_fixture::n2b_intent::actual_owned::{PreparedUserIntent,ReservedJournalData};
        use flashpoint_keeper::{local_run::ClosedOwnedRun,reconcile::LocalRehearsalProfile};
        let _:fn(&mut PreparedUserIntent,&mut ClosedOwnedRun,&LocalRehearsalProfile,
            &IncomingPacket,Fences,&ReservedJournalData)->Result<OriginalMessage,Refusal>
            =PreparedUserIntent::admit_before_crypto;
    }

}

// BEGIN FP005 C2 SOURCE CONTROLS. Compiled behavioral RED/GREEN: NOT_RUN.
mod c2_controls {
    use super::fp005_fixture::{owned_public_control::*, signing_channel};
    use std::time::Duration;
    // Synthetic flag observations do not prove a native fcntl failure.
    #[test]
    fn c2_pipe_mode_unknown_refuses_before_io() {
        let calls = std::cell::Cell::new(0);
        let error = guarded_pipe_read(None, || {
            calls.set(calls.get() + 1);
            Ok(7)
        }).expect_err("unknown pipe flags must refuse before I/O");
        assert_eq!(error.kind(), std::io::ErrorKind::Other, "actual error: {error:?}");
        assert_eq!(calls.get(), 0, "callback ran despite unknown flags: {error:?}");
    }
    #[test]
    fn c2_pipe_mode_blocking_refuses_before_io() {
        let calls = std::cell::Cell::new(0);
        let error = guarded_pipe_read(Some(0), || {
            calls.set(calls.get() + 1);
            Ok(7)
        }).expect_err("blocking pipe flags must refuse before I/O");
        assert_eq!(error.kind(), std::io::ErrorKind::Other, "actual error: {error:?}");
        assert_eq!(calls.get(), 0, "callback ran despite blocking flags: {error:?}");
    }
    #[test]
    fn c2_pipe_mode_nonblocking_calls_once() {
        let calls = std::cell::Cell::new(0);
        let result = guarded_pipe_read(Some(libc::O_NONBLOCK), || {
            calls.set(calls.get() + 1);
            Ok(7)
        });
        assert!(result.is_ok(), "actual I/O result: {result:?}");
        assert_eq!(result.unwrap(), 7);
        assert_eq!(calls.get(), 1);
    }
    // Literal keys/order do not come from the C2 codec under test.
    fn projection() -> BootstrapProjection {
        BootstrapProjection { instance: "11".repeat(32), root_nonce: "55".repeat(32),
            candidate_sha256: "22".repeat(32), elf_sha256: "33".repeat(32),
            genesis: "11111111111111111111111111111111".into(),
            program: "2Z8hfCkiDfxSsJ4Zw2Z19MBUNM7kPJcP4L35xfjbppWU".into(),
            admin: "11111111111111111111111111111111".into(),
            buyer: "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA".into(),
            web_url: "http://127.0.0.1:4173".into(), api_url: "http://127.0.0.1:8787".into(),
            rpc_url: "http://127.0.0.1:8899".into() }
    }
    const CONTEXT: &str = "36214ae87370c870ffe19bf42b0ad8018f8a1b7e00844fca99cb5e8fb0f0ffd6";
    const MESSAGE: &str = "RlAwMDUgQzIgcHVibGljIHN5bnRoZXRpYyBieXRlcw==";
    const MESSAGE_DIGEST: &str = "3b3fd0a527a206a3f4bb0cdc7ba5b1d486030b315f256491b2d7f112622058e0";
    fn raw(phase: &str) -> Vec<u8> {
        let p = projection();
        let mut fields = vec![("schema", "fp005-public-control/v1".to_string()),
            ("phase", phase.into()), ("instance", p.instance), ("root_nonce", p.root_nonce)];
        if phase == "bootstrap" {
            fields.extend([("candidate_sha256", p.candidate_sha256), ("elf_sha256", p.elf_sha256),
                ("genesis", p.genesis), ("program", p.program), ("admin", p.admin), ("buyer", p.buyer),
                ("web_url", p.web_url), ("api_url", p.api_url), ("rpc_url", p.rpc_url)]);
        }
        fields.push(("context_sha256", CONTEXT.into()));
        if !matches!(phase, "bootstrap" | "close" | "closed") {
            fields.extend([("navigation_generation", "1".into()), ("document_nonce", "44".repeat(32)),
                ("wallet_epoch", "1".into()), ("wallet", "11111111111111111111111111111111".into())]);
        }
        if matches!(phase, "auth_ready" | "auth_armed") {
            fields.extend([("challenge_id", "public-challenge-1".into()),
                ("message_sha256", MESSAGE_DIGEST.into()), ("message_base64", MESSAGE.into())]);
        }
        if phase == "step_done" { fields.extend([("request_id", "1".into()), ("terminal_kind", "signed".into())]); }
        let members: Vec<String> = fields.iter().map(|(k,v)| format!("{}:{}",
            serde_json::to_string(k).unwrap(), serde_json::to_string(v).unwrap())).collect();
        format!("{{{}}}\n", members.join(",")).into_bytes()
    }
    fn fences() -> CurrentFences {
        CurrentFences { navigation_generation: "1".into(), document_nonce: "44".repeat(32),
            wallet_epoch: "1".into(), wallet: "11111111111111111111111111111111".into() }
    }
    fn root() -> RootControl { RootControl::new(projection(), CONTEXT.into()) }
    fn ready_root() -> RootControl {
        let mut root = root(); root.begin().expect("behavioral RED: bootstrap");
        assert_eq!(root.receive(&raw("ready")).unwrap(), ControlEvent::Ready(fences())); root
    }
    fn replace(phase: &str, key: &str, value: serde_json::Value) -> Vec<u8> {
        // Change one value while retaining the independently selected literal field order.
        let text = String::from_utf8(raw(phase)).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        let old = format!("{}:{}", serde_json::to_string(key).unwrap(), parsed[key]);
        text.replace(&old, &format!("{}:{}", serde_json::to_string(key).unwrap(), value)).into_bytes()
    }
    #[test]
    fn c2_context_digest_excludes_itself_and_document_identity() {
        assert_eq!(context_digest(&projection()).unwrap(), CONTEXT);
        let mut p = projection(); p.root_nonce = "66".repeat(32);
        assert_ne!(context_digest(&p).unwrap(), CONTEXT);
    }
    macro_rules! roundtrip {
        ($name:ident, $phase:literal) => { #[test] fn $name() {
            let bytes = raw($phase); let frame = decode_control(&bytes).expect("behavioral RED: codec");
            assert_eq!(encode_control(&frame).unwrap(), bytes);
        }};
    }
    roundtrip!(c2_bootstrap_roundtrip, "bootstrap"); roundtrip!(c2_ready_roundtrip, "ready");
    roundtrip!(c2_drive_auth_roundtrip, "drive_auth"); roundtrip!(c2_auth_ready_roundtrip, "auth_ready");
    roundtrip!(c2_auth_armed_roundtrip, "auth_armed"); roundtrip!(c2_step_done_roundtrip, "step_done");
    roundtrip!(c2_close_roundtrip, "close"); roundtrip!(c2_closed_roundtrip, "closed");
    #[test]
    fn c2_codec_refuses_field_order_types_unknown_missing_duplicate_and_aliases() {
        let bytes = raw("ready"); let text = String::from_utf8(bytes.clone()).unwrap();
        let mut cases = vec![replace("ready", "root_nonce", serde_json::json!(1)),
            replace("ready", "instance", serde_json::Value::Null),
            replace("ready", "phase", serde_json::json!([])),
            text.replace('{', "{\"schema\":\"fp005-public-control/v1\",").into_bytes(),
            text.replace("ready", "\\u0072eady").into_bytes(),
            text.replacen('{', "{\"extra\":\"public\",", 1).into_bytes(),
            text.replace("\"navigation_generation\":\"1\",", "").into_bytes(),
            text.replace("\"schema\":\"fp005-public-control/v1\",\"phase\":\"ready\"",
                "\"phase\":\"ready\",\"schema\":\"fp005-public-control/v1\"").into_bytes()];
        cases.push(serde_json::to_string_pretty(&serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()).unwrap().into_bytes());
        for bytes in cases { assert_eq!(decode_control(&bytes), Err(Refusal::Canonical)); }
    }
    #[test]
    fn c2_framing_every_split_and_fixed1024_on_existing_single_reader() {
        for phase in ["bootstrap", "ready", "auth_ready", "step_done"] {
            let bytes = raw(phase);
            for split in 0..=bytes.len() {
                let mut reader = signing_channel::FrameReader::new(); let mut got = vec![];
                for piece in [&bytes[..split], &bytes[split..]] {
                    for chunk in piece.chunks(1024) { got.extend(reader.push(chunk).unwrap()); }
                }
                reader.end().unwrap(); assert_eq!(got, vec![bytes.clone()]); assert_eq!(reader.retained_bytes(), 0);
            }
        }
    }
    #[test]
    fn c2_stream_two_lf_coalescing_and_truncated_residue_poison_permanently() {
        for bytes in [ [raw("step_done"), raw("close")].concat(), b"{}\r\n".to_vec(),
            b"{}".to_vec(), vec![255, 10], "\u{feff}{}\n".as_bytes().to_vec(), vec![b'x'; 8193] ] {
            let mut reader = signing_channel::FrameReader::new();
            assert!(reader.push(&bytes).and_then(|_| reader.end()).is_err());
            assert!(reader.push(&raw("ready")).is_err());
        }
    }
    macro_rules! root_mismatch {
        ($name:ident,$phase:literal,$key:literal,$value:expr,$reason:ident) => { #[test] fn $name() {
            let mut root = if $phase == "ready" { let mut r=root();r.begin().unwrap();r } else {
                let mut r=ready_root();r.drive_auth("55".repeat(32),fences()).unwrap();r };
            assert_eq!(root.receive(&replace($phase,$key,serde_json::json!($value))),Err(Refusal::$reason));
            assert_eq!(root.state(),ControlState::Poisoned);
            assert_eq!(root.receive(&raw($phase)),Err(Refusal::Poisoned));
        }};
    }
    root_mismatch!(c2_forged_instance,"ready","instance","99".repeat(32),Pins);
    root_mismatch!(c2_forged_context,"ready","context_sha256","99".repeat(32),Context);
    root_mismatch!(c2_forged_nonce,"ready","root_nonce","99".repeat(32),Nonce);
    root_mismatch!(c2_navigation_stale,"auth_ready","navigation_generation","2",Fences);
    root_mismatch!(c2_document_stale,"auth_ready","document_nonce","99".repeat(32),Fences);
    root_mismatch!(c2_epoch_stale,"auth_ready","wallet_epoch","2",Fences);
    root_mismatch!(c2_wallet_stale,"auth_ready","wallet","TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA",Fences);
    root_mismatch!(c2_forged_message_digest,"auth_ready","message_sha256","99".repeat(32),Digest);
    root_mismatch!(c2_noncanonical_message_base64,"auth_ready","message_base64","AR==",Canonical);
    root_mismatch!(c2_auth_over4096,"auth_ready","message_base64", "A".repeat(5464),Limit);
    #[test]
    fn c2_incoming_frame_never_selects_drive_or_installs_signing_expectation() {
        let mut root = ready_root();
        assert_eq!(root.receive(&raw("auth_ready")), Err(Refusal::Phase));
        assert_eq!(root.state(), ControlState::Poisoned);
    }
    #[test]
    fn c2_root_selects_auth_before_ready_bytes_and_preserves_opaque_original_message() {
        let mut root = ready_root(); root.drive_auth("55".repeat(32), fences()).unwrap();
        let event = root.receive(&raw("auth_ready")).unwrap();
        let ControlEvent::AuthPrepared(prepared) = event else { panic!("auth preparation expected") };
        assert_eq!(prepared.original_message, b"FP005 C2 public synthetic bytes");
        assert_eq!(prepared.challenge_id, "public-challenge-1"); assert_eq!(prepared.fences, fences());
        assert_eq!(root.state(), ControlState::AwaitRootExpectation);
        assert_eq!(root.receive(&raw("auth_armed")), Err(Refusal::Phase));
    }
    #[test]
    fn c2_terminal_alone_cannot_allow_close_before_explicit_node_step_done_ack() {
        let public = C2RamPublic::new(); let mut root = public.ready_root();
        let mut signer = public.signer(); let mut channel = signing_channel::Channel::new(public.pins);
        let terminal = public.dispatch(&mut root, &mut channel, &mut signer, &"55".repeat(32), "1");
        assert!(matches!(terminal.outcome, signing_channel::Outcome::Signed(_)));
        assert_eq!(root.state(), ControlState::AwaitStepDone);
        assert_eq!(root.close(), Err(Refusal::Phase));
        assert_eq!(root.state(), ControlState::AwaitStepDone);
        assert_eq!(root.receive(&public.frame("step_done", &"55".repeat(32), "1")),
            Ok(ControlEvent::StepDone { request_id: "1".into(), terminal_kind: "signed".into() }));
        assert!(matches!(root.close().unwrap(), ControlFrame::Close(_)));
        assert_eq!(root.receive(&public.frame("closed", &"55".repeat(32), "1")), Ok(ControlEvent::Closed));
        assert_eq!(signer.signing_calls(), 1); assert_eq!(channel.next_id(), 2);
    }
    #[test]
    fn c2_one_use_control_nonce_is_not_c1_signing_id_or_reset() {
        let mut root = ready_root(); root.drive_auth("55".repeat(32), fences()).unwrap();
        assert_eq!(root.drive_auth("55".repeat(32), fences()), Err(Refusal::Replay));
        assert_eq!(root.state(), ControlState::Poisoned);
    }
    #[test]
    fn c2_all_uncertainties_and_corrected_replay_stay_poisoned() {
        for event in [Uncertainty::Eof,Uncertainty::Timeout,Uncertainty::Late,Uncertainty::Unknown,
            Uncertainty::Overflow,Uncertainty::Write,Uncertainty::Cancel,Uncertainty::Residue] {
            let mut root = root(); root.uncertain(event); assert_eq!(root.state(),ControlState::Poisoned);
            assert_eq!(root.begin(),Err(Refusal::Poisoned));
        }
    }
    // C2-only synthetic public fixture. RAM keys exist only if an admitted test runs.
    // Independent literal field order + SHA256 supplies expectations, never context_digest.
    struct C2RamPublic {
        admin: solana_keypair::Keypair, buyer: solana_keypair::Keypair,
        pins: super::fp005_fixture::ram_signer::PublicPins,
        projection: BootstrapProjection, context: String,
    }
    impl C2RamPublic {
        fn new() -> Self {
            use solana_signer::Signer; use sha2::{Digest, Sha256};
            let admin = solana_keypair::Keypair::new(); let buyer = solana_keypair::Keypair::new();
            let pins = super::fp005_fixture::ram_signer::PublicPins { candidate: [0x22;32], elf: [0x33;32],
                genesis: [0;32], program: market_client::ID.to_bytes(), instance: [0x11;32],
                admin: admin.pubkey().to_bytes(), buyer: buyer.pubkey().to_bytes() };
            let mut projection = projection(); projection.admin = admin.pubkey().to_string();
            projection.buyer = buyer.pubkey().to_string(); projection.program = market_client::ID.to_string();
            let fields = [("schema", "fp005-public-control/v1".into()), ("phase", "bootstrap".into()),
                ("instance", projection.instance.clone()), ("root_nonce", projection.root_nonce.clone()),
                ("candidate_sha256", projection.candidate_sha256.clone()), ("elf_sha256", projection.elf_sha256.clone()),
                ("genesis", projection.genesis.clone()), ("program", projection.program.clone()),
                ("admin", projection.admin.clone()), ("buyer", projection.buyer.clone()),
                ("web_url", projection.web_url.clone()), ("api_url", projection.api_url.clone()), ("rpc_url", projection.rpc_url.clone())];
            let digest = Sha256::digest(Self::ordered(&fields));
            let context = digest.iter().map(|b| format!("{b:02x}")).collect();
            Self { admin, buyer, pins, projection, context }
        }
        fn ordered(fields: &[(&str, String)]) -> Vec<u8> {
            let members: Vec<String> = fields.iter().map(|(key,value)| format!("{}:{}",
                serde_json::to_string(key).unwrap(), serde_json::to_string(value).unwrap())).collect();
            format!("{{{}}}\n", members.join(",")).into_bytes()
        }
        fn fences(&self) -> CurrentFences { CurrentFences { wallet: self.projection.admin.clone(), ..fences() } }
        fn frame(&self, phase: &str, nonce: &str, id: &str) -> Vec<u8> {
            let mut fields = vec![("schema", "fp005-public-control/v1".into()), ("phase", phase.into()),
                ("instance", "11".repeat(32)), ("root_nonce", nonce.into()), ("context_sha256", self.context.clone())];
            if !matches!(phase, "close" | "closed") {
                fields.extend([("navigation_generation", "1".into()), ("document_nonce", "44".repeat(32)),
                    ("wallet_epoch", "1".into()), ("wallet", self.projection.admin.clone())]);
            }
            if matches!(phase, "auth_ready" | "auth_armed") {
                fields.extend([("challenge_id", "public-challenge-1".into()), ("message_sha256", MESSAGE_DIGEST.into()),
                    ("message_base64", MESSAGE.into())]);
            }
            if phase == "step_done" { fields.extend([("request_id", id.into()), ("terminal_kind", "signed".into())]); }
            Self::ordered(&fields)
        }
        fn signer(&self) -> super::fp005_fixture::ram_signer::RamSignerKernel<'_> {
            super::fp005_fixture::ram_signer::RamSignerKernel::new(&self.admin, &self.buyer, self.pins)
        }
        fn ready_root(&self) -> RootControl {
            let mut root = RootControl::new(self.projection.clone(), self.context.clone()); root.begin().unwrap();
            assert_eq!(root.receive(&self.frame("ready", &"55".repeat(32), "1")), Ok(ControlEvent::Ready(self.fences()))); root
        }
        fn dispatch(&self, root: &mut RootControl, channel: &mut signing_channel::Channel,
            signer: &mut super::fp005_fixture::ram_signer::RamSignerKernel<'_>, nonce: &str, id: &str) -> signing_channel::Terminal {
            use super::fp005_fixture::ram_signer::KnownWallet;
            let drive = root.drive_auth(nonce.into(), self.fences()).unwrap();
            let ControlFrame::DriveAuth { header, .. } = drive else { panic!("selected drive required") };
            assert_eq!(header.root_nonce, nonce); assert_eq!(header.context_sha256, self.context);
            let ControlEvent::AuthPrepared(prepared) = root.receive(&self.frame("auth_ready", nonce, id)).unwrap()
                else { panic!("captured auth required") };
            assert_eq!(prepared.original_message, b"FP005 C2 public synthetic bytes");
            root.install_auth(channel, signing_channel::RootExpectation::Auth(
                signer.expect_auth(KnownWallet::Admin, &prepared.original_message))).unwrap();
            assert!(channel.has_expectation());
            assert_eq!(root.receive(&self.frame("auth_armed", nonce, id)), Ok(ControlEvent::AuthArmed));
            let fields = [("schema", "fp005-ram-wallet/v1".into()), ("instance", "11".repeat(32)),
                ("request_id", id.into()), ("op", "sign_message".into()), ("candidate_sha256", "22".repeat(32)),
                ("elf_sha256", "33".repeat(32)), ("genesis", self.projection.genesis.clone()),
                ("program", self.projection.program.clone()), ("wallet", self.projection.admin.clone()),
                ("navigation_generation", "1".into()), ("document_nonce", "44".repeat(32)), ("wallet_epoch", "1".into()),
                ("payload_base64", MESSAGE.into())];
            let request = signing_channel::decode_request(&Self::ordered(&fields)).unwrap();
            root.signing_request(&request).unwrap(); let terminal = channel.dispatch(&request, signer).unwrap();
            assert_eq!(terminal.request_id, id); assert!(matches!(terminal.outcome, signing_channel::Outcome::Signed(_)));
            root.known_terminal(&terminal).unwrap(); terminal
        }
    }
    #[test]
    fn c2_dynamic_projection_uses_independent_literal_digest() {
        let public = C2RamPublic::new(); assert_eq!(context_digest(&public.projection).unwrap(), public.context);
    }
    #[test]
    fn c2_ack_before_actual_terminal_refused() {
        let public = C2RamPublic::new(); let mut root = public.ready_root();
        root.drive_auth("55".repeat(32), public.fences()).unwrap();
        assert_eq!(root.receive(&public.frame("step_done", &"55".repeat(32), "1")), Err(Refusal::Phase));
        assert_eq!(root.state(), ControlState::Poisoned);
    }
    #[test]
    fn c2_actual_terminal_wrong_ack_id_refused() {
        let public = C2RamPublic::new(); let mut root = public.ready_root(); let mut signer = public.signer();
        let mut channel = signing_channel::Channel::new(public.pins);
        public.dispatch(&mut root, &mut channel, &mut signer, &"55".repeat(32), "1");
        assert!(root.receive(&public.frame("step_done", &"55".repeat(32), "2")).is_err());
        assert_eq!(root.state(), ControlState::Poisoned); assert_eq!(signer.signing_calls(), 1);
    }
    #[test]
    fn c2_actual_terminal_late_ack_fences_refused() {
        let public = C2RamPublic::new(); let mut root = public.ready_root(); let mut signer = public.signer();
        let mut channel = signing_channel::Channel::new(public.pins);
        public.dispatch(&mut root, &mut channel, &mut signer, &"55".repeat(32), "1");
        let ack = String::from_utf8(public.frame("step_done", &"55".repeat(32), "1")).unwrap()
            .replace(&"44".repeat(32), &"99".repeat(32));
        assert_eq!(root.receive(ack.as_bytes()), Err(Refusal::Fences)); assert_eq!(root.state(), ControlState::Poisoned);
    }
    #[test]
    fn c2_actual_terminal_ack_is_one_use() {
        let public = C2RamPublic::new(); let mut root = public.ready_root(); let mut signer = public.signer();
        let mut channel = signing_channel::Channel::new(public.pins);
        public.dispatch(&mut root, &mut channel, &mut signer, &"55".repeat(32), "1");
        let ack = public.frame("step_done", &"55".repeat(32), "1"); root.receive(&ack).unwrap();
        assert!(root.receive(&ack).is_err()); assert_eq!(root.state(), ControlState::Poisoned);
    }
    #[test]
    fn c2_next_nonce_retains_bootstrap_context_and_c1_id2() {
        let public = C2RamPublic::new(); let mut root = public.ready_root(); let mut signer = public.signer();
        let mut channel = signing_channel::Channel::new(public.pins);
        for (nonce,id) in [("55".repeat(32), "1"), ("66".repeat(32), "2")] {
            public.dispatch(&mut root, &mut channel, &mut signer, &nonce, id);
            assert_eq!(root.state(), ControlState::AwaitStepDone);
            root.receive(&public.frame("step_done", &nonce, id)).unwrap();
        }
        let ControlFrame::Close(header) = root.close().unwrap() else { panic!("close required") };
        assert_eq!(header.root_nonce, "66".repeat(32)); assert_eq!(header.context_sha256, public.context);
        assert_eq!(channel.next_id(), 3); assert_eq!(signer.signing_calls(), 2);
    }
    #[test]
    fn c2_nonadjacent_completed_nonce_cannot_replay() {
        let public = C2RamPublic::new(); let mut root = public.ready_root(); let mut signer = public.signer();
        let mut channel = signing_channel::Channel::new(public.pins);
        for (nonce,id) in [("55".repeat(32), "1"), ("66".repeat(32), "2")] {
            public.dispatch(&mut root, &mut channel, &mut signer, &nonce, id);
            root.receive(&public.frame("step_done", &nonce, id)).unwrap();
        }
        assert_eq!(root.drive_auth("55".repeat(32), public.fences()), Err(Refusal::Replay));
        assert_eq!(root.state(), ControlState::Poisoned); assert_eq!(signer.signing_calls(), 2);
    }

    #[test]
    fn c2_exact_root_launch_pins_no_caller_argv_or_environment() {
        let launch = OwnedNodeLaunch::root_selected();
        if cfg!(target_os="linux") {
            assert_eq!(launch.node(), "/opt/flashpoint/node-24.21.0/bin/node");
            let root=std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
            assert_eq!(std::path::Path::new(launch.entry()), root.join("apps/web/e2e/fixtures/fp005.ts"));
            assert_eq!(std::path::Path::new(launch.cwd()), root);
        } else {
            assert_eq!(launch.node(), "~/.local/share/flashpoint/toolchains/node-v24.21.0-npm-11.6.2/bin/node");
            assert_eq!(launch.entry(), "~/dev/flashpoint-wt/fp005-devnet-demo-1001/apps/web/e2e/fixtures/fp005.ts");
            assert_eq!(launch.cwd(), "~/dev/flashpoint-wt/fp005-devnet-demo-1001");
        }
        assert_eq!(launch.mode(), "--owned-channel-probe");
        assert_eq!(launch.environment(), &[("LANG", "C"), ("LC_ALL", "C")]);
    }
    #[test]
    fn c2_closed_target_mode_admits_qualified_linux_browser_and_refuses_foreign_modes() {
        let admit=OwnedNodeLaunch::target_admission_for_test;
        assert_eq!(admit("linux","gnu","x86_64",64,"--owned-channel-probe"),Ok(()));
        assert_eq!(admit("linux","gnu","x86_64",64,"--owned-browser-dependencies"),Ok(()));
        assert_eq!(admit("darwin","","aarch64",64,"--owned-browser-dependencies"),Ok(()));
        for (os,env,arch,width,mode) in [
            ("linux","musl","x86_64",64,"--owned-channel-probe"),
            ("linux","gnu","aarch64",64,"--owned-channel-probe"),
            ("linux","gnu","x86_64",32,"--owned-channel-probe"),
            ("other","gnu","x86_64",64,"--owned-channel-probe"),
            ("linux","gnu","x86_64",64,"--caller-argv"),
            ("darwin","","aarch64",32,"--owned-channel-probe"),
        ] {assert_eq!(admit(os,env,arch,width,mode),Err(Refusal::Launch));}
    }
    #[test]
    fn c2_owned_child_positive_future_session_requires_actual_signature_refusal_and_closure() {
        // Future actual session <=8s inclusive of <=2s cleanup. No SOURCE spawn.
        use super::fp005_fixture::ram_signer::{PublicPins,RamSignerKernel};
        use solana_keypair::Keypair; use solana_signer::Signer;
        let start=std::time::Instant::now(); let admin=Keypair::new();let buyer=Keypair::new();
        let pins=PublicPins{candidate:[0x22;32],elf:[0x33;32],genesis:[0;32],
            program:market_client::ID.to_bytes(),instance:[0x11;32],admin:admin.pubkey().to_bytes(),buyer:buyer.pubkey().to_bytes()};
        let mut signer=RamSignerKernel::new(&admin,&buyer,pins);let mut public=projection();
        public.admin=admin.pubkey().to_string();public.buyer=buyer.pubkey().to_string();public.program=market_client::ID.to_string();
        let receipt = OwnedNodeChild::probe(OwnedNodeLaunch::root_selected(), public, &mut signer,
            ProbeBudget { session: Duration::from_secs(8), cleanup: Duration::from_secs(2) })
            .expect("behavioral RED: actual owned child remains NonAdmitted until new runtime admission");
        assert_eq!(receipt.original_message, b"FP005 C2 public synthetic bytes");
        assert_eq!(receipt.signature.len(),64); assert!(receipt.signature_verified);
        assert_eq!(receipt.signing_calls_after_success,1); assert_eq!(receipt.signing_calls_after_refusal,1);
        assert!(receipt.known_refusal && receipt.node_closed && receipt.native_waited && receipt.native_group_absent);
        assert!(receipt.eof && receipt.empty_residue && receipt.no_pending);
        assert_eq!((receipt.actual_issuer_n,receipt.actual_browser_n,receipt.main_n,receipt.normal_n),(0,0,0,0));
        assert_eq!(signer.signing_calls(),1); assert!(start.elapsed()<=Duration::from_secs(8));
        assert!(receipt.elapsed <= Duration::from_secs(8)); assert!(receipt.cleanup_elapsed <= Duration::from_secs(2));
    }
    // BEGIN FP005 C2 STREAM CLEANUP NEGATIVE CONTROLS. Runtime NOT_RUN.
    #[test]
    fn c2_negative_stderr_lifetime_tail_over4096() {
        let start = std::time::Instant::now();
        let mut fixture = C2RamPublic::new(); fixture.pins.instance = [0xa1; 32];
        let mut signer = fixture.signer();
        let mut public = fixture.projection.clone(); public.instance = "a1".repeat(32);
        let receipt = OwnedNodeChild::probe_negative(OwnedNodeLaunch::root_selected(), public,
            &mut signer, NegativeFault::StderrLifetimeTailOver4096,
            ProbeBudget { session: Duration::from_secs(8), cleanup: Duration::from_secs(2) })
            .expect("NEW_RED: lifetime stderr negative child is NON_ADMITTED before spawn");
        // Fixed peer emits 4097 actual stderr bytes across acknowledged ready
        // and its next phase, including an EOF tail larger than one raw read.
        assert!(receipt.acknowledged_ready);
        assert_eq!(receipt.original_refusal, Refusal::Limit);
        assert_eq!(receipt.stderr_observed_bytes, 4097); assert!(receipt.stderr_tail_bytes > 1024);
        assert!(receipt.native_waited && receipt.native_group_absent);
        assert!(receipt.stdout_eof && receipt.stderr_eof && receipt.empty_residue && receipt.no_pending);
        assert_eq!(receipt.actual_child_n, 1); assert_eq!(receipt.evidence_class, "simulated");
        assert_eq!((receipt.signing_calls, receipt.actual_issuer_n, receipt.actual_browser_n,
            receipt.main_n, receipt.normal_n), (0, 0, 0, 0, 0));
        assert_eq!(signer.signing_calls(), 0);
        assert!(start.elapsed() <= Duration::from_secs(8));
        assert!(receipt.elapsed <= Duration::from_secs(8)); assert!(receipt.cleanup_elapsed <= Duration::from_secs(2));
    }
    #[test]
    fn c2_negative_eof_ignored_forced_cleanup() {
        let start = std::time::Instant::now();
        let mut fixture = C2RamPublic::new(); fixture.pins.instance = [0xa2; 32];
        let mut signer = fixture.signer();
        let mut public = fixture.projection.clone(); public.instance = "a2".repeat(32);
        let receipt = OwnedNodeChild::probe_negative(OwnedNodeLaunch::root_selected(), public,
            &mut signer, NegativeFault::EofIgnoredForcedCleanup,
            ProbeBudget { session: Duration::from_secs(8), cleanup: Duration::from_secs(2) })
            .expect("NEW_RED: ignored-EOF negative child is NON_ADMITTED before spawn");
        // Actual peer ignores stdin EOF. A successful forced cleanup cannot
        // replace the original operation timeout with a normal receipt.
        assert!(receipt.acknowledged_ready && receipt.forced_kill);
        assert_eq!(receipt.original_refusal, Refusal::CleanupUnknown);
        assert!(receipt.native_waited && receipt.native_group_absent);
        assert!(receipt.stdout_eof && receipt.stderr_eof && receipt.empty_residue && receipt.no_pending);
        assert_eq!(receipt.actual_child_n, 1); assert_eq!(receipt.evidence_class, "simulated");
        assert_eq!((receipt.signing_calls, receipt.actual_issuer_n, receipt.actual_browser_n,
            receipt.main_n, receipt.normal_n), (0, 0, 0, 0, 0));
        assert_eq!(signer.signing_calls(), 0);
        assert!(start.elapsed() <= Duration::from_secs(8));
        assert!(receipt.elapsed <= Duration::from_secs(8)); assert!(receipt.cleanup_elapsed <= Duration::from_secs(2));
    }
    // END FP005 C2 STREAM CLEANUP NEGATIVE CONTROLS.
    #[test]
    fn c2_stderr4096_before_accumulation_and_fixed_io1024() {
        let mut stderr = BoundedStderr::new(); stderr.push(&[b'x';4096]).unwrap();
        assert_eq!(stderr.len(),4096); assert_eq!(stderr.push(&[b'x']),Err(Refusal::Limit));
        assert_eq!(stderr.len(),4096); assert_eq!(RAW_READ_CHUNK,1024);
    }
    #[test]
    fn c2_cleanup_unknown_is_never_normal_receipt_and_no_drop_proof() {
        assert_eq!(classify_group_absence(GroupObservation::OtherOsError(1)),Err(Refusal::CleanupUnknown));
        assert_eq!(classify_group_absence(GroupObservation::NativeEsrch),Ok(true));
        assert_eq!(classify_group_absence(GroupObservation::Present),Ok(false));
    }
}
// END FP005 C2 SOURCE CONTROLS.

// BEGIN FP005 C3 SOURCE CONTROLS. Synthetic model corpus only; no output receipt.
mod c3_report_controls {
    use super::fp005_fixture::completed_report::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};
    fn sha(bytes: &[u8]) -> String { Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect() }
    fn families() -> Vec<String> { [
        "replay_2026_date_prefix", "model_clock_ttl_once", "quote_minshares_range",
        "real_sbf_buy_lifecycle_claim", "journal_unknown_reload", "source_fault_pause_restart",
        "direct_ingestion_version", "indexer_completeness_rebuild", "accounting_referral_void",
        "map_broken_branches", "contextual_export_privacy", "role_operator_intent",
    ].iter().map(|s|s.to_string()).collect() }
    fn inventory() -> Value { json!([
        {"id":"candidate-main","path":"bin/flashpoint-keeper","kind":"binary","sha256":"11".repeat(32),"length":17},
        {"id":"candidate-elf","path":"target/deploy/market.so","kind":"elf","sha256":"22".repeat(32),"length":19},
        {"id":"candidate-input","path":"research/fp005/acceptance-cases.json","kind":"input","sha256":"33".repeat(32),"length":23},
        {"id":"candidate-app","path":"apps/web/src/main.tsx","kind":"source","sha256":"44".repeat(32),"length":29},
        {"id":"candidate-asset","path":"apps/web/dist/assets/main.js","kind":"asset","sha256":"55".repeat(32),"length":31}
    ]) }
    // Independent literal serialization recipe; never call producer digest to
    // construct its own expected candidate digest.
    fn inventory_digest() -> String {
        let mut entries = inventory().as_array().unwrap().clone();
        entries.sort_by(|a,b|a["path"].as_str().unwrap().as_bytes().cmp(b["path"].as_str().unwrap().as_bytes())
            .then(a["id"].as_str().unwrap().as_bytes().cmp(b["id"].as_str().unwrap().as_bytes())));
        let rows:Vec<String>=entries.iter().map(|e|format!("{{\"id\":{},\"path\":{},\"kind\":{},\"sha256\":{},\"length\":{}}}",
            e["id"],e["path"],e["kind"],e["sha256"],e["length"])).collect();
        sha(format!("[{}]\n",rows.join(",")).as_bytes())
    }
    fn pins() -> RootExpected { RootExpected {
        nonce:"77".repeat(32),candidate_code_digest:inventory_digest(),
        elf_digest:"22".repeat(32),genesis:"source-only-genesis".into(),profile_digest:"66".repeat(32),
        run_id:"1".into(),market_ids:vec!["aa".repeat(32),"bb".repeat(32)],
        market_runs:vec![json!({"run_id":"1","market_id":"aa".repeat(32)}),json!({"run_id":"2","market_id":"bb".repeat(32)})],
        cohort_run_ids:vec!["1".into(),"2".into()],input_sha256:"33".repeat(32),
        inventory:inventory(),family_ids:families(),numeric_cases:vec![FrozenNumericCase{
            id:"source-only-frozen-gross2".into(),class:"arithmetic_mechanism".into(),input_sha256:sha(b"gross2-net1-frozen-before-observation"),
        }],
    } }
    fn artifact(id:&str,kind:&str,raw:&[u8],receipt:Option<String>)->Value { json!({
        "id":id,"kind":kind,"encoding":"base64","raw_base64":STANDARD.encode(raw),"sha256":sha(raw),
        "length":raw.len(),"source_owner":"synthetic-model-only","run_id":"1",
        "market_id":"aa".repeat(32),"context_slot":"1","receipt_sha256":receipt,
    }) }
    fn golden()->Value {
        let receipt=sha(b"synthetic-finalized-receipt");
        let refs=json!(["receipt","instruction","before","after"]);
        let processes:Vec<Value>=["node","browser"].iter().map(|id|json!({
            "id":id,"terminal":true,"native_waited":true,"group_absent":true,"receipt_artifact_id":"cleanup"
        })).collect();
        json!({"schema":"fp005.cp6.completed/v1","evidence_class":"simulated","n":1,
            "invocation":{"nonce":"77".repeat(32),"mode":"NORMAL","input_sha256":"33".repeat(32),"start_ms":1,"end_ms":2},
            "bindings":{"candidate_code_digest":inventory_digest(),"elf_digest":"22".repeat(32),"genesis":"source-only-genesis",
                "profile_digest":"66".repeat(32),"run_id":"1","market_ids":["aa".repeat(32),"bb".repeat(32)],
                "market_runs":[{"run_id":"1","market_id":"aa".repeat(32)},{"run_id":"2","market_id":"bb".repeat(32)}],"cohort_run_ids":["1","2"]},
            "inventory":inventory(),"artifacts":[
                artifact("receipt","receipt",b"synthetic-finalized-receipt",Some(receipt.clone())),
                artifact("instruction","instruction",b"source-synthetic-instruction",Some(receipt.clone())),
                artifact("before","account-before",b"source-synthetic-before",Some(receipt.clone())),
                artifact("after","account-after",b"source-synthetic-after",Some(receipt)),
                artifact("cleanup","cleanup-receipt",b"source-synthetic-closed",Some(sha(b"source-synthetic-closed"))),
                artifact("snapshot","store-json",b"source-synthetic-snapshot",None),
                artifact("rebuild","store-json",b"source-synthetic-snapshot",None),
                artifact("svg","svg",b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>",None),
                artifact("http","http-entity-body",b"{}",None),
            ],"families":families().iter().map(|id|json!({"id":id,"status":"satisfied","artifact_ids":refs})).collect::<Vec<_>>(),
            "numeric_rows":[{"id":"numeric-source-only","expected_case_id":"source-only-frozen-gross2","expected_class":"arithmetic_mechanism",
                "expected_input_sha256":sha(b"gross2-net1-frozen-before-observation"),"instruction_artifact_id":"instruction",
                "receipt_artifact_id":"receipt","pre_artifact_ids":["before"],"post_artifact_ids":["after"]}],
            "cleanup":{"status":"closed","processes":processes,"resources":[
                {"id":"vite","owner":"node","terminal":true,"receipt_artifact_id":"cleanup"},
                {"id":"main","owner":"root","terminal":true,"receipt_artifact_id":"cleanup"}],"index_rebuild":{"status":"equal","snapshot_artifact_id":"snapshot","rebuild_artifact_id":"rebuild"},
                "validator":{"terminal":true,"native_waited":true,"group_absent":true,"ledger_removed":true,"receipt_artifact_id":"cleanup"}},
            "export":{"svg_artifact_id":"svg","position_artifact_id":"after","consent":true},"operator_rehearsal":{"status":"pending","n":0}})
    }
    fn bytes(v:&Value)->Vec<u8>{serde_json::to_vec(v).unwrap()}
    fn reject(mutator:impl FnOnce(&mut Value),reason:Refusal) {
        let mut v=golden();mutator(&mut v);assert_eq!(validate_model(&bytes(&v),&pins()).unwrap_err(),reason);
    }
    #[test]
    fn c3_complete_synthetic_corpus_is_model_only_and_operator_pending() {
        let checked=validate_model(&bytes(&golden()),&pins()).expect("behavioral RED before enforcement");
        assert_eq!(checked.evidence_class(),"simulated");assert_eq!(checked.n(),1);
        assert_eq!(checked.local_ready_candidate(),Readiness::NotMet);assert_eq!(checked.actual_completion_n(),0);
    }
    #[test]
    fn c3_equal_cleanup_images_share_exact_bytes_but_reject_tampering(){
        let mut value=golden();
        value["cleanup"]["index_rebuild"]["rebuild_artifact_id"]=json!("snapshot");
        value["artifacts"].as_array_mut().unwrap().retain(|row|row["id"]!="rebuild");
        assert!(validate_model(&bytes(&value),&pins()).is_ok());
        let mut missing=value.clone();
        missing["cleanup"]["index_rebuild"]["rebuild_artifact_id"]=json!("missing");
        assert_eq!(validate_model(&bytes(&missing),&pins()).unwrap_err(),Refusal::Reference);
        let snapshot=value["artifacts"].as_array_mut().unwrap().iter_mut()
            .find(|row|row["id"]=="snapshot").unwrap();
        snapshot["raw_base64"]=json!(STANDARD.encode(b"changed-snapshot"));
        assert_eq!(validate_model(&bytes(&value),&pins()).unwrap_err(),Refusal::Artifact);
    }
    #[test]
    fn c3_inventory_recipe_is_sorted_literal_fields_with_final_lf() {
        assert_eq!(candidate_digest(&inventory()).unwrap(),inventory_digest());
        let mut reversed=inventory().as_array().unwrap().clone();reversed.reverse();
        assert_eq!(candidate_digest(&json!(reversed)).unwrap(),inventory_digest());
    }
    #[test]
    fn c3_missing_and_additional_closed_outer_fields_refused() {
        for key in ["schema","evidence_class","n","invocation","bindings","inventory","artifacts","families","numeric_rows","cleanup","export","operator_rehearsal"] {
            reject(|v|{v.as_object_mut().unwrap().remove(key);},Refusal::Schema);
        }
        reject(|v|v["unexpected"]=json!(true),Refusal::Schema);
    }
    #[test]
    fn c3_every_nested_shape_is_closed() {
        for pointer in ["/invocation","/bindings","/inventory/0","/artifacts/0","/families/0","/numeric_rows/0","/cleanup","/cleanup/processes/0","/cleanup/index_rebuild","/cleanup/validator","/export","/operator_rehearsal"] {
            reject(|v|{v.pointer_mut(pointer).unwrap().as_object_mut().unwrap().insert("extra".into(),json!(true));},Refusal::Schema);
        }
    }
    macro_rules! mutate {
        ($name:ident,$pointer:literal,$value:expr,$reason:ident)=>{#[test] fn $name(){reject(|v|*v.pointer_mut($pointer).unwrap()=json!($value),Refusal::$reason);}};
    }
    mutate!(c3_wrong_schema,"/schema","fp005.partial/v1",Schema);
    mutate!(c3_wrong_class,"/evidence_class","realized",Evidence);
    mutate!(c3_wrong_n,"/n",2,Evidence);
    mutate!(c3_diagnostic_not_normal,"/invocation/mode","DIAGNOSTIC",Invocation);
    mutate!(c3_stale_nonce,"/invocation/nonce","old-invocation",Invocation);
    mutate!(c3_wrong_input,"/invocation/input_sha256","99".repeat(32),Invocation);
    mutate!(c3_reversed_time,"/invocation/end_ms",0,Invocation);
    mutate!(c3_wrong_code,"/bindings/candidate_code_digest","99".repeat(32),Binding);
    mutate!(c3_wrong_elf,"/bindings/elf_digest","99".repeat(32),Binding);
    mutate!(c3_wrong_genesis,"/bindings/genesis","old-genesis",Binding);
    mutate!(c3_wrong_profile,"/bindings/profile_digest","99".repeat(32),Binding);
    mutate!(c3_wrong_run,"/bindings/run_id","2",Binding);
    mutate!(c3_wrong_markets,"/bindings/market_ids",["2"],Binding);
    mutate!(c3_fault_namespace_cannot_be_hero,"/artifacts/0/run_id","2",Binding);
    mutate!(c3_market_decimal_alias_refused,"/bindings/market_ids/0","1",Binding);
    mutate!(c3_unknown_native_cohort_refused,"/bindings/cohort_run_ids/1","3",Binding);
    mutate!(c3_nonfinancial_null_cannot_tag_instruction,"/artifacts/1/market_id",Value::Null,Binding);
    mutate!(c3_wrong_artifact_digest,"/artifacts/0/sha256","99".repeat(32),Artifact);
    mutate!(c3_wrong_artifact_length,"/artifacts/0/length",1,Artifact);
    mutate!(c3_wrong_artifact_run,"/artifacts/0/run_id","2",Binding);
    mutate!(c3_wrong_artifact_market,"/artifacts/0/market_id","2",Binding);
    mutate!(c3_valid_foreign_artifact_market,"/artifacts/0/market_id","cc".repeat(32),Binding);
    mutate!(c3_noncanonical_slot,"/artifacts/0/context_slot","01",Artifact);
    mutate!(c3_base64_alias,"/artifacts/0/raw_base64","AR==",Artifact);
    mutate!(c3_missing_receipt_linkage,"/artifacts/0/receipt_sha256",Value::Null,Receipt);
    mutate!(c3_receipt_digest_dangling,"/artifacts/1/receipt_sha256","99".repeat(32),Receipt);
    mutate!(c3_unsatisfied_family,"/families/0/status","unknown",Family);
    mutate!(c3_family_dangling,"/families/0/artifact_ids",["missing"],Reference);
    mutate!(c3_numeric_expected_from_observed,"/numeric_rows/0/expected_case_id","observed-result",Expectation);
    mutate!(c3_numeric_wrong_class,"/numeric_rows/0/expected_class","integrated_selected",Expectation);
    mutate!(c3_numeric_wrong_frozen_input,"/numeric_rows/0/expected_input_sha256","99".repeat(32),Expectation);
    mutate!(c3_numeric_missing_receipt,"/numeric_rows/0/receipt_artifact_id","missing",Reference);
    mutate!(c3_unclosed_cleanup,"/cleanup/status","partial",Cleanup);
    mutate!(c3_unknown_group,"/cleanup/processes/0/group_absent",Value::Null,Cleanup);
    mutate!(c3_signal_is_not_wait,"/cleanup/processes/0/native_waited",false,Cleanup);
    mutate!(c3_vite_cannot_claim_root_owner,"/cleanup/resources/0/owner","root",Cleanup);
    mutate!(c3_main_cannot_claim_node_owner,"/cleanup/resources/1/owner","node",Cleanup);
    mutate!(c3_resource_terminal_required,"/cleanup/resources/0/terminal",false,Cleanup);
    mutate!(c3_phantom_proxy_resource_refused,"/cleanup/resources/1/id","proxy",Cleanup);
    mutate!(c3_resources_cannot_be_null,"/cleanup/resources",Value::Null,Schema);
    mutate!(c3_missing_index_rebuild,"/cleanup/index_rebuild/status","unknown",Cleanup);
    mutate!(c3_ledger_not_removed,"/cleanup/validator/ledger_removed",false,Cleanup);
    mutate!(c3_export_without_consent,"/export/consent",false,Export);
    mutate!(c3_fabricated_operator,"/operator_rehearsal/n",1,Operator);
    #[test]
    fn c3_missing_duplicate_family_and_artifact_are_not_coverage() {
        reject(|v|{v["families"].as_array_mut().unwrap().pop();},Refusal::Family);
        reject(|v|{let copy=v["families"][0].clone();v["families"][1]=copy;},Refusal::Family);
        reject(|v|{let copy=v["artifacts"][0].clone();v["artifacts"].as_array_mut().unwrap().push(copy);},Refusal::Artifact);
        reject(|v|{v["artifacts"].as_array_mut().unwrap().remove(0);},Refusal::Reference);
    }
    #[test]
    fn c3_inventory_rejects_volatile_docs_traversal_duplicates_and_pin_drift() {
        for path in ["../binary","/absolute","reports/fp005/local-demo.json","docs/plans/FP-005/Handoff.md",".local/output"] {
            reject(|v|v["inventory"][0]["path"]=json!(path),Refusal::Inventory);
        }
        reject(|v|{let copy=v["inventory"][0].clone();v["inventory"].as_array_mut().unwrap().push(copy);},Refusal::Inventory);
        reject(|v|v["inventory"][0]["sha256"]=json!("99".repeat(32)),Refusal::Inventory);
    }
    #[test]
    fn c3_raw_artifact_keeps_eight_mib_cap_inside_sixteen_mib_bundle() {
        let raw=vec![b'x';8*1024*1024+1];
        reject(|v|v["artifacts"][0]=artifact("receipt","receipt",&raw,Some(sha(&raw))),Refusal::Artifact);
    }
    #[test]
    fn c3_limit_is_before_accumulation_and_preserves_prior_bytes() {
        assert_eq!(MAX_ENCODED_BUNDLE,16*1024*1024);
        let mut crossing=BoundedCollector::new();
        crossing.push(&vec![b' ';8*1024*1024+1]).unwrap();
        assert_eq!(crossing.retained_bytes(),8*1024*1024+1);
        crossing.push(&vec![b' ';MAX_ENCODED_BUNDLE-crossing.retained_bytes()]).unwrap();
        assert_eq!(crossing.push(b"x"),Err(Refusal::Limit));
        let mut collector=BoundedCollector::new();collector.push(b"{}").unwrap();
        let before=collector.retained_bytes();assert_eq!(before,2);
        assert_eq!(collector.push(&vec![b' ';MAX_ENCODED_BUNDLE]),Err(Refusal::Limit));
        assert_eq!(collector.retained_bytes(),before);
        assert_eq!(validate_model(&vec![b' ';MAX_ENCODED_BUNDLE+1],&pins()).unwrap_err(),Refusal::Limit);
    }
    #[test]
    fn c3_public_json_bool_pid_or_callback_never_creates_completion_witness() {
        for value in [json!(true),json!({"pid":1,"closed":true}),golden()["cleanup"].clone(),json!({"drop":true})] {
            assert_eq!(refuse_unowned_completion(&value),Err(Refusal::Witness));
        }
    }
    #[test]
    fn c3_raw_http_and_store_serialization_have_separate_kinds() {
        let mut v=golden();let duplicate=artifact("http-other","http-entity-body",b"source-synthetic-snapshot",None);
        v["artifacts"].as_array_mut().unwrap().push(duplicate);
        let checked=validate_model(&bytes(&v),&pins()).unwrap();
        assert_eq!(checked.artifact_kind("snapshot"),Some("store-json"));
        assert_eq!(checked.artifact_kind("http-other"),Some("http-entity-body"));
    }
    #[test]
    fn c3_required_nested_fields_are_never_defaults() {
        for (pointer, fields) in [
            ("/invocation",vec!["nonce","mode","input_sha256","start_ms","end_ms"]),
            ("/bindings",vec!["candidate_code_digest","elf_digest","genesis","profile_digest","run_id","market_ids","market_runs","cohort_run_ids"]),
            ("/artifacts/0",vec!["id","kind","encoding","raw_base64","sha256","length","source_owner","run_id","market_id","context_slot","receipt_sha256"]),
            ("/numeric_rows/0",vec!["id","expected_case_id","expected_class","expected_input_sha256","instruction_artifact_id","receipt_artifact_id","pre_artifact_ids","post_artifact_ids"]),
        ] { for field in fields {reject(|v|{v.pointer_mut(pointer).unwrap().as_object_mut().unwrap().remove(field);},Refusal::Schema);} }
    }
    #[test]
    fn c3_cross_language_json_numbers_and_ascii_inventory_are_closed() {
        reject(|v|v["invocation"]["start_ms"]=json!(9_007_199_254_740_992u64),Refusal::Invocation);
        reject(|v|v["invocation"]["start_ms"]=json!(1.5),Refusal::Invocation);
        reject(|v|v["inventory"][0]["length"]=json!(9_007_199_254_740_992u64),Refusal::Inventory);
        reject(|v|v["inventory"][0]["id"]=json!("candidaté"),Refusal::Inventory);
        reject(|v|v["inventory"][0]["path"]=json!("bin/кандидат"),Refusal::Inventory);
    }
    #[test]
    fn c3_numeric_empty_duplicate_or_unwitnessed_rows_refused() {
        reject(|v|v["numeric_rows"]=json!([]),Refusal::Expectation);
        reject(|v|{let row=v["numeric_rows"][0].clone();v["numeric_rows"].as_array_mut().unwrap().push(row);},Refusal::Expectation);
        reject(|v|v["numeric_rows"][0]["pre_artifact_ids"]=json!([]),Refusal::Reference);
        reject(|v|v["numeric_rows"][0]["post_artifact_ids"]=json!(["missing"]),Refusal::Reference);
    }
    #[test]
    fn c3_stale_partial_handoff_and_unwind_are_never_fresh_invocation() {
        for v in [json!({"schema":"fp005.cp6.invocation/v1","mode":"NORMAL","nonce":"old-invocation"}),
            json!({"schema":"fp005.cp6.partial/v1"}),json!({"unwind":true})] {
            assert_eq!(validate_handoff_model(&bytes(&v),&pins()).unwrap_err(),Refusal::Handoff);
        }
    }
    #[test]
    fn c3_admission_pin_family_ids_cannot_be_redefined_by_matching_caller_and_report() {
        let mut expected = pins();
        let mut value = golden();
        expected.family_ids[0] = "caller-defined-family".into();
        value["families"][0]["id"] = json!("caller-defined-family");
        assert_eq!(validate_model(&bytes(&value), &expected).unwrap_err(), Refusal::Family);
    }
    #[test]
    fn c3_admission_pin_numeric_class_cannot_be_redefined_by_matching_caller_and_report() {
        let mut expected = pins();
        let mut value = golden();
        expected.numeric_cases[0].class = "caller-defined-proof".into();
        value["numeric_rows"][0]["expected_class"] = json!("caller-defined-proof");
        assert_eq!(validate_model(&bytes(&value), &expected).unwrap_err(), Refusal::Expectation);
    }

}
// END FP005 C3 SOURCE CONTROLS.

// BEGIN FP005 C5 SOURCE CONTROLS. Model only; behavioral RED/GREEN NOT_RUN.
mod c5_custody_controls {
    use super::fp005_fixture::owned_public_control::*;
    fn model() -> BrowserClosureModel {
        BrowserClosureModel { census_armed_before_launch: true, census_complete: true,
            registration: BrowserRegistrationModel::NativeBirthMatched, node_waited: true,
            node_group: NativeGroupModel::Esrch, browser_waited: true, browser_group: NativeGroupModel::Esrch,
            descendants: DescendantModel::AllOwnedWaitedAbsent, close: BrowserCloseModel::Settled,
            eof: true, residue_bytes: 0, pending_signing: false }
    }
    fn expected(m: &BrowserClosureModel, decision: ModelClosureDecision) {
        assert_eq!(assess_browser_closure_model(m), Ok(ModelClosureAssessment { evidence_class: "model", actual_n: 0, decision }));
    }
    #[test]
    fn c5_closed_mechanism_model_is_never_actual_native_custody() { expected(&model(), ModelClosureDecision::Closed); }
    #[test]
    fn c5_detached_browser_survives_dead_node_group() { let mut m=model();m.browser_group=NativeGroupModel::Present;expected(&m,ModelClosureDecision::Open); }
    #[test]
    fn c5_renderer_survives_direct_child_exit() { let mut m=model();m.descendants=DescendantModel::Survivor;expected(&m,ModelClosureDecision::Open); }
    #[test]
    fn c5_early_bind_failure_before_registration_is_unknown() { let mut m=model();m.registration=BrowserRegistrationModel::Unregistered;expected(&m,ModelClosureDecision::Unknown); }
    #[test]
    fn c5_stale_pid_birth_mismatch_never_grants_kill_ownership() { let mut m=model();m.registration=BrowserRegistrationModel::BirthMismatch;expected(&m,ModelClosureDecision::Unknown); }
    #[test]
    fn c5_escaped_or_reparented_descendants_remain_unknown() { let mut m=model();m.descendants=DescendantModel::EscapedOrReparented;expected(&m,ModelClosureDecision::Unknown); }
    #[test]
    fn c5_census_must_be_armed_before_launch() { let mut m=model();m.census_armed_before_launch=false;expected(&m,ModelClosureDecision::Unknown); }
    #[test]
    fn c5_one_absent_snapshot_is_not_complete_census() { let mut m=model();m.census_complete=false;expected(&m,ModelClosureDecision::Unknown); }
    #[test]
    fn c5_native_eperm_is_unknown_not_absence() { let mut m=model();m.browser_group=NativeGroupModel::OsError(1);expected(&m,ModelClosureDecision::Unknown); }
    #[test]
    fn c5_close_rejection_deadline_and_late_promise_do_not_prove_wait() {
        for c in [BrowserCloseModel::Rejected,BrowserCloseModel::Deadline,BrowserCloseModel::Late] {
            let mut m=model();m.close=c;expected(&m,ModelClosureDecision::Unknown);
        }
    }
    #[test]
    fn c5_signal_connection_close_and_drop_are_not_native_wait() {
        let mut m=model();m.browser_waited=false;expected(&m,ModelClosureDecision::Unknown);
        let mut m=model();m.node_waited=false;expected(&m,ModelClosureDecision::Unknown);
    }
    #[test]
    fn c5_eof_residue_and_pending_signing_are_required_closure_predicates() {
        let mut m=model();m.eof=false;expected(&m,ModelClosureDecision::Unknown);
        let mut m=model();m.residue_bytes=1;expected(&m,ModelClosureDecision::Unknown);
        let mut m=model();m.pending_signing=true;expected(&m,ModelClosureDecision::Unknown);
    }
}
// Compiled C5 finite-codec controls. No native/browser calls in these controls.
mod c5_concrete_codec_controls {
    #[test]
    fn c5_typed_birth_wire_domains() {
        let boot="01234567-89ab-cdef-0123-456789abcdef";
        let registered=|birth:&str| frame("child_registered",&format!(",\"census_nonce\":\"{}\",\"child_kind\":\"browser\",\"pid\":\"42\",\"pgid\":\"42\",\"birth_identity\":\"{}\"","44".repeat(32),birth));
        for birth in ["42:100:20".to_owned(),format!("linux:42:{boot}:123")] {
            let wire=registered(&birth);let decoded=decode_control(&wire).expect("typed native birth");
            assert_eq!(encode_control(&decoded).unwrap(),wire);
        }
        for birth in [format!("linux:43:{boot}:123"),"linux:42::123".into(),
            format!("linux:42:{}:123",boot.to_uppercase()),format!("linux:42:{boot}:0"),
            format!("linux:42:{boot}:18446744073709551616"),"43:100:20".into(),"42::20".into()] {
            assert_eq!(decode_control(&registered(&birth)),Err(Refusal::Canonical),"{birth}");
        }
    }
    use super::fp005_fixture::owned_public_control::*;
    fn frame(phase:&str,extra:&str)->Vec<u8>{format!("{{\"schema\":\"fp005-public-control/v1\",\"phase\":\"{phase}\",\"instance\":\"{}\",\"root_nonce\":\"{}\",\"context_sha256\":\"{}\"{extra}}}\n","11".repeat(32),"22".repeat(32),"33".repeat(32)).into_bytes()}
    #[test]
    fn c5_finite_register_roundtrip(){let wire=frame("register_child",&format!(",\"census_nonce\":\"{}\",\"child_kind\":\"browser\",\"pid\":\"42\"","44".repeat(32)));let decoded=decode_control(&wire).unwrap();assert_eq!(encode_control(&decoded).unwrap(),wire);}
    #[test]
    fn c5_extra_public_custody_boolean_is_refused(){let wire=frame("browser_closed",&format!(",\"census_nonce\":\"{}\",\"pid\":\"42\",\"wait_kind\":\"captured-child-exit-close\",\"native_owned\":\"true\"","44".repeat(32)));assert_eq!(decode_control(&wire),Err(Refusal::Canonical));}
    #[test]
    fn c5_absence_is_not_the_captured_child_wait(){let wire=frame("browser_closed",&format!(",\"census_nonce\":\"{}\",\"pid\":\"42\",\"wait_kind\":\"pid-absent\"","44".repeat(32)));assert_eq!(decode_control(&wire),Err(Refusal::Canonical));}
    #[test]
    fn c5_public_pid_leading_zero_is_refused(){let wire=frame("register_child",&format!(",\"census_nonce\":\"{}\",\"child_kind\":\"browser\",\"pid\":\"042\"","44".repeat(32)));assert_eq!(decode_control(&wire),Err(Refusal::Canonical));}
    #[test]
    fn c5_fixed_selected_mode_is_not_probe(){assert_eq!(OwnedNodeLaunch::root_selected_browser().mode(),"--owned-browser-dependencies");assert_eq!(OwnedNodeLaunch::root_selected().mode(),"--owned-channel-probe");}
}

// Compiled finite-codec controls use literal independently ordered wire bytes.
// They are synthetic controls, actual native/browser n=0.
mod c5_retained_action_codec_controls {
    use super::fp005_fixture::owned_public_control::*;
    fn frame(phase:&str,extra:&str)->Vec<u8>{format!("{{\"schema\":\"fp005-public-control/v1\",\"phase\":\"{phase}\",\"instance\":\"{}\",\"root_nonce\":\"{}\",\"context_sha256\":\"{}\"{extra}}}\n","11".repeat(32),"22".repeat(32),"33".repeat(32)).into_bytes()}
    fn journal(phase:&str,id:&str,extra:&str)->Vec<u8>{frame(phase,&format!(",\"census_nonce\":\"{}\",\"pid\":\"42\",\"action_nonce\":\"{}\",\"request_id\":\"{id}\",\"journal_base64\":\"e30=\"{extra}","44".repeat(32),"55".repeat(32)))}
    #[test] fn actual_journal_handshake_is_finite_and_roundtrips() {
        for phase in ["transaction_journal","transaction_journal_armed"] {
            let wire=journal(phase,"1","");let decoded=decode_control(&wire).unwrap();assert_eq!(encode_control(&decoded).unwrap(),wire);
        }
    }
    #[test] fn journal_data_cannot_claim_native_admission() {
        assert_eq!(decode_control(&journal("transaction_journal","1",",\"native_admitted\":\"true\"")),Err(Refusal::Canonical));
        assert_eq!(decode_control(&journal("transaction_journal","01","")),Err(Refusal::Canonical));
        let first=journal("transaction_journal","1","");let double=[first.clone(),first].concat();assert!(decode_control(&double).is_err());
    }
    #[test] fn unsigned_packet_and_reserved_record_are_distinct_inputs() {
        let extra=format!(",\"census_nonce\":\"{}\",\"pid\":\"42\",\"action_nonce\":\"{}\",\"navigation_generation\":\"1\",\"document_nonce\":\"{}\",\"wallet_epoch\":\"1\",\"wallet\":\"11111111111111111111111111111111\",\"packet_sha256\":\"{}\",\"packet_base64\":\"AQ==\",\"journal_base64\":\"e30=\"","44".repeat(32),"55".repeat(32),"66".repeat(32),"77".repeat(32));
        let wire=frame("transaction_ready",&extra);let decoded=decode_control(&wire).unwrap();assert_eq!(encode_control(&decoded).unwrap(),wire);
        let old=frame("transaction_ready",&extra.replace(",\"journal_base64\":\"e30=\"",""));assert!(decode_control(&old).is_err());
    }
    #[test] fn reserved_capture_bounds_apply_before_any_native_consumer() {
        use base64::{engine::general_purpose::STANDARD,Engine};
        let wire=journal("transaction_journal","1","");let too_big=String::from_utf8(wire).unwrap().replace("e30=",&STANDARD.encode(vec![b'x';2049]));
        assert_eq!(decode_control(too_big.as_bytes()),Err(Refusal::Limit));
    }
}

// END FP005 C5 SOURCE CONTROLS.

// BEGIN FP005 C6-A SOURCE CONTROLS.
// Independent synthetic expectations. RED/GREEN/compiler enumeration NOT_RUN;
// these controls are not native custody, provider, NORMAL or completion evidence.
mod c6a_source_controls {
    use super::fp005_fixture::root_setup::*;
    use super::fp005_fixture::main_launch::{ChildObservation, LaunchSpec, OwnedChild, Refusal as N3Refusal};
    use local_harness::localhost::LedgerHistoryProfile;
    use std::{path::PathBuf, time::Duration};

    fn launch() -> LaunchSpec {
        LaunchSpec { binary: "/synthetic-owned/fp005/keeper".into(), candidate_sha256: [11;32],
            cwd: "/synthetic-owned/fp005".into(), owned_root: "/synthetic-owned/fp005".into(),
            db_relative: ".local/fp005/normal.db".into(), bind: "127.0.0.1:18080".into(),
            web_origin: "http://127.0.0.1:14173".into(), rpc_endpoint: "http://127.0.0.1:18899".into() }
    }
    fn model() -> SetupModel {
        SetupModel { launch: launch(), history: LedgerHistoryProfile::OwnedRun,
            candidate: CandidateModel { regular: true, symlink: false, nlink: 1,
                root_uid: 501, candidate_uid: 501, executable: true, byte_length: 3,
                observed_sha256: [11;32], copied_count: 1 },
            root: RootLayoutModel::PrivateAbsoluteDirectory,
            db_before_stage: DatabaseBeforeStage::Absent,
            profile_rpc: "http://127.0.0.1:18899".into(), browser_rpc: "http://127.0.0.1:18899".into(),
            events: vec![SetupEvent::CandidateCopied, SetupEvent::ProxyReady, SetupEvent::ViteReady,
                SetupEvent::ProfileConstructed, SetupEvent::N3PublicStaged, SetupEvent::ExistingRunnerOpened,
                SetupEvent::ExistingWriterDropped, SetupEvent::NativeMainStarted],
            main_db: "/synthetic-owned/fp005/.local/fp005/normal.db".into(),
            reopen_db: "/synthetic-owned/fp005/.local/fp005/normal.db".into(),
            rebuild_db: "/synthetic-owned/fp005/.local/fp005/normal.db".into() }
    }
    fn refused(change: impl FnOnce(&mut SetupModel), why: Refusal) {
        let mut value = model(); change(&mut value);
        assert_eq!(assess_setup_model(&value), Err(why));
    }
    #[test]
    fn c6a_private_owned_layout_model_is_explicitly_n0() {
        assert_eq!(assess_setup_model(&model()), Ok(ModelAssessment { evidence_class: "model", actual_n: 0 }));
    }
    #[test]
    fn c6a_relative_root_refused() { refused(|m| m.launch.owned_root="relative".into(), Refusal::Layout); }
    #[test]
    fn c6a_cwd_must_be_exact_owned_root() { refused(|m| m.launch.cwd="/other-owned".into(), Refusal::Layout); }
    #[test]
    fn c6a_root_symlink_or_public_directory_refused() {
        for layout in [RootLayoutModel::Symlink, RootLayoutModel::PublicDirectory] {
            refused(|m| m.root=layout, Refusal::Layout);
        }
    }
    #[test]
    fn c6a_db_name_is_one_normal_path() {
        for path in [".local/fp005/other.db", "../normal.db", "/normal.db", ".local/fp005/../normal.db"] {
            refused(|m| m.launch.db_relative=path.into(), Refusal::DatabasePath);
        }
    }
    #[test]
    fn c6a_candidate_outside_owned_root_refused() { refused(|m| m.launch.binary="/external/keeper".into(), Refusal::Candidate); }
    #[test]
    fn c6a_candidate_hash_is_pinned_independently() { refused(|m| m.candidate.observed_sha256[0]^=1, Refusal::Candidate); }
    #[test]
    fn c6a_candidate_native_file_shape_refused() {
        refused(|m| m.candidate.regular=false, Refusal::Candidate);
        refused(|m| m.candidate.symlink=true, Refusal::Candidate);
        refused(|m| m.candidate.nlink=2, Refusal::Candidate);
        refused(|m| m.candidate.candidate_uid=502, Refusal::Candidate);
        refused(|m| m.candidate.executable=false, Refusal::Candidate);
    }
    #[test]
    fn c6a_candidate_length_bounds_and_single_copy() {
        refused(|m| m.candidate.byte_length=0, Refusal::Candidate);
        refused(|m| m.candidate.byte_length=64*1024*1024+1, Refusal::Candidate);
        refused(|m| m.candidate.copied_count=2, Refusal::Candidate);
    }
    #[test]
    fn c6a_native_launch_shape_has_exact_n3_argv_and_empty_environment() {
        let value=launch();
        let shape=native_launch_shape(&value).expect("future behavioral RED: SOURCE port is NonAdmitted");
        assert_eq!(shape.program, PathBuf::from("/synthetic-owned/fp005/keeper"));
        assert_eq!(shape.cwd, PathBuf::from("/synthetic-owned/fp005"));
        assert_eq!(shape.argv, vec!["api-local-rehearsal", "--db", ".local/fp005/normal.db",
            "--bind", "127.0.0.1:18080", "--web-origin", "http://127.0.0.1:14173",
            "--public-config", ".local/fp005/public-config.json", "--public-genesis", ".local/fp005/public-genesis.bin"]);
        assert_eq!(shape.argv, value.public_argv());
        assert!(shape.env_clear && shape.stdin_null && shape.new_process_group);
        assert!(shape.public_environment.is_empty());
    }
    #[test]
    fn c6a_database_must_be_absent_before_n3_stage() {
        for before in [DatabaseBeforeStage::ExistingFile, DatabaseBeforeStage::Symlink, DatabaseBeforeStage::Unknown] {
            refused(|m| m.db_before_stage=before, Refusal::StageOrder);
        }
    }
    #[test]
    fn c6a_n3_public_stage_precedes_existing_runner_open() {
        refused(|m| m.events.swap(4,5), Refusal::StageOrder);
        refused(|m| { m.events.remove(4); }, Refusal::StageOrder);
    }
    #[test]
    fn c6a_existing_writer_drop_precedes_main_start() { refused(|m| m.events.swap(6,7), Refusal::StageOrder); }
    #[test]
    fn c6a_main_reopen_rebuild_keep_same_database() {
        refused(|m| m.main_db="/other/main.db".into(), Refusal::DatabasePath);
        refused(|m| m.reopen_db="/other/copy.db".into(), Refusal::DatabasePath);
        refused(|m| m.rebuild_db="/other/rebuild.db".into(), Refusal::DatabasePath);
    }
    #[test]
    fn c6a_normal_uses_actual_owned_history_profile() {
        assert_eq!(normal_history_profile(), LedgerHistoryProfile::OwnedRun);
        refused(|m| m.history=LedgerHistoryProfile::CliDefault, Refusal::History);
    }
    #[test]
    fn c6a_existing_diagnostic_default_and_budgets_remain_separate() {
        assert_eq!(LedgerHistoryProfile::default(), LedgerHistoryProfile::CliDefault);
        assert!(super::fp005_fixture::within_native_budget(Duration::from_secs(159), Some(Duration::from_secs(34))));
        assert!(!super::fp005_fixture::within_native_budget(Duration::from_secs(160), None));
        assert!(!super::fp005_fixture::within_native_budget(Duration::from_secs(1), Some(Duration::from_secs(35))));
    }
    #[test]
    fn c6a_proxy_and_vite_precede_profile_and_main() {
        refused(|m| m.events.swap(1,3), Refusal::WebDependency);
        refused(|m| m.events.swap(2,3), Refusal::WebDependency);
    }
    #[test]
    fn c6a_profile_keeper_browser_literal_rpc_must_match() {
        refused(|m| m.profile_rpc="http://localhost:18899".into(), Refusal::WebDependency);
        refused(|m| m.browser_rpc="http://127.0.0.1:18900".into(), Refusal::WebDependency);
    }
    fn terminal() -> ChildObservation {
        ChildObservation { ready:false, terminal:true, waited:true, group_absent:Some(true), elapsed:Duration::from_secs(1) }
    }
    #[test]
    fn c6a_terminal_native_wait_and_group_absence_allow_same_path_model() {
        assert_eq!(assess_reopen_model(terminal(), NativeGroupModel::Esrch,
            &model().main_db, &model().reopen_db), Ok(ModelAssessment { evidence_class:"model", actual_n:0 }));
    }
    #[test]
    fn c6a_eperm_and_other_native_errors_stay_unknown() {
        for error in [1, 5, 22] {
            assert_eq!(assess_reopen_model(terminal(), NativeGroupModel::OsError(error),
                &model().main_db, &model().reopen_db), Err(Refusal::UnknownCustody));
        }
    }
    #[test]
    fn c6a_parent_exit_or_signal_without_wait_cannot_reopen() {
        let mut observation=terminal(); observation.waited=false;
        assert_eq!(assess_reopen_model(observation, NativeGroupModel::Esrch,
            &model().main_db, &model().reopen_db), Err(Refusal::Terminal));
        observation=terminal(); observation.terminal=false;
        assert_eq!(assess_reopen_model(observation, NativeGroupModel::Esrch,
            &model().main_db, &model().reopen_db), Err(Refusal::Terminal));
    }
    #[test]
    fn c6a_present_or_unknown_group_blocks_reopen() {
        assert_eq!(assess_reopen_model(terminal(), NativeGroupModel::Present,
            &model().main_db, &model().reopen_db), Err(Refusal::Terminal));
        let mut observation=terminal(); observation.group_absent=None;
        assert_eq!(assess_reopen_model(observation, NativeGroupModel::Esrch,
            &model().main_db, &model().reopen_db), Err(Refusal::UnknownCustody));
    }
    #[test]
    fn c6a_reopen_never_selects_another_store_path() {
        assert_eq!(assess_reopen_model(terminal(), NativeGroupModel::Esrch,
            &model().main_db, &PathBuf::from("/other/copy.db")), Err(Refusal::DatabasePath));
    }
    #[test]
    fn c6a_cleanup_allowance_never_exceeds_two_seconds() {
        assert_eq!(bounded_close_allowance(Duration::from_secs(9)), Ok(Duration::from_secs(2)));
        assert_eq!(bounded_close_allowance(Duration::from_millis(100)), Ok(Duration::from_millis(100)));
        assert_eq!(bounded_close_allowance(Duration::ZERO), Err(Refusal::Budget));
    }
    #[test]
    fn c6a_output_overflow_is_refused_before_accumulation() {
        let mut output=BoundedMainOutput::new();
        output.push_stdout(&vec![b'x';4096]).expect("future behavioral RED: bounded SOURCE port");
        assert_eq!(output.stdout_len(),4096);
        assert_eq!(output.push_stdout(b"x"),Err(Refusal::OutputLimit));
        assert_eq!(output.stdout_len(),4096);
        output.push_stderr(&vec![b'e';4096]).unwrap();
        assert_eq!(output.push_stderr(b"e"),Err(Refusal::OutputLimit));
        assert_eq!(output.stderr_len(),4096);
    }
    #[test]
    fn c6a_native_adapter_is_existing_owned_child_and_source_start_refuses() {
        fn existing_trait<C:OwnedChild>(child:&mut C) { assert_eq!(child.start(&launch()),Err(N3Refusal::NonAdmitted)); }
        let mut native=NativeMain::source_port(); existing_trait(&mut native);
        let observation=native.observe();
        assert!(!observation.ready && !observation.terminal && !observation.waited);
        assert_eq!(observation.group_absent,None);
        let closed=native.close(Duration::from_secs(2));
        assert!(!closed.terminal && !closed.waited);
        assert_eq!(closed.group_absent,None);
    }
}
// END FP005 C6-A SOURCE CONTROLS.

// C6-B SOURCE CONTROLS BEGIN: independent public model fixtures; compiled RED pending.
mod c6b_source_controls {
    use super::fp005_fixture::{signing_channel::*, main_launch::*, root_setup::NativeMain, BootstrapRoles, ram_signer::{RamSignerKernel, PublicPins}};
    use serde_json::{Value, json};
    use std::path::PathBuf;
    const REQUEST_KEYS: [&str;12] = ["schema","instance","request_id","op","candidate_sha256","elf_sha256","genesis","program","wallet","actor_attempt","actor_stage","payload_base64"];
    const BOOTSTRAP_KEYS: [&str;17] = ["schema","instance","actor_attempt","candidate_sha256","elf_sha256","actor_binary_sha256","genesis","program","wallet","origin","run_id","operation_request_id","expected_cursor","operation_payload_base64","auth_clock_ms","cut_stage","channel_request_id"];
    const STAGE_KEYS: [&str;4] = ["schema","instance","actor_attempt","stage"];
    fn request() -> Vec<(String,Value)> {
        REQUEST_KEYS.iter().zip(["fp005-ram-native-auth/v1","1111111111111111111111111111111111111111111111111111111111111111","1","sign_message","2222222222222222222222222222222222222222222222222222222222222222","3333333333333333333333333333333333333333333333333333333333333333","11111111111111111111111111111111","11111111111111111111111111111111","11111111111111111111111111111111","4444444444444444444444444444444444444444444444444444444444444444","challenge","YQ=="]).map(|(k,v)|(k.to_string(),json!(v))).collect()
    }
    fn bootstrap() -> Vec<(String,Value)> {
        BOOTSTRAP_KEYS.iter().zip(["fp005-native-actor-bootstrap/v2","1111111111111111111111111111111111111111111111111111111111111111","4444444444444444444444444444444444444444444444444444444444444444","2222222222222222222222222222222222222222222222222222222222222222","3333333333333333333333333333333333333333333333333333333333333333","5555555555555555555555555555555555555555555555555555555555555555","11111111111111111111111111111111","11111111111111111111111111111111","11111111111111111111111111111111","http://127.0.0.1:4173","7","same-request","0","YQ==","100000","precommit","37"]).map(|(k,v)|(k.to_string(),json!(v))).collect()
    }
    fn stage(schema:&str, value:&str) -> Vec<(String,Value)> {
        STAGE_KEYS.iter().zip([schema,"instance-public","attempt-public",value]).map(|(k,v)|(k.to_string(),json!(v))).collect()
    }
    #[test] fn native_literal_key_orders_are_closed() {
        assert_eq!(NATIVE_REQUEST_FIELDS,REQUEST_KEYS); assert_eq!(NATIVE_BOOTSTRAP_FIELDS.as_slice(),BOOTSTRAP_KEYS.as_slice()); assert_eq!(NATIVE_STAGE_FIELDS,STAGE_KEYS);
        assert_eq!(NATIVE_REQUEST_SCHEMA,"fp005-ram-native-auth/v1"); assert_eq!(NATIVE_EVENT_SCHEMA,"fp005-native-actor-event/v1"); assert_eq!(NATIVE_ACK_SCHEMA,"fp005-native-actor-ack/v1");
    }
    #[test] fn native_valid_request_reaches_future_behavioral_red() { assert!(assess_native_fields(NativeProfile::Request,&request()).is_ok()); }
    #[test] fn native_valid_bootstrap_reaches_future_behavioral_red() { assert!(assess_native_fields(NativeProfile::Bootstrap,&bootstrap()).is_ok()); }
    #[test] fn native_aftercommit_bootstrap() { let mut v=bootstrap();v[15].1=json!("aftercommit");assert!(assess_native_fields(NativeProfile::Bootstrap,&v).is_ok()); }
    #[test] fn native_request_reordered() { let mut v=request();v.swap(1,2);assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_missing() { let mut v=request();v.pop();assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_duplicate() { let mut v=request();v.push(v[0].clone());assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_number() { let mut v=request();v[2].1=json!(1);assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_bool() { let mut v=request();v[10].1=json!(true);assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_null() { let mut v=request();v[11].1=Value::Null;assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_wrong_schema() { let mut v=request();v[0].1=json!("fp005-ram-signing/v1");assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_transaction_op() { let mut v=request();v[3].1=json!("sign_transaction");assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_wrong_stage() { let mut v=request();v[10].1=json!("precommit");assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_navigation_field() { let mut v=request();v.push(("navigation_generation".into(),json!("1")));assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_document_field() { let mut v=request();v.push(("document_nonce".into(),json!("x")));assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_wallet_epoch() { let mut v=request();v.push(("wallet_epoch".into(),json!("1")));assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_key_field() { let mut v=request();v.push(("private_key".into(),json!("synthetic-not-secret")));assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_bearer_field() { let mut v=request();v.push(("bearer".into(),json!("synthetic-not-secret")));assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_request_pid_field() { let mut v=request();v.push(("pid".into(),json!("1")));assert_eq!(assess_native_fields(NativeProfile::Request,&v),Err(NativeRefusal::Fields)); }
    #[test] fn native_bootstrap_missing() {let mut v=bootstrap();v.pop();assert_eq!(assess_native_fields(NativeProfile::Bootstrap,&v),Err(NativeRefusal::Fields));}
    #[test] fn native_bootstrap_reordered() {let mut v=bootstrap();v.swap(4,5);assert_eq!(assess_native_fields(NativeProfile::Bootstrap,&v),Err(NativeRefusal::Fields));}
    #[test] fn native_bootstrap_wrong_type() {let mut v=bootstrap();v[14].1=json!(100000);assert_eq!(assess_native_fields(NativeProfile::Bootstrap,&v),Err(NativeRefusal::Fields));}
    #[test] fn native_bootstrap_private_session() {let mut v=bootstrap();v.push(("session".into(),json!("synthetic")));assert_eq!(assess_native_fields(NativeProfile::Bootstrap,&v),Err(NativeRefusal::Fields));}
    #[test] fn native_bootstrap_dbpath() {let mut v=bootstrap();v.push(("db_path".into(),json!("normal.db")));assert_eq!(assess_native_fields(NativeProfile::Bootstrap,&v),Err(NativeRefusal::Fields));}
    #[test] fn native_bootstrap_wrong_cut() {let mut v=bootstrap();v[15].1=json!("beforewrite");assert_eq!(assess_native_fields(NativeProfile::Bootstrap,&v),Err(NativeRefusal::Fields));}
    #[test] fn native_event_bootstrap_ready() { assert!(assess_native_fields(NativeProfile::Event,&stage("fp005-native-actor-event/v1","bootstrap_ready")).is_ok()); }
    #[test] fn native_ack_bootstrap_ready() { assert!(assess_native_fields(NativeProfile::Ack,&stage("fp005-native-actor-ack/v1","bootstrap_ready")).is_ok()); }
    #[test] fn native_event_auth_ready() { assert!(assess_native_fields(NativeProfile::Event,&stage("fp005-native-actor-event/v1","auth_ready")).is_ok()); }
    #[test] fn native_ack_auth_ready() { assert!(assess_native_fields(NativeProfile::Ack,&stage("fp005-native-actor-ack/v1","auth_ready")).is_ok()); }
    #[test] fn native_event_precommit() { assert!(assess_native_fields(NativeProfile::Event,&stage("fp005-native-actor-event/v1","precommit")).is_ok()); }
    #[test] fn native_ack_precommit() { assert!(assess_native_fields(NativeProfile::Ack,&stage("fp005-native-actor-ack/v1","precommit")).is_ok()); }
    #[test] fn native_event_aftercommit() { assert!(assess_native_fields(NativeProfile::Event,&stage("fp005-native-actor-event/v1","aftercommit")).is_ok()); }
    #[test] fn native_ack_aftercommit() { assert!(assess_native_fields(NativeProfile::Ack,&stage("fp005-native-actor-ack/v1","aftercommit")).is_ok()); }
    #[test] fn native_event_closed() { assert!(assess_native_fields(NativeProfile::Event,&stage("fp005-native-actor-event/v1","closed")).is_ok()); }
    #[test] fn native_ack_closed() { assert!(assess_native_fields(NativeProfile::Ack,&stage("fp005-native-actor-ack/v1","closed")).is_ok()); }

    const CHALLENGE:&[u8]=b"Flashpoint local wallet authentication v1\nDomain: 127.0.0.1:4173\nAudience: flashpoint-local-wallet-auth-v1\nOrigin: http://127.0.0.1:4173\nGenesis: 11111111111111111111111111111111\nProgram: 11111111111111111111111111111111\nWallet: 11111111111111111111111111111111\nNonce: 0000000000000000000000000000000000000000000000000000000000000000\nIssued-At: 100\nExpires-At: 400\nResources: profile privacy x\nThis signature authorizes local profile access, not spending or withdrawal.\n";
    fn policy() -> wallet_auth::Policy {wallet_auth::Policy::new("http://127.0.0.1:4173",[0;32],[0;32]).unwrap()}
    #[test] fn native_existing_local_policy_and_canonical_owner() {
        let p=policy();assert_eq!(p.mode(),wallet_auth::PolicyMode::LocalOnly);
        let parsed=wallet_auth::parse_challenge(CHALLENGE,&p,100).unwrap();assert_eq!(parsed.as_bytes(),CHALLENGE);assert_eq!(parsed.wallet(),[0;32]);assert_eq!(parsed.expires_at(),400);
        assert!(assess_native_auth(&p,CHALLENGE,[0;32],100,"attempt-public",NativeStage::Challenge).is_ok());
    }
    #[test] fn native_local_origin_refuses_https_and_host_aliases() {for o in ["https://127.0.0.1:4173","http://localhost:4173","http://127.0.0.1:0"] {assert!(wallet_auth::Policy::new(o,[0;32],[0;32]).is_err());}}
    #[test] fn native_wrong_origin_policy() {let p=wallet_auth::Policy::new("http://127.0.0.1:4174",[0;32],[0;32]).unwrap();assert!(wallet_auth::parse_challenge(CHALLENGE,&p,100).is_err());}
    #[test] fn native_wrong_genesis_policy() {let p=wallet_auth::Policy::new("http://127.0.0.1:4173",[1;32],[0;32]).unwrap();assert!(wallet_auth::parse_challenge(CHALLENGE,&p,100).is_err());}
    #[test] fn native_wrong_program_policy() {let p=wallet_auth::Policy::new("http://127.0.0.1:4173",[0;32],[1;32]).unwrap();assert!(wallet_auth::parse_challenge(CHALLENGE,&p,100).is_err());}
    #[test] fn native_ttl_equality_expired() {assert!(wallet_auth::parse_challenge(CHALLENGE,&policy(),400).is_err());}
    #[test] fn native_future_skew_boundary() {assert!(wallet_auth::parse_challenge(CHALLENGE,&policy(),70).is_ok());assert!(wallet_auth::parse_challenge(CHALLENGE,&policy(),69).is_err());}
    #[test] fn native_canonical_message_mutation() {let v=String::from_utf8(CHALLENGE.to_vec()).unwrap().replace("Expires-At: 400","Expires-At: 401");assert!(wallet_auth::parse_challenge(v.as_bytes(),&policy(),100).is_err());}
    #[test] fn native_wrong_admin_assessment() {assert_eq!(assess_native_auth(&policy(),CHALLENGE,[1;32],100,"attempt-public",NativeStage::Challenge),Err(NativeRefusal::Policy));}
    #[test] fn native_current_stage_mismatch() {assert_eq!(assess_native_auth(&policy(),CHALLENGE,[0;32],100,"attempt-public",NativeStage::Precommit),Err(NativeRefusal::Stage));}
    #[test] fn native_attempt_mismatch() {assert_eq!(assess_native_attempt("attempt-public","another-attempt",NativeStage::Challenge,NativeStage::Challenge),Err(NativeRefusal::Attempt));}
    #[test] fn native_attempt_current_stage_exact() {assert!(assess_native_attempt("attempt-public","attempt-public",NativeStage::Challenge,NativeStage::Challenge).is_ok());}
    #[test] fn native_dto_cannot_mint_root_and_signing_stays_zero() {
        let roles=BootstrapRoles::new();let pins=PublicPins{candidate:[1;32],elf:[2;32],genesis:[3;32],program:[4;32],instance:[5;32],admin:[6;32],buyer:[7;32]};
        let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,pins);let mut owner=Channel::new(pins);
        let dto=NativeRequest{fields:std::array::from_fn(|i|request()[i].1.as_str().unwrap().to_owned())};
        assert_eq!(owner.dispatch_native(&dto,&mut signer),Err(super::fp005_fixture::signing_channel::Refusal::NonAdmitted));assert_eq!(signer.signing_calls(),0);assert!(!owner.has_expectation());assert_eq!(owner.next_id(),1);
    }
    fn launch() -> ActorLaunchSpec {ActorLaunchSpec{binary:PathBuf::from("/owned/root/fp005_demo-pinned"),binary_sha256:[9;32],cwd:PathBuf::from("/owned/root"),owned_root:PathBuf::from("/owned/root"),db_relative:PathBuf::from(".local/fp005/normal.db"),role:ActorRole::ProtectedCommit,panic:ActorPanic::Unwind}}
    #[test] fn native_fixed_actor_launch_shape() {assert_eq!(launch().public_argv(),["--exact","c6b_source_controls::native_commit_actor_entry","--ignored","--nocapture","--test-threads=1"]);assert!(assess_actor_launch(&launch()).is_ok());}
    #[test] fn native_same_owned_child_start_actor_refuses() {let mut child=NativeMain::source_port();assert_eq!(child.start_actor(&launch()),Err(super::fp005_fixture::main_launch::Refusal::NonAdmitted));}
    #[test] #[ignore] fn native_commit_actor_entry() {if std::env::var_os("FP005_NATIVE_ACTOR_ROLE").is_some() { use super::c6bn_probe_controls::ProbeApi; assert!(NativeMain::configured_actor_probe_entry_for_test().is_ok(),"configured pre-store probe refused"); } else { assert_eq!(actor_entry_source_port(),Err(NativeRefusal::NonAdmitted)); }}
    #[test] fn native_source_entry_does_not_open_store() {assert_eq!(actor_entry_source_port(),Err(NativeRefusal::NonAdmitted));}
    #[test] fn native_launch_wrong_role(){let mut v=launch();v.role=ActorRole::Other;assert_eq!(assess_actor_launch(&v),Err(NativeRefusal::Launch));}
    #[test] fn native_launch_abort(){let mut v=launch();v.panic=ActorPanic::Abort;assert_eq!(assess_actor_launch(&v),Err(NativeRefusal::Launch));}
    #[test] fn native_launch_wrong_db(){let mut v=launch();v.db_relative=PathBuf::from("other.db");assert_eq!(assess_actor_launch(&v),Err(NativeRefusal::Launch));}
    #[test] fn native_launch_wrong_cwd(){let mut v=launch();v.cwd=PathBuf::from("/outside");assert_eq!(assess_actor_launch(&v),Err(NativeRefusal::Launch));}
    #[test] fn native_launch_wrong_hash(){let mut v=launch();v.binary_sha256=[0;32];assert_eq!(assess_actor_launch(&v),Err(NativeRefusal::Launch));}

    #[test] fn native_event_cross_profile_refuses() {assert_eq!(assess_native_fields(NativeProfile::Ack,&stage("fp005-native-actor-event/v1","precommit")),Err(NativeRefusal::Fields));}
    #[test] fn native_matching_ack_advances_source_model() {let mut v=NativeStageOwner::model_expected("instance-public","attempt-public",NativeStage::Precommit);assert!(v.assess_ack("instance-public","attempt-public",NativeStage::Precommit).is_ok());}
    #[test] fn native_wrong_ack_keeps_poisoned() {let mut v=NativeStageOwner::model_expected("instance-public","attempt-public",NativeStage::Precommit);assert_eq!(v.assess_ack("foreign","attempt-public",NativeStage::Precommit),Err(NativeRefusal::Stage));v.uncertain(NativeIoFault::Residue);assert!(v.poisoned());assert_eq!(v.assess_ack("instance-public","attempt-public",NativeStage::Precommit),Err(NativeRefusal::Poisoned));}
    #[test] fn native_partial_write_poisons_forever(){let mut v=NativeStageOwner::source_port();v.uncertain(NativeIoFault::PartialWrite);assert!(v.poisoned());assert_eq!(v.assess_ack("instance-public","attempt-public",NativeStage::Precommit),Err(NativeRefusal::Poisoned));}
    #[test] fn native_coalesced_poisons_forever(){let mut v=NativeStageOwner::source_port();v.uncertain(NativeIoFault::Coalesced);assert!(v.poisoned());assert_eq!(v.assess_ack("instance-public","attempt-public",NativeStage::Precommit),Err(NativeRefusal::Poisoned));}
    #[test] fn native_eof_poisons_forever(){let mut v=NativeStageOwner::source_port();v.uncertain(NativeIoFault::Eof);assert!(v.poisoned());assert_eq!(v.assess_ack("instance-public","attempt-public",NativeStage::Precommit),Err(NativeRefusal::Poisoned));}
    #[test] fn native_residue_poisons_forever(){let mut v=NativeStageOwner::source_port();v.uncertain(NativeIoFault::Residue);assert!(v.poisoned());assert_eq!(v.assess_ack("instance-public","attempt-public",NativeStage::Precommit),Err(NativeRefusal::Poisoned));}
    #[test] fn native_timeout_poisons_forever(){let mut v=NativeStageOwner::source_port();v.uncertain(NativeIoFault::Timeout);assert!(v.poisoned());assert_eq!(v.assess_ack("instance-public","attempt-public",NativeStage::Precommit),Err(NativeRefusal::Poisoned));}
    #[test] fn native_stderr_contamination_poisons_forever(){let mut v=NativeStageOwner::source_port();v.uncertain(NativeIoFault::Contamination);assert!(v.poisoned());assert_eq!(v.assess_ack("instance-public","attempt-public",NativeStage::Precommit),Err(NativeRefusal::Poisoned));}

    #[test] fn native_stderr_protocol_stdout_diagnostics_are_separate() {assert!(assess_native_lanes(&[b"{}\n".as_slice()],&[b"libtest diagnostics\n".as_slice()]).is_ok());}
    #[test] fn native_stderr_8192_boundary() {assert!(assess_native_lanes(&[vec![b'a';8192].as_slice()],&[]).is_ok());}
    #[test] fn native_stderr_8193_refused() {assert_eq!(assess_native_lanes(&[vec![b'a';8193].as_slice()],&[]),Err(NativeRefusal::Bounds));}
    #[test] fn native_stdout_4096_boundary() {assert!(assess_native_lanes(&[],&[vec![b'a';4096].as_slice()]).is_ok());}
    #[test] fn native_stdout_4097_refused() {assert_eq!(assess_native_lanes(&[],&[vec![b'a';4097].as_slice()]),Err(NativeRefusal::Bounds));}
    #[test] fn native_auth_4096_signature_64_bounds() {assert_eq!((AUTH_LIMIT,NATIVE_SIGNATURE_LIMIT),(4096,64));assert!(assess_native_payload(&vec![0;4096],&[0;64]).is_ok());}
    #[test] fn native_auth_4097_refused() {assert_eq!(assess_native_payload(&vec![0;4097],&[0;64]),Err(NativeRefusal::Bounds));}
    #[test] fn native_signature_63_refused() {assert_eq!(assess_native_payload(b"a",&[0;63]),Err(NativeRefusal::Bounds));}
    #[test] fn native_signature_65_refused() {assert_eq!(assess_native_payload(b"a",&[0;65]),Err(NativeRefusal::Bounds));}
    #[test] fn native_precommit_ack_failure_prevents_commit() {assert_eq!(assess_commit_cut(NativeStage::Precommit,AckWrite::Failed),Ok(CommitDisposition::RollbackRequired));}
    #[test] fn native_aftercommit_ack_failure_is_unknown_until_readback() {assert_eq!(assess_commit_cut(NativeStage::Aftercommit,AckWrite::Failed),Ok(CommitDisposition::UnknownUntilSameDbReadback));}
    #[test] fn native_precommit_matching_ack_permits_final_reauth_model() {assert_eq!(assess_commit_cut(NativeStage::Precommit,AckWrite::Complete),Ok(CommitDisposition::FinalReauthenticationRequired));}
    #[test] fn native_aftercommit_matching_ack_retains_commit_model() {assert_eq!(assess_commit_cut(NativeStage::Aftercommit,AckWrite::Complete),Ok(CommitDisposition::CommittedReadbackRequired));}
    fn retry()->RetryIdentity {RetryIdentity{wallet:[1;32],genesis:[2;32],program:[3;32],request:"same-request".into(),run:"same-run".into(),payload:b"same-payload".to_vec()}}
    #[test] fn native_retry_same_identity_once_model() {assert!(assess_native_retry(&retry(),&retry()).is_ok());}
    #[test] fn native_retry_wrong_wallet(){let mut v=retry();v.wallet[0]^=1;assert_eq!(assess_native_retry(&retry(),&v),Err(NativeRefusal::Attempt));}
    #[test] fn native_retry_wrong_genesis(){let mut v=retry();v.genesis[0]^=1;assert_eq!(assess_native_retry(&retry(),&v),Err(NativeRefusal::Attempt));}
    #[test] fn native_retry_wrong_program(){let mut v=retry();v.program[0]^=1;assert_eq!(assess_native_retry(&retry(),&v),Err(NativeRefusal::Attempt));}
    #[test] fn native_retry_wrong_request(){let mut v=retry();v.request.push_str("-changed");assert_eq!(assess_native_retry(&retry(),&v),Err(NativeRefusal::Attempt));}
    #[test] fn native_retry_wrong_run(){let mut v=retry();v.run.push_str("-changed");assert_eq!(assess_native_retry(&retry(),&v),Err(NativeRefusal::Attempt));}
    #[test] fn native_retry_wrong_payload(){let mut v=retry();v.payload.push(0);assert_eq!(assess_native_retry(&retry(),&v),Err(NativeRefusal::Attempt));}

    #[test] fn native_reopen_requires_terminal_wait_esrch() {assert!(assess_native_reopen(NativeClosureModel::TerminalWaitEsrch).is_ok());for v in [NativeClosureModel::CallbackOnly,NativeClosureModel::DropOnly,NativeClosureModel::WaitWithoutEsrch,NativeClosureModel::CompetingWriter]{assert_eq!(assess_native_reopen(v),Err(NativeRefusal::Custody));}}
    fn entry()->ActorEntryModel {ActorEntryModel{argv:vec!["--exact".into(),"c6b_source_controls::native_commit_actor_entry".into(),"--ignored".into(),"--nocapture".into(),"--test-threads=1".into()],role_marker:"fp005-native-protected-commit/v1".into(),cwd:PathBuf::from("/owned/root"),owned_cwd:PathBuf::from("/owned/root"),observed_binary_sha256:[9;32],expected_binary_sha256:[9;32],panic:ActorPanic::Unwind}}
    #[test] fn native_fixed_entry_model_before_store() {assert!(assess_actor_entry(&entry()).is_ok());}
    #[test] fn native_entry_wrong_test_arg() {let mut v=entry();v.argv[1]="another_test".into();assert_eq!(assess_actor_entry(&v),Err(NativeRefusal::Launch));}
    #[test] fn native_entry_extra_arg() {let mut v=entry();v.argv.push("--include-ignored".into());assert_eq!(assess_actor_entry(&v),Err(NativeRefusal::Launch));}
    #[test] fn native_entry_wrong_role_marker() {let mut v=entry();v.role_marker="other-public-role".into();assert_eq!(assess_actor_entry(&v),Err(NativeRefusal::Launch));}
    #[test] fn native_entry_foreign_cwd() {let mut v=entry();v.cwd=PathBuf::from("/foreign");assert_eq!(assess_actor_entry(&v),Err(NativeRefusal::Launch));}
    #[test] fn native_entry_unpinned_hash() {let mut v=entry();v.observed_binary_sha256=[8;32];assert_eq!(assess_actor_entry(&v),Err(NativeRefusal::Launch));}
    #[test] fn native_entry_abort_before_store() {let mut v=entry();v.panic=ActorPanic::Abort;assert_eq!(assess_actor_entry(&v),Err(NativeRefusal::Launch));}
    const RAW_REQUEST:&[u8]=b"{\"schema\":\"fp005-ram-native-auth/v1\",\"instance\":\"1111111111111111111111111111111111111111111111111111111111111111\",\"request_id\":\"1\",\"op\":\"sign_message\",\"candidate_sha256\":\"2222222222222222222222222222222222222222222222222222222222222222\",\"elf_sha256\":\"3333333333333333333333333333333333333333333333333333333333333333\",\"genesis\":\"11111111111111111111111111111111\",\"program\":\"11111111111111111111111111111111\",\"wallet\":\"11111111111111111111111111111111\",\"actor_attempt\":\"4444444444444444444444444444444444444444444444444444444444444444\",\"actor_stage\":\"challenge\",\"payload_base64\":\"YQ==\"}\n";
    #[test] fn native_raw_codec_exact_profile() {let v=parse_native_request(RAW_REQUEST).expect("canonical native request reaches future behavioral RED");assert_eq!(encode_native_request(&v).unwrap(),RAW_REQUEST);}
    #[test] fn native_raw_crlf_refused() {let v=String::from_utf8(RAW_REQUEST.to_vec()).unwrap().replace("}\n","}\r\n");assert!(parse_native_request(v.as_bytes()).is_err());}
    #[test] fn native_raw_duplicate_field_refused() {let v=String::from_utf8(RAW_REQUEST.to_vec()).unwrap().replacen("{","{\"schema\":\"fp005-ram-native-auth/v1\",",1);assert!(parse_native_request(v.as_bytes()).is_err());}
    #[test] fn native_raw_alias_whitespace_refused() {let v=String::from_utf8(RAW_REQUEST.to_vec()).unwrap().replacen("{","{ ",1);assert!(parse_native_request(v.as_bytes()).is_err());}
    #[test] fn native_raw_missing_lf_refused() {assert!(parse_native_request(&RAW_REQUEST[..RAW_REQUEST.len()-1]).is_err());}
    #[test] fn native_raw_coalesced_frames_refused() {let mut v=RAW_REQUEST.to_vec();v.extend_from_slice(RAW_REQUEST);assert!(parse_native_request(&v).is_err());}
    #[test] fn native_event_unknown_stage_refused() {assert_eq!(assess_native_fields(NativeProfile::Event,&stage("fp005-native-actor-event/v1","signing")),Err(NativeRefusal::Fields));}
    #[test] fn native_event_number_field_refused() {let mut v=stage("fp005-native-actor-event/v1","precommit");v[2].1=json!(1);assert_eq!(assess_native_fields(NativeProfile::Event,&v),Err(NativeRefusal::Fields));}
    #[test] fn native_ack_extra_private_field_refused() {let mut v=stage("fp005-native-actor-ack/v1","precommit");v.push(("principal".into(),json!("synthetic")));assert_eq!(assess_native_fields(NativeProfile::Ack,&v),Err(NativeRefusal::Fields));}
    #[test] fn native_public_dto_never_installs_context_for_wrong_policy_time_message() {
        let roles=BootstrapRoles::new();let pins=PublicPins{candidate:[1;32],elf:[2;32],genesis:[3;32],program:[4;32],instance:[5;32],admin:[6;32],buyer:[7;32]};
        let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,pins);let mut owner=Channel::new(pins);
        for i in [0usize,6,7,8,9,10,11] {let mut v=request();v[i].1=json!("wrong-public-value");let dto=NativeRequest{fields:std::array::from_fn(|j|v[j].1.as_str().unwrap().to_owned())};assert_eq!(owner.dispatch_native(&dto,&mut signer),Err(super::fp005_fixture::signing_channel::Refusal::NonAdmitted));assert_eq!(signer.signing_calls(),0);}
    }

    // BEGIN FP005 C6B-M ACK CONTROLS.
    trait ModelStageFactory: Sized {
        fn model_expected(_instance: &str, _attempt: &str, _stage: NativeStage) -> Self;
    }
    impl ModelStageFactory for NativeStageOwner {
        fn model_expected(_instance: &str, _attempt: &str, _stage: NativeStage) -> Self {
            Self::source_port()
        }
    }
    #[test]
    fn model_ack_source_unknown() {
        let mut owner = NativeStageOwner::source_port();
        assert_eq!(owner.assess_ack("first-instance", "first-attempt", NativeStage::AuthReady), Err(NativeRefusal::NonAdmitted));
        assert_eq!(owner.assess_ack("first-instance", "first-attempt", NativeStage::AuthReady), Err(NativeRefusal::NonAdmitted));
        owner.uncertain(NativeIoFault::Timeout);
        assert_eq!(owner.assess_ack("first-instance", "first-attempt", NativeStage::AuthReady), Err(NativeRefusal::Poisoned));
    }
    #[test]
    fn model_ack_empty_expectation() {
        for (instance, attempt) in [("", "attempt"), ("instance", ""), ("bad instance", "attempt"), ("instance", "bad\nattempt")] {
            let mut owner = NativeStageOwner::model_expected(instance, attempt, NativeStage::Precommit);
            assert_eq!(owner.assess_ack(instance, attempt, NativeStage::Precommit), Err(NativeRefusal::NonAdmitted));
            assert_eq!(owner.assess_ack("instance", "attempt", NativeStage::Precommit), Err(NativeRefusal::NonAdmitted));
        }
        let mut owner = NativeStageOwner::model_expected("instance", "attempt", NativeStage::Challenge);
        assert_eq!(owner.assess_ack("instance", "attempt", NativeStage::Challenge), Err(NativeRefusal::NonAdmitted));
    }
    #[test]
    fn model_ack_wrong_instance() {
        let mut owner = NativeStageOwner::model_expected("expected-i", "expected-a", NativeStage::Precommit);
        assert_eq!(owner.assess_ack("foreign-i", "expected-a", NativeStage::Precommit), Err(NativeRefusal::Stage));
        assert!(owner.poisoned());
        assert_eq!(owner.assess_ack("expected-i", "expected-a", NativeStage::Precommit), Err(NativeRefusal::Poisoned));
    }
    #[test]
    fn model_ack_wrong_attempt() {
        let mut owner = NativeStageOwner::model_expected("expected-i", "expected-a", NativeStage::Precommit);
        assert_eq!(owner.assess_ack("expected-i", "foreign-a", NativeStage::Precommit), Err(NativeRefusal::Stage));
        assert!(owner.poisoned());
        assert_eq!(owner.assess_ack("expected-i", "expected-a", NativeStage::Precommit), Err(NativeRefusal::Poisoned));
    }
    #[test]
    fn model_ack_wrong_stage() {
        let mut owner = NativeStageOwner::model_expected("expected-i", "expected-a", NativeStage::AuthReady);
        assert_eq!(owner.assess_ack("expected-i", "expected-a", NativeStage::Precommit), Err(NativeRefusal::Stage));
        assert!(owner.poisoned());
        assert_eq!(owner.assess_ack("expected-i", "expected-a", NativeStage::AuthReady), Err(NativeRefusal::Poisoned));
    }
    #[test]
    fn model_ack_once() {
        let mut owner = NativeStageOwner::model_expected("once-i", "once-a", NativeStage::Precommit);
        assert!(owner.assess_ack("once-i", "once-a", NativeStage::Precommit).is_ok());
        assert!(!owner.poisoned());
        assert_eq!(owner.assess_ack("once-i", "once-a", NativeStage::Precommit), Err(NativeRefusal::Stage));
        assert!(owner.poisoned());
        assert_eq!(owner.assess_ack("once-i", "once-a", NativeStage::Precommit), Err(NativeRefusal::Poisoned));
    }
    #[test]
    fn model_ack_poison_permanent() {
        let mut owner = NativeStageOwner::model_expected("poison-i", "poison-a", NativeStage::Closed);
        owner.uncertain(NativeIoFault::Residue);
        for _ in 0..3 {
            assert_eq!(owner.assess_ack("poison-i", "poison-a", NativeStage::Closed), Err(NativeRefusal::Poisoned));
            assert!(owner.poisoned());
        }
    }
    #[test]
    fn model_ack_all_faults() {
        for fault in [NativeIoFault::PartialWrite, NativeIoFault::Coalesced, NativeIoFault::Eof, NativeIoFault::Residue, NativeIoFault::Timeout, NativeIoFault::Contamination] {
            let mut owner = NativeStageOwner::model_expected("fault-i", "fault-a", NativeStage::BootstrapReady);
            owner.uncertain(fault);
            assert!(owner.poisoned());
            assert_eq!(owner.assess_ack("fault-i", "fault-a", NativeStage::BootstrapReady), Err(NativeRefusal::Poisoned));
        }
    }
    #[test]
    fn model_ack_other_tuple() {
        for (instance, attempt) in [("instance-2", "attempt-9"), ("public.other", "nonce_3")] {
            let mut owner = NativeStageOwner::model_expected(instance, attempt, NativeStage::Aftercommit);
            assert!(owner.assess_ack(instance, attempt, NativeStage::Aftercommit).is_ok());
            assert_eq!(owner.assess_ack("instance-public", "attempt-public", NativeStage::Aftercommit), Err(NativeRefusal::Stage));
        }
    }
    #[test]
    fn model_ack_all_known_stages() {
        for stage in [NativeStage::BootstrapReady, NativeStage::AuthReady, NativeStage::Precommit, NativeStage::Aftercommit, NativeStage::Closed] {
            let mut owner = NativeStageOwner::model_expected("stages-i", "stages-a", stage);
            assert!(owner.assess_ack("stages-i", "stages-a", stage).is_ok());
            assert_eq!(owner.assess_ack("stages-i", "stages-a", stage), Err(NativeRefusal::Stage));
        }
    }
    #[test]
    fn model_ack_evidence_n0() {
        let mut owner = NativeStageOwner::model_expected("evidence-i", "evidence-a", NativeStage::Closed);
        assert_eq!(owner.assess_ack("evidence-i", "evidence-a", NativeStage::Closed), Ok(NativeModelAssessment { evidence_class: "model", actual_n: 0 }));
    }
    #[test]
    fn model_ack_empty_incoming() {
        for (instance, attempt) in [("", "incoming-a"), ("incoming-i", ""), ("bad instance", "incoming-a"), ("incoming-i", "bad\nattempt")] {
            let mut owner = NativeStageOwner::model_expected("incoming-i", "incoming-a", NativeStage::Precommit);
            assert_eq!(owner.assess_ack(instance, attempt, NativeStage::Precommit), Err(NativeRefusal::Stage));
            assert!(owner.poisoned());
            assert_eq!(owner.assess_ack("incoming-i", "incoming-a", NativeStage::Precommit), Err(NativeRefusal::Poisoned));
        }
    }
    // END FP005 C6B-M ACK CONTROLS.
    // BEGIN FP005 C6B V2 CODEC CONTROLS.
    // Missing inherent codecs must yield a compiled behavioral NonAdmitted RED.
    trait NativeBootstrapCodec: Sized {
        fn parse(_: &[u8]) -> Result<Self, NativeRefusal> { Err(NativeRefusal::NonAdmitted) }
        fn encode(&self) -> Result<Vec<u8>, NativeRefusal> { Err(NativeRefusal::NonAdmitted) }
    }
    impl NativeBootstrapCodec for NativeBootstrap {}
    trait NativeStageCodec: Sized {
        fn parse(_: NativeProfile, _: &[u8]) -> Result<Self, NativeRefusal> { Err(NativeRefusal::NonAdmitted) }
        fn encode(&self, _: NativeProfile) -> Result<Vec<u8>, NativeRefusal> { Err(NativeRefusal::NonAdmitted) }
    }
    impl NativeStageCodec for NativeStageFrame {}
    const V2_BOOTSTRAP: &[u8] = concat!(r#"{"schema":"fp005-native-actor-bootstrap/v2","instance":"1111111111111111111111111111111111111111111111111111111111111111","actor_attempt":"4444444444444444444444444444444444444444444444444444444444444444","candidate_sha256":"2222222222222222222222222222222222222222222222222222222222222222","elf_sha256":"3333333333333333333333333333333333333333333333333333333333333333","actor_binary_sha256":"5555555555555555555555555555555555555555555555555555555555555555","genesis":"11111111111111111111111111111111","program":"11111111111111111111111111111111","wallet":"11111111111111111111111111111111","origin":"http://127.0.0.1:4173","run_id":"7","operation_request_id":"same-request","expected_cursor":"0","operation_payload_base64":"YQ==","auth_clock_ms":"100000","cut_stage":"precommit","channel_request_id":"37"}"#, "\n").as_bytes();
    const V2_OTHER_BOOTSTRAP: &[u8] = concat!(r#"{"schema":"fp005-native-actor-bootstrap/v2","instance":"6666666666666666666666666666666666666666666666666666666666666666","actor_attempt":"7777777777777777777777777777777777777777777777777777777777777777","candidate_sha256":"8888888888888888888888888888888888888888888888888888888888888888","elf_sha256":"9999999999999999999999999999999999999999999999999999999999999999","actor_binary_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","genesis":"11111111111111111111111111111111","program":"11111111111111111111111111111111","wallet":"11111111111111111111111111111111","origin":"http://127.0.0.1:5173","run_id":"9223372036854775808","operation_request_id":"operation.other_2","expected_cursor":"19","operation_payload_base64":"YmM=","auth_clock_ms":"200000","cut_stage":"aftercommit","channel_request_id":"18446744073709551615"}"#, "\n").as_bytes();
    const V2_EVENT_GOLDENS: [&[u8];5] = [
        b"{\"schema\":\"fp005-native-actor-event/v1\",\"instance\":\"instance-public\",\"actor_attempt\":\"attempt-public\",\"stage\":\"bootstrap_ready\"}\n",
        b"{\"schema\":\"fp005-native-actor-event/v1\",\"instance\":\"instance-public\",\"actor_attempt\":\"attempt-public\",\"stage\":\"auth_ready\"}\n",
        b"{\"schema\":\"fp005-native-actor-event/v1\",\"instance\":\"instance-public\",\"actor_attempt\":\"attempt-public\",\"stage\":\"precommit\"}\n",
        b"{\"schema\":\"fp005-native-actor-event/v1\",\"instance\":\"instance-public\",\"actor_attempt\":\"attempt-public\",\"stage\":\"aftercommit\"}\n",
        b"{\"schema\":\"fp005-native-actor-event/v1\",\"instance\":\"instance-public\",\"actor_attempt\":\"attempt-public\",\"stage\":\"closed\"}\n",
    ];
    const V2_ACK_GOLDENS: [&[u8];5] = [
        b"{\"schema\":\"fp005-native-actor-ack/v1\",\"instance\":\"other.instance_2\",\"actor_attempt\":\"other-attempt.3\",\"stage\":\"bootstrap_ready\"}\n",
        b"{\"schema\":\"fp005-native-actor-ack/v1\",\"instance\":\"other.instance_2\",\"actor_attempt\":\"other-attempt.3\",\"stage\":\"auth_ready\"}\n",
        b"{\"schema\":\"fp005-native-actor-ack/v1\",\"instance\":\"other.instance_2\",\"actor_attempt\":\"other-attempt.3\",\"stage\":\"precommit\"}\n",
        b"{\"schema\":\"fp005-native-actor-ack/v1\",\"instance\":\"other.instance_2\",\"actor_attempt\":\"other-attempt.3\",\"stage\":\"aftercommit\"}\n",
        b"{\"schema\":\"fp005-native-actor-ack/v1\",\"instance\":\"other.instance_2\",\"actor_attempt\":\"other-attempt.3\",\"stage\":\"closed\"}\n",
    ];
    fn v2_bootstrap_data() -> NativeBootstrap {
        NativeBootstrap::parse(V2_BOOTSTRAP).expect("bootstrap v2 codec must accept independent literal before any DTO indexing")
    }
    fn v2_stage_data(profile: NativeProfile) -> NativeStageFrame {
        NativeStageFrame::parse(profile, if profile == NativeProfile::Event { V2_EVENT_GOLDENS[2] } else { V2_ACK_GOLDENS[2] }).expect("stage codec must accept independent literal")
    }
    fn v2_replace(raw: &[u8], old: &str, new: &str) -> Vec<u8> {
        String::from_utf8(raw.to_vec()).unwrap().replacen(old,new,1).into_bytes()
    }
    fn v2_bad_bootstrap(raw: &[u8]) { assert_eq!(NativeBootstrap::parse(raw),Err(NativeRefusal::Fields)); }
    fn v2_bad_stage(profile: NativeProfile, raw: &[u8]) { assert_eq!(NativeStageFrame::parse(profile,raw),Err(NativeRefusal::Fields)); }
    #[test] fn v2_bootstrap_golden() {
        let value=v2_bootstrap_data();
        assert_eq!(value.encode().unwrap(),V2_BOOTSTRAP);
        assert_eq!(value.fields[11],"same-request");assert_eq!(value.fields.as_slice()[16],"37");
    }
    #[test] fn v2_bootstrap_other_golden() {
        let value=NativeBootstrap::parse(V2_OTHER_BOOTSTRAP).unwrap();
        assert_eq!(value.encode().unwrap(),V2_OTHER_BOOTSTRAP);
        assert_eq!(value.fields[10],"9223372036854775808");assert_eq!(value.fields.as_slice()[16],"18446744073709551615");
    }
    #[test] fn v2_event_all_stages() {
        for raw in V2_EVENT_GOLDENS {let value=NativeStageFrame::parse(NativeProfile::Event,raw).unwrap();assert_eq!(value.encode(NativeProfile::Event).unwrap(),raw);}
    }
    #[test] fn v2_ack_all_stages() {
        for raw in V2_ACK_GOLDENS {let value=NativeStageFrame::parse(NativeProfile::Ack,raw).unwrap();assert_eq!(value.encode(NativeProfile::Ack).unwrap(),raw);}
    }
    #[test] fn v2_stage_profile_domain() {
        let value=v2_stage_data(NativeProfile::Event);
        for profile in [NativeProfile::Bootstrap,NativeProfile::Request] {
            assert_eq!(value.encode(profile),Err(NativeRefusal::Fields));
            assert_eq!(NativeStageFrame::parse(profile,V2_EVENT_GOLDENS[2]),Err(NativeRefusal::Fields));
        }
    }
    #[test] fn v2_bootstrap_old_schema_refused() {
        v2_bootstrap_data();
        let old=v2_replace(V2_BOOTSTRAP,"fp005-native-actor-bootstrap/v2","fp005-native-actor-bootstrap/v1");
        v2_bad_bootstrap(&v2_replace(&old,",\"channel_request_id\":\"37\"",""));
    }
    #[test] fn v2_bootstrap_v1_with_id_refused() {v2_bootstrap_data();v2_bad_bootstrap(&v2_replace(V2_BOOTSTRAP,"fp005-native-actor-bootstrap/v2","fp005-native-actor-bootstrap/v1"));}
    #[test] fn v2_bootstrap_v2_without_id_refused() {v2_bootstrap_data();v2_bad_bootstrap(&v2_replace(V2_BOOTSTRAP,",\"channel_request_id\":\"37\"",""));}
    #[test] fn v2_bootstrap_sql_id_independent() {
        let mut value=v2_bootstrap_data();value.fields[11]="sql-operation-900".into();value.fields.as_mut_slice()[16]="1".into();
        let raw=v2_replace(&v2_replace(V2_BOOTSTRAP,"same-request","sql-operation-900"),"\"channel_request_id\":\"37\"","\"channel_request_id\":\"1\"");
        assert_eq!(value.encode().unwrap(),raw);assert_eq!(NativeBootstrap::parse(&raw).unwrap(),value);
        value.fields.as_mut_slice()[16]="sql-operation-900".into();assert_eq!(value.encode(),Err(NativeRefusal::Fields));
    }
    #[test] fn v2_channel_id_canonical() {
        let mut value=v2_bootstrap_data();
        for id in ["0","01","+1","-1"," 1","1 ","1\t",""] {
            value.fields.as_mut_slice()[16]=id.into();assert_eq!(value.encode(),Err(NativeRefusal::Fields));
            let mut fields=bootstrap();fields[16].1=json!(id);assert_eq!(assess_native_fields(NativeProfile::Bootstrap,&fields),Err(NativeRefusal::Fields));
            v2_bad_bootstrap(&v2_replace(V2_BOOTSTRAP,"\"channel_request_id\":\"37\"",&format!("\"channel_request_id\":{}",json!(id))));
        }
    }
    #[test] fn v2_channel_id_u64_boundary() {
        let mut value=v2_bootstrap_data();value.fields.as_mut_slice()[16]="18446744073709551615".into();
        let raw=v2_replace(V2_BOOTSTRAP,"\"channel_request_id\":\"37\"","\"channel_request_id\":\"18446744073709551615\"");
        assert_eq!(value.encode().unwrap(),raw);assert_eq!(NativeBootstrap::parse(&raw).unwrap(),value);
        value.fields.as_mut_slice()[16]="18446744073709551616".into();assert_eq!(value.encode(),Err(NativeRefusal::Fields));
        v2_bad_bootstrap(&v2_replace(&raw,"18446744073709551615","18446744073709551616"));
    }
    #[test] fn v2_run_id_canonical() {
        let mut value=v2_bootstrap_data();
        for run in ["0","01","+1","-1"," 1","1 ","18446744073709551616"] {value.fields[10]=run.into();assert_eq!(value.encode(),Err(NativeRefusal::Fields));v2_bad_bootstrap(&v2_replace(V2_BOOTSTRAP,"\"run_id\":\"7\"",&format!("\"run_id\":{}",json!(run))));}
        value.fields[10]="18446744073709551615".into();assert_eq!(NativeBootstrap::parse(&value.encode().unwrap()).unwrap(),value);
    }
    #[test] fn v2_cursor_clock_zero_and_overflow() {
        let mut value=v2_bootstrap_data();
        for index in [12,14] {
            for number in ["0","18446744073709551615"] {value.fields[index]=number.into();assert_eq!(NativeBootstrap::parse(&value.encode().unwrap()).unwrap(),value);}
            for number in ["01","+1","-1"," 0","18446744073709551616"] {value.fields[index]=number.into();assert_eq!(value.encode(),Err(NativeRefusal::Fields));}
            value=v2_bootstrap_data();
        }
    }
    #[test] fn v2_raw_fieldshape_refused() {
        v2_bootstrap_data();v2_stage_data(NativeProfile::Event);
        for token in ["37","true","null","[]","{}"] {v2_bad_bootstrap(&v2_replace(V2_BOOTSTRAP,"\"channel_request_id\":\"37\"",&format!("\"channel_request_id\":{token}")));}
        for token in ["1","false","null","[]","{}"] {v2_bad_stage(NativeProfile::Event,&v2_replace(V2_EVENT_GOLDENS[2],"\"actor_attempt\":\"attempt-public\"",&format!("\"actor_attempt\":{token}")));}
        v2_bad_bootstrap(&v2_replace(V2_BOOTSTRAP,"\"channel_request_id\"","\"Channel_request_id\""));
        v2_bad_stage(NativeProfile::Event,&v2_replace(V2_EVENT_GOLDENS[2],"\"stage\"","\"Stage\""));
    }
    #[test] fn v2_raw_missing_extra_fields_refused() {
        v2_bootstrap_data();v2_stage_data(NativeProfile::Ack);
        v2_bad_bootstrap(&v2_replace(V2_BOOTSTRAP,",\"channel_request_id\":\"37\"",""));
        for key in ["extra","private_key","session","db_path","pid"] {v2_bad_bootstrap(&v2_replace(V2_BOOTSTRAP,"}\n",&format!(",\"{key}\":\"synthetic\"}}\n")));v2_bad_stage(NativeProfile::Ack,&v2_replace(V2_ACK_GOLDENS[2],"}\n",&format!(",\"{key}\":\"synthetic\"}}\n")));}
        v2_bad_stage(NativeProfile::Ack,&v2_replace(V2_ACK_GOLDENS[2],",\"stage\":\"precommit\"",""));
    }
    #[test] fn v2_raw_duplicate_fields_refused() {
        v2_bootstrap_data();v2_stage_data(NativeProfile::Event);
        for duplicate in [",\"channel_request_id\":\"37\"",",\"channel_request_id\":\"2\""] {v2_bad_bootstrap(&v2_replace(V2_BOOTSTRAP,"}\n",&format!("{duplicate}}}\n")));}
        v2_bad_stage(NativeProfile::Event,&v2_replace(V2_EVENT_GOLDENS[2],"}\n",",\"stage\":\"precommit\"}\n"));
    }
    #[test] fn v2_raw_order_refused() {
        v2_bootstrap_data();v2_stage_data(NativeProfile::Ack);
        v2_bad_bootstrap(&v2_replace(V2_BOOTSTRAP,"\"cut_stage\":\"precommit\",\"channel_request_id\":\"37\"","\"channel_request_id\":\"37\",\"cut_stage\":\"precommit\""));
        v2_bad_stage(NativeProfile::Ack,&v2_replace(V2_ACK_GOLDENS[2],"\"instance\":\"other.instance_2\",\"actor_attempt\":\"other-attempt.3\"","\"actor_attempt\":\"other-attempt.3\",\"instance\":\"other.instance_2\""));
    }
    #[test] fn v2_raw_whitespace_escape_alias_refused() {
        v2_bootstrap_data();v2_stage_data(NativeProfile::Event);
        for raw in [v2_replace(V2_BOOTSTRAP,"{","{ "),v2_replace(V2_BOOTSTRAP,"same-request","same\\u002drequest"),v2_replace(V2_BOOTSTRAP,"channel_request_id","channel_request_\\u0069d"),v2_replace(V2_BOOTSTRAP,"http://","http:\\/\\/")] {v2_bad_bootstrap(&raw);}
        for raw in [v2_replace(V2_EVENT_GOLDENS[2],":",": "),v2_replace(V2_EVENT_GOLDENS[2],"precommit","pre\\u0063ommit")] {v2_bad_stage(NativeProfile::Event,&raw);}
    }
    #[test] fn v2_raw_crlf_missing_lf_refused() {
        v2_bootstrap_data();v2_stage_data(NativeProfile::Ack);
        for raw in [v2_replace(V2_BOOTSTRAP,"\n","\r\n"),V2_BOOTSTRAP[..V2_BOOTSTRAP.len()-1].to_vec()] {v2_bad_bootstrap(&raw);}
        for raw in [v2_replace(V2_ACK_GOLDENS[2],"\n","\r\n"),V2_ACK_GOLDENS[2][..V2_ACK_GOLDENS[2].len()-1].to_vec()] {v2_bad_stage(NativeProfile::Ack,&raw);}
    }
    #[test] fn v2_raw_bom_utf8_refused() {
        v2_bootstrap_data();v2_stage_data(NativeProfile::Event);
        for prefix in [vec![0xef,0xbb,0xbf],vec![0xff],vec![0xc3]] {let mut raw=prefix.clone();raw.extend_from_slice(V2_BOOTSTRAP);v2_bad_bootstrap(&raw);let mut raw=prefix;raw.extend_from_slice(V2_EVENT_GOLDENS[2]);v2_bad_stage(NativeProfile::Event,&raw);}
    }
    #[test] fn v2_raw_coalesced_residue_refused() {
        v2_bootstrap_data();v2_stage_data(NativeProfile::Ack);
        for suffix in [V2_BOOTSTRAP,&b"x"[..],&b" "[..],&b"\n"[..]] {let mut raw=V2_BOOTSTRAP.to_vec();raw.extend_from_slice(suffix);v2_bad_bootstrap(&raw);}
        for suffix in [V2_ACK_GOLDENS[2],&b"x"[..],&b" "[..],&b"\n"[..]] {let mut raw=V2_ACK_GOLDENS[2].to_vec();raw.extend_from_slice(suffix);v2_bad_stage(NativeProfile::Ack,&raw);}
    }
    #[test] fn v2_raw_nonobject_contamination_refused() {
        v2_bootstrap_data();v2_stage_data(NativeProfile::Event);
        for raw in [&b"[]\n"[..],&b"null\n"[..],&b"\"diagnostic\"\n"[..],&b"true\n"[..],&b"42\n"[..],&b"diagnostic: actor ready\n"[..]] {v2_bad_bootstrap(raw);v2_bad_stage(NativeProfile::Event,raw);}
        v2_bad_bootstrap(&v2_replace(V2_BOOTSTRAP,"{","diagnostic: {"));
        v2_bad_stage(NativeProfile::Event,&v2_replace(V2_EVENT_GOLDENS[2],"{","diagnostic: {"));
    }
    #[test] fn v2_raw_cross_profile_refused() {
        v2_bootstrap_data();v2_stage_data(NativeProfile::Event);v2_stage_data(NativeProfile::Ack);
        v2_bad_bootstrap(V2_EVENT_GOLDENS[2]);v2_bad_bootstrap(V2_ACK_GOLDENS[2]);
        v2_bad_stage(NativeProfile::Event,V2_BOOTSTRAP);v2_bad_stage(NativeProfile::Ack,V2_BOOTSTRAP);
        v2_bad_stage(NativeProfile::Event,V2_ACK_GOLDENS[2]);v2_bad_stage(NativeProfile::Ack,V2_EVENT_GOLDENS[2]);
        assert_eq!(parse_native_request(V2_BOOTSTRAP),Err(NativeRefusal::Fields));
    }
    #[test] fn v2_bootstrap_policy_payload_boundaries() {
        use base64::Engine;
        let mut value=v2_bootstrap_data();
        for origin in ["https://127.0.0.1:4173","http://localhost:4173","http://127.0.0.1:0"] {value.fields[9]=origin.into();assert_eq!(value.encode(),Err(NativeRefusal::Fields));}
        value=v2_bootstrap_data();
        value.fields[13]=base64::engine::general_purpose::STANDARD.encode(vec![b'a';4096]);assert_eq!(NativeBootstrap::parse(&value.encode().unwrap()).unwrap(),value);
        value.fields[13]=base64::engine::general_purpose::STANDARD.encode(vec![b'a';4097]);assert_eq!(value.encode(),Err(NativeRefusal::Fields));
        for payload in ["YQ","YQ=","YR==","!===","YQ==\n"] {value.fields[13]=payload.into();assert_eq!(value.encode(),Err(NativeRefusal::Fields));v2_bad_bootstrap(&v2_replace(V2_BOOTSTRAP,"\"YQ==\"",&json!(payload).to_string()));}
    }
    #[test] fn v2_stage_labels_and_stages_refused() {
        for profile in [NativeProfile::Event,NativeProfile::Ack] {
            let mut value=v2_stage_data(profile);
            for index in [1,2] {for label in ["","bad label","bad\nlabel","a/b","µ"] {value.fields[index]=label.into();assert_eq!(value.encode(profile),Err(NativeRefusal::Fields));}value=v2_stage_data(profile);value.fields[index]="x".repeat(257);assert_eq!(value.encode(profile),Err(NativeRefusal::Fields));value=v2_stage_data(profile);value.fields[index]="x".repeat(256);assert_eq!(NativeStageFrame::parse(profile,&value.encode(profile).unwrap()).unwrap(),value);value=v2_stage_data(profile);}
            for stage in ["challenge","unknown_stage","","PRECOMMIT"] {value.fields[3]=stage.into();assert_eq!(value.encode(profile),Err(NativeRefusal::Fields));let raw=if profile==NativeProfile::Event {V2_EVENT_GOLDENS[2]} else {V2_ACK_GOLDENS[2]};v2_bad_stage(profile,&v2_replace(raw,"precommit",stage));}
        }
    }
    #[test] fn v2_raw_8192_8193_bounds() {
        v2_bootstrap_data();v2_stage_data(NativeProfile::Event);
        let mut raw=vec![b'a';8192];raw[..8].copy_from_slice(b"{\"pad\":\"");raw[8189..].copy_from_slice(b"\"}\n");
        let mut reader=FrameReader::new();assert_eq!(reader.push(&raw).unwrap(),vec![raw.clone()]);assert!(reader.end().is_ok());
        v2_bad_bootstrap(&raw);for profile in [NativeProfile::Event,NativeProfile::Ack] {v2_bad_stage(profile,&raw);}
        let mut oversized=vec![b'a';8193];oversized[8192]=b'\n';
        assert_eq!(NativeBootstrap::parse(&oversized),Err(NativeRefusal::Bounds));
        for profile in [NativeProfile::Event,NativeProfile::Ack] {assert_eq!(NativeStageFrame::parse(profile,&oversized),Err(NativeRefusal::Bounds));}
        let mut value=v2_bootstrap_data();value.fields[13]="a".repeat(8193);assert_eq!(value.encode(),Err(NativeRefusal::Bounds));
        let mut value=v2_stage_data(NativeProfile::Ack);value.fields[1]="a".repeat(8193);assert_eq!(value.encode(NativeProfile::Ack),Err(NativeRefusal::Bounds));
    }
    #[test] fn v2_codec_no_native_admission() {
        v2_bootstrap_data();v2_stage_data(NativeProfile::Ack);
        let roles=BootstrapRoles::new();let pins=PublicPins{candidate:[1;32],elf:[2;32],genesis:[3;32],program:[4;32],instance:[5;32],admin:[6;32],buyer:[7;32]};
        let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,pins);let mut owner=Channel::new(pins);
        let dto=NativeRequest{fields:std::array::from_fn(|i|request()[i].1.as_str().unwrap().to_owned())};
        assert_eq!(owner.dispatch_native(&dto,&mut signer),Err(super::fp005_fixture::signing_channel::Refusal::NonAdmitted));assert_eq!(signer.signing_calls(),0);assert!(!owner.has_expectation());assert_eq!(owner.next_id(),1);
        assert_eq!(actor_entry_source_port(),Err(NativeRefusal::NonAdmitted));
        let mut child=NativeMain::source_port();assert_eq!(child.start_actor(&launch()),Err(super::fp005_fixture::main_launch::Refusal::NonAdmitted));
    }
    #[test] fn v2_codec_model_evidence_only() {
        let value=v2_bootstrap_data();let fields:Vec<_>=BOOTSTRAP_KEYS.iter().zip(&value.fields).map(|(k,v)|(k.to_string(),json!(v))).collect();
        assert_eq!(assess_native_fields(NativeProfile::Bootstrap,&fields),Ok(NativeModelAssessment{evidence_class:"model",actual_n:0}));
        for profile in [NativeProfile::Event,NativeProfile::Ack] {let value=v2_stage_data(profile);let fields:Vec<_>=STAGE_KEYS.iter().zip(&value.fields).map(|(k,v)|(k.to_string(),json!(v))).collect();assert_eq!(assess_native_fields(profile,&fields),Ok(NativeModelAssessment{evidence_class:"model",actual_n:0}));}
        assert_eq!(assess_native_reopen(NativeClosureModel::TerminalWaitEsrch),Ok(NativeModelAssessment{evidence_class:"model",actual_n:0}));
    }
    // END FP005 C6B V2 CODEC CONTROLS.
}
// C6-B SOURCE CONTROLS END
// BEGIN FP005 C6-A NATIVE ADAPTER CONTROLS.
#[cfg(unix)]
mod c6a_native_controls {
    use super::fp005_fixture::main_launch::{ChildObservation, LaunchSpec, NonAdmittedMain, OwnedChild, Refusal};
    use super::fp005_fixture::root_setup::NativeMain;
    use flashpoint_keeper::store::Store;
    use sha2::{Digest, Sha256};
    use std::{cell::Cell, fs, os::unix::fs::PermissionsExt, path::PathBuf,
        panic::{catch_unwind, AssertUnwindSafe}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

    // This fallback makes missing native enforcement a compiled behavioral RED.
    // Inherent adapter methods supersede it once actual implementation exists.
    trait NativeControls: Sized {
        fn from_checked_launch(_: &LaunchSpec) -> Result<NativeMain, Refusal> { Err(Refusal::NonAdmitted) }
        fn owned_binding(&self) -> Option<(u32, i32)> { None }
        fn output_lengths(&self) -> (usize, usize) { (0, 0) }
        fn work_failure(&self) -> Option<Refusal> { None }
        fn block_stdout_for_test(&mut self) -> Result<(), Refusal> { Err(Refusal::NonAdmitted) }
        fn simulated_retired_reuse_for_test(self) -> (usize,usize) { (1,1) }
        fn simulated_unbound_waited_for_test(self) -> (usize,usize) { (0,1) }
        fn simulated_exec_enoexec_once_for_test(&mut self) {}
        fn last_spawn_errno_for_test(&self) -> Option<i32> { None }
    }
    impl NativeControls for NativeMain {}

    const NATIVE_STUB_C: &str = r#"
#define _POSIX_C_SOURCE 200809L
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <signal.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <limits.h>
extern char **environ;
static void nap(long ms) { struct timespec t={ms/1000,(ms%1000)*1000000}; nanosleep(&t,NULL); }
int main(int argc,char **argv) {
    alarm(8);
    const char *want[]={"api-local-rehearsal","--db",".local/fp005/normal.db","--bind","127.0.0.1:18080","--web-origin","http://127.0.0.1:14173","--public-config",".local/fp005/public-config.json","--public-genesis",".local/fp005/public-genesis.bin"};
    if(argc!=12 || environ[0]!=NULL || getpgid(0)!=getpid()) return 41;
    for(int i=0;i<11;i++) if(strcmp(argv[i+1],want[i])) return 42;
    char cwd[PATH_MAX]; struct stat st; char byte;
    if(!getcwd(cwd,sizeof(cwd)) || stat(".",&st) || (st.st_mode&0777)!=0700 || read(0,&byte,1)!=0) return 43;
    FILE *f=fopen("expected-cwd","r"); char expected[PATH_MAX]={0};
    if(!f || !fgets(expected,sizeof(expected),f)) return 44;
    fclose(f); if(strcmp(expected,cwd)) return 45;
    f=fopen("native-mode","r"); char mode[32]={0};
    if(!f || !fgets(mode,sizeof(mode),f)) return 46;
    fclose(f);
    // Hold the actual child long enough for independent native lineage capture.
    nap(150);
    if(!strcmp(mode,"early")) return 0;
    if(!strcmp(mode,"quiet")) { nap(3000); return 0; }
    if(!strcmp(mode,"stubborn-survivor")) {
        if(signal(SIGTERM,SIG_IGN)==SIG_ERR) return 48;
        pid_t c=fork(); if(c<0) return 49;
        if(!c) { alarm(3); nap(1500); _exit(0); }
        fputs("keeper api local rehearsal reconstruction: 127.0.0.1:18080\n",stdout); fflush(stdout);
        nap(3000); return 0;
    }
    const char *banner="keeper api local rehearsal reconstruction: 127.0.0.1:18080\n";
    if(!strcmp(mode,"wrong")) { puts("keeper api local rehearsal reconstruction: 127.0.0.1:18081"); fflush(stdout); nap(3000); return 0; }
    if(!strcmp(mode,"partial")) { fwrite(banner,1,15,stdout); fflush(stdout); while(access("partial-release",F_OK)!=0) nap(1); fputs(banner+15,stdout); }
    else fputs(banner,stdout);
    if(!strcmp(mode,"out4097") || !strcmp(mode,"bounds")) {
        size_t total=!strcmp(mode,"bounds")?4096:4097;
        for(size_t i=strlen(banner);i<total;i++) fputc('x',stdout);
    }
    if(!strcmp(mode,"err4097") || !strcmp(mode,"bounds")) {
        size_t total=!strcmp(mode,"bounds")?4096:4097;
        for(size_t i=0;i<total;i++) fputc('e',stderr);
        fflush(stderr);
    }
    fflush(stdout);
    if(!strcmp(mode,"survivor")) {
        pid_t c=fork(); if(c<0) return 47;
        if(!c) { alarm(3); nap(1500); _exit(0); }
        nap(400); return 0;
    }
    nap(3000); return 0;
}
"#;

    struct Scratch(PathBuf);
    impl Scratch {
        fn new(mode: &str) -> Self {
            let nonce=SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let root=std::env::temp_dir().join(format!("fp005-native-{}-{nonce}",std::process::id()));
            fs::create_dir(&root).unwrap();
            let root=fs::canonicalize(root).unwrap();
            fs::set_permissions(&root,fs::Permissions::from_mode(0o700)).unwrap();
            fs::create_dir_all(root.join(".local/fp005")).unwrap();
            fs::write(root.join("expected-cwd"),root.to_str().unwrap()).unwrap();
            fs::write(root.join("native-mode"),mode).unwrap();
            let artifact=std::env::var_os("FP005_NATIVE_FIXTURE_BIN").expect("public compiled fixture path");
            fs::copy(artifact,root.join("native-main")).unwrap();
            fs::set_permissions(root.join("native-main"),fs::Permissions::from_mode(0o700)).unwrap();
            Self(root)
        }
        fn launch(&self) -> LaunchSpec {
            let binary=self.0.join("native-main");
            LaunchSpec {candidate_sha256:Sha256::digest(fs::read(&binary).unwrap()).into(),binary,
                cwd:self.0.clone(),owned_root:self.0.clone(),db_relative:".local/fp005/normal.db".into(),
                bind:"127.0.0.1:18080".into(),web_origin:"http://127.0.0.1:14173".into(),rpc_endpoint:"http://127.0.0.1:18899".into()}
        }
        fn native(&self) -> NativeMain { NativeMain::from_checked_launch(&self.launch()).expect("compiled native capability must replace NonAdmitted") }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn pause() { std::thread::sleep(Duration::from_millis(180)); }
    fn closed(child:&mut NativeMain) -> ChildObservation {
        let start=Instant::now(); let o=child.close(Duration::from_secs(9));
        assert!(start.elapsed()<Duration::from_millis(2100));
        assert!(o.terminal && o.waited); assert_eq!(o.group_absent,Some(true)); o
    }
    fn launched(root:&Scratch,child:&mut NativeMain) {
        let mut writer=Some(());
        let o=NonAdmittedMain::launch(&root.launch(),&mut writer,child,Duration::from_secs(1)).unwrap();
        assert!(writer.is_none()); assert!(!o.hero_admitted && !o.integrated_ready);
    }
    fn fails(mode:&str,expected:Refusal) {
        let root=Scratch::new(mode); let mut child=root.native(); let mut writer=Some(());
        assert_eq!(NonAdmittedMain::launch(&root.launch(),&mut writer,&mut child,Duration::from_millis(600)),Err(expected));
        assert!(writer.is_none()); assert_eq!(child.observe().group_absent,Some(true));
    }
    // BEGIN FP005 C6BN CLOSE ORDER CONTROLS.
    #[test]
    fn close_order_natural_exit_skips_native_signal() {
        let r=Scratch::new("early"); let mut c=r.native();
        c.start(&r.launch()).unwrap();
        let binding=c.owned_binding().expect("actual held Child and registered group");
        assert!(c.wait_child_without_retire_for_test(Duration::from_secs(1)));
        assert_eq!(c.owned_binding(),Some(binding));
        assert_eq!(c.signal_diagnostics_for_test().len(),0);
        let o=closed(&mut c);
        assert!(o.terminal && o.waited); assert_eq!(o.group_absent,Some(true));
        assert_eq!(c.owned_binding(),None);
        assert_eq!(c.signal_diagnostics_for_test().len(),0,"SOURCE_CLOSE_ORDER_REQUIRED");
    }
    #[test]
    fn close_order_survivor_still_signals_registered_group() {
        let r=Scratch::new("survivor"); let mut c=r.native();
        c.start(&r.launch()).unwrap();
        let binding=c.owned_binding().expect("actual held Child and registered group");
        assert!(c.wait_child_without_retire_for_test(Duration::from_secs(1)));
        assert_eq!(c.owned_binding(),Some(binding));
        assert_eq!(c.observe().group_absent,Some(false));
        assert_eq!(c.signal_diagnostics_for_test().len(),0);
        let o=closed(&mut c);
        assert!(c.signal_diagnostics_for_test().len()>=1);
        assert!(o.terminal && o.waited); assert_eq!(o.group_absent,Some(true));
        assert_eq!(c.observe().group_absent,Some(true));
        assert_eq!(c.owned_binding(),None);
    }
    // END FP005 C6BN CLOSE ORDER CONTROLS.
    // BEGIN FP005 C6BN DIRECT TARGET CONTROLS.
    #[test]
    fn direct_target_quiet_initial_term_is_held_pid() {
        let r=Scratch::new("quiet"); let mut c=r.native(); c.start(&r.launch()).unwrap();
        let (pid,_group)=c.owned_binding().unwrap();
        let o=closed(&mut c); let signals=c.signal_targets_for_test();
        assert_eq!(signals.first(),Some(&(pid as i32,libc::SIGTERM,false)),"SOURCE_DIRECT_TARGET_REQUIRED");
        assert!(o.terminal && o.waited && c.native_closure_for_test());
    }
    #[test]
    fn direct_target_prewaited_survivor_is_group_only() {
        let r=Scratch::new("survivor"); let mut c=r.native(); launched(&r,&mut c);
        let (_pid,group)=c.owned_binding().unwrap();
        assert!(c.wait_child_without_retire_for_test(Duration::from_secs(1)));
        assert_eq!(c.observe().group_absent,Some(false));
        let o=closed(&mut c); let signals=c.signal_targets_for_test();
        assert!(!signals.is_empty()); assert!(signals.iter().all(|(target,_,waited)|*target == -group && *waited),"SOURCE_DIRECT_TARGET_REQUIRED");
        assert!(o.terminal && o.waited && c.native_closure_for_test());
    }
    #[test]
    fn direct_target_stubborn_survivor_has_both_kill_phases() {
        let r=Scratch::new("stubborn-survivor"); let mut c=r.native(); launched(&r,&mut c);
        let (pid,group)=c.owned_binding().unwrap(); let started=Instant::now();
        let o=closed(&mut c); let signals=c.signal_targets_for_test();
        assert_eq!(signals,vec![(pid as i32,libc::SIGTERM,false),(pid as i32,libc::SIGKILL,false),(-group,libc::SIGKILL,true)],"SOURCE_DIRECT_TARGET_REQUIRED");
        assert!(started.elapsed()<Duration::from_secs(2));
        assert!(o.terminal && o.waited && c.native_closure_for_test());
    }
    #[test]
    fn direct_target_simulated_drop_preserves_group_insurance() {
        assert_eq!(NativeMain::source_port().simulated_bound_drop_insurance_for_test(),(0,1,Some(-2)),"simulated only: existing Drop group insurance");
    }
    // END FP005 C6BN DIRECT TARGET CONTROLS.
    #[test] fn actual_native_exact_launch_wait() {
        let r=Scratch::new("ready"); let mut c=r.native(); launched(&r,&mut c);
        let (pid,pgid)=c.owned_binding().expect("actual held Child and native getpgid");
        assert_eq!(pid as i32,pgid); assert_eq!(unsafe {libc::getpgid(pid as i32)},pgid);
        assert_eq!(c.observe().group_absent,Some(false)); closed(&mut c);
        assert_eq!(unsafe {libc::kill(-pgid,0)},-1); assert_eq!(std::io::Error::last_os_error().raw_os_error(),Some(libc::ESRCH));
    }
    #[test] fn actual_native_partial_banner() {
        let r=Scratch::new("partial"); let mut c=r.native();
        let deadline=Instant::now()+Duration::from_secs(1); c.start(&r.launch()).unwrap();
        loop {
            let o=c.observe();
            if c.output_lengths().0==15 { assert!(!o.ready); break; }
            assert!(Instant::now()<deadline,"public partial banner must arrive within original deadline");
            std::thread::yield_now();
        }
        eprintln!("FP005_NATIVE_PARTIAL bytes=15 ready=false");
        fs::write(r.0.join("partial-release"),b"public release").unwrap();
        loop {
            if c.observe().ready { break; }
            assert!(Instant::now()<deadline,"public full banner must arrive within original deadline");
            std::thread::yield_now();
        }
        assert!(c.observe().ready); closed(&mut c);
    }
    #[test] fn actual_native_wrong_banner() { fails("wrong",Refusal::Startup); }
    #[test] fn actual_native_early_exit() { fails("early",Refusal::EarlyExit); }
    #[test] fn actual_native_no_ready_timeout() {
        let r=Scratch::new("quiet"); let mut c=r.native(); let mut w=Some(());
        assert_eq!(NonAdmittedMain::launch(&r.launch(),&mut w,&mut c,Duration::from_millis(250)),Err(Refusal::StartupTimeout));
        assert!(w.is_none()); assert_eq!(c.observe().group_absent,Some(true));
    }
    #[test] fn actual_native_stdout_overflow() {
        let r=Scratch::new("out4097"); let mut c=r.native(); let mut w=Some(());
        assert_eq!(NonAdmittedMain::launch(&r.launch(),&mut w,&mut c,Duration::from_secs(1)),Err(Refusal::Startup));
        assert_eq!(c.work_failure(),Some(Refusal::Startup)); assert!(c.output_lengths().0<=4096); assert_eq!(c.observe().group_absent,Some(true));
    }
    #[test] fn actual_native_stderr_overflow() {
        let r=Scratch::new("err4097"); let mut c=r.native(); let mut w=Some(());
        assert_eq!(NonAdmittedMain::launch(&r.launch(),&mut w,&mut c,Duration::from_secs(1)),Err(Refusal::Startup));
        assert!(c.output_lengths().1<=4096); assert_eq!(c.work_failure(),Some(Refusal::Startup)); assert_eq!(c.observe().group_absent,Some(true));
    }
    #[test] fn actual_native_4096_bounds() {
        let r=Scratch::new("bounds"); let mut c=r.native(); launched(&r,&mut c); pause(); c.observe();
        assert_eq!(c.output_lengths(),(4096,4096)); assert_eq!(c.work_failure(),None); closed(&mut c);
    }
    #[test] fn actual_native_blocking_pipe_refuses_read() {
        let r=Scratch::new("quiet"); let mut c=r.native(); c.start(&r.launch()).unwrap(); pause();
        c.block_stdout_for_test().unwrap(); let now=Instant::now(); let o=c.observe();
        assert!(now.elapsed()<Duration::from_millis(100)); assert!(!o.ready);
        assert_eq!(c.work_failure(),Some(Refusal::UnknownCustody));
        let o=c.close(Duration::from_secs(2)); assert!(!o.waited || o.group_absent.is_none());
    }
    #[test] fn actual_native_group_survivor_blocks_reopen() {
        let r=Scratch::new("survivor"); let mut c=r.native(); launched(&r,&mut c);
        std::thread::sleep(Duration::from_millis(500)); let o=c.observe();
        assert!(o.terminal && o.waited); assert_eq!(o.group_absent,Some(false));
        let calls=Cell::new(0); assert_eq!(NonAdmittedMain::reopen(&mut c,|| {calls.set(1);Ok(())}),Err(Refusal::ChildNotTerminal));
        assert_eq!(calls.get(),0); closed(&mut c);
    }
    #[test] fn actual_native_same_store_writer_handoff() {
        let r=Scratch::new("ready"); let mut c=r.native(); let db=r.0.join(".local/fp005/normal.db");
        let mut w=Some(Store::open(&db).unwrap()); assert!(Store::open(&db).is_err());
        NonAdmittedMain::launch(&r.launch(),&mut w,&mut c,Duration::from_secs(1)).unwrap(); assert!(w.is_none());
        assert!(NonAdmittedMain::reopen(&mut c,||Store::open(&db).map_err(|_|Refusal::Store)).is_err());
        closed(&mut c); let store=NonAdmittedMain::reopen(&mut c,||Store::open(&db).map_err(|_|Refusal::Store)).unwrap(); drop(store);
    }
    #[test] fn actual_native_missing_writer_no_spawn() {
        let r=Scratch::new("ready"); let mut c=r.native(); let mut w:Option<()>=None;
        assert_eq!(NonAdmittedMain::launch(&r.launch(),&mut w,&mut c,Duration::from_secs(1)),Err(Refusal::MissingWriter));
        assert_eq!(c.owned_binding(),None); assert_eq!(c.observe().group_absent,None);
    }
    #[test] fn actual_native_candidate_digest_refuses() {
        let r=Scratch::new("ready"); let mut c=r.native(); let l=r.launch(); fs::write(&l.binary,b"changed public fixture").unwrap();
        let mut w=Some(()); assert_eq!(NonAdmittedMain::launch(&l,&mut w,&mut c,Duration::from_secs(1)),Err(Refusal::Candidate));
        assert!(w.is_some()); assert_eq!(c.owned_binding(),None); assert!(matches!(NativeMain::from_checked_launch(&l),Err(Refusal::Candidate)));
    }
    #[test] fn actual_native_private_root_refuses() {
        let r=Scratch::new("ready"); let c=r.native(); assert_eq!(c.owned_binding(),None);
        fs::set_permissions(&r.0,fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(NativeMain::from_checked_launch(&r.launch()),Err(Refusal::NonOwnedPath)));
    }
    #[test] fn actual_native_failed_start_consumes_writer() {
        let r=Scratch::new("ready"); let mut c=r.native(); let l=r.launch(); let mut w=Some(());
        // Explicit simulated one-use spawn refusal after writer handoff/attempted.
        c.simulated_spawn_refusal_once_for_test();
        assert_eq!(NonAdmittedMain::launch(&l,&mut w,&mut c,Duration::from_secs(1)),Err(Refusal::Startup));
        assert!(w.is_none()); assert_eq!(c.owned_binding(),None);
        assert_eq!(c.start(&l),Err(Refusal::Startup));
    }
    #[test] fn actual_native_double_start_refuses() {
        let r=Scratch::new("ready"); let mut c=r.native(); launched(&r,&mut c); let binding=c.owned_binding();
        assert_eq!(c.start(&r.launch()),Err(Refusal::Startup)); assert_eq!(c.owned_binding(),binding); closed(&mut c);
    }
    #[test] fn actual_native_never_started_unknown() {
        let r=Scratch::new("ready"); let mut c=r.native(); let o=c.close(Duration::from_secs(2));
        assert!(!o.terminal && !o.waited && !o.ready); assert_eq!(o.group_absent,None); assert_eq!(c.owned_binding(),None);
    }
    #[test] fn actual_native_unwind_bounded_cleanup() {
        let r=Scratch::new("ready"); let mut c=r.native(); launched(&r,&mut c); let start=Instant::now();
        let result=catch_unwind(AssertUnwindSafe(|| {let _=NonAdmittedMain::with_child(&mut c,Duration::from_secs(9),|| panic!("controlled public unwind"));}));
        assert!(result.is_err()); assert!(start.elapsed()<Duration::from_millis(2100));
        let o=c.observe(); assert!(o.terminal && o.waited); assert_eq!(o.group_absent,Some(true));
    }
    #[test] fn repair_native_retired_handles_released() {
        let r=Scratch::new("ready"); let mut c=r.native(); c.start(&r.launch()).unwrap();
        closed(&mut c);
        assert_eq!(c.owned_binding(),None,"repair: actual terminal/wait/ESRCH must release custody handles");
    }
    #[test] fn repair_retired_reuse_has_zero_native_operations() {
        let r=Scratch::new("ready"); let mut c=r.native(); c.start(&r.launch()).unwrap();
        closed(&mut c);
        // Explicit simulated reuse counters; no foreign process ID is signalled.
        assert_eq!(c.simulated_retired_reuse_for_test(),(0,0),"repair: retired observe/close/Drop must not query or signal a reused identifier");
    }
    #[test] fn repair_unbound_waited_pid_never_signalled() {
        // Explicit simulation of an unbound child already waited by its owner.
        assert_eq!(NativeMain::source_port().simulated_unbound_waited_for_test(),(0,0),"repair: actual-wait state forbids direct PID insurance");
    }
    #[test] fn repair_non_native_image_refuses_before_spawn() {
        let r=Scratch::new("ready");
        for image in [b"public invalid executable image padded to thirty-two bytes".as_slice(),b"#!/bin/sh\nexit 0\n# public padding to thirty-two bytes\n".as_slice()] {
            assert!(image.len()>=32);
            fs::write(r.0.join("native-main"),image).unwrap();
            assert!(matches!(NativeMain::from_checked_launch(&r.launch()),Err(Refusal::Candidate)),"repair: text and interpreter scripts must refuse native admission before spawn");
        }
    }
    #[test] fn repair_execve_enoexec_refuses_without_child() {
        let r=Scratch::new("ready"); let mut c=r.native(); let l=r.launch(); let mut w=Some(());
        c.simulated_exec_enoexec_once_for_test();
        let result=NonAdmittedMain::launch(&l,&mut w,&mut c,Duration::from_secs(1));
        // The old adapter launches only the valid public stub; retire it before RED.
        if c.owned_binding().is_some() { closed(&mut c); }
        assert_eq!(result,Err(Refusal::Startup),"repair: execve ENOEXEC must refuse without shell fallback");
        assert!(w.is_none()); assert_eq!(c.owned_binding(),None);
        assert_eq!(c.last_spawn_errno_for_test(),Some(libc::ENOEXEC));
        assert_eq!(c.start(&l),Err(Refusal::Startup));
        eprintln!("FP005_NATIVE_EXECVE class=simulated errno={}",libc::ENOEXEC);

        // Verification only, after the injected-refusal assertion: no malformed
        // image can reach the previous Command execvp fallback on the RED tree.
        let bad=Scratch::new("ready"); let mut image=[0u8;32];
        image[..7].copy_from_slice(&[0x7f,b'E',b'L',b'F',2,1,1]);
        fs::write(bad.0.join("native-main"),image).unwrap();
        let launch=bad.launch();
        let mut kernel=NativeMain::from_checked_launch(&launch).expect("shape guard leaves executable validation to kernel");
        let mut writer=Some(());
        assert_eq!(NonAdmittedMain::launch(&launch,&mut writer,&mut kernel,Duration::from_secs(1)),Err(Refusal::Startup));
        assert!(writer.is_none()); assert_eq!(kernel.owned_binding(),None);
        let actual_errno=kernel.last_spawn_errno_for_test();
        eprintln!("FP005_NATIVE_EXECVE class=actual-kernel errno={actual_errno:?}");
        assert!(actual_errno.is_some(),"kernel must return an observed public errno");
        assert_eq!(kernel.start(&launch),Err(Refusal::Startup));
    }

    // BEGIN FP005 SHARED PROCESS CORE CONTROLS; native execution is separately admitted.
    #[test]
    fn shared_core_available_in_common_adapter() {
        assert_eq!(NativeMain::shared_core_available_for_test(),1024);
    }
    #[test]
    fn shared_core_registration_error_retains_native_child() {
        let r=Scratch::new("quiet");let mut c=r.native();
        c.refuse_registration_once_for_test();
        assert_eq!(c.start(&r.launch()),Err(Refusal::UnknownCustody));
        let d=c.custody_diagnostic_for_test();
        assert!(d.has_child && !d.has_group && d.terminal && d.waited,
            "SHARED_CORE_EARLY_CUSTODY_REQUIRED: actual Child survives failed group registration");
        assert!(!c.native_closure_for_test());
        assert!(d.first_unknown.is_some());
    }
    #[test]
    fn shared_core_native_eof_closes_without_signal() {
        let r=Scratch::new("early");let mut c=r.native();c.start(&r.launch()).unwrap();
        assert!(c.wait_child_without_retire_for_test(Duration::from_secs(1)));
        closed(&mut c);
        assert!(c.native_closure_for_test());
        assert!(c.signal_diagnostics_for_test().is_empty());
    }
    #[test]
    fn shared_core_forced_pipe_close_never_issues_native_eof() {
        let r=Scratch::new("quiet");let mut c=r.native();c.start(&r.launch()).unwrap();
        c.block_stdout_for_test().unwrap();c.observe();c.close(Duration::from_secs(2));
        assert!(!c.native_closure_for_test());
        let d=c.custody_diagnostic_for_test();
        assert!(d.first_unknown.is_some());
        assert!(format!("{:?}",d.stdout_end).contains("ForcedClosedError"));
    }
    #[test]
    fn shared_core_retired_identity_reuse_has_no_operation() {
        let r=Scratch::new("ready");let mut c=r.native();launched(&r,&mut c);closed(&mut c);
        assert!(c.native_closure_for_test());
        assert_eq!(c.simulated_retired_reuse_for_test(),(0,0));
    }
    #[test]
    fn shared_core_fixed_reads_preserve_independent_output_bounds() {
        let r=Scratch::new("bounds");let mut c=r.native();launched(&r,&mut c);pause();c.observe();
        assert_eq!(c.output_lengths(),(4096,4096));
        assert_eq!(c.work_failure(),None);closed(&mut c);
        assert!(c.native_closure_for_test());
    }
    #[test]
    fn shared_core_unwind_keeps_actual_cleanup_owner() {
        let r=Scratch::new("quiet");let mut c=r.native();c.start(&r.launch()).unwrap();
        let held=c.owned_binding().unwrap();
        let unwound=catch_unwind(AssertUnwindSafe(|| {panic!("shared-core synthetic caller unwind");}));
        assert!(unwound.is_err());assert_eq!(c.owned_binding(),Some(held));
        closed(&mut c);assert!(c.native_closure_for_test());
    }
    // END FP005 SHARED PROCESS CORE CONTROLS.
}
// END FP005 C6-A NATIVE ADAPTER CONTROLS.
// BEGIN FP005 C6BN PRESTORE PROBE CONTROLS.
mod c6bn_probe_controls {
    use super::fp005_fixture::{signing_channel::*, main_launch::*, root_setup::NativeMain,
        BootstrapRoles, ram_signer::{PublicPins, RamSignerKernel, KnownWallet}};
    use sha2::{Digest, Sha256};
    use std::{fs, path::PathBuf, os::unix::fs::PermissionsExt, sync::OnceLock,
        sync::atomic::{AtomicU64,Ordering}, time::Duration};
    pub(crate) trait ProbeApi: Sized {
        fn run_configured_probe_for_test(&mut self,_:&ActorLaunchSpec,_:&mut Channel,_:&NativeBootstrap,_:NativeStage,_:Option<NativeIoFault>,_:Duration)->Result<(),NativeRefusal> {Err(NativeRefusal::NonAdmitted)}
        fn configured_actor_probe_entry_for_test()->Result<(),NativeRefusal> {Err(NativeRefusal::NonAdmitted)}
        fn probe_observations_for_test(&self)->(Vec<u8>,Vec<Vec<u8>>,Vec<u8>,Option<(u32,i32)>,bool) {(vec![],vec![],vec![],None,false)}
        fn probe_wrong_ack_for_test(&mut self) {}
        fn probe_partial_ack_for_test(&mut self) {}
    }
    impl ProbeApi for NativeMain {}
    struct MissingPending;
    impl MissingPending {fn request_id(&self)->u64 {0} fn bootstrap(&self)->NativeBootstrap {bootstrap()}}
    trait ChannelApi: Sized {
        fn new_probe_channel_for_test(_:PublicPins)->Result<Channel,NativeRefusal> {Err(NativeRefusal::NonAdmitted)}
        fn new_probe_channel_at_max_for_test(_:PublicPins)->Result<Channel,NativeRefusal> {Err(NativeRefusal::NonAdmitted)}
        fn begin_configured_probe_for_test(&mut self,_:&NativeBootstrap)->Result<MissingPending,NativeRefusal> {Err(NativeRefusal::NonAdmitted)}
    }
    impl ChannelApi for Channel {}
    fn pins()->PublicPins {PublicPins{candidate:[0x22;32],elf:[0x33;32],genesis:[0;32],program:[0;32],instance:[0x11;32],admin:[6;32],buyer:[7;32]}}
    fn channel()->Channel {Channel::new_probe_channel_for_test(pins()).expect("NonAdmitted: configured test Channel constructor missing")}
    fn bootstrap()->NativeBootstrap {NativeBootstrap{fields:["fp005-native-actor-bootstrap/v2".into(),"11".repeat(32),"44".repeat(32),"22".repeat(32),"33".repeat(32),"55".repeat(32),"11111111111111111111111111111111".into(),"11111111111111111111111111111111".into(),"11111111111111111111111111111111".into(),"http://127.0.0.1:4173".into(),"7".into(),"sql-distinct".into(),"0".into(),"YQ==".into(),"100000".into(),"precommit".into(),"37".into()]}}
    static SOURCE:OnceLock<PathBuf>=OnceLock::new();
    static SEQ:AtomicU64=AtomicU64::new(0);
    struct Scratch {root:PathBuf,launch:ActorLaunchSpec}
    impl Scratch {
        fn new()->Self {
            let d=PathBuf::from(std::env::var_os("FP005_NATIVE_FIXTURE_BIN").expect("owned public fixture path")).parent().unwrap().to_path_buf();
            let root=d.join(format!("probe-{}-{}",std::process::id(),SEQ.fetch_add(1,Ordering::Relaxed)));
            fs::create_dir(&root).unwrap();fs::set_permissions(&root,fs::Permissions::from_mode(0o700)).unwrap();
            for p in [root.join(".local"),root.join(".local/fp005")] {fs::create_dir(&p).unwrap();fs::set_permissions(&p,fs::Permissions::from_mode(0o700)).unwrap();}
            let source=SOURCE.get_or_init(||fs::canonicalize(std::env::current_exe().unwrap()).unwrap());
            let binary=root.join("actor");fs::copy(source,&binary).unwrap();fs::set_permissions(&binary,fs::Permissions::from_mode(0o700)).unwrap();
            let launch=ActorLaunchSpec{binary_sha256:Sha256::digest(fs::read(&binary).unwrap()).into(),binary,cwd:root.clone(),owned_root:root.clone(),db_relative:PathBuf::from(ACTOR_DB_RELATIVE),role:ActorRole::ProtectedCommit,panic:ActorPanic::Unwind};Self{root,launch}
        }
        fn no_store(&self) {assert!(!self.root.join(ACTOR_DB_RELATIVE).exists(),"pre-store probe must never create normal.db");}
    }
    // The actor copy stays per Scratch (launch requires nlink==1/0700 inside the owned root, and
    // some controls rewrite it), so Drop must retire the whole root: ~55 MB per Scratch otherwise.
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
    fn run(s:&Scratch,c:&mut Channel,stop:NativeStage,fault:Option<NativeIoFault>)->(NativeMain,Result<(),NativeRefusal>) {
        let mut native=NativeMain::source_port();let result=native.run_configured_probe_for_test(&s.launch,c,&bootstrap(),stop,fault,Duration::from_secs(2));s.no_store();(native,result)
    }
    fn retired(n:&mut NativeMain) {let o=n.observe();assert!(o.terminal&&o.waited);assert_eq!(o.group_absent,Some(true));assert!(!o.ready);assert_eq!(n.owned_binding(),None);}
    // BEGIN FP005 C6BNS2A1 STORE HANDOFF CONTROLS.
    mod store_handoff_controls {
    use super::*;
    // BEGIN FP005 SOURCE PRIOR DIAGNOSTIC.
    #[test]
    fn source_prior_diagnostic() {
        use solana_signer::Signer;
        let s=Scratch::new(); let roles=BootstrapRoles::new();
        let p=PublicPins{genesis:[9;32],program:market_client::ID.to_bytes(),
            admin:roles.admin.pubkey().to_bytes(),buyer:roles.buyer.pubkey().to_bytes(),..pins()};
        let mut b=bootstrap();
        b.fields[6]=PublicHash::new_from_array(p.genesis).to_string();
        b.fields[7]=PublicAddress::new_from_array(p.program).to_string();
        b.fields[8]=PublicAddress::new_from_array(p.admin).to_string();
        b.fields[14]="1000000".into();
        let mut c=Channel::new_probe_channel_for_test(p).unwrap();
        let mut n = NativeMain::source_port();
        let started = std::time::Instant::now();
        let result = n.run_configured_probe_for_test(&s.launch, &mut c, &b, NativeStage::Closed, None, Duration::from_secs(2));
        let elapsed_us = started.elapsed().as_micros();
        let observation = n.observe();
        let (parent_stage, durations_us, stdout_eof, stderr_eof) = n.probe_diagnostics_for_test();
        let (wire, events, diagnostics, binding, held_before_ack) = n.probe_observations_for_test();
        eprintln!("FP005_C6BN_DIAGNOSTIC RESULT={result:?} PARENT_STAGE={parent_stage:?} ELAPSED_US={elapsed_us} WIRE_BYTES={} EVENT_N={} STDOUT_BYTES={} HELD_BEFORE_ACK={held_before_ack} TERMINAL={} WAITED={} GROUP_ABSENT={:?} STDOUT_EOF={stdout_eof} STDERR_EOF={stderr_eof}", wire.len(), events.len(), diagnostics.len(), observation.terminal, observation.waited, observation.group_absent);
        for (stage, duration) in ["CHECK1", "CHECK2", "SPAWN", "BOOTSTRAP_WRITTEN", "WAIT_READY"].into_iter().zip(durations_us) {
            eprintln!("FP005_C6BN_PARENT_STAGE {stage} ELAPSED_US={duration:?}");
        }
        for stage in ["ENTER", "ENV_OK", "DIGEST_OK", "IMAGE_OK", "BOOTSTRAP_OK", "ENTRY_OK", "UNWIND_OK"] {
            let marker = format!("FP005_C6BN_STAGE {stage}\n");
            if diagnostics.windows(marker.len()).any(|w| w == marker.as_bytes()) {
                eprintln!("FP005_C6BN_CHILD_STAGE {stage}");
            }
            for refusal in ["NonAdmitted", "Fields", "Policy", "Attempt", "Stage", "Launch", "Bounds", "Poisoned", "Custody"] {
                let marker = format!("FP005_C6BN_REFUSAL {stage} {refusal}\n");
                if diagnostics.windows(marker.len()).any(|w| w == marker.as_bytes()) {
                    eprintln!("FP005_C6BN_CHILD_REFUSAL {stage} {refusal}");
                }
            }
        }
        if diagnostics.split(|byte| *byte==b'\n').any(|line| line==b"FP005_C6BN_UNWIND_CAUGHT") {
            eprintln!("FP005_C6BN_UNWIND_CAUGHT");
        }
        // Only recognized public counts and booleans leave the diagnostic lane.
        let mut env_class = None;
        for line in diagnostics.split(|byte| *byte == b'\n') {
            let Some(line) = std::str::from_utf8(line).ok() else { continue };
            let Some(fields) = line.strip_prefix("FP005_C6BN_ENV_CLASS ") else { continue };
            let fields: Vec<_> = fields.split(' ').collect();
            if fields.len() != 8 { continue; }
            let number = |index: usize, key: &str| -> Option<u32> {
                let raw = fields[index].strip_prefix(key)?;
                let value: u32 = raw.parse().ok()?;
                (raw == value.to_string()).then_some(value)
            };
            let boolean = |index: usize, key: &str| -> Option<bool> {
                match fields[index].strip_prefix(key)? {
                    "true" => Some(true), "false" => Some(false), _ => None,
                }
            };
            let recognized = (|| Some((number(0, "TOTAL=")?, number(1, "ROLE_COUNT=")?, boolean(2, "ROLE_MATCH=")?, number(3, "ENCODING_COUNT=")?, boolean(4, "FALLBACK=")?, boolean(5, "NUMERIC=")?, boolean(6, "UID_MATCH=")?, number(7, "OTHER=")?)))();
            if let Some(value) = recognized {
                assert!(env_class.is_none(), "a single recognized public env classification is required");
                env_class = Some(value);
            }
        }
        match env_class {
            Some((total, role_count, role_match, encoding_count, fallback, numeric, uid_match, other)) => eprintln!("FP005_C6BN_ENV_CLASS TOTAL={total} ROLE_COUNT={role_count} ROLE_MATCH={role_match} ENCODING_COUNT={encoding_count} FALLBACK={fallback} NUMERIC={numeric} UID_MATCH={uid_match} OTHER={other}"),
            None => eprintln!("FP005_C6BN_ENV_CLASS UNKNOWN"),
        }
        eprintln!("FP005_C6BN_PRIOR_CUSTODY {:?}", n.custody_diagnostic_for_test());
        let result_class=match result {Ok(())=>"OK",Err(NativeRefusal::Poisoned)=>"ERR_POISONED",Err(_)=>"UNEXPECTED_REFUSAL"};
        eprintln!("FP005_C6BN_PRIOR_RESULT CLASS={result_class} SEMANTIC_PRESTORE_GREEN={}", result==Ok(()));
        assert!(matches!(result,Ok(())|Err(NativeRefusal::Poisoned)),"unexpected operation result remains BLOCKED");
        let (pid, group) = binding.expect("diagnostic requires the actual held Child");
        assert_eq!(pid as i32, group);
        retired(&mut n);
        assert!(stdout_eof && stderr_eof, "actual pipe EOF is required");
        s.no_store();
        assert!(n.native_closure_for_test(),"known closure requires no Unknown and both native EOFs");
        assert!(wire.len()<=65536 && diagnostics.len()<=65536 && events.len()<=2,"bounded observational output");
        eprintln!("FP005_C6BN_PRIOR_DIAGNOSTIC N=1 CONTRACT=CUSTODY_ONLY SEMANTIC_RESULT={result_class} STORE_N=0");
    }
    // END FP005 SOURCE PRIOR DIAGNOSTIC.
    #[test]
    fn store_budget_preserves_entry_and_expiry() {
        let now=std::time::Instant::now();
        let entered=now.checked_sub(std::time::Duration::from_secs(1)).unwrap();
        let allowance=std::time::Duration::from_secs(30);
        let expected=entered.checked_add(std::time::Duration::from_secs(15)).unwrap();
        let actual=NativeMain::store_entry_deadline_for_test(entered,allowance).unwrap();
        assert_eq!(actual,expected,"SOURCE_STORE_DEADLINE_REQUIRED: deadline must preserve entry");
        let expired_entry=now.checked_sub(std::time::Duration::from_secs(20)).unwrap();
        assert!(NativeMain::store_entry_deadline_for_test(expired_entry,allowance).is_err(),
            "SOURCE_STORE_DEADLINE_REQUIRED: expiry must refuse before pending/spawn");
        assert!(NativeMain::require_store_deadline_for_test(entered).is_err(),
            "SOURCE_STORE_DEADLINE_REQUIRED: absolute expired deadline must refuse");
    }

// INSERT only within existing c6bn_probe_controls module; reuse its Scratch,
// pins/bootstrap helpers and existing NativeMain/OwnedChild imports. SOURCE only.
mod s2a1_public_fixture {
// SOURCE PROPOSAL ONLY: not compiled; intended inside fp005_demo.rs additive test module.
// Synthetic public account bytes; actual Bank / executable ELF acceptance n=0.
// This helper borrows the configured owner's Store. It never opens/manages a DB.
// Initial root-fixture admin authentication only. Actor auth MUST use the future
// actual-held-Child HRTB issuer and canonical validator; do not call this for actors.
use anchor_lang::{prelude::Pubkey, AccountSerialize, solana_program::{bpf_loader_upgradeable, clock::Clock}};
use flashpoint_keeper::{
    auth::{ServerAuthPolicy, VerifyProof},
    indexer::run::abi_digest,
    public_replay::{Catalog, Manifest},
    reconcile::{DevnetProfile, DevnetProfileBindings, prove_demo_context},
    rpc::{AccountSnapshot, RpcAccount},
    store::{Store, DemoStartRequest, DemoRunOutcome, DemoRunSnapshot, digest_bytes},
};
use solana_signer::Signer;
use market_client::state;
use crate::fp005_fixture::{BootstrapRoles, ram_signer::{PublicPins, KnownWallet, RamSignerKernel}};

// These paths are relative to the future tests/fp005_demo.rs location, not this proposal.
const CATALOG_BYTES: &[u8] = include_bytes!("../../../research/fp005/catalog.json");
const MANIFEST_BYTES: &[u8] = include_bytes!("../../../research/fp005/reconstructions/england-argentina-2026.json");
const FIXTURE_GENESIS: [u8;32] = [9;32]; // existing public keeper synthetic binding
const FIXTURE_NOW: u64 = 1000;

// Root chooses these identities before any actor frame. No new wire schema.
// Exact existing typed start payload is DemoStartRequest, not an invented RunSpec DTO.
pub(super) fn prepare_cursor_zero(
    store: &mut Store,
    roles: &BootstrapRoles,
    pins: PublicPins,
    run_id: u64,
    start_request_id: &str,
) -> (ServerAuthPolicy, Manifest, DevnetProfile, DemoStartRequest, DemoRunOutcome, DemoRunSnapshot) {
    prepare_cursor_zero_with_roles(store,roles,pins,run_id,start_request_id,roles.expected(Pubkey::new_from_array([5;32])))
}
pub(super) fn prepare_advance_cursor_zero(store:&mut Store,roles:&BootstrapRoles,pins:PublicPins,start_request_id:&str)
 -> (ServerAuthPolicy, Manifest, DevnetProfile, DemoStartRequest, DemoRunOutcome, DemoRunSnapshot) {
    let admin=pins.admin;
    let selected=flashpoint_keeper::reconcile::ExpectedRoles{admin,creator:admin,resolver:admin,pauser:admin,
        usdc_mint:[5;32],rent_refund_to:[7;32]};
    prepare_cursor_zero_with_roles(store,roles,pins,7,start_request_id,selected)
}
pub(super) fn prepare_cursor_zero_with_roles(
    store: &mut Store,
    roles: &BootstrapRoles,
    pins: PublicPins,
    run_id: u64,
    start_request_id: &str,
    selected_roles:flashpoint_keeper::reconcile::ExpectedRoles,
) -> (ServerAuthPolicy, Manifest, DevnetProfile, DemoStartRequest, DemoRunOutcome, DemoRunSnapshot) {
    assert_eq!(pins.genesis, FIXTURE_GENESIS);
    assert_eq!(pins.program, market_client::ID.to_bytes());
    assert_eq!(pins.admin, roles.admin.pubkey().to_bytes());
    assert_eq!(pins.buyer, roles.buyer.pubkey().to_bytes());
    store.bind_chain(pins.genesis, pins.program).unwrap();
    let policy = ServerAuthPolicy::from_store("http://127.0.0.1:4173", store).unwrap();
    let catalog = Catalog::from_bytes(CATALOG_BYTES).unwrap();
    let manifest = Manifest::from_bytes(MANIFEST_BYTES, catalog.item("england-argentina-2026").unwrap()).unwrap();
    let (profile,snapshot)=crate::fp005_fixture::configured_public_observation::rows(
        pins.genesis,selected_roles,
        Clock {slot:100,epoch_start_timestamp:0,epoch:0,leader_schedule_epoch:0,unix_timestamp:FIXTURE_NOW as i64});
    let context=prove_demo_context(&profile,pins.genesis,abi_digest(),10,11,&snapshot).unwrap();
    let challenge = store.auth_challenge(&policy,roles.admin.pubkey(),FIXTURE_NOW).unwrap();
    let mut kernel = RamSignerKernel::new(&roles.admin,&roles.buyer,pins);
    let mut expected = kernel.expect_auth(KnownWallet::Admin,challenge.as_bytes());
    let signature:[u8;64] = kernel.sign_auth(&mut expected,&pins,pins.admin,challenge.as_bytes()).unwrap().as_ref().try_into().unwrap();
    let challenge_id:String = challenge.nonce().iter().map(|b| format!("{b:02x}")).collect();
    let grant = store.auth_verify(&policy,&VerifyProof {challenge_id:&challenge_id,account:roles.admin.pubkey(),signed_message:challenge.as_bytes(),signature:&signature,signature_type:"ed25519"},FIXTURE_NOW).unwrap();
    let principal = store.authenticate_wallet(&policy,grant.token(),FIXTURE_NOW).unwrap();
    let request = DemoStartRequest {match_id:manifest.match_id.clone(),source_digest:manifest.archive_digest,run_id,request_id:start_request_id.to_owned(),expected_cursor:0,consent_version:1};
    let outcome = store.start_demo_run(&policy,&principal,&profile,&context,&manifest,&request,||Ok(FIXTURE_NOW)).unwrap();
    assert_eq!(outcome.cursor,0);
    let capture = store.capture_demo_run(run_id,&manifest,&profile).unwrap();
    (policy,manifest,profile,request,outcome,capture)
}

}
fn s2a1_initial()->(Scratch,NativeMain,crate::fp005_fixture::root_setup::ConfiguredSourceStore,
    BootstrapRoles,PublicPins,NativeBootstrap,flashpoint_keeper::public_replay::Manifest,
    flashpoint_keeper::reconcile::DevnetProfile,flashpoint_keeper::store::DemoRunSnapshot) {
    use solana_signer::Signer;
    let s=Scratch::new(); let roles=BootstrapRoles::new();
    let p=PublicPins{genesis:[9;32],program:market_client::ID.to_bytes(),
        admin:roles.admin.pubkey().to_bytes(),buyer:roles.buyer.pubkey().to_bytes(),..pins()};
    let mut b=bootstrap();
    b.fields[6]=PublicHash::new_from_array(p.genesis).to_string();
    b.fields[7]=PublicAddress::new_from_array(p.program).to_string();
    b.fields[8]=PublicAddress::new_from_array(p.admin).to_string();
    b.fields[14]="1000000".into();
    let mut c=Channel::new_probe_channel_for_test(p).unwrap();
    let mut prior=NativeMain::source_port();
    assert_eq!(prior.run_configured_probe_for_test(&s.launch,&mut c,&b,NativeStage::Closed,None,Duration::from_secs(2)),Ok(()));
    retired(&mut prior); s.no_store();
    let mut writer=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&prior).expect("SOURCE_CONFIGURED_STORE_REQUIRED: actual retired prior must open configured Store");
    let (_,manifest,profile,_,_,before)=s2a1_public_fixture::prepare_cursor_zero(
        writer.store_mut().unwrap(),&roles,p,7,"initial-start");
    (s,prior,writer,roles,p,b,manifest,profile,before)
}
#[test]
fn configured_store_handoff_roundtrip_capture_unchanged() {
    let (s,prior,writer,_roles,p,b,manifest,profile,before)=s2a1_initial();
    let token=writer.retire(prior).unwrap();
    let mut successor=NativeMain::configured_successor(token,&s.launch).unwrap();
    let mut c=Channel::new_probe_channel_for_test(p).unwrap();
    assert_eq!(successor.run_configured_store_capture_for_test(&s.launch,&mut c,&b,Duration::from_secs(15)),Ok(()));
    retired(&mut successor);
    let (_,events,_,binding,held)=successor.probe_observations_for_test();
    assert!(binding.unwrap().0>0); assert!(held); assert_eq!(events.len(),2);
    let mut reopened=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&successor).unwrap();
    assert_eq!(reopened.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap(),before);
    assert_eq!(c.next_id(),2); assert!(!c.poisoned());
}
#[test]
fn configured_store_handoff_requires_actual_prior_retirement() {
    let empty=NativeMain::source_port();
    assert!(crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&empty).is_err());
    let s=Scratch::new(); let mut c=channel(); let mut cut=NativeMain::source_port();
    assert_eq!(cut.run_configured_probe_for_test(&s.launch,&mut c,&bootstrap(),NativeStage::BootstrapReady,None,Duration::from_secs(2)),Err(NativeRefusal::Poisoned));
    // Even actual known process closure of refused operation does not mint Store capability.
    assert!(crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&cut).is_err());
    s.no_store(); assert!(c.poisoned());
}
#[test]
fn configured_store_handoff_actual_writer_drop_before_actor_open() {
    let (s,prior,writer,_roles,p,b,manifest,profile,before)=s2a1_initial();
    assert!(flashpoint_keeper::store::Store::open(s.root.join(ACTOR_DB_RELATIVE)).is_err());
    let token=writer.retire(prior).unwrap();
    // Actual lease was released by retirement, not a bool/synthetic observation.
    let lock_probe=flashpoint_keeper::store::Store::open(s.root.join(ACTOR_DB_RELATIVE)).unwrap();
    drop(lock_probe);
    let mut successor=NativeMain::configured_successor(token,&s.launch).unwrap();
    let mut c=Channel::new_probe_channel_for_test(p).unwrap();
    assert_eq!(successor.run_configured_store_capture_for_test(&s.launch,&mut c,&b,Duration::from_secs(15)),Ok(()));
    retired(&mut successor);
    let mut reopened=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&successor).unwrap();
    assert_eq!(reopened.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap(),before);
}
#[test]
fn configured_store_handoff_alias_and_wrong_successor_refused() {
    use std::os::unix::fs::symlink;
    // Valid independent ScratchB: same pinned native source, valid mode/owner,
    // fixed DB relative path. A malformed path cannot cover this bypass.
    let (a,prior,writer,_roles,_p,_b,_m,_profile,_before)=s2a1_initial();
    let b=Scratch::new(); b.no_store();
    let token=writer.retire(prior).unwrap();
    assert!(NativeMain::configured_successor(token,&b.launch).is_err(),
        "SOURCE_STORE_PATH_BINDING_REQUIRED: constructor must refuse genuine valid B");
    b.no_store();
    // New actual A/token because constructor refusal consumes the first token.
    let (a,prior,writer,_roles,p,wire_bootstrap,_m,_profile,_before)=s2a1_initial();
    let b=Scratch::new(); b.no_store();
    let token=writer.retire(prior).unwrap();
    let mut successor=NativeMain::configured_successor(token,&a.launch).unwrap();
    let mut c=Channel::new_probe_channel_for_test(p).unwrap();
    assert_eq!(successor.run_configured_store_capture_for_test(&b.launch,&mut c,&wire_bootstrap,Duration::from_secs(15)),
        Err(NativeRefusal::Launch),"SOURCE_STORE_PATH_BINDING_REQUIRED: run must not retarget constructor-bound A to valid B");
    assert_eq!(successor.owned_binding(),None); assert_eq!(c.next_id(),1);
    assert!(!c.has_expectation()); assert!(!c.poisoned());
    assert_eq!(successor.probe_observations_for_test().3,None);
    b.no_store();
    // Refusal before attempting must leave A's one bound launch usable;
    // the successful actual A launch additionally proves no attempted reset.
    assert_eq!(successor.run_configured_store_capture_for_test(&a.launch,&mut c,&wire_bootstrap,Duration::from_secs(15)),Ok(()));
    retired(&mut successor); assert_eq!(c.next_id(),2); b.no_store();
    // Malformed lexical alias remains a separate coverage row.
    let (a,prior,writer,_roles,_p,_b,_m,_profile,_before)=s2a1_initial();
    let token=writer.retire(prior).unwrap();
    let mut alias=a.launch.clone(); alias.db_relative=".local/fp005/../fp005/normal.db".into();
    assert!(NativeMain::configured_successor(token,&alias).is_err());
    // Fixed-parent symlink refusal remains the native existing path owner's job.
    let a=Scratch::new(); let mut c=channel(); let mut prior=NativeMain::source_port();
    assert_eq!(prior.run_configured_probe_for_test(&a.launch,&mut c,&bootstrap(),NativeStage::Closed,None,Duration::from_secs(2)),Ok(()));
    retired(&mut prior);
    fs::rename(a.root.join(".local/fp005"),a.root.join(".local/real-fp005")).unwrap();
    symlink(a.root.join(".local/real-fp005"),a.root.join(".local/fp005")).unwrap();
    assert!(crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&prior).is_err());
    assert!(!a.root.join(ACTOR_DB_RELATIVE).exists());
}
#[test]
#[ignore]
fn native_store_capture_entry() {
    if std::env::var_os("FP005_NATIVE_ACTOR_ROLE").is_some() {
        assert!(NativeMain::configured_actor_store_capture_entry_for_test().is_ok(),"configured Store open/drop refused");
    } else {
        assert_eq!(actor_entry_source_port(),Err(NativeRefusal::NonAdmitted));
    }
}

#[test]
#[ignore]
fn native_store_auth_entry() {
    if std::env::var_os("FP005_NATIVE_ACTOR_ROLE").is_some() {
        assert!(NativeMain::configured_actor_store_auth_entry_for_test().is_ok(),"configured Store auth refused");
    } else {
        assert_eq!(actor_entry_source_port(),Err(NativeRefusal::NonAdmitted));
    }
}

#[test]
#[ignore]
fn native_store_advance_entry() {
    if std::env::var_os("FP005_NATIVE_ACTOR_ROLE").is_some() {
        assert!(NativeMain::configured_actor_store_advance_entry_for_test().is_ok(),"configured Store advance refused");
    } else {
        assert_eq!(actor_entry_source_port(),Err(NativeRefusal::NonAdmitted));
    }
}

#[test]
#[ignore]
fn native_store_advance_next_entry() {
    if std::env::var_os("FP005_NATIVE_ACTOR_ROLE").is_some() {
        assert!(NativeMain::configured_actor_store_advance_next_entry_for_test().is_ok(),"configured Store advance refused");
    } else {
        assert_eq!(actor_entry_source_port(),Err(NativeRefusal::NonAdmitted));
    }
}

// BEGIN FP005 S2B COMPLETE R3.
fn s2b_initial()->(Scratch,NativeMain,crate::fp005_fixture::root_setup::ConfiguredSourceStore,
    BootstrapRoles,PublicPins,NativeBootstrap,flashpoint_keeper::public_replay::Manifest,
    flashpoint_keeper::reconcile::DevnetProfile,flashpoint_keeper::store::DemoRunSnapshot) {
    use solana_signer::Signer;
    let s=Scratch::new(); let roles=BootstrapRoles::new();
    let p=PublicPins{genesis:[9;32],program:market_client::ID.to_bytes(),
        admin:roles.admin.pubkey().to_bytes(),buyer:roles.buyer.pubkey().to_bytes(),..pins()};
    let mut b=bootstrap();
    b.fields[6]=PublicHash::new_from_array(p.genesis).to_string();
    b.fields[7]=PublicAddress::new_from_array(p.program).to_string();
    b.fields[8]=PublicAddress::new_from_array(p.admin).to_string();
    b.fields[14]="1000000".into();
    let mut c=Channel::new_probe_channel_for_test(p).unwrap();
    let mut prior=NativeMain::source_port();
    assert_eq!(prior.run_configured_probe_for_test(&s.launch,&mut c,&b,NativeStage::Closed,None,Duration::from_secs(2)),Ok(()));
    retired(&mut prior); s.no_store();
    let mut writer=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&prior).expect("SOURCE_CONFIGURED_STORE_REQUIRED: actual retired prior must open configured Store");
    let (_,manifest,profile,_,_,before)=s2a1_public_fixture::prepare_advance_cursor_zero(
        writer.store_mut().unwrap(),&roles,p,"initial-start");
    (s,prior,writer,roles,p,b,manifest,profile,before)
}
fn s2b_original(p:PublicPins,b:&mut NativeBootstrap,next:bool)->ConfiguredOriginal {
    use base64::{engine::general_purpose::STANDARD,Engine};
    let request=flashpoint_keeper::store::DemoAdvanceRequest{run_id:7,
        request_id:if next {"advance-next-8"} else {"advance-original-7"}.into(),
        expected_cursor:if next {7} else {0},through_seq:if next {8} else {7},consent_version:1};
    let policy=wallet_auth::Policy::new("http://127.0.0.1:4173",p.genesis,p.program).unwrap();
    b.fields[9]=policy.origin().into();b.fields[10]=request.run_id.to_string();
    b.fields[11]=request.request_id.clone();b.fields[12]=request.expected_cursor.to_string();
    b.fields[13]=STANDARD.encode(serde_json::to_vec(&request).unwrap());b.fields[14]="1000000".into();
    ConfiguredOriginal::select(p,b.fields[2].clone(),request,policy,1_000_000).unwrap()
}
fn s2b_freeze_expected(before:&flashpoint_keeper::store::DemoRunSnapshot,
    manifest:&flashpoint_keeper::public_replay::Manifest,profile:&flashpoint_keeper::reconcile::DevnetProfile)
    ->crate::fp005_fixture::s2b_expected_oracle::Frozen {
    crate::fp005_fixture::s2b_expected_oracle::freeze(before,manifest,profile)
}
fn s2b_step(s:&Scratch,prior:NativeMain,writer:crate::fp005_fixture::root_setup::ConfiguredSourceStore,
    roles:&BootstrapRoles,p:PublicPins,b:&mut NativeBootstrap,next:bool,stop:NativeStage)->NativeMain {
    s2b_step_fault(s,prior,writer,roles,p,b,next,stop,None)
}
fn s2b_step_fault(s:&Scratch,prior:NativeMain,writer:crate::fp005_fixture::root_setup::ConfiguredSourceStore,
    roles:&BootstrapRoles,p:PublicPins,b:&mut NativeBootstrap,next:bool,stop:NativeStage,
    fault:Option<crate::fp005_fixture::root_setup::ConfiguredAdvanceIoFault>)->NativeMain {
    let mut owner=NativeMain::configured_successor(writer.retire(prior).unwrap(),&s.launch).unwrap();
    if let Some(fault)=fault {owner.set_configured_advance_io_fault_for_test(fault).unwrap();}
    let original=s2b_original(p,b,next);
    let mut channel=Channel::new_probe_channel_for_test(p).unwrap();
    let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
    let result=if next {owner.run_configured_store_advance_next_for_test(&s.launch,&mut channel,b,original,&mut signer,stop,Duration::from_secs(15))}
        else {owner.run_configured_store_advance_for_test(&s.launch,&mut channel,b,original,&mut signer,stop,Duration::from_secs(15))};
    let successful=stop==NativeStage::Closed && fault.is_none();
    assert_eq!(result,if successful {Ok(())} else {Err(NativeRefusal::Poisoned)});
    let stage=if let Some(fault)=fault {match fault {
        crate::fp005_fixture::root_setup::ConfiguredAdvanceIoFault::PrecommitAckClosed=>"precommit",_=>"aftercommit",
    }} else {match stop {NativeStage::Precommit=>"precommit",NativeStage::Aftercommit=>"aftercommit",_=>"closed"}};
    owner.assert_configured_advance_stage_for_test(stage);
    if fault==Some(crate::fp005_fixture::root_setup::ConfiguredAdvanceIoFault::AftercommitAckClosedUnknown) {
        let observed=owner.observe();
        assert!(observed.terminal && observed.waited && !observed.ready);
        assert_eq!(observed.group_absent,None,"STICKY_UNKNOWN_MUST_NOT_BECOME_KNOWN_CLOSURE");
        assert_eq!(owner.owned_binding(),None);
        let (_,_,stdout_eof,stderr_eof)=owner.probe_diagnostics_for_test();
        assert!(stdout_eof && stderr_eof);
        assert!(owner.configured_advance_precleanup_wait_eof_for_test(),"ACTUAL_PRE_CLEANUP_WAIT_AND_BOTH_NATIVE_EOF_REQUIRED");
        assert!(!owner.native_closure_for_test());
    } else {
        retired(&mut owner);
    }
    assert_eq!(signer.signing_calls(),1);assert_eq!(channel.next_id(),2);
    assert_eq!(channel.poisoned(),!successful);
    owner
}

// 1. Independent expectations are frozen before the first measured Child.
#[test]
fn configured_advance_zero_to_seven_full_independent_expected() {
    let (s,prior,writer,roles,p,mut b,manifest,profile,before)=s2b_initial();
    let frozen=s2b_freeze_expected(&before,&manifest,&profile);
    let owner=s2b_step(&s,prior,writer,&roles,p,&mut b,false,NativeStage::Closed);
    let mut readback=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&owner).unwrap();
    let actual=readback.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap();
    frozen.seven.assert_expected_snapshot(&actual);
    assert_eq!(actual.run(),frozen.seven.outcome());
    assert_eq!(actual.intents().len(),2);assert_eq!(actual.planning_inputs().len(),2);
}

// 2. The actual SAME Child reaches auth-clock2 while the SQL tx is open.
#[test]
fn configured_advance_clock2_cut_cursor_zero_full_rollback() {
    let (s,prior,writer,roles,p,mut b,manifest,profile,before)=s2b_initial();
    let _frozen=s2b_freeze_expected(&before,&manifest,&profile);
    let cut=s2b_step(&s,prior,writer,&roles,p,&mut b,false,NativeStage::Precommit);
    assert!(cut.native_closure_for_test());
    let mut recovered=crate::fp005_fixture::root_setup::ConfiguredSourceStore::recover_advance_cut(&cut).unwrap();
    let actual=recovered.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap();
    assert_eq!(actual,before,"CLOCK2_COMPLETE_CURSOR_ZERO_ROLLBACK_REQUIRED");
    assert!(actual.runtime_overlay().is_none() && actual.planning_inputs().is_empty());
    let retry=s2b_step(&s,cut,recovered,&roles,p,&mut b,false,NativeStage::Closed);
    let mut readback=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&retry).unwrap();
    _frozen.seven.assert_expected_snapshot(&readback.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap());
}

// No networking. Only explicit synthetic finalized observations enter Sender.
struct S2bExpiryRpc;
impl flashpoint_keeper::sender::SenderRpc for S2bExpiryRpc {
    fn genesis_hash(&self)->Result<[u8;32],flashpoint_keeper::rpc::RpcError> {Ok([9;32])}
    fn block_height(&self,_:u64)->Result<u64,flashpoint_keeper::rpc::RpcError> {Ok(81)}
    fn slot(&self,_:u64)->Result<u64,flashpoint_keeper::rpc::RpcError> {Ok(101)}
    fn signature_statuses(&self,signatures:&[[u8;64]])->Result<flashpoint_keeper::rpc::SignatureSnapshot,flashpoint_keeper::rpc::RpcError> {
        assert_eq!(signatures.len(),1);Ok(flashpoint_keeper::rpc::SignatureSnapshot{context_slot:101,statuses:vec![None]})
    }
    fn send_transaction(&self,_:&[u8],_:u64)->Result<[u8;64],flashpoint_keeper::rpc::RpcError> {
        panic!("S2B_SYNTHETIC_EXPIRY_MUST_NEVER_SEND")
    }
}
fn s2b_seed_native_packets(writer:&mut crate::fp005_fixture::root_setup::ConfiguredSourceStore,
    roles:&BootstrapRoles,p:PublicPins,manifest:&flashpoint_keeper::public_replay::Manifest,
    profile:&flashpoint_keeper::reconcile::DevnetProfile)
    ->Vec<([u8;32],flashpoint_keeper::store::DemoLifecycleTracking)> {
    use anchor_lang::solana_program::clock::Clock;
    use flashpoint_keeper::{auth::{ServerAuthPolicy,VerifyProof},indexer::run::abi_digest,
        planner::PlannerPolicy,reconcile::{prove_demo_snapshot,demo_snapshot_keys,demo_market_roles,ReconcileRequest},
        sender::{Sender,AccountEvidence,SendOutcome},store::{DemoLifecyclePrepareRequest,TransportState,digest_bytes}};
    use crate::fp005_fixture::ram_signer::KnownWallet;
    use solana_signer::Signer;
    let store=writer.store_mut().unwrap();
    let before=store.capture_demo_run(7,manifest,profile).unwrap();
    assert_eq!(before.run().cursor,7);assert_eq!(before.intents().len(),2);
    let ids:Vec<_>=before.intents().iter().map(|i|i.id).collect();
    let policy=ServerAuthPolicy::from_store("http://127.0.0.1:4173",store).unwrap();
    let challenge=store.auth_challenge(&policy,roles.admin.pubkey(),1000).unwrap();
    let mut kernel=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
    let mut expected=kernel.expect_auth(KnownWallet::Admin,challenge.as_bytes());
    let signature:[u8;64]=kernel.sign_auth(&mut expected,&p,p.admin,challenge.as_bytes()).unwrap().as_ref().try_into().unwrap();
    let challenge_id:String=challenge.nonce().iter().map(|b|format!("{b:02x}")).collect();
    let grant=store.auth_verify(&policy,&VerifyProof {challenge_id:&challenge_id,account:roles.admin.pubkey(),
        signed_message:challenge.as_bytes(),signature:&signature,signature_type:"ed25519"},1000).unwrap();
    let principal=store.authenticate_wallet(&policy,grant.token(),1000).unwrap();
    let (_,mut rows)=crate::fp005_fixture::configured_public_observation::rows(p.genesis,profile.bindings().roles.clone(),
        Clock{slot:101,epoch_start_timestamp:0,epoch:0,leader_schedule_epoch:0,unix_timestamp:1003});
    let request=ReconcileRequest {genesis:p.genesis,source:7,fixture:1<<63,
        original_terms:before.run().desired.as_ref().unwrap().markets.iter().map(|m|m.original_terms.clone()).collect(),
        persisted_floor:101,observed_floor:101,roles:demo_market_roles(profile)};
    // Lifecycle refund is ADMIN; the profile's distinct treasury remains [7;32].
    assert_eq!(request.roles.rent_refund_to,p.admin);assert_eq!(profile.bindings().roles.rent_refund_to,[7;32]);
    rows.accounts.resize(demo_snapshot_keys(profile,&request).unwrap().len(),None);
    let bank=prove_demo_snapshot(profile,p.genesis,abi_digest(),10,101,&request,&rows).unwrap();
    let prepare_request=DemoLifecyclePrepareRequest{consent_version:1,expected_cursor:7,compute_unit_price_micro_lamports:17};
    let latest=flashpoint_keeper::rpc::LatestBlockhash{context_slot:101,blockhash:[21;32],last_valid_block_height:80};
    let planner=PlannerPolicy{admission_window_slots:50};
    // Both preparations are admitted before either transport state changes.
    let preparations:Vec<_>=ids.iter().map(|id|store.prepare_demo_lifecycle(&policy,&principal,profile,manifest,
        7,*id,&prepare_request,&bank,&latest,50,planner,||Ok(1000)).unwrap()).collect();
    let mut packets=Vec::new();
    for (id,preparation) in ids.iter().zip(&preparations) {
        let transaction=solana_transaction::Transaction::new(&[&roles.admin],preparation.message().unwrap(),
            PublicHash::new_from_array(preparation.blockhash()));
        let wire=bincode::serialize(&transaction).unwrap();
        assert_eq!(transaction.signatures.len(),1);
        let mut signature=[0u8;64];signature.copy_from_slice(transaction.signatures[0].as_ref());
        let expected_packet=flashpoint_keeper::store::SignedSubmission {bytes:wire.clone(),signature,
            blockhash:[21;32],last_valid_block_height:80,context_slot:101};
        assert_eq!(preparation.blockhash(),expected_packet.blockhash);
        assert!(store.persist_demo_lifecycle_signed(&policy,&principal,profile,manifest,7,*id,preparation.id(),
            &wire,&bank,planner,||Ok(1000)).unwrap());
        let intent=store.intent(*id).unwrap().unwrap();
        assert_eq!(intent.signed.as_ref(),Some(&expected_packet),"EXACT_NATIVE_TRANSACTION_PACKET_REQUIRED");
        assert_ne!(expected_packet.signature,[0;64]);
        packets.push(expected_packet);
    }
    let attempted=store.begin_demo_lifecycle_attempt(&policy,&principal,profile,manifest,7,ids[0],preparations[0].id(),
        &bank,79,planner,||Ok(1000)).unwrap();
    assert_eq!(attempted.packet(),&packets[0]);
    let message=preparations[1].message().unwrap();
    let mut accounts=|_:&mut flashpoint_keeper::store::Store,_:&flashpoint_keeper::store::Intent,_:u64|
        ->Result<AccountEvidence,flashpoint_keeper::sender::SenderError> {Ok(AccountEvidence::Pending)};
    assert_eq!(Sender::new(store,p.program).poll(ids[1],&message,&S2bExpiryRpc,&mut accounts).unwrap(),SendOutcome::ExpiredUnresolved);
    let seeded=store.capture_demo_run(7,manifest,profile).unwrap();
    assert_eq!(seeded.planning_inputs(),before.planning_inputs(),"PREPARATION_MUST_PRESERVE_ORIGINAL_PLANNING_BYTES");
    assert!(seeded.source_fault().is_none() && seeded.fault_marker().is_none());assert_eq!(seeded.context_floor(),101);
    assert!(seeded.runtime_overlay().is_some());
    let expiry=seeded.intent_column_names().iter().position(|s|s=="expired_without_attempt").unwrap();
    let packet_digest=seeded.intent_column_names().iter().position(|s|s=="packet_digest").unwrap();
    let raw_id=seeded.intent_column_names().iter().position(|s|s=="id").unwrap();
    // Independent test expectation for the frozen native outbox packet contract.
    let expected_digest=|packet:&flashpoint_keeper::store::SignedSubmission| -> [u8;32] {
        let mut hasher=Sha256::new();hasher.update(b"FP002:signed-packet:v1");
        hasher.update((packet.bytes.len() as u64).to_be_bytes());hasher.update(&packet.bytes);
        hasher.update(packet.signature);hasher.update(packet.blockhash);
        hasher.update(packet.last_valid_block_height.to_be_bytes());hasher.update(packet.context_slot.to_be_bytes());
        hasher.finalize().into()
    };
    for (index,id) in ids.iter().enumerate() {
        let i=seeded.intents().iter().position(|i|i.id==*id).unwrap();let intent=&seeded.intents()[i];
        assert_eq!(intent.signed.as_ref(),Some(&packets[index]));
        assert_eq!(intent.attempted,index==0);
        assert_eq!(intent.transport,if index==0 {TransportState::Unknown} else {TransportState::ExpiredUnresolved});
        assert_eq!(seeded.intent_rows()[i][expiry],rusqlite::types::Value::Integer(if index==0 {0}else{1}));
        assert_eq!(seeded.intent_rows()[i][raw_id],rusqlite::types::Value::Blob(id.to_vec()));
        let digest=expected_digest(&packets[index]);
        assert_ne!(digest,digest_bytes(&packets[index].bytes),"RAW_WIRE_HASH_IS_NOT_NATIVE_PACKET_DIGEST");
        for field in 0..4 {
            let mut changed=packets[index].clone();
            match field {0=>changed.signature[0]^=1,1=>changed.blockhash[0]^=1,
                2=>changed.last_valid_block_height+=1,3=>changed.context_slot+=1,_=>unreachable!()}
            assert_ne!(expected_digest(&changed),digest,"NATIVE_PACKET_DIGEST_BINDS_EVERY_METADATA_FIELD");
        }
        assert_eq!(seeded.intent_rows()[i][packet_digest],rusqlite::types::Value::Blob(digest.to_vec()));
    }
    ids.into_iter().map(|id|(id,store.demo_lifecycle_tracking(7,id).unwrap().unwrap())).collect()
}

// 3. Full populated capture plus the preparation namespace's separate tracking.
#[test]
fn configured_advance_populated_seven_to_eight_clock2_cut_preserves_full_s1() {
    let (s,prior,writer,roles,p,mut b,manifest,profile,before)=s2b_initial();
    let frozen=s2b_freeze_expected(&before,&manifest,&profile);
    let owner=s2b_step(&s,prior,writer,&roles,p,&mut b,false,NativeStage::Closed);
    let mut writer=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&owner).unwrap();
    frozen.seven.assert_expected_snapshot(&writer.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap());
    let tracking=s2b_seed_native_packets(&mut writer,&roles,p,&manifest,&profile);
    let populated=writer.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap();
    let cut=s2b_step(&s,owner,writer,&roles,p,&mut b,true,NativeStage::Precommit);
    assert!(cut.native_closure_for_test());
    let mut recovered=crate::fp005_fixture::root_setup::ConfiguredSourceStore::recover_advance_cut(&cut).unwrap();
    assert_eq!(recovered.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap(),populated,
        "POPULATED_CLOCK2_ALL_RAW_COLUMNS_AND_NAMESPACES_REQUIRED");
    for (id,expected) in tracking {
        assert_eq!(recovered.store_mut().unwrap().demo_lifecycle_tracking(7,id).unwrap().unwrap(),expected);
    }
}

// 4. Actual owned stdin EOF must surface as the exact typed clock2 auth error.
#[test]
fn configured_advance_actual_clock2_io_refusal_full_rollback() {
    use crate::fp005_fixture::root_setup::ConfiguredAdvanceIoFault;
    let (s,prior,writer,roles,p,mut b,manifest,profile,before)=s2b_initial();
    let _frozen=s2b_freeze_expected(&before,&manifest,&profile);
    let cut=s2b_step_fault(&s,prior,writer,&roles,p,&mut b,false,NativeStage::Closed,
        Some(ConfiguredAdvanceIoFault::PrecommitAckClosed));
    assert!(cut.configured_advance_precleanup_wait_eof_for_test(),"ACTUAL_PRE_CLEANUP_WAIT_AND_BOTH_NATIVE_EOF_REQUIRED");
    let diagnostics=cut.probe_observations_for_test().2;
    assert_eq!(diagnostics.split(|b|*b==b'\n').filter(|line|*line==b"FP005_C6BNS2B_TYPED_CLOCK2_IO ClockUnavailable 2 Eof").count(),1,
        "ACTUAL_TYPED_CLOCK2_EOF_REQUIRED");
    assert!(cut.native_closure_for_test());
    let mut recovered=crate::fp005_fixture::root_setup::ConfiguredSourceStore::recover_advance_cut(&cut).unwrap();
    assert_eq!(recovered.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap(),before);
}

// 5. Commit precedes matching aftercommit, then fresh auth returns Original7.
#[test]
fn configured_advance_aftercommit_cut_fresh_auth_original_retry_no_extra_effect() {
    let (s,prior,writer,roles,p,mut b,manifest,profile,before)=s2b_initial();
    let frozen=s2b_freeze_expected(&before,&manifest,&profile);
    let cut=s2b_step(&s,prior,writer,&roles,p,&mut b,false,NativeStage::Aftercommit);
    let mut recovered=crate::fp005_fixture::root_setup::ConfiguredSourceStore::recover_advance_cut(&cut).unwrap();
    let committed=recovered.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap();
    frozen.seven.assert_expected_snapshot(&committed);
    let retry=s2b_step(&s,cut,recovered,&roles,p,&mut b,false,NativeStage::Closed);
    let mut readback=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&retry).unwrap();
    assert_eq!(readback.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap(),committed);
}

// 6. A real aftercommit ACK writer failure preserves commit; Unknown is sticky.
#[test]
fn configured_advance_aftercommit_ack_write_failure_and_sticky_unknown() {
    use crate::fp005_fixture::root_setup::ConfiguredAdvanceIoFault;
    for unknown in [false,true] {
        let (s,prior,writer,roles,p,mut b,manifest,profile,before)=s2b_initial();
        let frozen=s2b_freeze_expected(&before,&manifest,&profile);
        let fault=if unknown {ConfiguredAdvanceIoFault::AftercommitAckClosedUnknown} else {ConfiguredAdvanceIoFault::AftercommitAckClosed};
        let cut=s2b_step_fault(&s,prior,writer,&roles,p,&mut b,false,NativeStage::Closed,Some(fault));
        assert!(cut.configured_advance_precleanup_wait_eof_for_test(),"ACTUAL_PRE_CLEANUP_WAIT_AND_BOTH_NATIVE_EOF_REQUIRED");
        assert!(crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&cut).is_err());
        if unknown {
            assert!(!cut.native_closure_for_test());
            assert!(crate::fp005_fixture::root_setup::ConfiguredSourceStore::recover_advance_cut(&cut).is_err());
            assert!(crate::fp005_fixture::root_setup::ConfiguredSourceStore::recover_auth_cut(&cut).is_err());
        } else {
            assert!(cut.native_closure_for_test());
            let mut recovered=crate::fp005_fixture::root_setup::ConfiguredSourceStore::recover_advance_cut(&cut).unwrap();
            frozen.seven.assert_expected_snapshot(&recovered.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap());
            let retry=s2b_step(&s,cut,recovered,&roles,p,&mut b,false,NativeStage::Closed);
            let mut readback=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&retry).unwrap();
            frozen.seven.assert_expected_snapshot(&readback.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap());
        }
    }
}

// 7. Nine coherent pre-ID refusals leave SAME Original usable; DB8 retains
// current state while the child separately checks exact historical outcome7.
#[test]
fn configured_advance_historical_original_after_later_advance_preserves_current_s1() {
    use base64::{engine::general_purpose::STANDARD,Engine};
    let (s,prior,writer,roles,p,mut b,manifest,profile,before)=s2b_initial();
    let frozen=s2b_freeze_expected(&before,&manifest,&profile);
    let cut=s2b_step(&s,prior,writer,&roles,p,&mut b,false,NativeStage::Aftercommit);
    let mut recovered=crate::fp005_fixture::root_setup::ConfiguredSourceStore::recover_advance_cut(&cut).unwrap();
    frozen.seven.assert_expected_snapshot(&recovered.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap());
    let mut retry=NativeMain::configured_successor(recovered.retire(cut).unwrap(),&s.launch).unwrap();
    for variation in 0..9 {
        let mut selected=p;let mut changed=b.clone();
        let mut request=flashpoint_keeper::store::DemoAdvanceRequest {run_id:7,request_id:"advance-original-7".into(),expected_cursor:0,through_seq:7,consent_version:1};
        let mut origin="http://127.0.0.1:4173";
        match variation {0=>request.run_id=8,1=>request.request_id="changed-original".into(),2=>request.expected_cursor=1,
            3=>request.through_seq=8,4=>request.consent_version=2,5=>origin="http://127.0.0.1:4174",
            6=>selected.genesis=[19;32],7=>selected.program=[20;32],8=>selected.admin=[21;32],_=>unreachable!()}
        let policy=wallet_auth::Policy::new(origin,selected.genesis,selected.program).unwrap();
        changed.fields[6]=PublicHash::new_from_array(selected.genesis).to_string();
        changed.fields[7]=PublicAddress::new_from_array(selected.program).to_string();changed.fields[8]=PublicAddress::new_from_array(selected.admin).to_string();
        changed.fields[9]=origin.into();changed.fields[10]=request.run_id.to_string();changed.fields[11]=request.request_id.clone();
        changed.fields[12]=request.expected_cursor.to_string();changed.fields[13]=STANDARD.encode(serde_json::to_vec(&request).unwrap());
        let original=ConfiguredOriginal::select(selected,changed.fields[2].clone(),request,policy,1_000_000).unwrap();
        original.check_bootstrap(&changed).unwrap();
        let mut channel=Channel::new_probe_channel_for_test(selected).unwrap();let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,selected);
        assert_eq!(retry.run_configured_store_advance_for_test(&s.launch,&mut channel,&changed,original,&mut signer,NativeStage::Closed,Duration::from_secs(15)),Err(NativeRefusal::Policy));
        assert_eq!(channel.next_id(),1);assert!(!channel.poisoned());assert_eq!(signer.signing_calls(),0);retry.assert_configured_unattempted_for_test();
    }
    let original=s2b_original(p,&mut b,false);let mut channel=Channel::new_probe_channel_for_test(p).unwrap();
    let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
    assert_eq!(retry.run_configured_store_advance_for_test(&s.launch,&mut channel,&b,original,&mut signer,NativeStage::Closed,Duration::from_secs(15)),Ok(()));
    retry.assert_configured_advance_stage_for_test("closed");retired(&mut retry);assert_eq!(channel.next_id(),2);assert_eq!(signer.signing_calls(),1);
    let mut writer=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&retry).unwrap();
    frozen.seven.assert_expected_snapshot(&writer.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap());
    let next=s2b_step(&s,retry,writer,&roles,p,&mut b,true,NativeStage::Closed);
    let mut writer=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&next).unwrap();
    let current=writer.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap();frozen.eight.assert_expected_snapshot(&current);
    assert_ne!(frozen.seven.outcome(),frozen.eight.outcome());
    let old=s2b_step(&s,next,writer,&roles,p,&mut b,false,NativeStage::Closed);
    let mut readback=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&old).unwrap();
    assert_eq!(readback.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap(),current);
}

// Causal transport mutation uses actual Child+crypto and SAME parser, while
// honestly classifying the altered ingress bytes as simulated transport.
#[test]
fn configured_advance_actual_parser_foreign_duplicate_reordered_refuse_without_recovery() {
    use crate::fp005_fixture::root_setup::ConfiguredTransportMutation;
    for mutation in [ConfiguredTransportMutation::ForeignInstance,ConfiguredTransportMutation::ForeignAttempt,
        ConfiguredTransportMutation::DuplicatePrecommit,ConfiguredTransportMutation::ReorderedAftercommit] {
        let (s,prior,writer,roles,p,mut b,manifest,profile,before)=s2b_initial();
        let _frozen=s2b_freeze_expected(&before,&manifest,&profile);
        let mut owner=NativeMain::configured_successor(writer.retire(prior).unwrap(),&s.launch).unwrap();
        owner.set_configured_transport_mutation_for_test(mutation).unwrap();
        let original=s2b_original(p,&mut b,false);let mut channel=Channel::new_probe_channel_for_test(p).unwrap();
        let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
        assert_eq!(owner.run_configured_store_advance_for_test(&s.launch,&mut channel,&b,original,&mut signer,NativeStage::Closed,Duration::from_secs(15)),Err(NativeRefusal::Stage));
        retired(&mut owner);owner.assert_configured_transport_rejected_for_test(mutation==ConfiguredTransportMutation::DuplicatePrecommit);
        assert_eq!(channel.next_id(),2);assert!(channel.poisoned());assert_eq!(signer.signing_calls(),1);
        assert!(crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&owner).is_err());
        assert!(crate::fp005_fixture::root_setup::ConfiguredSourceStore::recover_advance_cut(&owner).is_err());
        assert!(crate::fp005_fixture::root_setup::ConfiguredSourceStore::recover_auth_cut(&owner).is_err());
    }
}

// END FP005 S2B COMPLETE R3.

fn s2a2_original(p:PublicPins,b:&mut NativeBootstrap)->ConfiguredOriginal {
    use base64::{engine::general_purpose::STANDARD,Engine};
    let request=flashpoint_keeper::store::DemoAdvanceRequest {
        run_id:7,request_id:"auth-original".into(),expected_cursor:0,through_seq:1,consent_version:1};
    let policy=wallet_auth::Policy::new("http://127.0.0.1:4173",p.genesis,p.program).unwrap();
    // The root selects all independent values BEFORE the runner or first frame.
    b.fields[9]=policy.origin().to_owned(); b.fields[10]=request.run_id.to_string();
    b.fields[11]=request.request_id.clone(); b.fields[12]=request.expected_cursor.to_string();
    b.fields[13]=STANDARD.encode(serde_json::to_vec(&request).unwrap());
    b.fields[14]="1000000".into();
    ConfiguredOriginal::select(p,b.fields[2].clone(),request,policy,1_000_000).unwrap()
}
// Each variant is internally coherent and passes the SAME original/bootstrap
// validator used for ordinary first launch. Only the retired cut binds it out.
fn s2a2_changed_original(case:usize,mut p:PublicPins,b:&mut NativeBootstrap)->(PublicPins,ConfiguredOriginal) {
    use base64::{engine::general_purpose::STANDARD,Engine};
    let mut request=flashpoint_keeper::store::DemoAdvanceRequest {
        run_id:7,request_id:"auth-original".into(),expected_cursor:0,through_seq:1,consent_version:1};
    let mut origin="http://127.0.0.1:4173";
    let mut clock=1_000_000;
    match case {
        0=>p.admin=[31;32],
        1=>request.run_id=8,
        2=>request.request_id="valid-other-request".into(),
        3=>request.through_seq=2,
        4=>p.genesis=[32;32],
        5=>p.program=[33;32],
        6=>origin="http://127.0.0.1:4174",
        7=>clock=1_001_000,
        8=>b.fields[2]="34".repeat(32),
        _=>unreachable!(),
    }
    let policy=wallet_auth::Policy::new(origin,p.genesis,p.program).unwrap();
    b.fields[6]=PublicHash::new_from_array(p.genesis).to_string();
    b.fields[7]=PublicAddress::new_from_array(p.program).to_string();
    b.fields[8]=PublicAddress::new_from_array(p.admin).to_string();
    b.fields[9]=policy.origin().into(); b.fields[10]=request.run_id.to_string();
    b.fields[11]=request.request_id.clone(); b.fields[12]=request.expected_cursor.to_string();
    b.fields[13]=STANDARD.encode(serde_json::to_vec(&request).unwrap());b.fields[14]=clock.to_string();
    let original=ConfiguredOriginal::select(p,b.fields[2].clone(),request,policy,clock).unwrap();
    assert!(b.encode().is_ok(),"variant is canonical bootstrap {case}");
    // SAME read-only canonical validator checks request/payload/policy/clock
    // and all independent pins; no pending/ID/expectation is minted here.
    assert!(original.check_bootstrap(b).is_ok(),"variant passes generic Original/bootstrap validation {case}");
    (p,original)
}
#[test]
fn configured_auth_actual_roundtrip_one_signature_one_reserved_id() {
    let (s,prior,writer,roles,p,mut b,_manifest,_profile,_before)=s2a1_initial();
    let original=s2a2_original(p,&mut b);
    let token=writer.retire(prior).unwrap();
    let mut owner=NativeMain::configured_successor(token,&s.launch).unwrap();
    let mut channel=Channel::new_probe_channel_for_test(p).unwrap();
    let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
    assert_eq!(owner.run_configured_store_auth_for_test(&s.launch,&mut channel,&b,original,&mut signer,Duration::from_secs(15)),Ok(()));
    retired(&mut owner);
    // The fixed actual actor emits Closed only after real auth_verify and
    // authenticate_wallet succeed, then real Store Drop. No synthetic success DTO.
    assert_eq!(owner.probe_observations_for_test().1.len(),2);
    assert_eq!(signer.signing_calls(),1); assert_eq!(channel.next_id(),2);
    assert!(!channel.poisoned()); assert!(!channel.has_expectation());
}
#[test]
fn configured_auth_actual_opaque_capture_eq_after_auth() {
    let (s,prior,writer,roles,p,mut b,manifest,profile,before)=s2a1_initial();
    let original=s2a2_original(p,&mut b);
    let mut owner=NativeMain::configured_successor(writer.retire(prior).unwrap(),&s.launch).unwrap();
    let mut channel=Channel::new_probe_channel_for_test(p).unwrap();
    let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
    assert_eq!(owner.run_configured_store_auth_for_test(&s.launch,&mut channel,&b,original,&mut signer,Duration::from_secs(15)),Ok(()));
    retired(&mut owner);
    let mut reopened=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&owner).unwrap();
    assert_eq!(reopened.store_mut().unwrap().capture_demo_run(7,&manifest,&profile).unwrap(),before);
    assert_eq!(signer.signing_calls(),1); assert_eq!(channel.next_id(),2);
}
#[test]
fn configured_auth_actual_challenge_cut_known_close_same_original_fresh_owner_retry() {
    let (s,prior,writer,roles,p,mut b,_manifest,_profile,_before)=s2a1_initial();
    let original=s2a2_original(p,&mut b);
    let mut owner=NativeMain::configured_successor(writer.retire(prior).unwrap(),&s.launch).unwrap();
    let mut channel=Channel::new_probe_channel_for_test(p).unwrap();
    let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
    use crate::fp005_fixture::root_setup::{ConfiguredAuthFault,ConfiguredSourceStore};
    owner.configured_auth_fault_for_test(ConfiguredAuthFault::ChallengeCut);
    assert_eq!(owner.run_configured_store_auth_for_test(&s.launch,&mut channel,&b,original,&mut signer,Duration::from_secs(15)),Err(NativeRefusal::Poisoned));
    retired(&mut owner); assert!(channel.poisoned()); assert_eq!(signer.signing_calls(),0);
    assert_eq!(channel.next_id(),2);
    // Frozen success-only open must still refuse this cut operation.
    assert!(ConfiguredSourceStore::open(&owner).is_err());
    let recovery=ConfiguredSourceStore::recover_auth_cut(&owner).expect("validated intentional auth cut plus actual known closure");
    let token=recovery.retire(owner).unwrap();
    let mut retry=NativeMain::configured_successor(token,&s.launch).unwrap();
    let mut fresh=Channel::new_probe_channel_for_test(p).unwrap();
    let original=s2a2_original(p,&mut b);
    assert_eq!(retry.run_configured_store_auth_for_test(&s.launch,&mut fresh,&b,original,&mut signer,Duration::from_secs(15)),Ok(()));
    retired(&mut retry); assert_eq!(signer.signing_calls(),1); assert_eq!(fresh.next_id(),2);
    assert!(!fresh.poisoned()); assert!(channel.poisoned());
    // Additive causal family: fresh genuine cut/recovery/token/successor per
    // independent changed value. Original success below uses this SAME successor
    // without resetting any attempted/channel/Unknown state.
    for case in 0..9 {
        let (s,prior,writer,roles,p,mut b,_m,_profile,_before)=s2a1_initial();
        let original=s2a2_original(p,&mut b);
        let mut cut=NativeMain::configured_successor(writer.retire(prior).unwrap(),&s.launch).unwrap();
        let mut old=Channel::new_probe_channel_for_test(p).unwrap();
        let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
        cut.configured_auth_fault_for_test(ConfiguredAuthFault::ChallengeCut);
        assert_eq!(cut.run_configured_store_auth_for_test(&s.launch,&mut old,&b,original,&mut signer,Duration::from_secs(15)),Err(NativeRefusal::Poisoned));
        retired(&mut cut);assert!(old.poisoned());assert_eq!(signer.signing_calls(),0);
        assert!(ConfiguredSourceStore::open(&cut).is_err());
        let recovered=ConfiguredSourceStore::recover_auth_cut(&cut).unwrap();
        let mut retry=NativeMain::configured_successor(recovered.retire(cut).unwrap(),&s.launch).unwrap();
        let mut changed_bootstrap=b.clone();
        let (changed_p,changed)=s2a2_changed_original(case,p,&mut changed_bootstrap);
        let mut changed_channel=Channel::new_probe_channel_for_test(changed_p).unwrap();
        assert_eq!(retry.run_configured_store_auth_for_test(&s.launch,&mut changed_channel,&changed_bootstrap,changed,&mut signer,Duration::from_secs(15)),Err(NativeRefusal::Policy),
            "SOURCE_AUTH_RETRY_BINDING_REQUIRED: valid changed original {case} must refuse before pending/attempt/child");
        assert_eq!(changed_channel.next_id(),1,"SOURCE_AUTH_RETRY_BINDING_REQUIRED: changed Original must reject before pending/attempt/child");assert!(!changed_channel.has_expectation(),"SOURCE_AUTH_RETRY_BINDING_REQUIRED: changed Original must reject before pending/attempt/child");assert!(!changed_channel.poisoned(),"SOURCE_AUTH_RETRY_BINDING_REQUIRED: changed Original must reject before pending/attempt/child");
        assert_eq!(retry.owned_binding(),None,"SOURCE_AUTH_RETRY_BINDING_REQUIRED: changed Original must reject before pending/attempt/child");assert_eq!(retry.probe_observations_for_test(),(vec![],vec![],vec![],None,false),"SOURCE_AUTH_RETRY_BINDING_REQUIRED: changed Original must reject before pending/attempt/child");
        assert_eq!(signer.signing_calls(),0,"SOURCE_AUTH_RETRY_BINDING_REQUIRED: changed Original must not sign");
        let original=s2a2_original(p,&mut b);
        let mut same=Channel::new_probe_channel_for_test(p).unwrap();
        assert_eq!(retry.run_configured_store_auth_for_test(&s.launch,&mut same,&b,original,&mut signer,Duration::from_secs(15)),Ok(()),"unchanged original must remain usable without reset {case}");
        retired(&mut retry);assert_eq!(signer.signing_calls(),1);assert_eq!(same.next_id(),2);
        assert!(!same.poisoned());assert!(old.poisoned());
    }
}
#[test]
fn configured_auth_actual_request_replay_at_signing_boundary_no_second_signature() {
    let (s,prior,writer,roles,p,mut b,_manifest,_profile,_before)=s2a1_initial();
    let original=s2a2_original(p,&mut b);
    let mut owner=NativeMain::configured_successor(writer.retire(prior).unwrap(),&s.launch).unwrap();
    let mut channel=Channel::new_probe_channel_for_test(p).unwrap();
    let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
    use crate::fp005_fixture::root_setup::ConfiguredAuthFault;
    // Actual actor produces one native12 request. Test injects replay at root's
    // dispatch boundary, honestly not a claim of two physical actor frames.
    owner.configured_auth_fault_for_test(ConfiguredAuthFault::DuplicateDispatch);
    assert_eq!(owner.run_configured_store_auth_for_test(&s.launch,&mut channel,&b,original,&mut signer,Duration::from_secs(15)),Err(NativeRefusal::Poisoned));
    retired(&mut owner); assert_eq!(signer.signing_calls(),1);
    assert!(channel.poisoned()); assert_eq!(channel.next_id(),2);
}
#[test]
fn configured_auth_actual_native_transport_wrong_pins_admin_policy_time_zero_signatures() {
    use crate::fp005_fixture::root_setup::ConfiguredAuthFault;
    for fault in [ConfiguredAuthFault::WrongPins,ConfiguredAuthFault::WrongAdmin,ConfiguredAuthFault::WrongPolicy,ConfiguredAuthFault::WrongTime] {
    let (s,prior,writer,roles,p,mut b,_manifest,_profile,_before)=s2a1_initial();
    let original=s2a2_original(p,&mut b);
    let mut owner=NativeMain::configured_successor(writer.retire(prior).unwrap(),&s.launch).unwrap();
    let mut channel=Channel::new_probe_channel_for_test(p).unwrap();
    let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
        // Test stimulus tampers actual actor request at the existing root
        // transport/dispatch boundary. It does not claim an actor-issued policy.
        owner.configured_auth_fault_for_test(fault);
        assert!(owner.run_configured_store_auth_for_test(&s.launch,&mut channel,&b,original,&mut signer,Duration::from_secs(15)).is_err(),"actual transport fault {fault:?}");
        retired(&mut owner); assert_eq!(signer.signing_calls(),0);
        assert!(channel.poisoned()); assert_eq!(channel.next_id(),2);
    }
}
#[test]
fn configured_auth_actual_unknown_cut_never_reopens() {
    let (s,prior,writer,roles,p,mut b,_manifest,_profile,_before)=s2a1_initial();
    let original=s2a2_original(p,&mut b);
    let mut owner=NativeMain::configured_successor(writer.retire(prior).unwrap(),&s.launch).unwrap();
    let mut channel=Channel::new_probe_channel_for_test(p).unwrap();
    let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
    use crate::fp005_fixture::root_setup::{ConfiguredAuthFault,ConfiguredSourceStore};
    // Sticky Unknown is injected into SAME custody owner after real challenge.
    // This is an actual-process control with injected uncertainty, not an OS
    // assertion that EPERM happened on this host.
    owner.configured_auth_fault_for_test(ConfiguredAuthFault::UnknownChallengeCut);
    assert!(owner.run_configured_store_auth_for_test(&s.launch,&mut channel,&b,original,&mut signer,Duration::from_secs(15)).is_err());
    assert!(ConfiguredSourceStore::open(&owner).is_err());
    assert!(ConfiguredSourceStore::recover_auth_cut(&owner).is_err());
    assert_eq!(signer.signing_calls(),0); assert!(channel.poisoned());
    assert_eq!(channel.next_id(),2);
}
#[test]
fn configured_auth_actual_child_held_at_sole_crypto_callback() {
    let (s,prior,writer,roles,p,mut b,_manifest,_profile,_before)=s2a1_initial();
    let original=s2a2_original(p,&mut b);
    let mut owner=NativeMain::configured_successor(writer.retire(prior).unwrap(),&s.launch).unwrap();
    let mut channel=Channel::new_probe_channel_for_test(p).unwrap();
    let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
    assert_eq!(owner.run_configured_store_auth_for_test(&s.launch,&mut channel,&b,original,&mut signer,Duration::from_secs(15)),Ok(()));
    let crypto=owner.configured_auth_crypto_binding_for_test().expect("actual borrowed Child callback returned a signature");
    let ready=owner.probe_observations_for_test().3.expect("actual configured bootstrap binding");
    assert_eq!(crypto,ready); assert!(crypto.0>0); assert_eq!(crypto.0 as i32,crypto.1);
    assert_eq!(signer.signing_calls(),1); retired(&mut owner);
}
#[test]
fn configured_auth_actual_store_drop_before_closed_observed() {
    let (s,prior,writer,roles,p,mut b,_manifest,_profile,_before)=s2a1_initial();
    let original=s2a2_original(p,&mut b);
    let mut owner=NativeMain::configured_successor(writer.retire(prior).unwrap(),&s.launch).unwrap();
    let mut channel=Channel::new_probe_channel_for_test(p).unwrap();
    let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,p);
    assert_eq!(owner.run_configured_store_auth_for_test(&s.launch,&mut channel,&b,original,&mut signer,Duration::from_secs(15)),Ok(()));
    retired(&mut owner);
    let (_,events,diagnostics,_,_)=owner.probe_observations_for_test();
    let marker=b"FP005_C6BN_AUTH_VERIFIED_STORE_DROPPED_BEFORE_CLOSED\n";
    assert!(diagnostics.windows(marker.len()).any(|w|w==marker));
    assert_eq!(events.len(),2);
    // Marker is emitted by the pinned fixed entry only AFTER real Store Drop,
    // BEFORE its sole Closed write. Cross-pipe arrival order is not inferred.
    let reopened=crate::fp005_fixture::root_setup::ConfiguredSourceStore::open(&owner).unwrap();
    drop(reopened); assert_eq!(signer.signing_calls(),1);
}

    }
    // END FP005 C6BNS2A1 STORE HANDOFF CONTROLS.
    #[test] fn probe_roundtrip_before_store() {
        let mut c=channel();let s=Scratch::new();let (mut n,r)=run(&s,&mut c,NativeStage::Closed,None);assert_eq!(r,Ok(()));retired(&mut n);
        let (_,events,diag,binding,live)=n.probe_observations_for_test();assert_eq!(events.len(),2);assert!(diag.windows(b"FP005_C6BN_UNWIND_CAUGHT".len()).any(|w|w==b"FP005_C6BN_UNWIND_CAUGHT"));
        let (pid,group)=binding.expect("actual held Child before ACK");assert_eq!(pid as i32,group);assert!(live);assert!(!c.poisoned());assert!(!c.has_expectation());assert_eq!(c.next_id(),2);
    }
    #[test] fn probe_cut_before_ack_no_store() {let mut c=channel();let s=Scratch::new();let (mut n,r)=run(&s,&mut c,NativeStage::BootstrapReady,None);assert_eq!(r,Err(NativeRefusal::Poisoned));retired(&mut n);assert!(c.poisoned());assert_eq!(n.probe_observations_for_test().1.len(),1);}
    #[test] fn probe_ack_mismatch_no_store() {let mut c=channel();let s=Scratch::new();let mut n=NativeMain::source_port();n.probe_wrong_ack_for_test();assert!(n.run_configured_probe_for_test(&s.launch,&mut c,&bootstrap(),NativeStage::Closed,None,Duration::from_secs(2)).is_err());retired(&mut n);s.no_store();assert!(c.poisoned());assert_eq!(n.probe_observations_for_test().1.len(),1);}
    #[test] fn probe_canonical_stage_frames() {
        let mut c=channel();let s=Scratch::new();let (mut n,r)=run(&s,&mut c,NativeStage::Closed,None);assert_eq!(r,Ok(()));retired(&mut n);
        let (wire,events,_,_,_)=n.probe_observations_for_test();let parsed=NativeBootstrap::parse(&wire).unwrap();assert_eq!(parsed.fields[16],"1");assert_eq!(parsed.fields[11],"sql-distinct");
        for (bytes,stage) in events.iter().zip(["bootstrap_ready","closed"]) {let expected=format!("{{\"schema\":\"fp005-native-actor-event/v1\",\"instance\":\"{}\",\"actor_attempt\":\"{}\",\"stage\":\"{stage}\"}}\n","11".repeat(32),"44".repeat(32));assert_eq!(bytes,expected.as_bytes());}
    }
    fn browser_request(id:u64)->Request {Request{fields:["fp005-ram-wallet/v1".into(),"11".repeat(32),id.to_string(),"sign_transaction".into(),"22".repeat(32),"33".repeat(32),"11111111111111111111111111111111".into(),"11111111111111111111111111111111".into(),"11111111111111111111111111111111".into(),"1".into(),"44".repeat(32),"1".into(),"AQID".into()]}}
    #[test] fn probe_shared_channel_next_id_once() {
        let mut c=channel();let s=Scratch::new();let (_,r)=run(&s,&mut c,NativeStage::Closed,None);assert_eq!(r,Ok(()));assert_eq!(c.next_id(),2);
        let roles=BootstrapRoles::new();let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,pins());c.install_root(RootExpectation::Auth(signer.expect_auth(KnownWallet::Buyer,b"public"))).unwrap();
        assert!(matches!(c.dispatch(&browser_request(2),&mut signer).unwrap().outcome,Outcome::Refused(_)));assert_eq!(c.next_id(),3);assert_eq!(signer.signing_calls(),0);
        let pending=c.begin_configured_probe_for_test(&bootstrap()).unwrap();assert_eq!(pending.request_id(),3);assert_eq!(pending.bootstrap().fields[16],"3");drop(pending);assert_eq!(c.next_id(),4);assert!(c.poisoned());
    }
    #[test] fn probe_refuses_competing_expectation() {
        let mut c=channel();let pending=c.begin_configured_probe_for_test(&bootstrap()).unwrap();std::mem::forget(pending);assert_eq!(c.next_id(),2);
        assert!(matches!(c.begin_configured_probe_for_test(&bootstrap()),Err(NativeRefusal::Poisoned)));
        let roles=BootstrapRoles::new();let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,pins());assert!(c.install_root(RootExpectation::Auth(signer.expect_auth(KnownWallet::Buyer,b"public"))).is_err());assert_eq!(c.dispatch(&browser_request(2),&mut signer),Err(super::fp005_fixture::signing_channel::Refusal::Poisoned));assert_eq!(signer.signing_calls(),0);
        let mut occupied=channel();occupied.install_root(RootExpectation::Auth(signer.expect_auth(KnownWallet::Buyer,b"public"))).unwrap();assert!(occupied.begin_configured_probe_for_test(&bootstrap()).is_err());assert_eq!(occupied.next_id(),1);
    }
    #[test] fn probe_overflow_never_reuses() {let _=channel();let mut c=Channel::new_probe_channel_at_max_for_test(pins()).unwrap();let s=Scratch::new();let (_,r)=run(&s,&mut c,NativeStage::Closed,None);assert_eq!(r,Ok(()));assert_eq!(c.next_id(),u64::MAX);assert!(c.begin_configured_probe_for_test(&bootstrap()).is_err());assert_eq!(c.next_id(),u64::MAX);}
    #[test] fn probe_pending_drop_poison() {let mut c=channel();{let p=c.begin_configured_probe_for_test(&bootstrap()).unwrap();assert_eq!(p.request_id(),1);}assert!(c.poisoned());assert!(c.has_expectation());assert!(c.begin_configured_probe_for_test(&bootstrap()).is_err());assert_eq!(c.next_id(),2);}
    #[test] fn probe_partial_write_poison() {
        let mut c=channel();let s=Scratch::new();let (mut n,r)=run(&s,&mut c,NativeStage::Closed,Some(NativeIoFault::PartialWrite));assert!(r.is_err());retired(&mut n);assert!(c.poisoned());
        let mut c=channel();let s=Scratch::new();let mut n=NativeMain::source_port();n.probe_partial_ack_for_test();assert!(n.run_configured_probe_for_test(&s.launch,&mut c,&bootstrap(),NativeStage::Closed,None,Duration::from_secs(2)).is_err());retired(&mut n);s.no_store();assert!(c.poisoned());assert_eq!(n.probe_observations_for_test().1.len(),1);
    }
    #[test] fn probe_frame_contamination_poison() {let _=channel();for fault in [NativeIoFault::Contamination,NativeIoFault::Coalesced,NativeIoFault::Residue,NativeIoFault::Eof,NativeIoFault::Timeout] {let mut c=channel();let s=Scratch::new();let (mut n,r)=run(&s,&mut c,NativeStage::Closed,Some(fault));assert!(r.is_err(),"actual fault {fault:?}");retired(&mut n);assert!(c.poisoned());assert_eq!(c.next_id(),2);}}
    #[test] fn probe_checked_path_and_hash() {
        let mut c=channel();let s=Scratch::new();for kind in 0..6 {let mut l=s.launch.clone();match kind {0=>l.binary_sha256=[9;32],1=>l.cwd=PathBuf::from("/foreign"),2=>l.role=ActorRole::Other,3=>l.panic=ActorPanic::Abort,4=>l.db_relative=PathBuf::from("other.db"),_=>l.binary=fs::canonicalize(std::env::current_exe().unwrap()).unwrap()};let mut n=NativeMain::source_port();assert_eq!(n.run_configured_probe_for_test(&l,&mut c,&bootstrap(),NativeStage::Closed,None,Duration::from_secs(2)),Err(NativeRefusal::Launch));assert_eq!(n.owned_binding(),None);assert_eq!(c.next_id(),1);}
        fs::set_permissions(&s.root,fs::Permissions::from_mode(0o755)).unwrap();let mut n=NativeMain::source_port();assert_eq!(n.run_configured_probe_for_test(&s.launch,&mut c,&bootstrap(),NativeStage::Closed,None,Duration::from_secs(2)),Err(NativeRefusal::Launch));s.no_store();
    }
    #[test] fn probe_no_crypto_or_normal_admission() {
        let mut c=channel();let s=Scratch::new();let (mut n,r)=run(&s,&mut c,NativeStage::Closed,None);assert_eq!(r,Ok(()));retired(&mut n);
        assert_eq!(n.start_actor(&s.launch),Err(super::fp005_fixture::main_launch::Refusal::NonAdmitted));assert_eq!(actor_entry_source_port(),Err(NativeRefusal::NonAdmitted));
        let roles=BootstrapRoles::new();let mut signer=RamSignerKernel::new(&roles.admin,&roles.buyer,pins());let request=NativeRequest{fields:std::array::from_fn(|_|String::new())};assert_eq!(c.dispatch_native(&request,&mut signer),Err(super::fp005_fixture::signing_channel::Refusal::NonAdmitted));assert_eq!(signer.signing_calls(),0);assert!(!c.has_expectation());assert_eq!(c.next_id(),2);s.no_store();
    }
    // BEGIN FP005 C6BN SOURCE REPAIR CONTROLS.
    #[test]
    fn repair_pin_declared_hash_cannot_select_source() {
        let c = channel();
        let s = Scratch::new();
        let mut bytes = fs::read(&s.launch.binary).unwrap();
        bytes.push(b'P');
        fs::write(&s.launch.binary, &bytes).unwrap();
        let mut declared = s.launch.clone();
        declared.binary_sha256 = Sha256::digest(&bytes).into();
        assert_ne!(declared.binary_sha256, s.launch.binary_sha256);
        let n = NativeMain::source_port();
        let result = n.check_configured_actor_for_test(&declared);
        assert_eq!(n.owned_binding(), None, "check must never obtain Child custody");
        assert_eq!(c.next_id(), 1, "check must never reserve a Channel ID");
        s.no_store();
        assert_eq!(result, Err(NativeRefusal::Launch), "SOURCE_REPAIR_REQUIRED: caller hash cannot admit another image");
    }
    #[test]
    fn repair_closed_before_ack_refused() {
        let mut c = channel();
        let s = Scratch::new();
        let mut n = NativeMain::source_port();
        n.probe_early_closed_for_test();
        let result = n.run_configured_probe_for_test(&s.launch, &mut c, &bootstrap(), NativeStage::Closed, None, Duration::from_secs(2));
        let (_, events, diagnostics, binding, _) = n.probe_observations_for_test();
        assert!(diagnostics.windows(b"FP005_C6BN_EARLY_CLOSED".len()).any(|w| w == b"FP005_C6BN_EARLY_CLOSED"), "actual pinned producer must execute early-closed fault");
        let premature = n.premature_closed_for_test().expect("actual matching premature closed must be observed before its acceptance guard");
        assert_eq!(premature.fields[1], bootstrap().fields[1]);
        assert_eq!(premature.fields[2], bootstrap().fields[2]);
        assert_eq!(premature.fields[3], "closed");
        let (pid, group) = binding.expect("actual parent-held Child must produce the fault");
        assert_eq!(pid as i32, group);
        retired(&mut n);
        s.no_store();
        assert!(result.is_err(), "SOURCE_REPAIR_REQUIRED: closed before matching ACK must refuse");
        assert_eq!(events.len(), 1, "premature closed is evidence, never an accepted event");
        let accepted = NativeStageFrame::parse(NativeProfile::Event, &events[0]).unwrap();
        assert_eq!(accepted.fields[3], "bootstrap_ready");
        assert!(c.poisoned(), "early closed must permanently poison Channel");
        assert_eq!(c.next_id(), 2, "failed probe consumes its sole reservation");
    }
    // BEGIN FP005 C6BN FAULT CUSTODY DIAGNOSTICS.
    fn fault_custody_diagnostic(case: &str, wrong_ack: bool, fault: Option<NativeIoFault>) {
        let mut c = channel();
        let s = Scratch::new();
        let mut n = NativeMain::source_port();
        if wrong_ack { n.probe_wrong_ack_for_test(); }
        let started = std::time::Instant::now();
        let result = n.run_configured_probe_for_test(&s.launch, &mut c, &bootstrap(), NativeStage::Closed, fault, Duration::from_secs(2));
        let custody_before = n.custody_diagnostic_for_test();
        let diagnostic_before = n.probe_diagnostics_for_test();
        let observations_before = n.probe_observations_for_test();
        let observation = n.observe();
        let custody_after = n.custody_diagnostic_for_test();
        let diagnostic_after = n.probe_diagnostics_for_test();
        let observations_after = n.probe_observations_for_test();
        eprintln!("FP005_C6BN_FAULT CASE={case} RESULT={result:?} ELAPSED_US={} EVENT_N_BEFORE={} EVENT_N_AFTER={} TERMINAL={} WAITED={} GROUP_ABSENT={:?}", started.elapsed().as_micros(), observations_before.1.len(), observations_after.1.len(), observation.terminal, observation.waited, observation.group_absent);
        eprintln!("FP005_C6BN_FAULT_CUSTODY CASE={case} WHEN=BEFORE VALUE={custody_before:?}");
        eprintln!("FP005_C6BN_FAULT_CUSTODY CASE={case} WHEN=AFTER VALUE={custody_after:?}");
        eprintln!("FP005_C6BN_FAULT_TIMING CASE={case} WHEN=BEFORE VALUE={diagnostic_before:?}");
        eprintln!("FP005_C6BN_FAULT_TIMING CASE={case} WHEN=AFTER VALUE={diagnostic_after:?}");
        for stage in ["ENTER", "ENV_OK", "DIGEST_OK", "IMAGE_OK", "BOOTSTRAP_OK", "ENTRY_OK", "UNWIND_OK"] {
            let marker = format!("FP005_C6BN_STAGE {stage}\n");
            if observations_after.2.windows(marker.len()).any(|w| w == marker.as_bytes()) { eprintln!("FP005_C6BN_FAULT_STAGE CASE={case} STAGE={stage}"); }
            for refusal in ["NonAdmitted", "Fields", "Policy", "Attempt", "Stage", "Launch", "Bounds", "Poisoned", "Custody"] {
                let marker = format!("FP005_C6BN_REFUSAL {stage} {refusal}\n");
                if observations_after.2.windows(marker.len()).any(|w| w == marker.as_bytes()) { eprintln!("FP005_C6BN_FAULT_REFUSAL CASE={case} STAGE={stage} REFUSAL={refusal}"); }
            }
        }
        let (pid, group) = observations_after.3.expect("actual parent-held Child required");
        assert_eq!(pid as i32, group);
        s.no_store();
        assert!(result.is_err());
        assert!(observation.terminal && observation.waited);
        assert_eq!(observation.group_absent, Some(true), "FAULT_CUSTODY_GROUP_REQUIRED");
        assert!(!observation.ready);
        assert_eq!(n.owned_binding(), None);
        assert!(c.poisoned());
        assert_eq!(c.next_id(), 2);
        if wrong_ack { assert_eq!(observations_after.1.len(), 1); }
    }
    #[test]
    fn fault_custody_diagnostic_wrong_ack() { fault_custody_diagnostic("wrong_ack", true, None); }
    #[test]
    fn fault_custody_diagnostic_eof() { fault_custody_diagnostic("eof", false, Some(NativeIoFault::Eof)); }
    // END FP005 C6BN FAULT CUSTODY DIAGNOSTICS.
    // BEGIN FP005 C6BN SIGNAL CUSTODY DIAGNOSTICS.
    fn signal_diagnostic(case: &str, wrong_ack: bool, fault: Option<NativeIoFault>) {
        let mut c = channel();
        let s = Scratch::new();
        let mut n = NativeMain::source_port();
        if wrong_ack { n.probe_wrong_ack_for_test(); }
        let started = std::time::Instant::now();
        let result = n.run_configured_probe_for_test(&s.launch, &mut c, &bootstrap(), NativeStage::Closed, fault, Duration::from_secs(2));
        let signal_before = n.signal_diagnostics_for_test().to_vec();
        let custody_before = n.custody_diagnostic_for_test();
        let diagnostic_before = n.probe_diagnostics_for_test();
        let observations_before = n.probe_observations_for_test();
        let observation = n.observe();
        let signal_after = n.signal_diagnostics_for_test().to_vec();
        let custody_after = n.custody_diagnostic_for_test();
        let diagnostic_after = n.probe_diagnostics_for_test();
        let observations_after = n.probe_observations_for_test();
        eprintln!("FP005_C6BN_SIGNAL CASE={case} RESULT={result:?} ELAPSED_US={} EVENT_N_BEFORE={} EVENT_N_AFTER={} TERMINAL={} WAITED={} GROUP_ABSENT={:?}", started.elapsed().as_micros(), observations_before.1.len(), observations_after.1.len(), observation.terminal, observation.waited, observation.group_absent);
        eprintln!("FP005_C6BN_SIGNAL_CUSTODY CASE={case} WHEN=BEFORE VALUE={custody_before:?}");
        eprintln!("FP005_C6BN_SIGNAL_CUSTODY CASE={case} WHEN=AFTER VALUE={custody_after:?}");
        eprintln!("FP005_C6BN_SIGNAL_TIMING CASE={case} WHEN=BEFORE VALUE={diagnostic_before:?}");
        eprintln!("FP005_C6BN_SIGNAL_TIMING CASE={case} WHEN=AFTER VALUE={diagnostic_after:?}");
        for stage in ["ENTER", "ENV_OK", "DIGEST_OK", "IMAGE_OK", "BOOTSTRAP_OK", "ENTRY_OK", "UNWIND_OK"] {
            let marker = format!("FP005_C6BN_STAGE {stage}\n");
            if observations_after.2.windows(marker.len()).any(|w| w == marker.as_bytes()) { eprintln!("FP005_C6BN_SIGNAL_STAGE CASE={case} STAGE={stage}"); }
            for refusal in ["NonAdmitted", "Fields", "Policy", "Attempt", "Stage", "Launch", "Bounds", "Poisoned", "Custody"] {
                let marker = format!("FP005_C6BN_REFUSAL {stage} {refusal}\n");
                if observations_after.2.windows(marker.len()).any(|w| w == marker.as_bytes()) { eprintln!("FP005_C6BN_SIGNAL_REFUSAL CASE={case} STAGE={stage} REFUSAL={refusal}"); }
            }
        }
        eprintln!("FP005_C6BN_SIGNAL_RECORD CASE={case} WHEN=BEFORE VALUE={signal_before:?}");
        eprintln!("FP005_C6BN_SIGNAL_RECORD CASE={case} WHEN=AFTER VALUE={signal_after:?}");
        assert!(signal_after.len() <= 4);
        let (pid, group) = observations_after.3.expect("actual parent-held Child required");
        assert_eq!(pid as i32, group);
        s.no_store();
        assert!(result.is_err());
        assert!(observation.terminal && observation.waited);
        // group_absent is an observation; Unknown is retained and is not closure GREEN.
        assert!(!observation.ready);
        assert_eq!(n.owned_binding(), None);
        assert!(c.poisoned());
        assert_eq!(c.next_id(), 2);
        if wrong_ack { assert_eq!(observations_after.1.len(), 1); }
    }
    #[test]
    fn signal_diagnostic_wrong_ack() { signal_diagnostic("wrong_ack", true, None); }
    #[test]
    fn signal_diagnostic_eof() { signal_diagnostic("eof", false, Some(NativeIoFault::Eof)); }
    // END FP005 C6BN SIGNAL CUSTODY DIAGNOSTICS.
    #[test]
    fn probe_diagnostic_before_store() {
        let mut c = channel();
        let s = Scratch::new();
        let mut n = NativeMain::source_port();
        let started = std::time::Instant::now();
        let result = n.run_configured_probe_for_test(&s.launch, &mut c, &bootstrap(), NativeStage::Closed, None, Duration::from_secs(2));
        let elapsed_us = started.elapsed().as_micros();
        let observation = n.observe();
        let (parent_stage, durations_us, stdout_eof, stderr_eof) = n.probe_diagnostics_for_test();
        let (wire, events, diagnostics, binding, held_before_ack) = n.probe_observations_for_test();
        eprintln!("FP005_C6BN_DIAGNOSTIC RESULT={result:?} PARENT_STAGE={parent_stage:?} ELAPSED_US={elapsed_us} IMAGE_BYTES={} WIRE_BYTES={} EVENT_N={} STDOUT_BYTES={} HELD_BEFORE_ACK={held_before_ack} TERMINAL={} WAITED={} GROUP_ABSENT={:?} STDOUT_EOF={stdout_eof} STDERR_EOF={stderr_eof}", fs::metadata(&s.launch.binary).unwrap().len(), wire.len(), events.len(), diagnostics.len(), observation.terminal, observation.waited, observation.group_absent);
        for (stage, duration) in ["CHECK1", "CHECK2", "SPAWN", "BOOTSTRAP_WRITTEN", "WAIT_READY"].into_iter().zip(durations_us) {
            eprintln!("FP005_C6BN_PARENT_STAGE {stage} ELAPSED_US={duration:?}");
        }
        for stage in ["ENTER", "ENV_OK", "DIGEST_OK", "IMAGE_OK", "BOOTSTRAP_OK", "ENTRY_OK", "UNWIND_OK"] {
            let marker = format!("FP005_C6BN_STAGE {stage}\n");
            if diagnostics.windows(marker.len()).any(|w| w == marker.as_bytes()) {
                eprintln!("FP005_C6BN_CHILD_STAGE {stage}");
            }
            for refusal in ["NonAdmitted", "Fields", "Policy", "Attempt", "Stage", "Launch", "Bounds", "Poisoned", "Custody"] {
                let marker = format!("FP005_C6BN_REFUSAL {stage} {refusal}\n");
                if diagnostics.windows(marker.len()).any(|w| w == marker.as_bytes()) {
                    eprintln!("FP005_C6BN_CHILD_REFUSAL {stage} {refusal}");
                }
            }
        }
        // Only recognized public counts and booleans leave the diagnostic lane.
        let mut env_class = None;
        for line in diagnostics.split(|byte| *byte == b'\n') {
            let Some(line) = std::str::from_utf8(line).ok() else { continue };
            let Some(fields) = line.strip_prefix("FP005_C6BN_ENV_CLASS ") else { continue };
            let fields: Vec<_> = fields.split(' ').collect();
            if fields.len() != 8 { continue; }
            let number = |index: usize, key: &str| -> Option<u32> {
                let raw = fields[index].strip_prefix(key)?;
                let value: u32 = raw.parse().ok()?;
                (raw == value.to_string()).then_some(value)
            };
            let boolean = |index: usize, key: &str| -> Option<bool> {
                match fields[index].strip_prefix(key)? {
                    "true" => Some(true), "false" => Some(false), _ => None,
                }
            };
            let recognized = (|| Some((number(0, "TOTAL=")?, number(1, "ROLE_COUNT=")?, boolean(2, "ROLE_MATCH=")?, number(3, "ENCODING_COUNT=")?, boolean(4, "FALLBACK=")?, boolean(5, "NUMERIC=")?, boolean(6, "UID_MATCH=")?, number(7, "OTHER=")?)))();
            if let Some(value) = recognized {
                assert!(env_class.is_none(), "a single recognized public env classification is required");
                env_class = Some(value);
            }
        }
        match env_class {
            Some((total, role_count, role_match, encoding_count, fallback, numeric, uid_match, other)) => eprintln!("FP005_C6BN_ENV_CLASS TOTAL={total} ROLE_COUNT={role_count} ROLE_MATCH={role_match} ENCODING_COUNT={encoding_count} FALLBACK={fallback} NUMERIC={numeric} UID_MATCH={uid_match} OTHER={other}"),
            None => eprintln!("FP005_C6BN_ENV_CLASS UNKNOWN"),
        }
        eprintln!("FP005_C6BN_CUSTODY {:?}", n.custody_diagnostic_for_test());
        let (pid, group) = binding.expect("diagnostic requires the actual held Child");
        assert_eq!(pid as i32, group);
        retired(&mut n);
        assert!(stdout_eof && stderr_eof, "actual pipe EOF is required");
        s.no_store();
        assert_eq!(n.start_actor(&s.launch), Err(super::fp005_fixture::main_launch::Refusal::NonAdmitted));
        assert_eq!(actor_entry_source_port(), Err(NativeRefusal::NonAdmitted));
        let roles = BootstrapRoles::new();
        let mut signer = RamSignerKernel::new(&roles.admin, &roles.buyer, pins());
        let request = NativeRequest { fields: std::array::from_fn(|_| String::new()) };
        assert_eq!(c.dispatch_native(&request, &mut signer), Err(super::fp005_fixture::signing_channel::Refusal::NonAdmitted));
        assert_eq!(signer.signing_calls(), 0);
    }
    // BEGIN FP005 C6BN ENVIRONMENT CONTROLS.
    mod environment_controls {
        use super::{NativeMain, NativeRefusal, NATIVE_ROLE_MARKER};
        use std::ffi::OsString;
        const UID: u32 = 501;
        fn role() -> (&'static str, &'static str) {
            ("FP005_NATIVE_ACTOR_ROLE", NATIVE_ROLE_MARKER)
        }
        fn check(pairs: &[(&str, &str)], macos: bool) -> Result<(), NativeRefusal> {
            let variables: Vec<(OsString, OsString)> = pairs
                .iter()
                .map(|(key, value)| ((*key).into(), (*value).into()))
                .collect();
            NativeMain::configured_environment_for_test(&variables, UID, macos)
        }
        fn refused(pairs: &[(&str, &str)], macos: bool) {
            assert_eq!(check(pairs, macos), Err(NativeRefusal::Launch));
        }
        #[test]
        fn role_only() {
            assert_eq!(check(&[role()], false), Ok(()));
            assert_eq!(check(&[role()], true), Ok(()));
        }
        #[test]
        fn mac_numeric_after_role() {
            assert_eq!(
                check(
                    &[role(), ("__CF_USER_TEXT_ENCODING", "0x1F5:0x0:0x0")],
                    true
                ),
                Ok(()),
                "SOURCE_ENV_REQUIRED: canonical same-UID macOS numeric encoding"
            );
        }
        #[test]
        fn mac_numeric_before_role() {
            assert_eq!(
                check(
                    &[("__CF_USER_TEXT_ENCODING", "0x1F5:0x7:0xFFFFFFFF"), role()],
                    true
                ),
                Ok(()),
                "SOURCE_ENV_REQUIRED: ordered raw environment accepts canonical numeric encoding"
            );
        }
        #[test]
        fn unknown_extra() {
            refused(&[role(), ("FP005_UNKNOWN", "public")], true);
        }
        #[test]
        fn duplicate_role() {
            refused(&[role(), role()], true);
        }
        #[test]
        fn duplicate_encoding() {
            refused(
                &[
                    role(),
                    ("__CF_USER_TEXT_ENCODING", "0x1F5:0x0:0x0"),
                    ("__CF_USER_TEXT_ENCODING", "0x1F5:0x0:0x0"),
                ],
                true,
            );
        }
        #[test]
        fn missing_role() {
            refused(&[], true);
            refused(&[("__CF_USER_TEXT_ENCODING", "0x1F5:0x0:0x0")], true);
        }
        #[test]
        fn wrong_role() {
            refused(&[("FP005_NATIVE_ACTOR_ROLE", "foreign")], true);
        }
        #[test]
        fn wrong_uid() {
            refused(
                &[role(), ("__CF_USER_TEXT_ENCODING", "0x1F6:0x0:0x0")],
                true,
            );
        }
        #[test]
        fn malformed_encoding() {
            refused(
                &[role(), ("__CF_USER_TEXT_ENCODING", "0x1F5:0xGG:0x0")],
                true,
            );
        }
        #[test]
        fn overflow_encoding() {
            refused(
                &[role(), ("__CF_USER_TEXT_ENCODING", "0x1F5:0x100000000:0x0")],
                true,
            );
        }
        #[test]
        fn lowercase_hex() {
            refused(
                &[role(), ("__CF_USER_TEXT_ENCODING", "0x1f5:0x0:0x0")],
                true,
            );
        }
        #[test]
        fn padded_hex() {
            refused(
                &[role(), ("__CF_USER_TEXT_ENCODING", "0x01F5:0x0:0x0")],
                true,
            );
        }
        #[test]
        fn fallback_refused() {
            refused(&[role(), ("__CF_USER_TEXT_ENCODING", "0x1F5:0:0")], true);
        }
        #[test]
        fn non_macos_encoding() {
            refused(
                &[role(), ("__CF_USER_TEXT_ENCODING", "0x1F5:0x0:0x0")],
                false,
            );
        }
        #[test]
        fn trailing_field() {
            refused(
                &[role(), ("__CF_USER_TEXT_ENCODING", "0x1F5:0x0:0x0:0x0")],
                true,
            );
        }
    }
    // END FP005 C6BN ENVIRONMENT CONTROLS.
    // END FP005 C6BN SOURCE REPAIR CONTROLS.
}
// END FP005 C6BN PRESTORE PROBE CONTROLS.

// Additive native control; all preceding concrete tests and macro text preserved.
mod genuine_owned_observation_controls {
    use super::Bootstrap;

    #[test]
    #[ignore = "Root-only genuine localhost SBF validator, RAM setup and owned restart"]
    fn actual_closed_owned_context_empty_union_restart_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_for_test();
        fixture.assert_bootstrap();
        let result = fixture.closed_owned_observation_probe();
        assert_eq!(result["n"], 1);
        assert_eq!(result["old_incarnation_refused"], true);
        assert_eq!(result["successor_reaped"], true);
        assert_eq!(result["historical_bank_proven"], false);
        assert_eq!(result["normal_admitted"], false);
        println!("FP005_GENUINE_OWNED_OBSERVATION={}", result);
        fixture.finish();
    }
}

// Additive genuine history controls preserve every preceding macro/test byte.
mod genuine_owned_history_controls {
    use super::Bootstrap;

    #[test]
    #[ignore = "Root-only genuine localhost SBF, same-owned empty history, <=160s"]
    fn actual_closed_owned_empty_history_rollback_retry_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_for_test();
        let result = fixture.closed_owned_history_probe(false);
        assert_eq!(result["n"], 1);
        assert_eq!(result["prospective_nonempty_history_n"], 0);
        assert_eq!(result["auth_rollback_refused"], true);
        assert_eq!(result["original_retry_immutable"], true);
        assert_eq!(result["child_stopped_reaped"], true);
        assert_eq!(result["normal_admitted"], false);
        println!("FP005_GENUINE_OWNED_EMPTY_HISTORY={}", result);
        fixture.finish();
    }

    #[test]
    #[ignore = "Root-only retained localhost SBF first Goal, actual Clock wait, <=4200s"]
    fn actual_closed_owned_first_goal_history_without_warp_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_long_history_for_test();
        let result = fixture.closed_owned_history_probe(true);
        assert_eq!(result["n"], 1);
        assert_eq!(result["prospective_nonempty_history_n"], 1);
        assert!(!result["first"].as_array().unwrap().is_empty());
        assert_eq!(result["child_stopped_reaped"], true);
        assert_eq!(result["full_cp4_proven"], false);
        assert_eq!(result["normal_admitted"], false);
        println!("FP005_GENUINE_OWNED_FIRST_GOAL_HISTORY={}", result);
        fixture.finish();
    }
}

// Sequential quick control; the complete prior macro/test source is preserved.
mod genuine_owned_live_reopen_history_controls {
    use super::Bootstrap;

    #[test]
    #[ignore = "Root-only genuine localhost SBF, live-owner Store reopen, <=160s"]
    fn actual_closed_owned_live_reopen_refusal_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_for_test();
        let result = fixture.closed_owned_live_reopen_history_probe();
        assert_eq!(result["n"], 1);
        assert_eq!(result["prospective_nonempty_history_n"], 0);
        assert_eq!(result["live_reopen_check_performed"], true);
        assert_eq!(result["live_reopened_store_refused"], true);
        assert_eq!(result["live_reopen_owner_context_before_after_valid"], true);
        assert_eq!(result["stopped_owner_check_performed"], false);
        assert_eq!(result["stopped_owner_refused"], false);
        assert_eq!(result["reopened_committed_records_retained"], true);
        assert_eq!(result["child_stopped_reaped"], true);
        assert_eq!(result["full_cp4_proven"], false);
        assert_eq!(result["normal_admitted"], false);
        println!("FP005_GENUINE_OWNED_LIVE_REOPEN_HISTORY={}", result);
        fixture.finish();
    }
}

// Public consumer composes the real existing owner/history without another wait.
mod genuine_owned_public_view_controls {
    use super::Bootstrap;

    #[test]
    #[ignore = "Root-only genuine localhost SBF, issued public historical view, <=160s"]
    fn actual_closed_owned_empty_history_public_view_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_for_test();
        let result = fixture.closed_owned_public_history_probe(false);
        assert_eq!(result["n"], 1);
        assert_eq!(result["prospective_nonempty_history_n"], 0);
        assert_eq!(result["public_view"]["genuine_issued_view_n"], 6);
        assert_eq!(result["public_view"]["positive_routes"].as_array().unwrap().len(), 3);
        assert_eq!(result["public_view"]["setter_withdrawals"].as_array().unwrap().len(), 5);
        assert_eq!(result["public_view"]["no_store_refused"], true);
        assert_eq!(result["public_view"]["foreign_store_refused"], true);
        assert_eq!(result["public_view"]["store_unchanged"], true);
        assert_eq!(result["public_view"]["financial_proven"], false);
        assert_eq!(result["public_view"]["normal_admitted"], false);
        assert_eq!(result["child_stopped_reaped"], true);
        println!("FP005_GENUINE_OWNED_PUBLIC_EMPTY_HISTORY={}", result);
        fixture.finish();
    }

    #[test]
    #[ignore = "Root-only retained localhost SBF first Goal plus public consumer, <=4200s"]
    fn actual_closed_owned_first_goal_history_public_view_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_long_history_for_test();
        let result = fixture.closed_owned_public_history_probe(true);
        assert_eq!(result["n"], 1);
        assert_eq!(result["prospective_nonempty_history_n"], 1);
        assert!(!result["first"].as_array().unwrap().is_empty());
        assert_eq!(result["public_view"]["genuine_issued_view_n"], 6);
        assert_eq!(result["public_view"]["setter_withdrawals"].as_array().unwrap().len(), 5);
        assert_eq!(result["public_view"]["store_unchanged"], true);
        assert_eq!(result["public_view"]["finalized_current"], false);
        assert_eq!(result["public_view"]["financial_proven"], false);
        assert_eq!(result["full_cp4_proven"], false);
        assert_eq!(result["normal_admitted"], false);
        assert_eq!(result["child_stopped_reaped"], true);
        println!("FP005_GENUINE_OWNED_PUBLIC_FIRST_GOAL_HISTORY={}", result);
        fixture.finish();
    }
}

// Preparation has its own long branch; preceding macro/test bytes stay exact.
mod genuine_owned_preparation_controls {
    use super::Bootstrap;

    #[test]
    #[ignore = "Root-only retained localhost SBF first Goal plus original preparation HEIGHT, <=4200s"]
    fn actual_closed_owned_first_goal_preparation_same_p_expiry_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_long_history_for_test();
        let result = fixture.closed_owned_preparation_history_probe();
        assert_eq!(result["n"], 1);
        assert_eq!(result["prospective_nonempty_history_n"], 1);
        assert_eq!(result["owned_preparation_n"], 1);
        assert_eq!(result["genuine_issued_view_n"], 1);
        assert_eq!(result["same_p_retry_immutable"], true);
        assert_eq!(result["used_p_current_height_refused"], true,
            "OWNED_PREPARATION_CURRENT_HEIGHT_REQUIRED");
        assert_eq!(result["public_before_200_after_503"], true);
        assert_eq!(result["public_reissue_refused"], true);
        assert_eq!(result["planned_census_refused"], true);
        assert_eq!(result["advance_refused"], true);
        assert_eq!(result["full_postimage_unchanged"], true);
        assert_eq!(result["old_advance_retry_control"], "SKIPPED_PREPARATION_BRANCH");
        assert_eq!(result["child_stopped_reaped"], true);
        assert_eq!(result["reopened_committed_records_retained"], true);
        assert_eq!(result["normal_admitted"], false);
        assert_eq!(result["full_cp4_proven"], false);
        assert_eq!(result["full_index_proven"], false);
        assert_eq!(result["signed_or_terminal_proven"], false);
        assert_eq!(result["current_chain_proven"], false);
        if result["actual_intent_count"].as_u64().unwrap() >= 2 {
            assert_eq!(result["never_used"]["never_used_native_causal"], "PASS");
            assert_eq!(result["never_used"]["first_store_prepare_calls"], 1);
        } else {
            assert_eq!(result["never_used"]["never_used_native_causal"], "OPEN");
            assert_eq!(result["never_used"]["first_store_prepare_calls"], 0);
        }
        println!("FP005_GENUINE_OWNED_PREPARATION={}", result);
        fixture.finish();
    }
}

// One additive long Signed-only consuming FIRST and retained retry control.
mod genuine_owned_signed_controls {
    use super::Bootstrap;

    #[test]
    #[ignore = "Root-only retained localhost SBF first Goal plus consuming Signed FIRST/retry, <=4200s"]
    fn actual_closed_owned_signed_first_retained_retry_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_long_history_for_test();
        let result = fixture.closed_owned_signed_history_probe();
        assert_eq!(result["n"], 1);
        assert_eq!(result["owned_signed_first_n"], 1);
        assert_eq!(result["retained_retry_n"], 1);
        assert_eq!(result["bootstrap_finalized_receipts"], 6);
        assert_eq!(result["retained_retry_immutable"], true);
        assert_eq!(result["changed_preparation_refused"], true);
        assert_eq!(result["changed_wire_refused"], true);
        assert_eq!(result["same_owner_stop_refused"], true);
        assert_eq!(result["full_postimage_unchanged"], true);
        assert_eq!(result["reopened_committed_records_retained"], true);
        assert_eq!(result["child_stopped_reaped"], true);
        assert_eq!(result["normal_admitted"], false);
        assert_eq!(result["full_index_proven"], false);
        assert_eq!(result["full_cp4_proven"], false);
        assert_eq!(result["attempt_or_terminal_proven"], false);
        assert_eq!(result["current_chain_proven"], false);
        assert_eq!(result["old_advance_retry_control"], "SKIPPED_SIGNED_BRANCH");
        println!("FP005_GENUINE_OWNED_SIGNED={}", result);
        fixture.finish();
    }
}

// Additive genuine owned first-command physical flight. It keeps the complete
// old Signed-only case and all existing localhost acceptance cases intact.
mod genuine_owned_transport_controls {
    use super::Bootstrap;

    #[test]
    #[ignore = "Root-only retained localhost SBF first Goal plus owned physical ACK/accounts/terminal, <=4200s"]
    fn actual_closed_owned_transport_ack_accounts_terminal_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_long_history_for_test();
        let result = fixture.closed_owned_transport_history_probe();
        assert_eq!(result["n"], 1);
        assert_eq!(result["owned_signed_first_n"], 1);
        assert_eq!(result["retained_retry_n"], 1);
        assert_eq!(result["physical_send_receipt_n"], 1);
        assert_eq!(result["after_ack_accounts_result_n"], 1);
        assert_eq!(result["native_terminal_receipt_n"], 1);
        assert_eq!(result["native_postcondition_n"], 1);
        assert_eq!(result["bootstrap_finalized_receipts"], 6);
        assert_eq!(result["same_owner_stop_refused"], true);
        assert_eq!(result["reopened_committed_records_retained"], true);
        assert_eq!(result["child_stopped_reaped"], true);
        assert_eq!(result["simulated_timeout_n"], 0);
        assert_eq!(result["simulated_wrong_ack_n"], 0);
        assert_eq!(result["timeout_wrong_ack_status"], "NOT_RUN_NO_PUBLIC_OWNED_FAULT_PORT");
        assert_eq!(result["full_business_image_fixture_proven"], false);
        assert_eq!(result["terminal_first_raw_fixture_proven"], false);
        assert_eq!(result["normal_admitted"], false);
        assert_eq!(result["full_index_proven"], false);
        assert_eq!(result["full_cp4_proven"], false);
        assert_eq!(result["current_chain_proven"], false);
        eprintln!("FP005_GENUINE_OWNED_TRANSPORT={}", result);
        fixture.finish();
    }
}

// Two additive fault cases retain a matching concrete ACK before the simulated
// map. Both reuse the healthy long-history bootstrap, single signer and poll.
mod genuine_owned_post_ack_fault_controls {
    use super::Bootstrap;
    use flashpoint_keeper::sender::OwnedPostResponseFault;

    fn assert_fault_result(result: &serde_json::Value, timeout: u64, wrong_ack: u64) {
        assert_eq!(result["n"], 1);
        assert_eq!(result["native_matching_ack_n"], 1);
        assert_eq!(result["native_finality_proven_by_ack"], false);
        assert_eq!(result["physical_send_receipt_n"], 1);
        assert_eq!(result["after_ack_accounts_result_n"], 1);
        assert_eq!(result["after_fault_accounts_result_n"], 1);
        assert_eq!(result["simulated_timeout_n"], timeout);
        assert_eq!(result["simulated_wrong_ack_n"], wrong_ack);
        assert_eq!(result["timeout_wrong_ack_status"], "SIMULATED_ONLY_AFTER_MATCHING_NATIVE_ACK");
        assert_eq!(result["native_terminal_receipt_n"], 1);
        assert_eq!(result["native_postcondition_n"], 1);
        assert_eq!(result["additional_submit_call_n"], 0);
        assert_eq!(result["bootstrap_finalized_receipts"], 6);
        assert_eq!(result["owned_signed_first_n"], 1);
        assert_eq!(result["retained_retry_n"], 1);
        assert_eq!(result["issued_six_business_digest_proven"], true);
        assert_eq!(result["full_business_image_fixture_proven"], true);
        assert_eq!(result["terminal_first_raw_fixture_proven"], true);
        assert_eq!(result["issued_historical_current"], false);
        assert_eq!(result["issued_raw_first_preparation_terminal_proven"], true);
        assert_eq!(result["issued_historical_data_retained"], true);
        assert_eq!(result["live_foreign_incarnation_refused"], true);
        assert_eq!(result["same_owner_stop_refused"], true);
        assert_eq!(result["same_owner_stop_historical_refused"], true);
        assert_eq!(result["reopen_historical_refused"], true);
        assert_eq!(result["reopen_send_refused"], true);
        assert_eq!(result["reopened_committed_records_retained"], true);
        assert_eq!(result["child_stopped_reaped"], true);
        assert_eq!(result["post_reopen_six_business_digest_proven"], true);
        assert_eq!(result["post_reopen_raw_terminal_sql_proven"], true);
        assert_eq!(result["normal_admitted"], false);
        assert_eq!(result["full_index_proven"], false);
        assert_eq!(result["full_cp4_proven"], false);
        assert_eq!(result["current_chain_proven"], false);
    }

    #[test]
    #[ignore = "Root-only retained localhost SBF post-real-ACK simulated timeout/accounts/terminal, <=4200s"]
    fn actual_closed_owned_timeout_after_real_ack_accounts_terminal_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_long_history_for_test();
        let result = fixture.closed_owned_post_ack_fault_history_probe(OwnedPostResponseFault::TimeoutAfterRealAck);
        assert_fault_result(&result, 1, 0);
        eprintln!("FP005_GENUINE_OWNED_TIMEOUT_AFTER_REAL_ACK={}", result);
        fixture.finish();
    }

    #[test]
    #[ignore = "Root-only retained localhost SBF post-real-ACK simulated wrong ACK/accounts/terminal, <=4200s"]
    fn actual_closed_owned_wrong_ack_after_real_ack_accounts_terminal_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_long_history_for_test();
        let result = fixture.closed_owned_post_ack_fault_history_probe(OwnedPostResponseFault::WrongAckAfterRealAck);
        assert_fault_result(&result, 0, 1);
        eprintln!("FP005_GENUINE_OWNED_WRONG_ACK_AFTER_REAL_ACK={}", result);
        fixture.finish();
    }
}

// One additive genuine historical FULL scenario uses the old honest 55-minute
// transport flight and only the actual existing Runner's private FULL issuer.
mod genuine_owned_full_controls {
    use super::Bootstrap;

    #[test]
    #[ignore = "Root-only retained localhost SBF 55min first Goal/physical terminal/owned FULL/Stop-reopen, <=4200s"]
    fn actual_closed_owned_full_index_stop_reopen_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_long_history_for_test();
        let result = fixture.closed_owned_full_history_probe();
        assert_eq!(result["n"], 1);
        assert_eq!(result["bootstrap_finalized_receipts"], 6);
        assert_eq!(result["owned_signed_first_n"], 1);
        assert_eq!(result["retained_retry_n"], 1);
        assert_eq!(result["physical_send_receipt_n"], 1);
        assert_eq!(result["native_terminal_receipt_n"], 1);
        assert_eq!(result["native_postcondition_n"], 1);
        assert_eq!(result["owned_full_cut_n"], 1);
        assert_eq!(result["full_index_proven"], true);
        assert_eq!(result["post_index_non_index_rows_byte_exact"], true);
        assert_eq!(result["post_stop_six_business_digest_proven"], true);
        assert_eq!(result["post_reopen_six_business_digest_proven"], true);
        assert_eq!(result["live_foreign_full_incarnation_refused"], true);
        assert_eq!(result["stopped_full_issuer_refused"], true);
        assert_eq!(result["reopened_full_issuer_refused"], true);
        assert_eq!(result["issued_historical_data_retained"], true);
        assert_eq!(result["terminal_first_raw_fixture_proven"], true);
        assert_eq!(result["reopened_committed_records_retained"], true);
        assert_eq!(result["child_stopped_reaped"], true);
        assert_eq!(result["simulated_timeout_n"], 0);
        assert_eq!(result["simulated_wrong_ack_n"], 0);
        assert_eq!(result["full_historical_current"], false);
        assert_eq!(result["current_chain_proven"], false);
        assert_eq!(result["normal_admitted"], false);
        assert_eq!(result["full_cp4_proven"], false);
        eprintln!("FP005_GENUINE_OWNED_FULL={}", result);
        fixture.finish();
    }
}

// Additive Root-only consumers for a freshly admitted FP005 profile64 genesis.
// SOURCE recipes grant no native admission or historical/current result.
mod genuine_owned_profile64_controls {
    use super::Bootstrap;

    #[test]
    #[ignore = "Root-only fresh localhost SBF profile64/context; existing short160s and consuming closure"]
    fn actual_closed_owned_profile64_context_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_long_history_profile64_for_test();
        let result = fixture.closed_owned_profile64_context_probe();
        assert_eq!(result["n"], 1);
        assert_eq!(result["ticks_per_slot"], 64);
        assert_eq!(result["full_index_proven"], false);
        assert_eq!(result["current_chain_proven"], false);
        assert_eq!(result["normal_admitted"], false);
        let pid = i32::try_from(result["child_pid"].as_u64().unwrap()).unwrap();
        let ledger = std::path::PathBuf::from(result["owned_ledger"].as_str().unwrap());
        eprintln!("FP005_GENUINE_OWNED_PROFILE64_CONTEXT={}", result);
        fixture.finish();
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1, "actual owned PID absent");
        assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
        assert!(!ledger.exists(), "actual owned ledger absent after consuming closure");
    }

    #[test]
    #[ignore = "Root-only retained localhost SBF profile64 55min first Goal/physical terminal/owned FULL/Stop-reopen, <=4200s"]
    fn actual_closed_owned_profile64_full_index_stop_reopen_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_long_history_profile64_for_test();
        let result = fixture.closed_owned_full_history_probe();
        assert_eq!(result["n"], 1);
        assert_eq!(result["bootstrap_finalized_receipts"], 6);
        assert_eq!(result["owned_signed_first_n"], 1);
        assert_eq!(result["retained_retry_n"], 1);
        assert_eq!(result["physical_send_receipt_n"], 1);
        assert_eq!(result["native_terminal_receipt_n"], 1);
        assert_eq!(result["native_postcondition_n"], 1);
        assert_eq!(result["owned_full_cut_n"], 1);
        assert_eq!(result["full_index_proven"], true);
        assert_eq!(result["post_index_non_index_rows_byte_exact"], true);
        assert_eq!(result["post_stop_six_business_digest_proven"], true);
        assert_eq!(result["post_reopen_six_business_digest_proven"], true);
        assert_eq!(result["live_foreign_full_incarnation_refused"], true);
        assert_eq!(result["stopped_full_issuer_refused"], true);
        assert_eq!(result["reopened_full_issuer_refused"], true);
        assert_eq!(result["issued_historical_data_retained"], true);
        assert_eq!(result["terminal_first_raw_fixture_proven"], true);
        assert_eq!(result["reopened_committed_records_retained"], true);
        assert_eq!(result["child_stopped_reaped"], true);
        assert_eq!(result["simulated_timeout_n"], 0);
        assert_eq!(result["simulated_wrong_ack_n"], 0);
        assert_eq!(result["full_historical_current"], false);
        assert_eq!(result["current_chain_proven"], false);
        assert_eq!(result["normal_admitted"], false);
        assert_eq!(result["full_cp4_proven"], false);
        eprintln!("FP005_GENUINE_OWNED_PROFILE64_FULL={}", result);
        fixture.finish();
    }
}

// Additive genuine fixed64 restart control; every prior Demo byte stays exact.
mod genuine_owned_profile64_restart_controls {
    use super::Bootstrap;

    #[test]
    #[ignore = "Root-only fresh localhost SBF fixed64 retained FIRST/context/empty union/restart; diagnostic total240s/restart35s; consuming closure"]
    fn actual_closed_owned_profile64_context_empty_union_restart_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_long_history_profile64_for_test();
        fixture.assert_bootstrap();
        let result = fixture.closed_owned_profile64_observation_probe();
        assert_eq!(result["n"], 1);
        assert_eq!(result["old_incarnation_refused"], true);
        assert_eq!(result["successor_reaped"], true);
        assert_eq!(result["historical_bank_proven"], false);
        assert_eq!(result["normal_admitted"], false);
        assert_eq!(result["ticks_per_slot"], 64);
        assert_eq!(result["stopped_refused"], true);
        assert_eq!(result["full_index_proven"], false);
        assert_eq!(result["current_chain_proven"], false);
        assert_ne!(result["original_pid"], result["successor_pid"], "actual fresh successor Child");
        let pids = [result["original_pid"].as_u64().unwrap(),
            result["successor_pid"].as_u64().unwrap()];
        let ledger = std::path::PathBuf::from(result["owned_ledger"].as_str().unwrap());
        eprintln!("FP005_GENUINE_OWNED_PROFILE64_OBSERVATION={}", result);
        fixture.finish();
        for pid in pids {
            let pid = i32::try_from(pid).unwrap();
            assert_eq!(unsafe { libc::kill(pid, 0) }, -1, "actual original/successor PID absent");
            assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
        }
        assert!(!ledger.exists(), "actual same owned ledger absent after consuming closure");
    }
}

// Additive Root-only genuine healthy unsigned pair; old Demo bytes remain exact.
mod genuine_owned_profile64_pair_short_controls {
    use super::Bootstrap;

    #[test]
    #[ignore = "Root-only genuine localhost SBF fixed64 pair arm/Start/early unsigned Advance/global census; diagnostic240s/external300s; consuming closure"]
    fn actual_closed_owned_profile64_pair_short_advance_and_cleanup() {
        let mut fixture = Bootstrap::new_closed_owned_long_history_profile64_for_test();
        // Calling assert_bootstrap would tick the index and invalidate the empty cut.
        let result = fixture.closed_owned_profile64_pair_short_probe();
        assert_eq!(result["n"], 1);
        assert_eq!(result["ticks_per_slot"], 64);
        assert_eq!(result["shared_census_run_count"], 2);
        assert_eq!(result["original_starts_n"], 2);
        assert_eq!(result["original_advances_n"], 2);
        assert_eq!(result["first_intents_n"], 0);
        assert_eq!(result["cursor"], 3);
        assert_eq!(result["healthy_unsigned_pair_proven"], true);
        assert_eq!(result["empty_index_unchanged"], true);
        assert_eq!(result["full_index_proven"], false);
        assert_eq!(result["current_chain_proven"], false);
        assert_eq!(result["signed_or_terminal_proven"], false);
        assert_eq!(result["normal_admitted"], false);
        let pid = i32::try_from(result["child_pid"].as_u64().unwrap()).unwrap();
        let ledger = std::path::PathBuf::from(result["owned_ledger"].as_str().unwrap());
        eprintln!("FP005_GENUINE_PAIR_SHORT={}", result);
        fixture.finish();
        assert_eq!(unsafe { libc::kill(pid, 0) }, -1, "actual original validator PID absent");
        assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ESRCH));
        assert!(!ledger.exists(), "actual sole owned ledger absent after consuming closure");
    }
}

// Source proposal only. Root measures a fresh long native envelope before run.
mod genuine_owned_profile64_pair_original_preparation_controls {
    use super::Bootstrap;
    #[test]
    #[ignore = "Root-only genuine localhost SBF, both Original firstGoal55min Advances then Fault preparation1; fresh measured native budget; consuming closure"]
    fn actual_closed_owned_profile64_pair_original_preparation_and_cleanup() {
        let mut fixture=Bootstrap::new_closed_owned_long_history_profile64_for_test();
        let result=fixture.closed_owned_profile64_pair_original_preparation_probe();
        assert_eq!(result["n"],1);assert_eq!(result["ticks_per_slot"],64);
        assert_eq!(result["shared_census_run_count"],2);assert_eq!(result["original_starts_n"],2);
        assert_eq!(result["original_advances_n"],2);assert_eq!(result["cursor"],7);
        assert!(result["first_intents_n"].as_u64().unwrap()>0);
        assert_eq!(result["preparations_n"],1);assert_eq!(result["lifecycle_preparation_proven"],true);
        for field in ["signed_n","send_n","terminal_n"] {assert_eq!(result[field],0);}
        for field in ["full_index_proven","current_chain_proven","normal_admitted"] {assert_eq!(result[field],false);}
        let pid=i32::try_from(result["child_pid"].as_u64().unwrap()).unwrap();
        let ledger=std::path::PathBuf::from(result["owned_ledger"].as_str().unwrap());
        eprintln!("FP005_PAIR_ORIGINAL_PREPARATION={}",result);
        fixture.finish();
        assert_eq!(unsafe {libc::kill(pid,0)},-1,"actual original validator PID absent");
        assert_eq!(std::io::Error::last_os_error().raw_os_error(),Some(libc::ESRCH));
        assert!(!ledger.exists(),"actual sole retained ledger absent after consuming closure");
    }
}

// Source proposal; Root qualifies short controls before one fresh long envelope.
mod genuine_owned_profile64_pair_original_signed_controls {
    use super::Bootstrap;
    #[test]
    #[ignore = "Root-only genuine localhost SBF both firstGoal55min Advances, two preparations, Fault Signed then Hero Signed then exact Fault retained retry; measured fresh envelope; consuming closure"]
    fn actual_closed_owned_profile64_pair_original_signed_and_cleanup() {
        let mut fixture=Bootstrap::new_closed_owned_long_history_profile64_for_test();
        let result=fixture.closed_owned_profile64_pair_original_signed_probe();
        assert_eq!(result["n"],1);assert_eq!(result["ticks_per_slot"],64);
        for field in ["shared_census_run_count","original_starts_n","original_advances_n","preparations_n","signed_n","transports_n","signing_calls"] {
            assert_eq!(result[field],2);
        }
        assert_eq!(result["retained_fault_retry_proven"],true);assert_eq!(result["cursor"],7);
        assert_eq!(result["signed_or_terminal_proven"],true);
        for field in ["send_n","terminal_n"] {assert_eq!(result[field],0);}
        for field in ["full_index_proven","current_chain_proven","normal_admitted"] {assert_eq!(result[field],false);}
        let pid=i32::try_from(result["child_pid"].as_u64().unwrap()).unwrap();
        let ledger=std::path::PathBuf::from(result["owned_ledger"].as_str().unwrap());
        eprintln!("FP005_PAIR_ORIGINAL_SIGNED={}",result);
        fixture.finish();
        assert_eq!(unsafe {libc::kill(pid,0)},-1,"actual original validator PID absent");
        assert_eq!(std::io::Error::last_os_error().raw_os_error(),Some(libc::ESRCH));
        assert!(!ledger.exists(),"actual sole retained ledger absent after consuming closure");
    }
}

// Prepared NORMAL seed/N3 controls. Synthetic public files, no runtime admission.
mod normal_seed_n3_controls {
    use crate::fp005_fixture::{main_launch::{LaunchSpec,PublicMaterial},root_setup::{self,Refusal,NORMAL_DB_RELATIVE}};
    use flashpoint_keeper::indexer::history;
    use sha2::{Digest,Sha256};
    use std::{fs,os::unix::fs::{PermissionsExt,symlink},path::PathBuf};
    struct Scratch(PathBuf);
    impl Scratch{
        fn new()->Self{
            let p=std::env::temp_dir().join(format!("fp005-normal-seed-cas-{}-{}",std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            fs::create_dir(&p).unwrap();fs::set_permissions(&p,fs::Permissions::from_mode(0o700)).unwrap();
            Self(fs::canonicalize(p).unwrap())
        }
        fn source(&self)->PathBuf{
            let p=self.0.join("pinned-source");fs::write(&p,b"synthetic-public-candidate").unwrap();
            fs::set_permissions(&p,fs::Permissions::from_mode(0o500)).unwrap();p
        }
        fn launch(&self)->LaunchSpec{LaunchSpec{binary:self.0.join("candidate"),candidate_sha256:Sha256::digest(b"synthetic-public-candidate").into(),
            cwd:self.0.clone(),owned_root:self.0.clone(),db_relative:NORMAL_DB_RELATIVE.into(),bind:"127.0.0.1:45123".into(),
            web_origin:"http://127.0.0.1:4173".into(),rpc_endpoint:"http://127.0.0.1:45124/".into()}}
    }
    impl Drop for Scratch{fn drop(&mut self){let _=fs::remove_dir_all(&self.0);}}
    #[test]
    fn one_candidate_copy_precedes_normal_db(){
        let s=Scratch::new();let source=s.source();let launch=s.launch();
        root_setup::copy_pinned_candidate_for_stage(&launch,&source,launch.candidate_sha256).unwrap();
        assert_eq!(fs::read(&launch.binary).unwrap(),b"synthetic-public-candidate");
        assert!(!s.0.join(NORMAL_DB_RELATIVE).exists());
        assert_eq!(root_setup::copy_pinned_candidate_for_stage(&launch,&source,launch.candidate_sha256),Err(Refusal::Candidate));
        assert!(!s.0.join(NORMAL_DB_RELATIVE).exists());
    }
    #[test]
    fn changed_pin_never_copies_or_opens_db(){
        let s=Scratch::new();let source=s.source();let launch=s.launch();let mut wrong=launch.candidate_sha256;wrong[0]^=1;
        assert_eq!(root_setup::copy_pinned_candidate_for_stage(&launch,&source,wrong),Err(Refusal::Candidate));
        assert!(!launch.binary.exists());assert!(!s.0.join(NORMAL_DB_RELATIVE).exists());
    }
    #[test]
    fn staged_candidate_has_independent_inode_and_bytes(){
        use std::os::unix::fs::MetadataExt;
        let s=Scratch::new();let source=s.source();let launch=s.launch();
        root_setup::copy_pinned_candidate_for_stage(&launch,&source,launch.candidate_sha256).unwrap();
        assert_ne!(fs::metadata(&source).unwrap().ino(),fs::metadata(&launch.binary).unwrap().ino());
        assert_eq!(fs::metadata(&source).unwrap().nlink(),1);
        assert_eq!(fs::metadata(&launch.binary).unwrap().nlink(),1);
        fs::set_permissions(&source,fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(&source,b"changed-public-source").unwrap();
        assert_eq!(fs::read(&launch.binary).unwrap(),b"synthetic-public-candidate");
    }
    #[test]
    fn occupied_destination_is_preserved(){
        let s=Scratch::new();let source=s.source();let launch=s.launch();fs::write(&launch.binary,b"foreign-existing-file").unwrap();
        assert_eq!(root_setup::copy_pinned_candidate_for_stage(&launch,&source,launch.candidate_sha256),Err(Refusal::Candidate));
        assert_eq!(fs::read(&launch.binary).unwrap(),b"foreign-existing-file");assert!(!s.0.join(NORMAL_DB_RELATIVE).exists());
    }
    #[test]
    fn source_symlink_and_hardlink_refused(){
        let s=Scratch::new();let source=s.source();let launch=s.launch();let link=s.0.join("source-link");symlink(&source,&link).unwrap();
        assert_eq!(root_setup::copy_pinned_candidate_for_stage(&launch,&link,launch.candidate_sha256),Err(Refusal::Candidate));
        fs::remove_file(link).unwrap();fs::hard_link(&source,s.0.join("source-hardlink")).unwrap();
        assert_eq!(root_setup::copy_pinned_candidate_for_stage(&launch,&source,launch.candidate_sha256),Err(Refusal::Candidate));
        assert!(!launch.binary.exists());assert!(!s.0.join(NORMAL_DB_RELATIVE).exists());
    }
    fn public(s:&Scratch)->PublicMaterial{
        let raw_genesis=b"synthetic-public-genesis".to_vec();let pin=Sha256::digest(&raw_genesis).into();
        PublicMaterial{raw_genesis,raw_catalog:b"synthetic-catalog".to_vec(),
            raw_reconstructions:vec![("research/fp005/reconstructions/synthetic-2026.json".into(),b"synthetic-rows".to_vec())],
            raw_config:b"synthetic-public-config".to_vec(),expected_genesis_sha256:pin,
            origin:history::OriginManifest{version:1,genesis:[1;32],program:[2;32],usdc_mint:[3;32],abi_digest:[4;32],origin_slot:0,origin_signature:None,
                proof:history::OriginProof::ControlledLocalGenesisArtifact{elf_digest:[5;32],genesis_config_digest:[1;32],
                    initial_census_digest:history::initial_census_digest(),public_genesis:history::PublicGenesisArtifact{path:s.0.join("source.bin"),raw_sha256:pin,byte_length:24}}},
            profile_endpoint:s.launch().rpc_endpoint,admin:[6;32],treasury:[7;32],fee_payer:[6;32]}
    }
    #[test]
    fn copied_public_fields_cannot_change_seed_binding(){
        let s=Scratch::new();let baseline=public(&s);assert!(root_setup::public_material_matches(&baseline,&baseline));
        for field in 0..10{let mut wrong=public(&s);match field{
            0=>wrong.raw_genesis[0]^=1,1=>wrong.raw_catalog[0]^=1,2=>wrong.raw_reconstructions[0].1[0]^=1,
            3=>wrong.raw_config[0]^=1,4=>wrong.expected_genesis_sha256[0]^=1,5=>wrong.origin.genesis[0]^=1,
            6=>wrong.profile_endpoint.push('x'),7=>wrong.admin[0]^=1,8=>wrong.treasury[0]^=1,9=>wrong.fee_payer[0]^=1,_=>unreachable!()};
            assert!(!root_setup::public_material_matches(&baseline,&wrong),"public DATA field {field}");}
    }
    #[test]
    fn actual_selected_native_url_is_permitted_without_proxy_repin(){
        let s=Scratch::new();let launch=s.launch();let shape=root_setup::native_launch_shape(&launch).unwrap();
        assert!(shape.env_clear&&shape.stdin_null&&shape.new_process_group);assert_eq!(shape.argv,launch.public_argv());
        let mut wrong=launch;wrong.rpc_endpoint="https://api.devnet.solana.com".into();
        assert_eq!(root_setup::native_launch_shape(&wrong),Err(Refusal::WebDependency));
    }
    #[test]
    fn public_treasury_uses_distinct_same_ram_seed_and_profile_join(){
        use solana_signer::Signer;
        let roles=crate::fp005_fixture::BootstrapRoles::new();
        let mint=solana_pubkey::Pubkey::new_unique();
        let expected=roles.expected(mint);
        let admin=roles.admin.pubkey().to_bytes();let treasury=roles.treasury.pubkey().to_bytes();
        assert_ne!(admin,treasury);
        root_setup::seed_role_binding(expected.admin,expected.rent_refund_to,admin,treasury).unwrap();
        for (profile_admin,profile_treasury,native_admin,native_treasury) in [
            (admin,admin,admin,treasury),(treasury,treasury,admin,treasury),
            (admin,treasury,admin,admin),(admin,treasury,treasury,admin)]{
            assert_eq!(root_setup::seed_role_binding(profile_admin,profile_treasury,native_admin,native_treasury),Err(Refusal::History));
        }
    }

}
