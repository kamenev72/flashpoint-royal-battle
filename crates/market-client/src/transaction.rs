//! One host-only owner for bounded legacy packet checks and signed restoration.

use anchor_lang::prelude::Pubkey;
use anchor_lang::{InstructionData, ToAccountMetas};
use base64::{engine::general_purpose::STANDARD, Engine};
use bincode::Options;
use solana_compute_budget_interface::ComputeBudgetInstruction;
use solana_hash::Hash;
use solana_instruction::Instruction;
use solana_message::Message;
use solana_packet::PACKET_DATA_SIZE;
use solana_signature::Signature;
use solana_signer::{Signer, SignerError};
use solana_transaction::{sanitized::SanitizedTransaction, Transaction, TransactionError};
use std::collections::HashSet;

#[derive(Debug, PartialEq, Eq)]
pub struct PacketTooLarge {
    pub actual_bytes: usize,
    pub max_bytes: usize,
}

#[derive(Debug)]
pub enum LegacyBuildError {
    UnknownCuShape(String),
    Signing(SignerError),
    SignatureVerification(TransactionError),
    Serialization(bincode::Error),
    Deserialization(bincode::Error),
    PacketTooLarge(PacketTooLarge),
    InvalidPacketLayout,
    InvalidMessage,
    NonCanonicalPacket,
    MessageMismatch,
}

/// Private fields keep the signed, checked transaction tied to its exact bytes.
#[derive(Debug)]
pub struct CheckedLegacyTransaction {
    transaction: Transaction,
    packet_bytes: Vec<u8>,
}

impl CheckedLegacyTransaction {
    pub fn transaction(&self) -> &Transaction {
        &self.transaction
    }

    pub fn packet_bytes(&self) -> &[u8] {
        &self.packet_bytes
    }

    pub fn signature(&self) -> &Signature {
        &self.transaction.signatures[0]
    }

    pub fn packet_base64(&self) -> String {
        STANDARD.encode(&self.packet_bytes)
    }

    /// Consume the checked packet for a VM send without exposing mutable fields.
    pub fn into_transaction(self) -> Transaction {
        self.transaction
    }
}

/// Owned canonical unsigned structure tied to the caller's expected fee payer.
/// This snapshot does not establish financial intent, freshness or admission.
#[derive(Debug)]
pub struct CheckedUnsignedLegacyTransaction {
    transaction: Transaction,
    packet_bytes: Vec<u8>,
}

impl CheckedUnsignedLegacyTransaction {
    pub fn transaction(&self) -> &Transaction {
        &self.transaction
    }

    pub fn packet_bytes(&self) -> &[u8] {
        &self.packet_bytes
    }
}

fn check_size(actual_bytes: usize) -> Result<(), LegacyBuildError> {
    if actual_bytes > PACKET_DATA_SIZE {
        Err(LegacyBuildError::PacketTooLarge(PacketTooLarge {
            actual_bytes,
            max_bytes: PACKET_DATA_SIZE,
        }))
    } else {
        Ok(())
    }
}

/// Bound the SDK short-vector allocations without constructing a second message.
/// The SDK remains the semantic decoder, sanitizer and canonical serializer.
fn check_wire_bounds(bytes: &[u8]) -> Result<(), LegacyBuildError> {
    struct Cursor<'a> {
        bytes: &'a [u8],
        offset: usize,
    }
    impl Cursor<'_> {
        fn take(&mut self, len: usize) -> Result<&[u8], LegacyBuildError> {
            let end = self
                .offset
                .checked_add(len)
                .filter(|end| *end <= self.bytes.len())
                .ok_or(LegacyBuildError::InvalidPacketLayout)?;
            let slice = &self.bytes[self.offset..end];
            self.offset = end;
            Ok(slice)
        }

        fn vector_len(&mut self, element_min_size: usize) -> Result<usize, LegacyBuildError> {
            let mut len = 0usize;
            for index in 0..3 {
                let byte = self.take(1)?[0];
                if (index == 2 && byte > 3) || (index > 0 && byte == 0) {
                    return Err(LegacyBuildError::InvalidPacketLayout);
                }
                len |= usize::from(byte & 0x7f) << (index * 7);
                if byte & 0x80 == 0 {
                    if len > (self.bytes.len() - self.offset) / element_min_size {
                        return Err(LegacyBuildError::InvalidPacketLayout);
                    }
                    return Ok(len);
                }
            }
            Err(LegacyBuildError::InvalidPacketLayout)
        }
    }
    let mut cursor = Cursor { bytes, offset: 0 };
    let signatures = cursor.vector_len(64)?;
    cursor.take(signatures * 64)?;
    // A high bit in the first header byte denotes a versioned message.
    if cursor.take(3)?[0] & 0x80 != 0 {
        return Err(LegacyBuildError::InvalidPacketLayout);
    }
    let accounts = cursor.vector_len(32)?;
    cursor.take(accounts * 32)?;
    cursor.take(32)?; // recent_blockhash
    let instructions = cursor.vector_len(3)?;
    for _ in 0..instructions {
        cursor.take(1)?; // program_id_index
        let accounts = cursor.vector_len(1)?;
        cursor.take(accounts)?;
        let data = cursor.vector_len(1)?;
        cursor.take(data)?;
    }
    if cursor.offset != bytes.len() {
        return Err(LegacyBuildError::InvalidPacketLayout);
    }
    Ok(())
}

