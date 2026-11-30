//! Typed receipt decoding and chain-scoped event identities.
//! Durability, finality promotion and duplicate/conflict policy belong to Store.
pub mod accounting;
pub mod census;
pub mod codec;
pub mod history;
pub mod outcome;
pub mod read_api;
pub mod reconcile;
pub mod run;
pub mod store;
pub mod transaction;

use crate::rpc::{Commitment, HashBytes, PubkeyBytes, SignatureBytes};
use codec::{DecodedEvent, EventEnvelope};
use serde_json::Value;

#[derive(Clone, Debug)]
pub struct ReceiptContext {
    pub genesis: HashBytes,
    pub program: PubkeyBytes,
    pub signature: SignatureBytes,
    pub slot: u64,
    pub block_hash: Option<HashBytes>,
    pub context_slot: Option<u64>,
    pub commitment: Commitment,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PhysicalEventKey {
    pub genesis: HashBytes,
    pub program: PubkeyBytes,
    pub signature: SignatureBytes,
    pub outer_index: u16,
    pub inner_ordinal: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SemanticEventKey {
    Market {
        market: PubkeyBytes,
        event_seq: u64,
    },
    Subject {
        subject: PubkeyBytes,
        subject_seq: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservationKey {
    pub physical: PhysicalEventKey,
    pub observed_slot: u64,
    pub block_hash: HashBytes,
    pub commitment: Commitment,
    pub context_slot: u64,
    pub payload_digest: HashBytes,
}

#[derive(Debug)]
pub struct IndexedEvent {
    pub physical: PhysicalEventKey,
    pub semantic: SemanticEventKey,
    pub observation: ObservationKey,
    pub decoded: DecodedEvent,
    /// Exact admitted CPI frame retained for durable replay and rebuild.
    pub wire: Vec<u8>,
}

#[derive(Debug)]
pub struct DecodedReceipt {
    pub version: transaction::TransactionVersion,
    pub slot: u64,
    pub block_time: Option<i64>,
    pub success: bool,
    pub events: Vec<IndexedEvent>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReceiptError {
    UnknownContext,
    Transaction(transaction::TransactionError),
    Event(codec::DecodeError),
    EnvelopeSlotMismatch,
    FinalizedConflict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReplayRelation {
    Distinct,
    Duplicate,
    PendingObservation,
}

/// A pure admission decision used by the durable Store owner. Confirmed forks
/// are observations to retract/promote, never finalized identity conflicts.
pub fn classify_replay(
    existing: &IndexedEvent,
    incoming: &IndexedEvent,
) -> Result<ReplayRelation, ReceiptError> {
    let same_chain = existing.physical.genesis == incoming.physical.genesis
        && existing.physical.program == incoming.physical.program;
    if !same_chain
        || (existing.physical != incoming.physical && existing.semantic != incoming.semantic)
    {
        return Ok(ReplayRelation::Distinct);
    }
    let before = &existing.observation;
    let after = &incoming.observation;
    if before.commitment != Commitment::Finalized || after.commitment != Commitment::Finalized {
        return Ok(if before == after {
            ReplayRelation::Duplicate
        } else {
            ReplayRelation::PendingObservation
        });
    }
    if before.payload_digest != after.payload_digest
        || before.observed_slot != after.observed_slot
        || before.block_hash != after.block_hash
    {
        return Err(ReceiptError::FinalizedConflict);
    }
    Ok(ReplayRelation::Duplicate)
}

/// Decode one observation without mutating a cursor or a projection. The caller
/// must bind the requested slot, block identity and commitment to a coherent RPC
/// observation; getTransaction's recentBlockhash is not the containing block.
pub fn decode_receipt(
    value: &Value,
    context: &ReceiptContext,
) -> Result<DecodedReceipt, ReceiptError> {
    if context.commitment == Commitment::Processed {
        return Err(ReceiptError::UnknownContext);
    }
    let block_hash = context.block_hash.ok_or(ReceiptError::UnknownContext)?;
    let context_slot = context.context_slot.ok_or(ReceiptError::UnknownContext)?;
    if context_slot < context.slot {
        return Err(ReceiptError::UnknownContext);
    }
    let receipt =
        transaction::decode_transaction(value, &context.signature, context.slot, &context.program)
            .map_err(ReceiptError::Transaction)?;
    let mut events = Vec::with_capacity(receipt.events.len());
    for event in receipt.events {
        let decoded = codec::decode_event(&event.data).map_err(ReceiptError::Event)?;
        let (semantic, slot) = match decoded.envelope {
            EventEnvelope::Market {
                market,
                event_seq,
                slot,
                ..
            } => (SemanticEventKey::Market { market, event_seq }, slot),
            EventEnvelope::Subject {
                subject,
                subject_seq,
                slot,
                ..
            } => (
                SemanticEventKey::Subject {
                    subject,
                    subject_seq,
                },
                slot,
            ),
        };
        if slot != receipt.slot {
            return Err(ReceiptError::EnvelopeSlotMismatch);
        }
        let physical = PhysicalEventKey {
            genesis: context.genesis,
            program: context.program,
            signature: context.signature,
            outer_index: event.outer_index,
            inner_ordinal: event.inner_ordinal,
        };
        let observation = ObservationKey {
            physical: physical.clone(),
            observed_slot: receipt.slot,
            block_hash,
            commitment: context.commitment,
            context_slot,
            payload_digest: decoded.payload_digest,
        };
        events.push(IndexedEvent {
            physical,
            semantic,
            observation,
            decoded,
            wire: event.data,
        });
    }
    Ok(DecodedReceipt {
        version: receipt.version,
        slot: receipt.slot,
        block_time: receipt.block_time,
        success: receipt.success,
        events,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use anchor_lang::{AnchorSerialize, Discriminator};
    use market_client::events::{MarketEnvelope, Paused};
    use serde_json::{json, Value};

    fn encoded(bytes: &[u8]) -> String {
        bs58::encode(bytes).into_string()
    }

    fn fixture(event_slot: u64) -> Value {
        let program = [2; 32];
        let authority = anchor_lang::prelude::Pubkey::find_program_address(
            &[b"__event_authority"],
            &anchor_lang::prelude::Pubkey::new_from_array(program),
        )
        .0
        .to_bytes();
        let mut events = Vec::new();
        for seq in [1, 2] {
            let event = Paused {
                envelope: MarketEnvelope {
                    schema_version: 1,
                    market: [7; 32].into(),
                    event_seq: seq,
                    slot: event_slot,
                    unix_ts: 123,
                },
            };
            let mut bytes = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
            bytes.extend_from_slice(Paused::DISCRIMINATOR);
            event.serialize(&mut bytes).unwrap();
            events.push(json!({"programIdIndex":1,"accounts":[2],
                "data":encoded(&bytes),"stackHeight":2}));
        }
        json!({"version":"legacy","slot":42,"blockTime":123,
            "transaction":{"signatures":[encoded(&[1;64])],"message":{
                "header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,
                    "numReadonlyUnsignedAccounts":2},
                "accountKeys":[encoded(&[3;32]),encoded(&program),encoded(&authority)],
                "recentBlockhash":encoded(&[4;32]),
                "instructions":[{"programIdIndex":1,"accounts":[2],"data":""}]}},
            "meta":{"err":null,"innerInstructions":[{"index":0,"instructions":events}]}})
    }

    fn context(commitment: crate::rpc::Commitment) -> ReceiptContext {
        ReceiptContext {
            genesis: [8; 32],
            program: [2; 32],
            signature: [1; 64],
            slot: 42,
            block_hash: Some([9; 32]),
            context_slot: Some(43),
            commitment,
        }
    }

    #[test]
    fn physical_and_semantic_keys_preserve_all_events() {
        let result =
            decode_receipt(&fixture(42), &context(crate::rpc::Commitment::Finalized)).unwrap();
        assert!(result.success);
        assert_eq!(result.events.len(), 2);
        let first = &result.events[0];
        let second = &result.events[1];
        assert_eq!(first.physical.genesis, [8; 32]);
        assert_eq!(first.physical.program, [2; 32]);
        assert_eq!(first.physical.signature, [1; 64]);
        assert_eq!(first.physical.outer_index, 0);
        assert_eq!(first.physical.inner_ordinal, 0);
        assert_eq!(second.physical.inner_ordinal, 1);
        assert_ne!(first.physical, second.physical);
        assert_eq!(
            first.semantic,
            SemanticEventKey::Market {
                market: [7; 32],
                event_seq: 1
            }
        );
        assert_eq!(
            second.semantic,
            SemanticEventKey::Market {
                market: [7; 32],
                event_seq: 2
            }
        );
        assert_ne!(
            first.observation.payload_digest,
            second.observation.payload_digest
        );
        use sha2::Digest;
        assert_eq!(&first.wire[..8], anchor_lang::event::EVENT_IX_TAG_LE);
        assert_eq!(
            <[u8; 32]>::from(sha2::Sha256::digest(&first.wire)),
            first.observation.payload_digest
        );
    }

    #[test]
    fn confirmed_observation_is_fork_scoped() {
        let mut pending = context(crate::rpc::Commitment::Confirmed);
        let before = decode_receipt(&fixture(42), &pending).unwrap();
        pending.block_hash = Some([10; 32]);
        let after = decode_receipt(&fixture(42), &pending).unwrap();
        let finalized =
            decode_receipt(&fixture(42), &context(crate::rpc::Commitment::Finalized)).unwrap();
        assert_eq!(before.events[0].physical, after.events[0].physical);
        assert_ne!(before.events[0].observation, after.events[0].observation);
        assert_eq!(before.events[0].physical, finalized.events[0].physical);
        assert_ne!(
            before.events[0].observation,
            finalized.events[0].observation
        );
    }

    #[test]
    fn finalized_replay_noop_and_conflict_are_distinct_from_pending_forks() {
        let ctx = context(crate::rpc::Commitment::Finalized);
        let original = decode_receipt(&fixture(42), &ctx).unwrap();
        let mut later_context = ctx.clone();
        later_context.context_slot = Some(44);
        let duplicate = decode_receipt(&fixture(42), &later_context).unwrap();
        assert_eq!(
            classify_replay(&original.events[0], &duplicate.events[0]).unwrap(),
            ReplayRelation::Duplicate
        );
        assert_eq!(
            classify_replay(&original.events[0], &original.events[1]).unwrap(),
            ReplayRelation::Distinct
        );
        let mut other_block = ctx.clone();
        other_block.block_hash = Some([10; 32]);
        let competing = decode_receipt(&fixture(42), &other_block).unwrap();
        assert_eq!(
            classify_replay(&original.events[0], &competing.events[0]),
            Err(ReceiptError::FinalizedConflict)
        );
        other_block.commitment = crate::rpc::Commitment::Confirmed;
        let pending = decode_receipt(&fixture(42), &other_block).unwrap();
        assert_eq!(
            classify_replay(&pending.events[0], &original.events[0]).unwrap(),
            ReplayRelation::PendingObservation
        );
        let mut changed_payload = fixture(42);
        let data = changed_payload["meta"]["innerInstructions"][0]["instructions"][0]["data"]
            .as_str()
            .unwrap();
        let mut bytes = bs58::decode(data).into_vec().unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        changed_payload["meta"]["innerInstructions"][0]["instructions"][0]["data"] =
            json!(encoded(&bytes));
        let competing = decode_receipt(&changed_payload, &ctx).unwrap();
        assert_eq!(
            classify_replay(&original.events[0], &competing.events[0]),
            Err(ReceiptError::FinalizedConflict)
        );
    }

    #[test]
    fn missing_block_context_and_processed_stay_unknown() {
        let base = context(crate::rpc::Commitment::Confirmed);
        let mut missing_hash = base.clone();
        missing_hash.block_hash = None;
        let mut missing_context = base.clone();
        missing_context.context_slot = None;
        let mut stale = base.clone();
        stale.context_slot = Some(41);
        let processed = context(crate::rpc::Commitment::Processed);
        for ctx in [missing_hash, missing_context, stale, processed] {
            assert!(decode_receipt(&fixture(42), &ctx).is_err());
        }
    }

    #[test]
    fn envelope_slot_mismatch_and_failed_cpi_do_not_enter_history() {
        let ctx = context(crate::rpc::Commitment::Finalized);
        assert!(decode_receipt(&fixture(41), &ctx).is_err());
        let mut failed = fixture(42);
        failed["meta"]["err"] = json!({"InstructionError":[0,{"Custom":1}]});
        let result = decode_receipt(&failed, &ctx).unwrap();
        assert!(!result.success);
        assert!(result.events.is_empty());
    }
}

pub mod origin_artifact;