fn decode_bounded_legacy_transaction(packet_bytes: &[u8]) -> Result<Transaction, LegacyBuildError> {
    check_size(packet_bytes.len())?;
    // Bincode's read limit alone does not bound short_vec's capacity reservation.
    check_wire_bounds(packet_bytes)?;
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(PACKET_DATA_SIZE as u64)
        .reject_trailing_bytes()
        .deserialize(packet_bytes)
        .map_err(LegacyBuildError::Deserialization)
}

fn verify_transaction(transaction: &Transaction) -> Result<(), LegacyBuildError> {
    // Transaction::verify zips signatures with keys and accepts an empty set.
    // A complete legacy packet must have exactly the required signer count.
    let required = usize::from(transaction.message.header.num_required_signatures);
    if required == 0 || required >= 128 || transaction.signatures.len() != required {
        return Err(LegacyBuildError::InvalidMessage);
    }
    SanitizedTransaction::try_from_legacy_transaction(transaction.clone(), &HashSet::new())
        .map_err(|_| LegacyBuildError::InvalidMessage)?;
    transaction
        .verify()
        .map_err(LegacyBuildError::SignatureVerification)
}

/// Construct the immutable SDK message from explicit public inputs only.
/// The CU limit and price instructions precede the caller's instructions.
pub fn expected_message(
    blockhash: Hash,
    fee_payer: &Pubkey,
    instructions: &[Instruction],
    compute_unit_limit: u32,
    compute_unit_price_micro_lamports: u64,
) -> Message {
    let mut all_instructions = Vec::with_capacity(instructions.len() + 2);
    all_instructions.push(ComputeBudgetInstruction::set_compute_unit_limit(
        compute_unit_limit,
    ));
    all_instructions.push(ComputeBudgetInstruction::set_compute_unit_price(
        compute_unit_price_micro_lamports,
    ));
    all_instructions.extend_from_slice(instructions);

    Message::new_with_blockhash(&all_instructions, Some(fee_payer), &blockhash)
}

/// Build a legacy packet using only the caller's explicit blockhash and signers.
/// `other_signers` excludes the payer; duplicate public keys are coalesced.
pub fn build_legacy_transaction(
    blockhash: Hash,
    fee_payer: &dyn Signer,
    other_signers: &[&dyn Signer],
    instructions: &[Instruction],
    compute_unit_limit: u32,
    compute_unit_price_micro_lamports: u64,
) -> Result<CheckedLegacyTransaction, LegacyBuildError> {
    let message = expected_message(
        blockhash,
        &fee_payer.pubkey(),
        instructions,
        compute_unit_limit,
        compute_unit_price_micro_lamports,
    );
    let mut transaction = Transaction::new_unsigned(message);
    let mut signers = Vec::with_capacity(other_signers.len() + 1);
    signers.push(fee_payer);
    for signer in other_signers {
        if !signers
            .iter()
            .any(|known| known.pubkey() == signer.pubkey())
        {
            signers.push(*signer);
        }
    }
    transaction
        .try_sign(&signers, blockhash)
        .map_err(LegacyBuildError::Signing)?;
    verify_transaction(&transaction)?;
    let packet_bytes = bincode::serialize(&transaction).map_err(LegacyBuildError::Serialization)?;
    check_size(packet_bytes.len())?;
    Ok(CheckedLegacyTransaction {
        transaction,
        packet_bytes,
    })
}

/// Build a packet with the unchanged local measured limit for a known shape.
pub fn build_measured_legacy_transaction(
    blockhash: Hash,
    fee_payer: &dyn Signer,
    other_signers: &[&dyn Signer],
    instructions: &[Instruction],
    shape: &str,
    compute_unit_price_micro_lamports: u64,
) -> Result<CheckedLegacyTransaction, LegacyBuildError> {
    let compute_unit_limit = crate::cu::requested_limit(shape)
        .ok_or_else(|| LegacyBuildError::UnknownCuShape(shape.into()))?;
    build_legacy_transaction(
        blockhash,
        fee_payer,
        other_signers,
        instructions,
        compute_unit_limit,
        compute_unit_price_micro_lamports,
    )
}

/// Restore only a canonical, fully signed legacy packet for the expected message.
/// No signing or blockhash replacement occurs at this restart boundary.
pub fn restore_legacy_transaction(
    packet_bytes: &[u8],
    expected_message: &Message,
) -> Result<CheckedLegacyTransaction, LegacyBuildError> {
    let transaction = decode_bounded_legacy_transaction(packet_bytes)?;
    verify_transaction(&transaction)?;
    let canonical = bincode::serialize(&transaction).map_err(LegacyBuildError::Serialization)?;
    if canonical != packet_bytes {
        return Err(LegacyBuildError::NonCanonicalPacket);
    }
    if &transaction.message != expected_message {
        return Err(LegacyBuildError::MessageMismatch);
    }
    Ok(CheckedLegacyTransaction {
        transaction,
        packet_bytes: canonical,
    })
}

/// Check canonical bounded legacy structure with one unsigned, writable payer.
/// This boundary neither verifies signatures nor grants financial intent.
pub fn check_unsigned_legacy_transaction(
    packet_bytes: &[u8],
    expected_fee_payer: &Pubkey,
) -> Result<CheckedUnsignedLegacyTransaction, LegacyBuildError> {
    let transaction = decode_bounded_legacy_transaction(packet_bytes)?;
    if transaction.message.header.num_required_signatures != 1
        || transaction.signatures.len() != 1
        || transaction.message.header.num_readonly_signed_accounts != 0
        || transaction.message.account_keys.first() != Some(expected_fee_payer)
        || transaction.signatures[0] != Signature::default()
        || transaction.message.has_duplicates()
    {
        return Err(LegacyBuildError::InvalidMessage);
    }
    SanitizedTransaction::try_from_legacy_transaction(transaction.clone(), &HashSet::new())
        .map_err(|_| LegacyBuildError::InvalidMessage)?;
    let canonical = bincode::serialize(&transaction).map_err(LegacyBuildError::Serialization)?;
    if canonical != packet_bytes {
        return Err(LegacyBuildError::NonCanonicalPacket);
    }
    Ok(CheckedUnsignedLegacyTransaction {
        transaction,
        packet_bytes: canonical,
    })
}

/// Provisional local request, pending the actual SBF race measurement.
/// This is not a measured target-network CU shape.
pub const FENCE_COMPUTE_UNIT_LIMIT: u32 = 60_000;

/// Identity and CAS state from the caller's validated finalized snapshot.
/// The on-chain Config remains the owner of pauser authorization.
#[derive(Clone, Copy, Debug)]
pub struct FenceContext {
    pub config: Pubkey,
    pub market: Pubkey,
    pub pauser_authority: Pubkey,
    pub expected_lifecycle_seq: u64,
}

impl FenceContext {
    /// Generate the existing ABI's exact atomic revocation, never a standalone Resume.
    pub fn instructions(&self) -> [Instruction; 2] {
        let event_authority = Pubkey::find_program_address(&[b"__event_authority"], &crate::ID).0;
        [
            Instruction {
                program_id: crate::ID,
                accounts: crate::accounts::Resume {
                    config: self.config,
                    market: self.market,
                    pauser: self.pauser_authority,
                    event_authority,
                    program: crate::ID,
                }
                .to_account_metas(None),
                data: crate::instruction::Resume {
                    expected_lifecycle_seq: self.expected_lifecycle_seq,
                }
                .data(),
            },
            Instruction {
                program_id: crate::ID,
                accounts: crate::accounts::Pause {
                    config: self.config,
                    market: self.market,
                    pauser: self.pauser_authority,
                    event_authority,
                    program: crate::ID,
                }
                .to_account_metas(None),
                data: crate::instruction::Pause {}.data(),
            },
        ]
    }
}

/// Inspect any signed checked packet, including a restored packet, for the exact fence.
/// SDK message equality includes account order, privileges, CAS bytes, budget and
/// every instruction, so split, extra-action and alternate-role packets are refused.
pub fn validate_fence_transaction(
    checked: &CheckedLegacyTransaction,
    context: &FenceContext,
    compute_unit_price_micro_lamports: u64,
) -> Result<(), LegacyBuildError> {
    let message = &checked.transaction().message;
    let payer = message
        .account_keys
        .first()
        .ok_or(LegacyBuildError::InvalidMessage)?;
    let expected = expected_message(
        message.recent_blockhash,
        payer,
        &context.instructions(),
        FENCE_COMPUTE_UNIT_LIMIT,
        compute_unit_price_micro_lamports,
    );
    if message != &expected {
        return Err(LegacyBuildError::MessageMismatch);
    }
    Ok(())
}

/// Sign one revocation fence through the same checked legacy builder as all senders.
/// A source-invalid old packet stays immutable; this function does not cancel it.
pub fn build_fence_transaction(
    blockhash: Hash,
    fee_payer: &dyn Signer,
    pauser: &dyn Signer,
    context: &FenceContext,
    compute_unit_price_micro_lamports: u64,
) -> Result<CheckedLegacyTransaction, LegacyBuildError> {
    if pauser.try_pubkey().map_err(LegacyBuildError::Signing)? != context.pauser_authority {
        return Err(LegacyBuildError::MessageMismatch);
    }
    let checked = build_legacy_transaction(
        blockhash,
        fee_payer,
        &[pauser],
        &context.instructions(),
        FENCE_COMPUTE_UNIT_LIMIT,
        compute_unit_price_micro_lamports,
    )?;
    validate_fence_transaction(&checked, context, compute_unit_price_micro_lamports)?;
    Ok(checked)
}
