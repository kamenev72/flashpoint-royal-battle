//! Index namespace owned by the keeper Store and its existing writer lease.
use super::{
    decode_receipt,
    outcome::{classify_receipt, ValidationMode},
    ReceiptContext, SemanticEventKey,
};
use crate::rpc::Commitment;
use crate::store::{self, digest_bytes, encode_u64, Result, Store, StoreError};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexBinding {
    pub genesis: [u8; 32],
    pub program: [u8; 32],
    pub abi_digest: [u8; 32],
    pub manifest_digest: [u8; 32],
}

const EXTERNAL_FRONTIER_VERSION: u16 = 1;
const EXTERNAL_FRONTIER_KEY: &str = "external_origin_frontier";
const MAX_EXTERNAL_FRONTIER_BYTES: usize = 65_536;
pub(crate) const MAX_RETAINED_RECEIPTS: usize = 20_000;
pub(crate) const MAX_RETAINED_RECEIPT_BYTES: usize = 64 * 1024 * 1024;

/// Compact public declaration, not a decoded bootstrap effect or proof.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalBootstrapLocator {
    signature: Vec<u8>,
    #[serde(with = "decimal_u64")]
    slot: u64,
    block_hash: [u8; 32],
    transaction_ordinal: u32,
    outer_index: u16,
    inner_ordinal: Option<u16>,
}
impl ExternalBootstrapLocator {
    pub fn new(
        signature: [u8; 64],
        slot: u64,
        block_hash: [u8; 32],
        transaction_ordinal: u32,
        outer_index: u16,
        inner_ordinal: Option<u16>,
    ) -> Self {
        Self {
            signature: signature.to_vec(),
            slot,
            block_hash,
            transaction_ordinal,
            outer_index,
            inner_ordinal,
        }
    }
}

/// Expected source identity supplied by admission. Storing it grants no authority.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalOriginDeclaration {
    pub source_digest: [u8; 32],
    pub runtime_digest: [u8; 32],
    pub elf_digest: [u8; 32],
    pub bootstrap_locators: Vec<ExternalBootstrapLocator>,
    #[serde(with = "decimal_u64")]
    pub pinned_slot: u64,
    pub pinned_block_hash: [u8; 32],
    pub census_digest: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalFrontierPhase {
    HashGenesis,
    WalkBlocks,
    AwaitingProof,
}

/// Caller-decoded block observation. It carries no bootstrap or coverage proof.
#[derive(Clone, Debug)]
pub struct ExternalBlockChunk {
    pub slot: u64,
    pub block_hash: [u8; 32],
    pub parent_slot: u64,
    pub previous_block_hash: [u8; 32],
    pub raw_digest: [u8; 32],
    pub transaction_count: u32,
    pub first_ordinal: u32,
    pub next_ordinal: u32,
    pub relevant_receipts: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalPartialBlock {
    #[serde(with = "decimal_u64")]
    slot: u64,
    block_hash: [u8; 32],
    #[serde(with = "decimal_u64")]
    parent_slot: u64,
    previous_block_hash: [u8; 32],
    raw_digest: [u8; 32],
    transaction_count: u32,
    next_ordinal: u32,
}
impl ExternalPartialBlock {
    pub fn next_ordinal(&self) -> u32 {
        self.next_ordinal
    }
    pub fn raw_digest(&self) -> [u8; 32] {
        self.raw_digest
    }
    pub fn transaction_count(&self) -> u32 {
        self.transaction_count
    }
    fn matches(&self, c: &ExternalBlockChunk) -> bool {
        self.slot == c.slot
            && self.block_hash == c.block_hash
            && self.parent_slot == c.parent_slot
            && self.previous_block_hash == c.previous_block_hash
            && self.raw_digest == c.raw_digest
            && self.transaction_count == c.transaction_count
            && self.next_ordinal == c.first_ordinal
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FrozenIndexPrefix {
    #[serde(with = "decimal_u64")]
    watermark: u64,
    cursor_digest: [u8; 32],
    coverage_digest: [u8; 32],
    census_digest: [u8; 32],
    vaults_digest: [u8; 32],
}
impl FrozenIndexPrefix {
    fn from_snapshot(s: &IndexSnapshot) -> Self {
        Self {
            watermark: s.watermark,
            cursor_digest: digest_bytes(&s.cursor),
            coverage_digest: digest_bytes(&s.coverage),
            census_digest: digest_bytes(&s.census),
            vaults_digest: digest_bytes(&s.vaults),
        }
    }
    fn matches_batch(&self, b: &IndexBatch) -> bool {
        self.watermark == b.watermark
            && self.cursor_digest == digest_bytes(&b.cursor)
            && self.coverage_digest == digest_bytes(&b.coverage)
            && self.census_digest == digest_bytes(&b.census)
            && self.vaults_digest == digest_bytes(&b.vaults)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExternalFrontierWire {
    version: u16,
    binding: IndexBinding,
    declaration: ExternalOriginDeclaration,
    genesis_artifact_digest: [u8; 32],
    programdata: [u8; 32],
    slot_zero: super::origin_artifact::SlotZeroCursor,
    genesis_anchor: Option<[u8; 32]>,
    phase: ExternalFrontierPhase,
    prefix: FrozenIndexPrefix,
    #[serde(with = "optional_decimal_u64")]
    next_slot: Option<u64>,
    expected_block_hash: Option<[u8; 32]>,
    partial_block: Option<ExternalPartialBlock>,
    #[serde(with = "decimal_u64")]
    blocks_observed: u64,
    #[serde(with = "decimal_u64")]
    transactions_observed: u64,
    #[serde(with = "decimal_u64")]
    relevant_receipts_observed: u64,
}

/// Durable continuation only. No public deserializer, verified witness or
/// completion constructor exists; even AwaitingProof keeps the old prefix.
#[derive(Clone, Debug, Serialize)]
#[serde(transparent)]
pub struct ExternalOriginFrontier {
    wire: ExternalFrontierWire,
}

/// A private, compare-and-swap-bound continuation update created by the state
/// machine. Decoded files cannot create this update or complete financial data.
#[derive(Clone, Debug)]
pub struct ExternalFrontierUpdate {
    expected_digest: Option<[u8; 32]>,
    next: ExternalOriginFrontier,
    chunks: Vec<ExternalBlockChunk>,
}

/// Read-only structural assessment, with model accounting. This is neither
/// authentic external source/runtime/capacity admission nor an activation token.
/// It cannot serialize a proof, promote a watermark or clear a frontier. A future
/// activation owner must obtain actual admission and repeat the atomic SQL checks.
#[derive(Debug)]
pub struct ExternalStructuralCandidate {
    pinned_slot: u64,
    retained_count: u64,
    accounting: super::accounting::AccountingProjection,
}
impl ExternalStructuralCandidate {
    pub fn pinned_slot(&self) -> u64 {
        self.pinned_slot
    }
    pub fn retained_count(&self) -> u64 {
        self.retained_count
    }
    /// Complete MODEL replay and conservation under the supplied observations.
    /// This availability never changes the Store's admitted financial state.
    pub fn accounting(&self) -> &super::accounting::AccountingProjection {
        &self.accounting
    }
}

fn bootstrap_locators(
    b: &super::history::ExternalBootstrapBindings,
) -> Vec<ExternalBootstrapLocator> {
    [
        &b.program_create,
        &b.deploy,
        &b.mint_create,
        &b.mint_initialize,
    ]
    .into_iter()
    .chain(b.mint_issuance.iter())
    .chain([&b.mint_revoke, &b.config_initialize])
    .chain(b.config_transitions.iter().map(|t| &t.locator))
    .map(|l| {
        ExternalBootstrapLocator::new(
            l.signature,
            l.slot,
            l.blockhash,
            l.transaction_ordinal,
            l.outer_index,
            l.inner_ordinal,
        )
    })
    .collect()
}
impl ExternalFrontierUpdate {
    /// Tracking only; observing this continuation creates no private proof.
    pub(crate) fn next(&self) -> &ExternalOriginFrontier {
        &self.next
    }
}
impl ExternalOriginDeclaration {
    pub(crate) fn from_bridge(bridge: &super::history::ExternalArchiveBridge) -> Result<Self> {
        let (_, elf_digest) = bridge
            .manifest_binding()
            .ok_or_else(|| err("external bridge lacks manifest binding"))?;
        let d = bridge.declaration();
        Ok(Self {
            source_digest: d.source_contract_digest,
            runtime_digest: d.runtime_semantics_digest,
            elf_digest,
            bootstrap_locators: bootstrap_locators(&d.bootstrap),
            pinned_slot: d.pinned_slot,
            pinned_block_hash: d.pinned_blockhash,
            census_digest: d.census_digest,
        })
    }
}
impl ExternalOriginFrontier {
    pub fn start(
        binding: &IndexBinding,
        declaration: ExternalOriginDeclaration,
        genesis: &super::origin_artifact::VerifiedExternalGenesis,
        prefix: &IndexSnapshot,
    ) -> Result<ExternalFrontierUpdate> {
        if binding.genesis != genesis.genesis()
            || binding.program != genesis.program()
            || prefix.binding.as_ref() != Some(binding)
        {
            return Err(err("external origin binding mismatch"));
        }
        let next = Self {
            wire: ExternalFrontierWire {
                version: EXTERNAL_FRONTIER_VERSION,
                binding: binding.clone(),
                next_slot: Some(declaration.pinned_slot),
                expected_block_hash: Some(declaration.pinned_block_hash),
                declaration,
                genesis_artifact_digest: genesis.artifact_digest(),
                programdata: genesis.programdata(),
                slot_zero: genesis.begin_slot_zero(),
                genesis_anchor: None,
                phase: ExternalFrontierPhase::HashGenesis,
                prefix: FrozenIndexPrefix::from_snapshot(prefix),
                partial_block: None,
                blocks_observed: 0,
                transactions_observed: 0,
                relevant_receipts_observed: 0,
            },
        };
        next.validate()?;
        Ok(ExternalFrontierUpdate {
            expected_digest: None,
            next,
            chunks: vec![],
        })
    }
    pub fn phase(&self) -> ExternalFrontierPhase {
        self.wire.phase
    }
    pub fn declaration(&self) -> &ExternalOriginDeclaration {
        &self.wire.declaration
    }
    pub fn genesis_anchor(&self) -> Option<[u8; 32]> {
        self.wire.genesis_anchor
    }
    pub fn next_slot(&self) -> Option<u64> {
        self.wire.next_slot
    }
    pub fn expected_block_hash(&self) -> Option<[u8; 32]> {
        self.wire.expected_block_hash
    }
    pub fn partial_block(&self) -> Option<&ExternalPartialBlock> {
        self.wire.partial_block.as_ref()
    }
    pub fn blocks_observed(&self) -> u64 {
        self.wire.blocks_observed
    }
    pub fn transactions_observed(&self) -> u64 {
        self.wire.transactions_observed
    }
    pub fn relevant_receipts_observed(&self) -> u64 {
        self.wire.relevant_receipts_observed
    }
    /// The native proof must replay this cursor on restart, including after H0.
    pub fn slot_zero_cursor(&self) -> super::origin_artifact::SlotZeroCursor {
        self.wire.slot_zero.clone()
    }
    pub fn digest(&self) -> [u8; 32] {
        // Serialization is infallible for the bounded concrete wire format.
        digest_bytes(&serde_json::to_vec(self).expect("concrete external frontier serialization"))
    }
    pub fn validate_source(
        &self,
        binding: &IndexBinding,
        declaration: &ExternalOriginDeclaration,
        genesis: &super::origin_artifact::VerifiedExternalGenesis,
    ) -> Result<()> {
        self.validate()?;
        if &self.wire.binding != binding
            || &self.wire.declaration != declaration
            || genesis.genesis() != binding.genesis
            || genesis.program() != binding.program
            || genesis.artifact_digest() != self.wire.genesis_artifact_digest
            || genesis.programdata() != self.wire.programdata
            || self.wire.slot_zero.hash_steps_done() > genesis.hash_steps_total()
        {
            return Err(err("external source/runtime/artifact identity drift"));
        }
        Ok(())
    }
    /// Observe the live bridge's native cursor without doing native hash work.
    /// A saved frontier, an unbound scan or a completed walk cannot substitute.
    pub fn observe_genesis(
        &self,
        bridge: &super::history::ExternalArchiveBridge,
    ) -> Result<ExternalFrontierUpdate> {
        self.validate_source(
            &self.wire.binding,
            &self.wire.declaration,
            bridge.native_genesis(),
        )?;
        let (manifest_digest, elf_digest) = bridge
            .manifest_binding()
            .ok_or_else(|| err("external bridge lacks complete manifest binding"))?;
        let d = bridge.declaration();
        let b = &d.bootstrap;
        let locators = bootstrap_locators(b);
        if self.phase() != ExternalFrontierPhase::HashGenesis
            || manifest_digest != self.wire.binding.manifest_digest
            || elf_digest != self.wire.declaration.elf_digest
            || d.genesis != self.wire.binding.genesis
            || d.program != self.wire.binding.program
            || d.abi_digest != self.wire.binding.abi_digest
            || d.source_contract_digest != self.wire.declaration.source_digest
            || d.runtime_semantics_digest != self.wire.declaration.runtime_digest
            || d.pinned_slot != self.wire.declaration.pinned_slot
            || d.pinned_blockhash != self.wire.declaration.pinned_block_hash
            || d.census_digest != self.wire.declaration.census_digest
            || locators != self.wire.declaration.bootstrap_locators
            || bridge.next_slot() != Some(d.pinned_slot)
            || bridge.expected_blockhash() != d.pinned_blockhash
            || bridge.partial_block_digest().is_some()
            || bridge.next_transaction_ordinal() != 0
            || bridge.produced_blocks() != 0
            || bridge.checked_transactions() != 0
        {
            return Err(err("external bridge identity/genesis phase incident"));
        }
        let cursor = bridge.slot_zero_cursor();
        let observed_steps = cursor.hash_steps_done();
        let previous_steps = self.wire.slot_zero.hash_steps_done();
        if observed_steps < previous_steps
            || observed_steps == previous_steps
                && serde_json::to_vec(cursor).map_err(|_| err("external cursor serialization"))?
                    != serde_json::to_vec(&self.wire.slot_zero)
                        .map_err(|_| err("external cursor serialization"))?
        {
            return Err(err("external bridge native cursor regression/drift"));
        }
        let mut next = self.clone();
        next.wire.slot_zero = cursor.clone();
        next.wire.genesis_anchor = bridge.derived_anchor();
        if next.wire.genesis_anchor.is_some() {
            next.wire.phase = ExternalFrontierPhase::WalkBlocks;
        }
        next.validate()?;
        Ok(ExternalFrontierUpdate {
            expected_digest: Some(self.digest()),
            next,
            chunks: vec![],
        })
    }
    pub fn advance_genesis(
        &self,
        genesis: &mut super::origin_artifact::VerifiedExternalGenesis,
    ) -> Result<ExternalFrontierUpdate> {
        self.validate_source(&self.wire.binding, &self.wire.declaration, genesis)?;
        if self.phase() != ExternalFrontierPhase::HashGenesis {
            return Err(err("external genesis phase order"));
        }
        let mut next = self.clone();
        let anchor = genesis
            .advance_slot_zero(&mut next.wire.slot_zero)
            .map_err(|_| err("external native genesis cursor incident"))?;
        if let Some(anchor) = anchor {
            next.wire.genesis_anchor = Some(anchor);
            next.wire.phase = ExternalFrontierPhase::WalkBlocks;
        }
        next.validate()?;
        Ok(ExternalFrontierUpdate {
            expected_digest: Some(self.digest()),
            next,
            chunks: vec![],
        })
    }
    pub fn observe_blocks(&self, chunks: &[ExternalBlockChunk]) -> Result<ExternalFrontierUpdate> {
        self.validate()?;
        if self.phase() != ExternalFrontierPhase::WalkBlocks
            || chunks.is_empty()
            || chunks.len() > 3
        {
            return Err(err("external block phase or tick bound"));
        }
        let mut next = self.clone();
        let mut relevant = 0u32;
        for chunk in chunks {
            let w = &mut next.wire;
            if w.next_slot != Some(chunk.slot)
                || w.expected_block_hash != Some(chunk.block_hash)
                || chunk.parent_slot >= chunk.slot
                || chunk.slot > w.declaration.pinned_slot
                || chunk.first_ordinal > chunk.next_ordinal
                || chunk.next_ordinal > chunk.transaction_count
                || (chunk.first_ordinal == chunk.next_ordinal && chunk.transaction_count != 0)
                || chunk.relevant_receipts > chunk.next_ordinal - chunk.first_ordinal
            {
                return Err(err("external block hash/order/ordinal incident"));
            }
            match &w.partial_block {
                Some(partial) if !partial.matches(chunk) => {
                    return Err(err("unfinished external block digest drift"))
                }
                None if chunk.first_ordinal != 0 => {
                    return Err(err("external block start ordinal"))
                }
                _ => {}
            }
            relevant = relevant
                .checked_add(chunk.relevant_receipts)
                .ok_or_else(|| err("external receipt count overflow"))?;
            if relevant > 100 {
                return Err(err("external relevant receipt tick bound"));
            }
            w.transactions_observed = w
                .transactions_observed
                .checked_add(u64::from(chunk.next_ordinal - chunk.first_ordinal))
                .ok_or_else(|| err("external transaction count overflow"))?;
            w.relevant_receipts_observed = w
                .relevant_receipts_observed
                .checked_add(u64::from(chunk.relevant_receipts))
                .ok_or_else(|| err("external receipt count overflow"))?;
            if chunk.next_ordinal < chunk.transaction_count {
                w.partial_block = Some(ExternalPartialBlock {
                    slot: chunk.slot,
                    block_hash: chunk.block_hash,
                    parent_slot: chunk.parent_slot,
                    previous_block_hash: chunk.previous_block_hash,
                    raw_digest: chunk.raw_digest,
                    transaction_count: chunk.transaction_count,
                    next_ordinal: chunk.next_ordinal,
                });
            } else {
                w.partial_block = None;
                w.blocks_observed = w
                    .blocks_observed
                    .checked_add(1)
                    .ok_or_else(|| err("external block count overflow"))?;
                if chunk.parent_slot == 0 {
                    if Some(chunk.previous_block_hash) != w.genesis_anchor {
                        return Err(err("external genesis block boundary mismatch"));
                    }
                    w.next_slot = None;
                    w.expected_block_hash = None;
                    w.phase = ExternalFrontierPhase::AwaitingProof;
                } else {
                    w.next_slot = Some(chunk.parent_slot);
                    w.expected_block_hash = Some(chunk.previous_block_hash);
                }
            }
        }
        next.validate()?;
        Ok(ExternalFrontierUpdate {
            expected_digest: Some(self.digest()),
            next,
            chunks: chunks.to_vec(),
        })
    }
    fn validate(&self) -> Result<()> {
        let w = &self.wire;
        if w.version != EXTERNAL_FRONTIER_VERSION
            || w.declaration.pinned_slot <= w.prefix.watermark
            || w.declaration.bootstrap_locators.is_empty()
            || w.declaration.bootstrap_locators.iter().any(|l| {
                l.signature.len() != 64 || l.slot == 0 || l.slot > w.declaration.pinned_slot
            })
            || w.relevant_receipts_observed > w.transactions_observed
            || serde_json::to_vec(self)
                .map_err(|_| err("external frontier serialization"))?
                .len()
                > MAX_EXTERNAL_FRONTIER_BYTES
        {
            return Err(err("external frontier version/binding/bound incident"));
        }
        match w.phase {
            ExternalFrontierPhase::HashGenesis
                if w.genesis_anchor.is_none()
                    && w.partial_block.is_none()
                    && w.blocks_observed == 0
                    && w.transactions_observed == 0
                    && w.next_slot == Some(w.declaration.pinned_slot)
                    && w.expected_block_hash == Some(w.declaration.pinned_block_hash) => {}
            ExternalFrontierPhase::WalkBlocks
                if w.genesis_anchor.is_some()
                    && w.expected_block_hash.is_some()
                    && w.next_slot
                        .is_some_and(|n| n > 0 && n <= w.declaration.pinned_slot) => {}
            ExternalFrontierPhase::AwaitingProof
                if w.genesis_anchor.is_some()
                    && w.partial_block.is_none()
                    && w.next_slot.is_none()
                    && w.expected_block_hash.is_none()
                    && w.blocks_observed > 0 => {}
            _ => return Err(err("external frontier phase incident")),
        }
        if let Some(p) = &w.partial_block {
            if Some(p.slot) != w.next_slot
                || Some(p.block_hash) != w.expected_block_hash
                || p.parent_slot >= p.slot
                || p.next_ordinal == 0
                || p.next_ordinal >= p.transaction_count
                || u64::from(p.next_ordinal) > w.transactions_observed
            {
                return Err(err("external partial block ordinal incident"));
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug)]
pub struct ReceiptInput {
    pub context: ReceiptContext,
    pub raw: Value,
    pub block_ordinal: u32,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexJob {
    pub id: [u8; 32],
    #[serde(with = "decimal_u64")]
    pub slot: u64,
    pub resolved: bool,
    pub finalized: bool,
    pub payload: Vec<u8>,
}
#[derive(Clone, Debug)]
pub struct ObservationRetraction {
    pub signature: Vec<u8>,
    pub slot: u64,
    pub block_hash: [u8; 32],
}
#[derive(Clone, Debug, Default)]
pub struct IndexBatch {
    pub receipts: Vec<ReceiptInput>,
    pub retractions: Vec<ObservationRetraction>,
    pub jobs: Vec<IndexJob>,
    pub cursor: Vec<u8>,
    pub watermark: u64,
    pub coverage: Vec<u8>,
    pub census: Vec<u8>,
    pub vaults: Vec<u8>,
    pub external_frontier: Option<ExternalFrontierUpdate>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexSnapshot {
    pub cursor: Vec<u8>,
    #[serde(with = "decimal_u64")]
    pub watermark: u64,
    pub coverage: Vec<u8>,
    pub census: Vec<u8>,
    #[serde(default)]
    pub vaults: Vec<u8>,
    pub jobs: Vec<IndexJob>,
    pub events: Vec<StoredEvent>,
    pub retractions: Vec<Vec<u8>>,
    #[serde(with = "decimal_streams")]
    pub streams: BTreeMap<String, u64>,
    pub canonical_receipts: Vec<CanonicalReceipt>,
    pub pending_receipts: Vec<StoredReceipt>,
    #[serde(with = "decimal_u64")]
    pub canonical_count: u64,
    #[serde(with = "decimal_u64")]
    pub pending_count: u64,
    pub binding: Option<IndexBinding>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredEvent {
    pub physical: Vec<u8>,
    pub stream: String,
    #[serde(with = "decimal_u64")]
    pub seq: u64,
    #[serde(with = "decimal_u64")]
    pub slot: u64,
    pub block_hash: [u8; 32],
    pub wire: Vec<u8>,
    pub digest: [u8; 32],
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanonicalReceipt {
    pub context: StoredReceipt,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredReceipt {
    pub genesis: [u8; 32],
    pub program: [u8; 32],
    pub signature: Vec<u8>,
    #[serde(with = "decimal_u64")]
    pub slot: u64,
    pub block_hash: [u8; 32],
    #[serde(with = "decimal_u64")]
    pub context_slot: u64,
    pub finalized: bool,
    pub raw: Value,
    pub raw_digest: [u8; 32],
    pub block_ordinal: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RetainedReceiptFailure {
    Serialization,
    DigestMismatch,
    SignatureWidth,
}
impl RetainedReceiptFailure {
    fn message(self) -> &'static str {
        match self {
            Self::Serialization => "raw serialization",
            Self::DigestMismatch => "retained raw receipt digest mismatch",
            Self::SignatureWidth => "stored signature width",
        }
    }
}
impl StoredReceipt {
    pub fn input(&self) -> Result<ReceiptInput> {
        self.checked_input().map_err(|error| err(error.message()))
    }
    // The same retained-byte owner supplies a typed reason to public reads.
    pub(super) fn checked_input(
        &self,
    ) -> std::result::Result<ReceiptInput, RetainedReceiptFailure> {
        if digest_bytes(
            &serde_json::to_vec(&self.raw).map_err(|_| RetainedReceiptFailure::Serialization)?,
        ) != self.raw_digest
        {
            return Err(RetainedReceiptFailure::DigestMismatch);
        }
        Ok(ReceiptInput {
            context: ReceiptContext {
                genesis: self.genesis,
                program: self.program,
                signature: self
                    .signature
                    .clone()
                    .try_into()
                    .map_err(|_| RetainedReceiptFailure::SignatureWidth)?,
                slot: self.slot,
                block_hash: Some(self.block_hash),
                context_slot: Some(self.context_slot),
                commitment: if self.finalized {
                    Commitment::Finalized
                } else {
                    Commitment::Confirmed
                },
            },
            raw: self.raw.clone(),
            block_ordinal: self.block_ordinal,
        })
    }
    pub(crate) fn from_input(i: &ReceiptInput) -> Result<Self> {
        Ok(Self {
            genesis: i.context.genesis,
            program: i.context.program,
            signature: i.context.signature.to_vec(),
            slot: i.context.slot,
            block_hash: i.context.block_hash.ok_or_else(|| err("missing block"))?,
            context_slot: i
                .context
                .context_slot
                .ok_or_else(|| err("missing context"))?,
            finalized: i.context.commitment == Commitment::Finalized,
            raw: i.raw.clone(),
            raw_digest: digest_bytes(
                &serde_json::to_vec(&i.raw).map_err(|_| err("raw serialization"))?,
            ),
            block_ordinal: i.block_ordinal,
        })
    }
}
fn err(s: &str) -> StoreError {
    StoreError(s.into())
}
fn put<T: Serialize>(c: &Connection, k: &str, v: &T) -> Result<()> {
    let b = serde_json::to_vec(v).map_err(|_| err("index serialization"))?;
    c.execute("INSERT INTO index_state(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",params![k,b])?;
    Ok(())
}
fn get<T: serde::de::DeserializeOwned>(c: &Connection, k: &str) -> Result<Option<T>> {
    let b: Option<Vec<u8>> = c
        .query_row("SELECT value FROM index_state WHERE key=?1", [k], |r| {
            r.get(0)
        })
        .optional()?;
    b.map(|b| serde_json::from_slice(&b).map_err(|_| err("corrupt index state")))
        .transpose()
}
fn bound(c: &Connection, b: &IndexBinding) -> Result<()> {
    if get::<IndexBinding>(c, "binding")?.as_ref() != Some(b) {
        return Err(err("index chain/ABI/manifest binding mismatch"));
    }
    Ok(())
}
fn external_frontier_in(c: &Connection) -> Result<Option<ExternalOriginFrontier>> {
    // Bound before decoding, and before copying an oversized corrupt BLOB.
    let row: Option<(i64, Option<Vec<u8>>)> = c.query_row(
        "SELECT length(value), CASE WHEN length(value)<=65536 THEN value ELSE NULL END FROM index_state WHERE key=?1",
        [EXTERNAL_FRONTIER_KEY], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let Some((length, raw)) = row else {
        return Ok(None);
    };
    if length <= 0 || length > MAX_EXTERNAL_FRONTIER_BYTES as i64 {
        return Err(err("external frontier stored byte bound"));
    }
    let wire = serde_json::from_slice::<ExternalFrontierWire>(
        &raw.ok_or_else(|| err("external frontier bytes"))?,
    )
    .map_err(|_| err("corrupt external frontier state"))?;
    let frontier = ExternalOriginFrontier { wire };
    frontier.validate()?;
    Ok(Some(frontier))
}
fn validate_frontier_prefix(
    frontier: &ExternalOriginFrontier,
    state: &IndexSnapshot,
) -> Result<()> {
    if state.binding.as_ref() != Some(&frontier.wire.binding)
        || FrozenIndexPrefix::from_snapshot(state) != frontier.wire.prefix
    {
        return Err(err("external frontier changed admitted prefix/binding"));
    }
    Ok(())
}
fn validate_frontier_batch(
    current: Option<&ExternalOriginFrontier>,
    state: &IndexSnapshot,
    binding: &IndexBinding,
    batch: &IndexBatch,
) -> Result<()> {
    let Some(update) = &batch.external_frontier else {
        if let Some(frontier) = current {
            if !frontier.wire.prefix.matches_batch(batch) || !batch.receipts.is_empty() {
                return Err(err(
                    "unfinished external origin cannot change prefix or untracked receipts",
                ));
            }
        }
        return Ok(());
    };
    update.next.validate()?;
    validate_frontier_prefix(&update.next, state)?;
    if &update.next.wire.binding != binding || !update.next.wire.prefix.matches_batch(batch) {
        return Err(err("external update binding or early prefix advancement"));
    }
    let digest = current.map(ExternalOriginFrontier::digest);
    if update.expected_digest != digest && digest != Some(update.next.digest()) {
        return Err(err("stale external frontier compare-and-swap"));
    }
    if let Some(current) = current {
        if current.wire.binding != update.next.wire.binding
            || current.wire.declaration != update.next.wire.declaration
            || current.wire.genesis_artifact_digest != update.next.wire.genesis_artifact_digest
            || current.wire.programdata != update.next.wire.programdata
        {
            return Err(err("external source/runtime/manifest drift"));
        }
    }
    let claimed = update
        .chunks
        .iter()
        .map(|c| c.relevant_receipts as usize)
        .sum::<usize>();
    if claimed != batch.receipts.len() {
        return Err(err("external retained receipt count mismatch"));
    }
    let mut positions = BTreeSet::new();
    for receipt in &batch.receipts {
        if receipt.context.commitment != Commitment::Finalized
            || receipt.context.context_slot != Some(update.next.wire.declaration.pinned_slot)
            || !positions.insert((receipt.context.slot, receipt.block_ordinal))
            || !update.chunks.iter().any(|c| {
                receipt.context.slot == c.slot
                    && receipt.context.block_hash == Some(c.block_hash)
                    && (c.first_ordinal..c.next_ordinal).contains(&receipt.block_ordinal)
            })
        {
            return Err(err("external receipt chunk identity/finality mismatch"));
        }
    }
    for chunk in &update.chunks {
        if batch
            .receipts
            .iter()
            .filter(|r| {
                r.context.slot == chunk.slot
                    && r.context.block_hash == Some(chunk.block_hash)
                    && (chunk.first_ordinal..chunk.next_ordinal).contains(&r.block_ordinal)
            })
            .count()
            != chunk.relevant_receipts as usize
        {
            return Err(err("external per-block retained receipt count mismatch"));
        }
    }
    Ok(())
}
fn receipts(c: &Connection) -> Result<Vec<StoredReceipt>> {
    // SQLite does not copy an oversized BLOB into Rust or the JSON decoder.
    let row: Option<(i64, Option<Vec<u8>>)> = c
        .query_row(
            "SELECT length(value), CASE WHEN length(value)<=?1 THEN value ELSE NULL END FROM index_state WHERE key='receipts'",
            [MAX_RETAINED_RECEIPT_BYTES as i64],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((length, bytes)) = row else {
        return Ok(Vec::new());
    };
    if length < 0 || length > MAX_RETAINED_RECEIPT_BYTES as i64 {
        return Err(err("retained receipt byte bound"));
    }
    let all: Vec<StoredReceipt> =
        serde_json::from_slice(&bytes.ok_or_else(|| err("missing retained receipt bytes"))?)
            .map_err(|_| err("corrupt index state"))?;
    serialize_receipts(&all, io::sink())?;
    Ok(all)
}

struct ReceiptByteWriter<W> {
    inner: W,
    written: usize,
    oversized: bool,
}
impl<W: Write> Write for ReceiptByteWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self
            .written
            .checked_add(bytes.len())
            .map_or(true, |n| n > MAX_RETAINED_RECEIPT_BYTES)
        {
            self.oversized = true;
            return Err(io::Error::other("retained receipt byte bound"));
        }
        let n = self.inner.write(bytes)?;
        self.written += n;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn serialize_receipts<T: Serialize, W: Write>(all: &[T], inner: W) -> Result<()> {
    if all.len() > MAX_RETAINED_RECEIPTS {
        return Err(err("retained receipt row bound"));
    }
    let mut writer = ReceiptByteWriter {
        inner,
        written: 0,
        oversized: false,
    };
    serde_json::to_writer(&mut writer, all).map_err(|_| {
        err(if writer.oversized {
            "retained receipt byte bound"
        } else {
            "index serialization"
        })
    })
}

// The public read model uses the same complete StoredReceipt array framing,
// row unit and byte writer as the durable Store. References do not clone raw.
pub(super) fn validate_retained_snapshot(snapshot: &IndexSnapshot) -> Result<()> {
    let count = snapshot
        .canonical_receipts
        .len()
        .checked_add(snapshot.pending_receipts.len())
        .ok_or_else(|| err("retained receipt row bound"))?;
    if count > MAX_RETAINED_RECEIPTS {
        return Err(err("retained receipt row bound"));
    }
    let rows: Vec<_> = snapshot
        .canonical_receipts
        .iter()
        .map(|row| &row.context)
        .chain(&snapshot.pending_receipts)
        .collect();
    serialize_receipts(&rows, io::sink())
}

fn receipt_bytes(all: &[StoredReceipt]) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    serialize_receipts(all, &mut bytes)?;
    Ok(bytes)
}

fn put_receipt_bytes(c: &Connection, bytes: &[u8]) -> Result<()> {
    c.execute(
        "INSERT INTO index_state(key,value) VALUES('receipts',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        [bytes],
    )?;
    Ok(())
}

fn put_receipts(c: &Connection, all: &[StoredReceipt]) -> Result<()> {
    put_receipt_bytes(c, &receipt_bytes(all)?)
}
fn projection(all: &[StoredReceipt], mut state: IndexSnapshot) -> Result<IndexSnapshot> {
    let mut finalized_events = Vec::new();
    for receipt in all {
        let input = receipt.input()?;
        if state.binding.as_ref().map(|b| (b.genesis, b.program))
            != Some((receipt.genesis, receipt.program))
        {
            return Err(err("stored receipt binding mismatch"));
        }
        let decoded = classify_receipt(
            &input.raw,
            &input.context,
            ValidationMode::GenericConfigured,
        )
        .map_err(|_| err("stored receipt admission failed"))?
        .decoded;
        if receipt.finalized {
            finalized_events.push((receipt, decoded.events));
        }
    }
    state.pending_receipts = all.iter().filter(|r| !r.finalized).cloned().collect();
    state.events.clear();
    state.streams.clear();
    state.canonical_receipts = all
        .iter()
        .filter(|r| r.finalized)
        .cloned()
        .map(|context| CanonicalReceipt { context })
        .collect();
    state
        .canonical_receipts
        .sort_by_key(|r| (r.context.slot, r.context.block_ordinal));
    state.canonical_count = state.canonical_receipts.len() as u64;
    state.pending_count = all.iter().filter(|r| !r.finalized).count() as u64;
    let mut ordinal = BTreeMap::new();
    for r in all.iter().filter(|r| r.finalized) {
        if let Some(sig) = ordinal.insert((r.slot, r.block_ordinal), r.signature.clone()) {
            if sig != r.signature {
                return Err(err("canonical block ordinal conflict"));
            }
        }
    }
    let mut semantic = BTreeMap::new();
    let mut physical_indices: BTreeMap<Vec<u8>, usize> = BTreeMap::new();
    for (receipt, events) in finalized_events {
        for event in events {
            let mut physical = event.physical.signature.to_vec();
            physical.extend(event.physical.outer_index.to_be_bytes());
            physical.extend(event.physical.inner_ordinal.to_be_bytes());
            let (tag, key, seq) = match event.semantic {
                SemanticEventKey::Market { market, event_seq } => ("market", market, event_seq),
                SemanticEventKey::Subject {
                    subject,
                    subject_seq,
                } => ("subject", subject, subject_seq),
            };
            let stream = format!("{tag}:{}", bs58::encode(key).into_string());
            let e = StoredEvent {
                physical,
                stream: stream.clone(),
                seq,
                slot: receipt.slot,
                block_hash: receipt.block_hash,
                wire: event.wire,
                digest: event.observation.payload_digest,
            };
            if digest_bytes(&e.wire) != e.digest {
                return Err(err("wire digest mismatch"));
            }
            if let Some(&index) = physical_indices.get(&e.physical) {
                if state.events[index] != e {
                    return Err(err("finalized conflicting payload incident"));
                }
                continue;
            }
            if semantic
                .insert((stream.clone(), seq), e.physical.clone())
                .is_some()
            {
                return Err(err("finalized semantic ABI uniqueness incident"));
            }
            physical_indices.insert(e.physical.clone(), state.events.len());
            state.events.push(e);
        }
    }
    state
        .events
        .sort_by(|a, b| (&a.stream, a.seq, &a.physical).cmp(&(&b.stream, b.seq, &b.physical)));
    for e in &state.events {
        let n = state.streams.entry(e.stream.clone()).or_insert(0);
        if e.seq == n.checked_add(1).ok_or_else(|| err("sequence overflow"))? {
            *n = e.seq;
        }
    }
    Ok(state)
}
fn validated_history(c: &Connection) -> Result<IndexSnapshot> {
    let state: IndexSnapshot =
        get(c, "snapshot")?.ok_or_else(|| err("index migration required"))?;
    let binding = get::<IndexBinding>(c, "binding")?.ok_or_else(|| err("missing index binding"))?;
    if state.binding.as_ref() != Some(&binding)
        || store::chain_in(c)? != Some((binding.genesis, binding.program))
    {
        return Err(err("snapshot binding mismatch"));
    }
    if state
        .jobs
        .iter()
        .any(|j| j.finalized && !j.resolved && j.slot <= state.watermark)
    {
        return Err(err("snapshot unresolved canonical job"));
    }
    if projection(&receipts(c)?, state.clone())? != state {
        return Err(err("snapshot projection mismatch"));
    }
    if let Some(frontier) = external_frontier_in(c)? {
        validate_frontier_prefix(&frontier, &state)?;
    }
    Ok(state)
}
fn validated_snapshot(c: &Connection) -> Result<IndexSnapshot> {
    let state = validated_history(c)?;
    validate_money(c, &state)?;
    Ok(state)
}

#[derive(Debug)]
pub(super) enum MonetaryProjectionFailure {
    Accounting(super::accounting::AccountingError),
    VaultSource,
    Census,
    VaultIdentity,
    Conservation,
}
impl MonetaryProjectionFailure {
    pub(super) fn is_integrity(&self) -> bool {
        matches!(
            self,
            Self::Accounting(super::accounting::AccountingError::Inconsistent(_))
                | Self::VaultIdentity
                | Self::Conservation
        )
    }
    fn message(&self) -> &'static str {
        match self {
            Self::Accounting(_) => "financial replay incident",
            Self::VaultSource => "retained vault source incident",
            Self::Census => "retained financial census incident",
            Self::VaultIdentity => "retained vault identity incident",
            Self::Conservation => "finalized account conservation incident",
        }
    }
}
pub(super) fn monetary_projection(
    state: &IndexSnapshot,
) -> Result<(
    super::accounting::AccountingProjection,
    BTreeMap<[u8; 32], u128>,
)> {
    checked_monetary_projection(state).map_err(|error| err(error.message()))
}
pub(super) fn checked_monetary_projection(
    state: &IndexSnapshot,
) -> std::result::Result<
    (
        super::accounting::AccountingProjection,
        BTreeMap<[u8; 32], u128>,
    ),
    MonetaryProjectionFailure,
> {
    use super::accounting::{Availability, UnavailableReason};
    use super::reconcile::{self, ConservationError};
    let mut model = super::accounting::project_accounting(state)
        .map_err(MonetaryProjectionFailure::Accounting)?;
    let mut surplus = BTreeMap::new();
    // Validate retained source framing even when current history is incomplete.
    let source = if state.vaults.is_empty() {
        None
    } else {
        Some(
            reconcile::decode_vault_snapshot(&state.vaults)
                .map_err(|_| MonetaryProjectionFailure::VaultSource)?,
        )
    };
    // Absent UTC and a pending rule-1 bonus cannot replace or suppress money proof.
    let proof_model = model.conservation_model();
    let mark = |model: &mut super::accounting::AccountingProjection, reason: UnavailableReason| {
        match &mut model.availability {
            Availability::Available => model.availability = Availability::Unavailable(vec![reason]),
            Availability::Unavailable(reasons) => {
                if !reasons.contains(&reason) {
                    reasons.push(reason);
                }
            }
        }
    };
    if proof_model.availability.is_available() {
        if let Some((keys, vaults)) = source {
            let census = super::run::decode_census(&state.census)
                .map_err(|_| MonetaryProjectionFailure::Census)?;
            match reconcile::vault_keys(&census) {
                Ok(expected) if expected == keys => {}
                Err(
                    ConservationError::Cap
                    | ConservationError::Context
                    | ConservationError::Unavailable,
                ) => {
                    mark(&mut model, UnavailableReason::MissingConservation);
                }
                _ => return Err(MonetaryProjectionFailure::VaultIdentity),
            }
            if !matches!(&model.availability,Availability::Unavailable(reasons) if reasons.contains(&UnavailableReason::MissingConservation))
            {
                match reconcile::prove_conservation(&proof_model, &census, &vaults) {
                    Ok(proof) => surplus = proof.donation_surplus,
                    Err(
                        ConservationError::Unavailable
                        | ConservationError::Context
                        | ConservationError::Cap,
                    ) => {
                        mark(&mut model, UnavailableReason::AccountConservation);
                    }
                    Err(_) => return Err(MonetaryProjectionFailure::Conservation),
                }
            }
        } else {
            mark(&mut model, UnavailableReason::MissingConservation);
        }
    }
    Ok((model, surplus))
}

fn money_rows(state: &IndexSnapshot) -> Result<BTreeMap<String, Vec<u8>>> {
    let (model, surplus) = monetary_projection(state)?;
    let mut rows = BTreeMap::new();
    rows.insert("money:version".into(), encode_u64(1).to_vec());
    rows.insert("money:as_of".into(), encode_u64(model.as_of).to_vec());
    rows.insert(
        "money:availability".into(),
        format!("{:?}", model.availability).into_bytes(),
    );
    let address = |key: &[u8; 32]| bs58::encode(key).into_string();
    let mut amount = |key: String, value: u128| {
        rows.insert(key, store::encode_u128(value).to_vec());
    };
    for (key, market) in &model.markets {
        let prefix = format!("money:market:{}:", address(key));
        for (name, value) in [
            ("reserve", market.reserve_r),
            ("fee", market.fee_locked),
            ("gross", market.total_gross),
            ("cashback", market.cashback_accrued),
            ("referral", market.referral_accrued),
            ("swept", market.referral_swept),
            ("treasury", market.treasury_withdrawn),
            ("paid_winnings", market.paid_winnings),
            ("paid_cashback", market.paid_cashback),
            ("paid_refunds", market.paid_refunds),
            ("r_final", u128::from(market.r_final)),
            ("s_winner", market.s_winner),
        ] {
            amount(format!("{prefix}{name}"), value);
        }
        for (index, outcome) in market.outcomes.iter().enumerate() {
            for (name, value) in [("r", outcome.r), ("s", outcome.s), ("p", outcome.p)] {
                amount(format!("{prefix}outcome:{index}:{name}"), value);
            }
        }
        for (referrer, accrual) in &market.accruals {
            amount(
                format!("{prefix}accrual:{}", address(referrer)),
                accrual.amount,
            );
        }
    }
    for ((market, wallet), position) in &model.positions {
        let prefix = format!("money:position:{}:{}:", address(market), address(wallet));
        for (name, value) in [
            ("gross", position.gross),
            ("cashback", position.cashback_accrued),
            ("winnings", position.winnings),
            ("entitlement", position.entitlement),
            ("paid", position.paid),
            ("claimable", position.claimable),
            ("refund", position.refund),
        ] {
            amount(format!("{prefix}{name}"), value);
        }
        for (index, value) in position.shares.iter().enumerate() {
            amount(format!("{prefix}shares:{index}"), *value);
        }
        if let Some(profit) = position.profit {
            super::accounting::SignedAmount::new(profit.negative, profit.magnitude)
                .map_err(|_| err("noncanonical Profit"))?;
            amount(format!("{prefix}profit:magnitude"), profit.magnitude);
        }
        if let Some(roi) = position.roi {
            amount(format!("{prefix}roi:denominator"), roi.denominator);
        }
    }
    for (key, referrer) in &model.referrers {
        let prefix = format!("money:referrer:{}:", address(key));
        for (name, value) in [
            ("accrued", referrer.accrued),
            ("unswept", referrer.unswept),
            ("swept", referrer.swept),
            ("claimable", referrer.claimable),
            ("paid", referrer.paid),
            ("claimed_total", referrer.claimed_total),
        ] {
            amount(format!("{prefix}{name}"), value);
        }
    }
    for (key, value) in surplus {
        amount(format!("money:donation:{}", address(&key)), value);
    }
    drop(amount);
    for ((market, wallet), position) in &model.positions {
        if let Some(profit) = position.profit {
            rows.insert(
                format!(
                    "money:position:{}:{}:profit:negative",
                    address(market),
                    address(wallet)
                ),
                vec![u8::from(profit.negative)],
            );
        }
    }
    Ok(rows)
}
fn stored_money(c: &Connection) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut statement =
        c.prepare("SELECT key,value FROM index_state WHERE key GLOB 'money:*' ORDER BY key")?;
    let entries = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
    })?;
    Ok(entries.collect::<std::result::Result<BTreeMap<_, _>, _>>()?)
}
fn validate_money(c: &Connection, state: &IndexSnapshot) -> Result<()> {
    if store::meta_in(c, "index_money_version")?.as_deref() != Some(encode_u64(1).as_slice()) {
        return Err(err("financial namespace version incident"));
    }
    if stored_money(c)? != money_rows(state)? {
        return Err(err("financial projection incident"));
    }
    Ok(())
}
fn persist_money(c: &Connection, state: &IndexSnapshot) -> Result<()> {
    let rows = money_rows(state)?;
    c.execute("DELETE FROM index_state WHERE key GLOB 'money:*'", [])?;
    for (key, value) in rows {
        c.execute(
            "INSERT INTO index_state(key,value) VALUES(?1,?2)",
            params![key, value],
        )?;
    }
    Ok(())
}
fn admit_index_batch(binding: &IndexBinding, batch: &IndexBatch) -> Result<Vec<StoredReceipt>> {
    if batch.retractions.len() > 100
        || batch.receipts.len() > 100
        || batch.jobs.len() > 100
        || batch.cursor.len() > 65536
        || batch.census.len() > 16 * 1024 * 1024
        || batch.vaults.len() > 16 * 1024 * 1024
        || batch.coverage.len() > 1024 * 1024
    {
        return Err(err("index batch bound"));
    }
    let mut incoming = Vec::new();
    for r in &batch.receipts {
        if r.context.genesis != binding.genesis || r.context.program != binding.program {
            return Err(err("receipt binding mismatch"));
        }
        classify_receipt(&r.raw, &r.context, ValidationMode::GenericConfigured)
            .map_err(|_| err("receipt admission failed"))?;
        incoming.push(StoredReceipt::from_input(r)?);
    }
    Ok(incoming)
}

/// Apply an index batch inside the caller's existing transaction.
/// The caller owns rollback, commit and any authorization fence.
pub(crate) fn commit_index_batch_in(
    conn: &Connection,
    binding: &IndexBinding,
    batch: &IndexBatch,
) -> Result<()> {
    let incoming = admit_index_batch(binding, batch)?;
    commit_admitted_index_batch_in(conn, binding, batch, incoming)
}

struct PreparedIndexTransition {
    retained: Vec<u8>,
    state: IndexSnapshot,
    frontier: Option<ExternalOriginFrontier>,
}
/// The existing replay transition on ordinary data. Validation is invoked at
/// the same point after capacity preflight and before changing snapshot jobs.
/// The supplied closure only checks the old image; it performs no write.
fn prepare_index_transition(
    binding: &IndexBinding,
    batch: &IndexBatch,
    incoming: Vec<StoredReceipt>,
    mut all: Vec<StoredReceipt>,
    mut state: IndexSnapshot,
    frontier: Option<ExternalOriginFrontier>,
    validate_old: impl FnOnce() -> Result<()>,
) -> Result<PreparedIndexTransition> {
    validate_frontier_batch(frontier.as_ref(), &state, binding, batch)?;
    for retract in &batch.retractions {
        if retract.signature.len() != 64 {
            return Err(err("invalid retraction signature"));
        }
        let mut keep = Vec::new();
        for old in all.drain(..) {
            if !old.finalized
                && old.signature == retract.signature
                && old.slot == retract.slot
                && old.block_hash == retract.block_hash
            {
                state
                    .retractions
                    .push(serde_json::to_vec(&old).map_err(|_| err("audit serialization"))?);
            } else {
                keep.push(old);
            }
        }
        all = keep;
    }
    for r in incoming {
        if !r.finalized
            && all
                .iter()
                .any(|old| old.finalized && old.signature == r.signature)
        {
            // Keep the original confirmed observation for its resolved job.
            // Audit rows never enter the canonical monetary projection.
            let audit = serde_json::to_vec(&r).map_err(|_| err("audit serialization"))?;
            if !state.retractions.contains(&audit) {
                state.retractions.push(audit);
            }
            continue;
        }
        if !r.finalized {
            let mut keep = Vec::new();
            for old in all.drain(..) {
                if !old.finalized
                    && old.signature == r.signature
                    && (old.slot != r.slot || old.block_hash != r.block_hash || old.raw != r.raw)
                {
                    state
                        .retractions
                        .push(serde_json::to_vec(&old).map_err(|_| err("audit serialization"))?);
                } else {
                    keep.push(old);
                }
            }
            all = keep;
        }
        if r.finalized {
            if all.iter().any(|old| {
                old.finalized
                    && old.signature == r.signature
                    && (old.slot != r.slot
                        || old.block_hash != r.block_hash
                        || old.block_ordinal != r.block_ordinal
                        || old.raw != r.raw)
            }) {
                return Err(err("finalized receipt conflict incident"));
            }
            for pending in all
                .iter()
                .filter(|old| !old.finalized && old.signature == r.signature)
            {
                state
                    .retractions
                    .push(serde_json::to_vec(pending).map_err(|_| err("audit serialization"))?);
            }
            all.retain(|old| old.finalized || old.signature != r.signature);
        }
        if !all.iter().any(|old| {
            old.signature == r.signature
                && old.slot == r.slot
                && old.block_hash == r.block_hash
                && old.finalized == r.finalized
                && old.raw == r.raw
        }) {
            all.push(r);
        }
    }
    let retained = receipt_bytes(&all)?;
    validate_old()?;
    for job in &batch.jobs {
        if let Some(old) = state.jobs.iter_mut().find(|old| old.id == job.id) {
            if old.finalized {
                if !job.finalized {
                    continue;
                }
                if old.slot != job.slot || old.payload != job.payload {
                    return Err(err("canonical job identity conflict"));
                }
                if old.resolved && !job.resolved {
                    continue;
                }
            }
            *old = job.clone();
        } else {
            state.jobs.push(job.clone());
        }
    }
    if batch.watermark < state.watermark
        || state
            .jobs
            .iter()
            .any(|j| j.finalized && !j.resolved && j.slot <= batch.watermark)
    {
        return Err(err("unresolved job or watermark regression"));
    }
    state.cursor = batch.cursor.clone();
    state.watermark = batch.watermark;
    state.coverage = batch.coverage.clone();
    state.census = batch.census.clone();
    state.vaults = batch.vaults.clone();
    super::read_api::validate_generic_publication(&state)
        .map_err(|_| err("generic index batch requires valid local complete coverage"))?;
    state = projection(&all, state)?;
    Ok(PreparedIndexTransition {
        retained,
        state,
        frontier: batch
            .external_frontier
            .as_ref()
            .map(|update| update.next.clone()),
    })
}
fn commit_admitted_index_batch_in(
    conn: &Connection,
    binding: &IndexBinding,
    batch: &IndexBatch,
    incoming: Vec<StoredReceipt>,
) -> Result<()> {
    bound(conn, binding)?;
    let all = receipts(conn)?;
    let state = get(conn, "snapshot")?.ok_or_else(|| err("missing snapshot"))?;
    let frontier = external_frontier_in(conn)?;
    let prepared =
        prepare_index_transition(binding, batch, incoming, all, state, frontier, || {
            validated_snapshot(conn).map(|_| ())
        })?;
    put_receipt_bytes(conn, &prepared.retained)?;
    put(conn, "snapshot", &prepared.state)?;
    persist_money(conn, &prepared.state)?;
    if let Some(frontier) = &prepared.frontier {
        put(conn, EXTERNAL_FRONTIER_KEY, frontier)?;
    }
    Ok(())
}
/// Predict every cell in the same index namespace, including unchanged cells.
/// This is a read/data path. It never restores SQL or adopts a post-write diff.
pub(crate) fn predict_index_cells_in(
    conn: &Connection,
    binding: &IndexBinding,
    batch: &IndexBatch,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let incoming = admit_index_batch(binding, batch)?;
    bound(conn, binding)?;
    let all = receipts(conn)?;
    let state = get(conn, "snapshot")?.ok_or_else(|| err("missing snapshot"))?;
    let frontier = external_frontier_in(conn)?;
    let prepared =
        prepare_index_transition(binding, batch, incoming, all, state, frontier, || {
            validated_snapshot(conn).map(|_| ())
        })?;
    let mut stmt = conn.prepare("SELECT key,value FROM index_state ORDER BY key")?;
    let old = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
    })?;
    let mut cells = old.collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    cells.insert("receipts".into(), prepared.retained);
    cells.insert(
        "snapshot".into(),
        serde_json::to_vec(&prepared.state).map_err(|_| err("index serialization"))?,
    );
    cells.retain(|key, _| !key.starts_with("money:"));
    cells.extend(money_rows(&prepared.state)?);
    if let Some(frontier) = &prepared.frontier {
        cells.insert(
            EXTERNAL_FRONTIER_KEY.into(),
            serde_json::to_vec(frontier).map_err(|_| err("index serialization"))?,
        );
    }
    Ok(cells)
}

impl Store {
    pub fn migrate_index(&mut self, binding: &IndexBinding) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(chain) = store::chain_in(&tx)? {
            if chain != (binding.genesis, binding.program) {
                return Err(err("native chain binding mismatch"));
            }
        }
        let version = store::decode_u64(
            &store::meta_in(&tx, "schema_version")?.ok_or_else(|| err("missing version"))?,
        )?;
        if version == 3 {
            if store::schema_manifest(&tx)? != store::expected_manifest()?
                || store::schema_manifest(&tx)?
                    != store::meta_in(&tx, "schema_manifest")?
                        .ok_or_else(|| err("missing manifest"))?
                        .as_slice()
            {
                return Err(err("schema3 manifest mismatch"));
            }
            tx.execute_batch(store::index_schema())?;
            store::set_meta(&tx, "schema_version", &encode_u64(4))?;
            store::set_meta(&tx, "schema_manifest", &store::current_manifest()?)?;
            put(&tx, "binding", binding)?;
            put(
                &tx,
                "snapshot",
                &IndexSnapshot {
                    binding: Some(binding.clone()),
                    ..IndexSnapshot::default()
                },
            )?;
            put_receipts(&tx, &[])?;
        } else if version == 4 {
            bound(&tx, binding)?;
        } else {
            return Err(err("unrecognized migration version"));
        }
        store::bind_chain_in(&tx, binding.genesis, binding.program)?;
        match store::meta_in(&tx, "index_money_version")? {
            None => {
                if !stored_money(&tx)?.is_empty() {
                    return Err(err("unversioned financial namespace"));
                }
                let state = validated_history(&tx)?;
                persist_money(&tx, &state)?;
                store::set_meta(&tx, "index_money_version", &encode_u64(1))?;
            }
            Some(version) if version == encode_u64(1) => {}
            _ => return Err(err("unknown financial namespace version")),
        }
        tx.commit()?;
        Ok(())
    }
    pub fn index_snapshot(&self) -> Result<IndexSnapshot> {
        validated_snapshot(&self.conn)
    }
    pub fn external_origin_frontier(
        &self,
        binding: &IndexBinding,
    ) -> Result<Option<ExternalOriginFrontier>> {
        bound(&self.conn, binding)?;
        let snapshot = validated_snapshot(&self.conn)?;
        let frontier = external_frontier_in(&self.conn)?;
        if let Some(frontier) = &frontier {
            validate_frontier_prefix(frontier, &snapshot)?;
        }
        Ok(frontier)
    }
    pub fn index_accounting(&self) -> Result<super::accounting::AccountingProjection> {
        let state = validated_snapshot(&self.conn)?;
        Ok(monetary_projection(&state)?.0)
    }
    /// Assess the existing pending external scan without writing any SQL state.
    /// Same-bank account and private structural history checks remain distinct
    /// from authentic external source/runtime/capacity admission, which is absent.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_external_candidate(
        &self,
        binding: &IndexBinding,
        frontier: &ExternalOriginFrontier,
        history: &super::history::VerifiedExternalOriginHistory,
        profile: &crate::reconcile::DevnetProfile,
        admitted: &crate::reconcile::AdmittedDevnet,
        census: &super::census::CensusSnapshot,
        census_bytes: &[u8],
        vault_bytes: &[u8],
    ) -> Result<ExternalStructuralCandidate> {
        use super::history::{CensusTarget, PrefixEvidence, StreamKey};
        if census_bytes.len() > 16 * 1024 * 1024 || vault_bytes.len() > 16 * 1024 * 1024 {
            return Err(err("index batch bound"));
        }
        // A deferred, read-only snapshot prevents mixed SQL reads. No mutation,
        // persist_money or commit occurs; dropping it only releases the read view.
        let tx = self.conn.unchecked_transaction()?;
        bound(&tx, binding)?;
        let state = validated_snapshot(&tx)?;
        let current = external_frontier_in(&tx)?
            .ok_or_else(|| err("external structural candidate requires frontier"))?;
        validate_frontier_prefix(&current, &state)?;
        if current.digest() != frontier.digest()
            || current.phase() != ExternalFrontierPhase::AwaitingProof
        {
            return Err(err(
                "external structural candidate frontier compare-and-swap/phase",
            ));
        }
        let w = &current.wire;
        let d = history.declaration();
        let b = history.bootstrap().bindings();
        let p = profile.bindings();
        if history.manifest_binding() != Some((binding.manifest_digest, p.elf_digest))
            || d.genesis != binding.genesis
            || d.program != binding.program
            || d.abi_digest != binding.abi_digest
            || d.native_artifact_digest != w.genesis_artifact_digest
            || b.program_data != w.programdata
            || d.source_contract_digest != w.declaration.source_digest
            || d.runtime_semantics_digest != w.declaration.runtime_digest
            || p.elf_digest != w.declaration.elf_digest
            || bootstrap_locators(b) != w.declaration.bootstrap_locators
            || d.pinned_slot != w.declaration.pinned_slot
            || d.pinned_blockhash != w.declaration.pinned_block_hash
            || d.census_digest != w.declaration.census_digest
            || Some(history.slot_zero_anchor()) != w.genesis_anchor
            || history.produced_blocks() != w.blocks_observed
            || history.checked_transactions() != w.transactions_observed
            || history.bootstrap().census_slot() != d.pinned_slot
            || p.genesis != d.genesis
            || p.program != d.program
            || p.abi_digest != d.abi_digest
            || p.program_data != b.program_data
            || p.config != b.config
            || p.mint != b.mint
            || p.referral_vault != b.referral_vault
            || p.upgrade_authority != b.upgrade_authority
            || p.elf_byte_length != b.elf_byte_length
            || p.roles.admin != b.final_config.admin
            || p.roles.creator != b.final_config.creator
            || p.roles.resolver != b.final_config.resolver
            || p.roles.pauser != b.final_config.pauser
            || p.roles.rent_refund_to != b.final_config.treasury
            || p.roles.usdc_mint != b.mint
            || admitted.profile_digest() != profile.digest()
            || admitted.context_slot() != d.pinned_slot
            || census.context_slot != d.pinned_slot
            || census.usdc_mint != b.mint
            || digest_bytes(census_bytes) != d.census_digest
            || super::run::decode_census(census_bytes)
                .map_err(|_| err("external candidate census source incident"))?
                != *census
        {
            return Err(err(
                "external structural candidate history/profile/census binding",
            ));
        }
        let all = receipts(&tx)?;
        if state.pending_count != 0
            || state.canonical_count != all.len() as u64
            || state.canonical_count != history.retained_count() as u64
            || state.canonical_count != w.relevant_receipts_observed
        {
            return Err(err("external structural candidate retained count mismatch"));
        }
        history
            .crossmatch_retained(&state.canonical_receipts)
            .map_err(|_| err("external structural candidate retained transcript mismatch"))?;
        let mut events = Vec::new();
        for receipt in &all {
            let input = receipt.input()?;
            events.extend(
                decode_receipt(&input.raw, &input.context)
                    .map_err(|_| err("external candidate receipt admission"))?
                    .events
                    .into_iter()
                    .map(|event| event.semantic),
            );
        }
        let evidence = PrefixEvidence {
            genesis: binding.genesis,
            program: binding.program,
            abi_digest: binding.abi_digest,
            local_elf_digest: None,
            origin_witness: None,
            census_slot: census.context_slot,
            census_complete: true,
            census_targets: census
                .targets
                .iter()
                .map(|target| match target {
                    SemanticEventKey::Market { market, event_seq } => CensusTarget {
                        stream: StreamKey::Market(*market),
                        sequence: *event_seq,
                    },
                    SemanticEventKey::Subject {
                        subject,
                        subject_seq,
                    } => CensusTarget {
                        stream: StreamKey::Subject(*subject),
                        sequence: *subject_seq,
                    },
                })
                .collect(),
            events,
            unresolved_slots: state
                .jobs
                .iter()
                .filter(|job| job.finalized && !job.resolved && job.slot <= d.pinned_slot)
                .map(|job| job.slot)
                .collect(),
            blockers: vec![],
            scan_endpoint: true,
        };
        let to = super::history::evaluate_external_prefix(history, d.census_digest, &evidence)
            .map_err(|_| err("external structural candidate incomplete streams"))?;
        let origin =
            super::read_api::CoverageOrigin::from_external(history, binding, to, census_bytes)
                .map_err(|_| err("external candidate coverage origin incident"))?;
        // This ephemeral complete coverage is input to the existing MODEL money
        // owner only. Neither it nor the staged snapshot leaves this assessment.
        let mut staged = state;
        staged.watermark = to;
        staged.census = census_bytes.to_vec();
        staged.vaults = vault_bytes.to_vec();
        staged.coverage = serde_json::to_vec(&serde_json::json!({
            "complete": true, "origin_admitted": true,
            "as_of": to.to_string(), "census_slot": to.to_string(), "origin": origin,
        }))
        .map_err(|_| err("external candidate coverage serialization"))?;
        let staged = projection(&all, staged)?;
        let accounting = super::accounting::project_accounting(&staged)
            .map_err(|_| err("external candidate financial replay incident"))?;
        accounting
            .prove_replay(census, vault_bytes)
            .map_err(|error| {
                use super::accounting::ReplayGateError as E;
                err(match error {
                    E::Incomplete => "external structural candidate money unavailable",
                    E::VaultSource => "external candidate vault source incident",
                    E::VaultKeys | E::VaultIdentity => "external candidate vault identity incident",
                    E::Conservation => "external structural candidate conservation unavailable",
                })
            })?;
        Ok(ExternalStructuralCandidate {
            pinned_slot: to,
            retained_count: all.len() as u64,
            accounting,
        })
    }
    pub fn commit_index_batch(&mut self, binding: &IndexBinding, batch: &IndexBatch) -> Result<()> {
        // Admission is pure and runs before taking the SQL transaction; no RPC enters it.
        let incoming = admit_index_batch(binding, batch)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        commit_admitted_index_batch_in(&tx, binding, batch, incoming)?;
        tx.commit()?;
        Ok(())
    }
    pub fn rebuild_index(&mut self, binding: &IndexBinding) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        bound(&tx, binding)?;
        let state = get(&tx, "snapshot")?.ok_or_else(|| err("missing snapshot"))?;
        let state = projection(&receipts(&tx)?, state)?;
        put(&tx, "snapshot", &state)?;
        persist_money(&tx, &state)?;
        tx.commit()?;
        Ok(())
    }
    pub fn retract_index_observation(
        &mut self,
        binding: &IndexBinding,
        signature: [u8; 64],
        slot: u64,
        block_hash: [u8; 32],
    ) -> Result<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        bound(&tx, binding)?;
        let mut all = receipts(&tx)?;
        let mut state = validated_snapshot(&tx)?;
        let mut kept = Vec::new();
        for r in all.drain(..) {
            if !r.finalized
                && r.signature == signature
                && r.slot == slot
                && r.block_hash == block_hash
            {
                state
                    .retractions
                    .push(serde_json::to_vec(&r).map_err(|_| err("audit serialization"))?);
            } else {
                kept.push(r);
            }
        }
        state = projection(&kept, state)?;
        put_receipts(&tx, &kept)?;
        put(&tx, "snapshot", &state)?;
        persist_money(&tx, &state)?;
        tx.commit()?;
        Ok(())
    }
}

// Index numbers have a language-independent exact durable string form.
mod decimal_u64 {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&v.to_string())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
        let s = String::deserialize(d)?;
        let v = s.parse::<u64>().map_err(serde::de::Error::custom)?;
        if v.to_string() != s {
            return Err(serde::de::Error::custom("noncanonical unsigned integer"));
        }
        Ok(v)
    }
}
mod optional_decimal_u64 {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    pub fn serialize<S: Serializer>(v: &Option<u64>, s: S) -> Result<S::Ok, S::Error> {
        v.map(|v| v.to_string()).serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
        Option::<String>::deserialize(d)?
            .map(|s| {
                let n = s.parse::<u64>().map_err(serde::de::Error::custom)?;
                if n.to_string() != s {
                    return Err(serde::de::Error::custom("noncanonical optional slot"));
                }
                Ok(n)
            })
            .transpose()
    }
}
mod decimal_streams {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;
    pub fn serialize<S: Serializer>(v: &BTreeMap<String, u64>, s: S) -> Result<S::Ok, S::Error> {
        v.iter()
            .map(|(k, v)| (k.clone(), v.to_string()))
            .collect::<BTreeMap<_, _>>()
            .serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, u64>, D::Error> {
        BTreeMap::<String, String>::deserialize(d)?
            .into_iter()
            .map(|(k, s)| {
                let v = s.parse::<u64>().map_err(serde::de::Error::custom)?;
                if v.to_string() != s {
                    return Err(serde::de::Error::custom("noncanonical stream integer"));
                }
                Ok((k, v))
            })
            .collect()
    }
}

#[cfg(test)]
mod retention_tests {
    use super::*;

    fn receipt(ordinal: u32) -> StoredReceipt {
        let mut signature = vec![3; 64];
        signature[..4].copy_from_slice(&ordinal.to_le_bytes());
        // Framing-only data exercises the private aggregate owner. It creates
        // no decoded event, canonical transaction, origin witness or admission.
        StoredReceipt {
            genesis: [8; 32],
            program: [2; 32],
            signature,
            slot: 12,
            block_hash: [21; 32],
            context_slot: 12,
            finalized: true,
            raw: Value::Null,
            raw_digest: [0; 32],
            block_ordinal: ordinal,
        }
    }

    #[test]
    fn snapshot_refs_share_exact_store_framing_and_bounds() {
        let owned = vec![receipt(1), receipt(2)];
        let refs: Vec<_> = owned.iter().collect();
        let mut reference_bytes = Vec::new();
        serialize_receipts(&refs, &mut reference_bytes).unwrap();
        assert_eq!(receipt_bytes(&owned).unwrap(), reference_bytes);
        let mut snapshot = IndexSnapshot {
            canonical_receipts: vec![CanonicalReceipt {
                context: owned[0].clone(),
            }],
            pending_receipts: vec![owned[1].clone()],
            ..Default::default()
        };
        validate_retained_snapshot(&snapshot).unwrap();
        snapshot
            .pending_receipts
            .resize(MAX_RETAINED_RECEIPTS - 1, receipt(3));
        validate_retained_snapshot(&snapshot).unwrap();
        snapshot.pending_receipts.push(receipt(4));
        assert_eq!(
            validate_retained_snapshot(&snapshot)
                .unwrap_err()
                .to_string(),
            "retained receipt row bound"
        );
    }

    #[test]
    fn aggregate_row_boundary_roundtrips_and_overflow_never_writes() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(store::index_schema()).unwrap();
        let mut rows: Vec<_> = (0..MAX_RETAINED_RECEIPTS)
            .map(|n| receipt(n as u32))
            .collect();
        put_receipts(&c, &rows).unwrap();
        assert_eq!(receipts(&c).unwrap(), rows);
        let before: Vec<u8> = c
            .query_row(
                "SELECT value FROM index_state WHERE key='receipts'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        rows.push(receipt(MAX_RETAINED_RECEIPTS as u32));
        assert_eq!(
            put_receipts(&c, &rows).unwrap_err().to_string(),
            "retained receipt row bound"
        );
        let after: Vec<u8> = c
            .query_row(
                "SELECT value FROM index_state WHERE key='receipts'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(before, after);
        // The same shared reader also rejects a persisted oversized row count.
        c.execute(
            "UPDATE index_state SET value=?1 WHERE key='receipts'",
            [serde_json::to_vec(&rows).unwrap()],
        )
        .unwrap();
        assert_eq!(
            receipts(&c).unwrap_err().to_string(),
            "retained receipt row bound"
        );
    }

    #[test]
    fn canonical_aggregate_byte_limit_is_inclusive_and_exact() {
        let mut rows = vec![receipt(0)];
        rows[0].raw = Value::String(String::new());
        let framing = receipt_bytes(&rows).unwrap().len();
        rows[0].raw = Value::String("x".repeat(MAX_RETAINED_RECEIPT_BYTES - framing));
        let boundary = receipt_bytes(&rows).unwrap();
        assert_eq!(boundary.len(), MAX_RETAINED_RECEIPT_BYTES);
        drop(boundary);
        let mut snapshot = IndexSnapshot {
            pending_receipts: rows.clone(),
            ..Default::default()
        };
        validate_retained_snapshot(&snapshot).unwrap();
        if let Value::String(raw) = &mut snapshot.pending_receipts[0].raw {
            raw.push('x');
        }
        assert_eq!(
            validate_retained_snapshot(&snapshot)
                .unwrap_err()
                .to_string(),
            "retained receipt byte bound"
        );
        drop(snapshot);
        let Value::String(raw) = &mut rows[0].raw else {
            panic!("synthetic string fixture changed shape");
        };
        raw.push('x');
        assert_eq!(
            receipt_bytes(&rows).unwrap_err().to_string(),
            "retained receipt byte bound"
        );
    }
}

#[cfg(test)]
mod money_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Scratch(std::path::PathBuf);
    impl Scratch {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!(
                "fp004-money-{}-{}.sqlite",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )))
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
            let _ = std::fs::remove_file(self.0.with_extension("sqlite.writer-lock"));
        }
    }
    fn binding() -> IndexBinding {
        IndexBinding {
            genesis: [8; 32],
            program: market_client::ID.to_bytes(),
            abi_digest: [4; 32],
            manifest_digest: [5; 32],
        }
    }
    #[test]
    fn money_prefix_asof_is_exact_be8_and_unknown_never_available() {
        let path = Scratch::new();
        let mut store = Store::open(&path.0).unwrap();
        store.migrate_index(&binding()).unwrap();
        let batch = IndexBatch {
            watermark: u64::MAX,
            cursor: vec![42],
            ..Default::default()
        };
        store.commit_index_batch(&binding(), &batch).unwrap();
        let projected = store.index_accounting().unwrap();
        assert_eq!(projected.as_of, u64::MAX);
        assert!(!projected.availability.is_available());
        let (kind, value): (String, Vec<u8>) = store
            .conn
            .query_row(
                "SELECT typeof(value),value FROM index_state WHERE key='money:as_of'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(kind, "blob");
        assert_eq!(value, u64::MAX.to_be_bytes());
        drop(store);
        let store = Store::open(&path.0).unwrap();
        assert_eq!(store.index_accounting().unwrap(), projected);
    }
    #[test]
    fn money_sql_abort_rolls_back_cursor_and_every_document() {
        let path = Scratch::new();
        let mut store = Store::open(&path.0).unwrap();
        store.migrate_index(&binding()).unwrap();
        let before = store.index_snapshot().unwrap();
        let money = store.index_accounting().unwrap();
        store.conn.execute_batch("CREATE TRIGGER stop_money BEFORE INSERT ON index_state WHEN NEW.key='money:as_of' BEGIN SELECT RAISE(ABORT,'synthetic money barrier'); END;").unwrap();
        let batch = IndexBatch {
            watermark: 11,
            cursor: vec![42],
            ..Default::default()
        };
        assert!(store.commit_index_batch(&binding(), &batch).is_err());
        assert_eq!(store.index_snapshot().unwrap(), before);
        assert_eq!(store.index_accounting().unwrap(), money);
        store.conn.execute_batch("DROP TRIGGER stop_money").unwrap();
        store.commit_index_batch(&binding(), &batch).unwrap();
        assert_eq!(store.index_accounting().unwrap().as_of, 11);
    }
    #[test]
    fn malformed_money_projection_fails_and_explicit_rebuild_restores_source() {
        let path = Scratch::new();
        let mut store = Store::open(&path.0).unwrap();
        store.migrate_index(&binding()).unwrap();
        let before = store.index_snapshot().unwrap();
        let money = store.index_accounting().unwrap();
        store
            .conn
            .execute(
                "UPDATE index_state SET value=?1 WHERE key='money:as_of'",
                params![vec![1u8]],
            )
            .unwrap();
        assert!(store.index_accounting().is_err());
        store.rebuild_index(&binding()).unwrap();
        assert_eq!(store.index_accounting().unwrap(), money);
        assert_eq!(store.index_snapshot().unwrap(), before);
    }
}

// BEGIN FP005 WHOLE STORE CENSUS TRANSACTION ACCESSOR.
/// Called only after Store's complete SQL type/length census, inside its tx.
/// This deliberately accepts only the empty-index cut. It is NOT public admission.
pub(crate) fn reconstruction_empty_index_in(
    c: &Connection,
    expected: &IndexBinding,
) -> Result<IndexSnapshot> {
    bound(c, expected)?;
    let state = validated_snapshot(c)?;
    let all = receipts(c)?;
    let empty = IndexSnapshot {
        binding: Some(expected.clone()),
        ..IndexSnapshot::default()
    };
    // Exact equality includes pending/retracted/history/jobs/census/coverage,
    // vaults, streams, counters and cursor: canonical_count alone is insufficient.
    if state != empty || !all.is_empty() || external_frontier_in(c)?.is_some() {
        return Err(err("nonempty index requires approved dependency join"));
    }
    // All money keys must be precisely the native empty projection's rows.
    // No new accounting formula or receipt decoder is introduced.
    validate_money(c, &state)?;
    Ok(state)
}
// END FP005 WHOLE STORE CENSUS TRANSACTION ACCESSOR.

// BEGIN FP005 PRIVATE FULL INDEX OWNER CLOSURE.
/// Future SAME-Deferred-transaction reader, after Store's bounded SQL census.
/// Structural integrity and native money availability only: not source/runtime
/// admission. The existing empty-only consumer remains unchanged and fail closed.
pub(crate) fn reconstruction_full_index_in(
    c: &Connection,
    expected: &IndexBinding,
) -> Result<IndexSnapshot> {
    reconstruction_full_index_in_mode(c, expected, None)
}
pub(crate) fn reconstruction_full_index_in_mode(
    c: &Connection,
    expected: &IndexBinding,
    owned: Option<&super::run::OwnedIndexOutcomesView<'_>>,
) -> Result<IndexSnapshot> {
    bound(c, expected)?;
    let state = validated_snapshot(c)?;
    if external_frontier_in(c)?.is_some() {
        return Err(err("unfinished external index frontier"));
    }
    let unknown: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM index_state WHERE key NOT IN ('binding','snapshot','receipts') AND key NOT GLOB 'money:*')",
        [], |r| r.get(0),
    )?;
    if unknown {
        return Err(err("unknown non-money index namespace"));
    }
    // validated_snapshot already compares the exact money namespace with the
    // native money_rows owner. Audit receipts are never passed to projection.
    let live = receipts(c)?;
    if state.retractions.len() > MAX_RETAINED_RECEIPTS
        || state
            .retractions
            .iter()
            .try_fold(0usize, |n, r| n.checked_add(r.len()))
            .map_or(true, |n| n > MAX_RETAINED_RECEIPT_BYTES)
    {
        return Err(err("audit receipt bound"));
    }
    // Exact ObservationKey equality, with an injective exhaustive commitment
    // tag only because native Commitment does not implement Ord. Neither the
    // enclosing receipt's block_ordinal nor signature alone is observation ID.
    let observation_key = |key: &super::ObservationKey| {
        (
            key.physical.clone(),
            key.observed_slot,
            key.block_hash,
            match key.commitment {
                Commitment::Processed => 0u8,
                Commitment::Confirmed => 1u8,
                Commitment::Finalized => 2u8,
            },
            key.context_slot,
            key.payload_digest,
        )
    };
    let mut observations = BTreeSet::new();
    for receipt in &live {
        let input = receipt.input()?;
        let decoded = decode_receipt(&input.raw, &input.context)
            .map_err(|_| err("live receipt admission"))?;
        for event in &decoded.events {
            if !observations.insert(observation_key(&event.observation)) {
                return Err(err("audit receipt namespace duplication"));
            }
        }
    }
    let mut audit_rows = Vec::new();
    for raw in &state.retractions {
        let audit: StoredReceipt =
            serde_json::from_slice(raw).map_err(|_| err("corrupt audit receipt"))?;
        if audit.finalized || audit.genesis != expected.genesis || audit.program != expected.program
        {
            return Err(err("audit receipt finality/binding"));
        }
        let input = audit.input()?;
        let decoded = decode_receipt(&input.raw, &input.context)
            .map_err(|_| err("audit receipt admission"))?;
        for event in &decoded.events {
            if !observations.insert(observation_key(&event.observation)) {
                return Err(err("audit receipt namespace duplication"));
            }
        }
        audit_rows.push(audit);
    }
    if state.jobs.len() > MAX_RETAINED_RECEIPTS {
        return Err(err("retained index job bound"));
    }
    let retained: Vec<_> = live.iter().chain(audit_rows.iter()).collect();
    // Conservative subset: current job slot must join every retained row.
    // Native producer histories retaining older fork slots need a separate
    // contract; this reader does not claim full producer-history support.
    if let Some(view) = owned {
        if retained
            .iter()
            .any(|receipt| !view.contains_receipt(receipt))
        {
            return Err(err("owned retained observation absent"));
        }
        let mut seen = BTreeSet::new();
        for job in &state.jobs {
            if !job.resolved
                || !seen.insert(job.id)
                || !retained
                    .iter()
                    .any(|receipt| view.matches_job(job, receipt))
            {
                return Err(err("owned canonical job/outcome absent"));
            }
        }
        if retained
            .iter()
            .any(|receipt| !state.jobs.iter().any(|job| view.matches_job(job, receipt)))
        {
            return Err(err("owned retained receipt/audit lacks canonical job"));
        }
    } else {
        let mut by_job: BTreeMap<(Vec<u8>, u64, bool), Vec<usize>> = BTreeMap::new();
        for (ordinal, receipt) in retained.iter().enumerate() {
            by_job
                .entry((receipt.signature.clone(), receipt.slot, receipt.finalized))
                .or_default()
                .push(ordinal);
        }
        let mut seen = BTreeSet::new();
        let mut joined = BTreeSet::new();
        for job in &state.jobs {
            let signature = super::run::validate_retained_index_job(job)
                .map_err(|_| err("retained index job identity"))?;
            if !job.resolved || !seen.insert(job.id) {
                return Err(err("unresolved or duplicate index job"));
            }
            let indices = by_job
                .get(&(signature.to_vec(), job.slot, job.finalized))
                .ok_or_else(|| err("resolved index job without retained receipt/audit"))?;
            for &ordinal in indices {
                let receipt = retained[ordinal];
                let input = receipt.input()?;
                let decoded = decode_receipt(&input.raw, &input.context)
                    .map_err(|_| err("job retained receipt admission"))?;
                if decoded.events.is_empty() {
                    return Err(err(
                        "eventless resolved job requires original outcome proof",
                    ));
                }
                joined.insert(ordinal);
            }
        }
        if joined.len() != live.len() + audit_rows.len() {
            return Err(err("retained receipt/audit without canonical job"));
        }
    }
    // Ok(IndexSnapshot) alone does not mean native financial data is available.
    let (model, _) = monetary_projection(&state)?;
    if !model.replay_complete() {
        eprintln!("FP005_OWNED_RECONSTRUCTION_REFUSAL STAGE=money AVAILABLE={} MISSING_PREFIX={} MARKETS_UNAVAILABLE={}",
            model.availability.is_available(),model.missing_prefix.len(),
            model.markets.values().filter(|m|!m.availability.is_available()).count());
        return Err(err("native financial snapshot unavailable"));
    }
    super::read_api::validate_reconstruction_coverage(&state)
        .map_err(|_| err("native coverage provenance unavailable"))?;
    let census =
        super::run::decode_census(&state.census).map_err(|_| err("native financial census"))?;
    model
        .prove_replay(&census, &state.vaults)
        .map_err(|error| {
            use super::accounting::ReplayGateError as E;
            err(match error {
                E::Incomplete => "native financial snapshot unavailable",
                E::VaultSource => "native financial vaults",
                E::VaultKeys => "native financial vault keys",
                E::VaultIdentity => "native financial vault identity",
                E::Conservation => "native financial conservation unavailable",
            })
        })?;
    Ok(state)
}
// END FP005 PRIVATE FULL INDEX OWNER CLOSURE.

#[cfg(test)]
mod fp005_full_index_owner_tests {
    use super::*;
    use anchor_lang::{AnchorSerialize, Discriminator};
    use market_client::events::{MarketEnvelope, Paused};
    use serde_json::json;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Scratch(std::path::PathBuf);
    impl Scratch {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!(
                "fp005-owner-{}-{}.sqlite",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            )))
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
            let _ = std::fs::remove_file(self.0.with_extension("sqlite.writer-lock"));
        }
    }
    fn receipt(sig: u8, slot: u64, seq: u64, commitment: Commitment) -> ReceiptInput {
        let program = [2; 32];
        let authority = anchor_lang::prelude::Pubkey::find_program_address(
            &[b"__event_authority"],
            &program.into(),
        )
        .0
        .to_bytes();
        let event = Paused {
            envelope: MarketEnvelope {
                schema_version: 1,
                market: [7; 32].into(),
                event_seq: seq,
                slot,
                unix_ts: 123,
            },
        };
        let mut wire = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
        wire.extend(Paused::DISCRIMINATOR);
        event.serialize(&mut wire).unwrap();
        let enc = |bytes: &[u8]| bs58::encode(bytes).into_string();
        ReceiptInput {
            context: ReceiptContext {
                genesis: [8; 32],
                program,
                signature: [sig; 64],
                slot,
                block_hash: Some([9; 32]),
                context_slot: Some(slot + 1),
                commitment,
            },
            block_ordinal: sig as u32,
            raw: json!({"version":"legacy","slot":slot,"blockTime":123,"transaction":{"signatures":[enc(&[sig;64])],"message":{"header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":2},"accountKeys":[enc(&[3;32]),enc(&program),enc(&authority)],"recentBlockhash":enc(&[4;32]),"instructions":[{"programIdIndex":1,"accounts":[2],"data":""}]}},"meta":{"err":null,"innerInstructions":[{"index":0,"instructions":[{"programIdIndex":1,"accounts":[2],"data":enc(&wire),"stackHeight":2}]}]}}),
        }
    }
    fn complete_local_batch() -> (IndexBinding, IndexBatch) {
        use crate::indexer::{history::OriginWitness, read_api::CoverageOrigin};
        use crate::rpc::{AccountSnapshot, RpcAccount};
        use anchor_lang::{prelude::Pubkey, solana_program::program_pack::Pack, AccountSerialize};
        use anchor_spl::token::{self, spl_token::state::AccountState};
        use market_client::{
            events::{ConfigChanged, GlobalEnvelope},
            state,
        };

        let program = market_client::ID;
        let (config, bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &program);
        let (vault, vault_bump) =
            Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &program);
        let account = state::Config {
            version: 1,
            bump,
            seq: 1,
            usdc_mint: [7; 32].into(),
            referral_vault: vault,
            referral_vault_bump: vault_bump,
            ..Default::default()
        };
        let mut data = Vec::new();
        account.try_serialize(&mut data).unwrap();
        let census = serde_json::to_vec(&json!({"context_slot":"10","usdc_mint":vec![7;32],
        "accounts":[{"pubkey":config.to_bytes(),"owner":program.to_bytes(),"data":data,
        "executable":false,"lamports":"1","rent_epoch":"0","space":data.len().to_string()}]}))
        .unwrap();
        let binding = IndexBinding {
            genesis: [8; 32],
            program: program.to_bytes(),
            abi_digest: crate::indexer::run::abi_digest(),
            manifest_digest: [9; 32],
        };
        let witness = OriginWitness {
            genesis: binding.genesis,
            program: binding.program,
            abi_digest: binding.abi_digest,
            elf_digest: [10; 32],
            slot: 0,
            signature: None,
            genesis_config_digest: [11; 32],
            initial_census_digest: [12; 32],
        };
        let origin = CoverageOrigin::from_local(&witness, &binding, 10, &census).unwrap();
        let mut event = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
        event.extend(ConfigChanged::DISCRIMINATOR);
        ConfigChanged {
            envelope: GlobalEnvelope {
                schema_version: 1,
                subject: config,
                subject_seq: 1,
                slot: 1,
                unix_ts: 1,
            },
        }
        .serialize(&mut event)
        .unwrap();
        let mut input = receipt(3, 1, 1, Commitment::Finalized);
        input.context.program = binding.program;
        input.context.context_slot = Some(10);
        input.block_ordinal = 0;
        let authority = Pubkey::find_program_address(&[b"__event_authority"], &program).0;
        input.raw["transaction"]["message"]["accountKeys"][1] = json!(program.to_string());
        input.raw["transaction"]["message"]["accountKeys"][2] = json!(authority.to_string());
        input.raw["meta"]["innerInstructions"][0]["instructions"][0]["data"] =
            json!(bs58::encode(event).into_string());
        let mut token_data = vec![0; token::spl_token::state::Account::LEN];
        token::spl_token::state::Account::pack(
            token::spl_token::state::Account {
                mint: account.usdc_mint,
                owner: config,
                state: AccountState::Initialized,
                ..Default::default()
            },
            &mut token_data,
        )
        .unwrap();
        let vaults = crate::indexer::reconcile::encode_vault_snapshot(
            &[vault.to_bytes()],
            &AccountSnapshot {
                context_slot: 10,
                accounts: vec![Some(RpcAccount {
                    owner: token::ID.to_bytes(),
                    data: token_data,
                    executable: false,
                    lamports: 1,
                    rent_epoch: 0,
                    space: Some(165),
                })],
            },
        )
        .unwrap();
        (
            binding,
            IndexBatch {
                watermark: 10,
                receipts: vec![input],
                census,
                vaults,
                cursor: serde_json::to_vec(&json!({"finalized":{"origin_scanned":true},
            "witness":{"genesis":witness.genesis,"program":witness.program,
            "abi_digest":witness.abi_digest,"elf_digest":witness.elf_digest,
            "genesis_config_digest":witness.genesis_config_digest,
            "initial_census_digest":witness.initial_census_digest}}))
                .unwrap(),
                coverage: serde_json::to_vec(&json!({"complete":true,"origin_admitted":true,
            "as_of":"10","census_slot":"10","origin":origin}))
                .unwrap(),
                ..Default::default()
            },
        )
    }

    // SOURCE controls only: synthetic fixtures exercise the existing SQL owner.
    // No native/owned observation or full-history capability is manufactured.
    #[test]
    fn owned_index_prediction_exact_namespace_no_write_source_control() {
        let (_path, mut store, binding) = setup();
        let image = |store: &Store| -> BTreeMap<String, Vec<u8>> {
            let mut statement = store
                .conn
                .prepare("SELECT key,value FROM index_state ORDER BY key")
                .unwrap();
            statement
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .unwrap()
                .collect::<rusqlite::Result<BTreeMap<_, _>>>()
                .unwrap()
        };
        let before = image(&store);
        let (_, mut batch) = complete_local_batch();
        batch.receipts[0].context.signature = [4; 64];
        batch.receipts[0].context.commitment = Commitment::Confirmed;
        batch.receipts[0].raw["transaction"]["signatures"][0] =
            json!(bs58::encode([4; 64]).into_string());
        batch.jobs = vec![job(&[4; 64], batch.receipts[0].context.slot, false)];
        let predicted = predict_index_cells_in(&store.conn, &binding, &batch).unwrap();
        assert_eq!(image(&store), before, "PREDICTION_MUST_NOT_WRITE_SQL");
        assert_ne!(predicted, before, "PREDICTION_MUST_INCLUDE_PENDING_DELTA");
        store.commit_index_batch(&binding, &batch).unwrap();
        assert_eq!(
            image(&store),
            predicted,
            "OWNED_INDEX_EXACT_PREDICTION_REQUIRED"
        );
        assert_eq!(store.index_snapshot().unwrap().pending_count, 1);
    }
    #[test]
    fn owned_index_prediction_abort_does_not_adopt_source_control() {
        let (_path, mut store, binding) = setup();
        let before = store.index_snapshot().unwrap();
        let (_, mut batch) = complete_local_batch();
        batch.receipts.clear();
        batch.cursor = before.cursor.clone();
        let predicted = predict_index_cells_in(&store.conn, &binding, &batch).unwrap();
        store.conn.execute_batch("CREATE TEMP TRIGGER fp005_prediction_abort BEFORE INSERT ON index_state WHEN NEW.key='money:as_of' BEGIN SELECT RAISE(ABORT,'synthetic prediction abort'); END;").unwrap();
        assert!(store.commit_index_batch(&binding, &batch).is_err());
        assert_eq!(store.index_snapshot().unwrap(), before);
        assert_eq!(
            predict_index_cells_in(&store.conn, &binding, &batch).unwrap(),
            predicted
        );
    }
    fn job(signature: &[u8], slot: u64, finalized: bool) -> IndexJob {
        let signature_text = bs58::encode(signature).into_string();
        let payload = format!(
            "{{\"signature\":\"{}\",\"slot\":\"{}\",\"finalized\":{}}}",
            signature_text, slot, finalized
        )
        .into_bytes();
        let mut identity = signature.to_vec();
        identity.push(u8::from(finalized));
        IndexJob {
            id: digest_bytes(&identity),
            slot,
            finalized,
            resolved: true,
            payload,
        }
    }
    fn setup() -> (Scratch, Store, IndexBinding) {
        let path = Scratch::new();
        let mut store = Store::open(&path.0).unwrap();
        let (binding, mut batch) = complete_local_batch();
        let r = &batch.receipts[0];
        batch
            .jobs
            .push(job(&r.context.signature, r.context.slot, true));
        store.migrate_index(&binding).unwrap();
        store.commit_index_batch(&binding, &batch).unwrap();
        (path, store, binding)
    }
    fn closure(store: &Store, binding: &IndexBinding) -> Result<IndexSnapshot> {
        let tx = store.conn.unchecked_transaction()?;
        reconstruction_full_index_in(&tx, binding)
    }
    #[test]
    fn finalized_first_retains_confirmed_job_audit_without_reapplying_money() {
        let (_path, mut store, binding) = setup();
        let before = closure(&store, &binding).unwrap();
        let mut confirmed = before.canonical_receipts[0].context.input().unwrap();
        confirmed.context.commitment = Commitment::Confirmed;
        let expected = StoredReceipt::from_input(&confirmed).unwrap();
        let (_, mut batch) = complete_local_batch();
        batch.jobs = vec![job(
            &confirmed.context.signature,
            confirmed.context.slot,
            false,
        )];
        batch.receipts = vec![confirmed];
        store.commit_index_batch(&binding, &batch).unwrap();
        let after = closure(&store, &binding)
            .expect("resolved confirmed job must retain its original audit receipt");
        assert_eq!(after.canonical_receipts, before.canonical_receipts);
        assert!(after.pending_receipts.is_empty());
        assert_eq!(
            after.retractions,
            vec![serde_json::to_vec(&expected).unwrap()]
        );
        assert_eq!(money_rows(&after).unwrap(), money_rows(&before).unwrap());
        store.commit_index_batch(&binding, &batch).unwrap();
        assert_eq!(
            closure(&store, &binding).unwrap(),
            after,
            "reobserving the same audit is idempotent"
        );
    }
    #[test]
    fn confirmed_finalized_same_batch_retains_both_job_joins_in_either_order() {
        for finalized_first in [false, true] {
            let path = Scratch::new();
            let mut store = Store::open(&path.0).unwrap();
            let (binding, mut batch) = complete_local_batch();
            let finalized = batch.receipts[0].clone();
            let mut confirmed = finalized.clone();
            confirmed.context.commitment = Commitment::Confirmed;
            let audit =
                serde_json::to_vec(&StoredReceipt::from_input(&confirmed).unwrap()).unwrap();
            batch.jobs = vec![
                job(&finalized.context.signature, finalized.context.slot, true),
                job(&confirmed.context.signature, confirmed.context.slot, false),
            ];
            batch.receipts = if finalized_first {
                vec![finalized, confirmed]
            } else {
                vec![confirmed, finalized]
            };
            store.migrate_index(&binding).unwrap();
            store.commit_index_batch(&binding, &batch).unwrap();
            let snapshot = closure(&store, &binding)
                .expect("receipt arrival order cannot discard a resolved job's proof");
            assert_eq!(snapshot.jobs.len(), 2);
            assert_eq!(snapshot.canonical_receipts.len(), 1);
            assert!(snapshot.pending_receipts.is_empty());
            assert_eq!(snapshot.retractions, vec![audit]);
            assert_eq!(
                snapshot.events.len(),
                1,
                "audit never reapplies the canonical event"
            );
        }
    }
    fn pending(store: &mut Store, binding: &IndexBinding) -> StoredReceipt {
        let mut r = store.index_snapshot().unwrap().canonical_receipts[0]
            .context
            .input()
            .unwrap();
        r.context.signature = [4; 64];
        r.context.commitment = Commitment::Confirmed;
        r.raw["transaction"]["signatures"][0] = json!(bs58::encode([4; 64]).into_string());
        let (_, mut b) = complete_local_batch();
        b.receipts = vec![r.clone()];
        b.jobs = vec![job(&[4; 64], r.context.slot, false)];
        store.commit_index_batch(binding, &b).unwrap();
        StoredReceipt::from_input(&r).unwrap()
    }
    fn audit(store: &mut Store, binding: &IndexBinding) -> StoredReceipt {
        let r = pending(store, binding);
        let (_, mut b) = complete_local_batch();
        b.receipts.clear();
        b.retractions = vec![ObservationRetraction {
            signature: r.signature.clone(),
            slot: r.slot,
            block_hash: r.block_hash,
        }];
        store.commit_index_batch(binding, &b).unwrap();
        r
    }
    #[test]
    fn native_bootstrap_nonempty_and_pending_audit_closure_preserve_money() {
        let (_path, mut store, binding) = setup();
        let baseline = closure(&store, &binding).unwrap();
        assert!(!baseline.canonical_receipts.is_empty());
        assert!(store
            .index_accounting()
            .unwrap()
            .availability
            .is_available());
        let money = stored_money(&store.conn).unwrap();
        pending(&mut store, &binding);
        assert_eq!(closure(&store, &binding).unwrap().pending_count, 1);
        // Use a fresh fixture so each retained/audit join has exactly one target.
        let (_path2, mut second, binding2) = setup();
        audit(&mut second, &binding2);
        let state = closure(&second, &binding2).unwrap();
        assert_eq!(state.retractions.len(), 1);
        assert_eq!(state.pending_count, 0);
        assert_eq!(stored_money(&second.conn).unwrap(), money);
        assert_eq!(state.canonical_receipts, baseline.canonical_receipts);
    }
    #[test]
    fn audit_corruption_finality_binding_digest_and_raw_are_refused() {
        for case in 0..4 {
            let (_path, mut store, binding) = setup();
            let original = audit(&mut store, &binding);
            closure(&store, &binding).unwrap();
            let mut state = store.index_snapshot().unwrap();
            let mut r = original;
            match case {
                0 => r.finalized = true,
                1 => r.genesis = [99; 32],
                2 => r.raw_digest = [99; 32],
                _ => {
                    r.raw["transaction"]["signatures"][0] =
                        json!(bs58::encode([99; 64]).into_string());
                    r.raw_digest = digest_bytes(&serde_json::to_vec(&r.raw).unwrap());
                }
            }
            state.retractions[0] = serde_json::to_vec(&r).unwrap();
            put(&store.conn, "snapshot", &state).unwrap();
            let expected = match case {
                0 | 1 => "audit receipt finality/binding",
                2 => "retained raw receipt digest mismatch",
                _ => "audit receipt admission",
            };
            assert_eq!(closure(&store, &binding).unwrap_err().to_string(), expected);
        }
    }
    #[test]
    fn canonical_job_identity_and_coherent_unjoinable_targets_are_refused() {
        for case in 0..6 {
            let (_path, store, binding) = setup();
            closure(&store, &binding).unwrap();
            let mut state = store.index_snapshot().unwrap();
            let original = state.jobs[0].clone();
            match case {
                0 => state.jobs[0].id = [99; 32],
                1 => state.jobs[0] = job(&[3; 64], 2, true),
                2 => state.jobs[0] = job(&[3; 64], 1, false),
                3 => state.jobs[0].payload = b"{}".to_vec(),
                4 => state.jobs[0] = job(&[99; 64], 1, true),
                _ => state.jobs[0].resolved = false,
            }
            assert_ne!(state.jobs[0], original);
            put(&store.conn, "snapshot", &state).unwrap();
            let expected = match case {
                0 | 3 => "retained index job identity",
                5 => "snapshot unresolved canonical job",
                _ => "resolved index job without retained receipt/audit",
            };
            assert_eq!(closure(&store, &binding).unwrap_err().to_string(), expected);
        }
    }
    #[test]
    fn unknown_namespace_and_native_ok_but_unavailable_are_refused() {
        let (_path, store, binding) = setup();
        closure(&store, &binding).unwrap();
        store
            .conn
            .execute(
                "INSERT INTO index_state(key,value) VALUES('foreign:test',x'00')",
                [],
            )
            .unwrap();
        assert_eq!(
            closure(&store, &binding).unwrap_err().to_string(),
            "unknown non-money index namespace"
        );
        let path = Scratch::new();
        let mut empty = Store::open(&path.0).unwrap();
        empty.migrate_index(&binding).unwrap();
        assert!(empty.index_snapshot().is_ok());
        assert!(!empty
            .index_accounting()
            .unwrap()
            .availability
            .is_available());
        assert_eq!(
            closure(&empty, &binding).unwrap_err().to_string(),
            "native financial snapshot unavailable"
        );
    }

    #[test]
    fn native_model_ok_does_not_prove_coverage_origin() {
        let (_path, store, binding) = setup();
        closure(&store, &binding).unwrap();
        let mut state = store.index_snapshot().unwrap();
        let mut coverage: serde_json::Value = serde_json::from_slice(&state.coverage).unwrap();
        coverage["origin"]["binding"]["genesis"] = json!(vec![99; 32]);
        state.coverage = serde_json::to_vec(&coverage).unwrap();
        // Use the exact existing closed origin wire field; a foreign binding
        // or unknown field must fail native provenance without a fake authority.
        assert!(crate::indexer::read_api::validate_reconstruction_coverage(&state).is_err());
        let model =
            crate::indexer::read_api::FinancialReadModel::from_snapshot(&state, 1_800_000_000)
                .unwrap();
        let page = crate::indexer::read_api::ReadSnapshotCache::default()
            .query(
                &model,
                &crate::indexer::read_api::ReadQuery::history(),
                None,
                10,
            )
            .unwrap();
        assert_eq!(page["coverage"]["complete"], json!(false));
        assert!(page["coverage"]["unknown_reasons"]
            .as_array()
            .unwrap()
            .iter()
            .any(|reason| reason == "invalid_coverage_origin"));
        put(&store.conn, "snapshot", &state).unwrap();
        assert_eq!(
            closure(&store, &binding).unwrap_err().to_string(),
            "native coverage provenance unavailable"
        );
    }
    #[test]
    fn failed_audit_target_is_not_invented_as_resolved() {
        let (_path, mut store, binding) = setup();
        let mut r = store.index_snapshot().unwrap().canonical_receipts[0]
            .context
            .input()
            .unwrap();
        r.context.signature = [4; 64];
        r.context.commitment = Commitment::Confirmed;
        r.raw["transaction"]["signatures"][0] = json!(bs58::encode([4; 64]).into_string());
        r.raw["meta"]["err"] = json!({"InstructionError":[0,"InvalidArgument"]});
        assert!(decode_receipt(&r.raw, &r.context)
            .unwrap()
            .events
            .is_empty());
        let (_, mut b) = complete_local_batch();
        b.receipts = vec![r];
        b.jobs = vec![job(&[4; 64], 1, false)];
        store.commit_index_batch(&binding, &b).unwrap();
        assert_eq!(
            closure(&store, &binding).unwrap_err().to_string(),
            "eventless resolved job requires original outcome proof"
        );
    }

    #[test]
    fn audit_namespace_duplicates_live_overlap_and_unretained_job_refuse() {
        for overlap in [false, true] {
            let (_path, mut store, binding) = setup();
            if overlap {
                pending(&mut store, &binding);
            } else {
                audit(&mut store, &binding);
            }
            closure(&store, &binding).unwrap();
            let mut state = store.index_snapshot().unwrap();
            if overlap {
                state
                    .retractions
                    .push(serde_json::to_vec(&state.pending_receipts[0]).unwrap());
            } else {
                state.retractions.push(state.retractions[0].clone());
            }
            put(&store.conn, "snapshot", &state).unwrap();
            assert_eq!(
                closure(&store, &binding).unwrap_err().to_string(),
                "audit receipt namespace duplication"
            );
        }
        let (_path, store, binding) = setup();
        let mut state = store.index_snapshot().unwrap();
        state.jobs.clear();
        put(&store.conn, "snapshot", &state).unwrap();
        assert_eq!(
            closure(&store, &binding).unwrap_err().to_string(),
            "retained receipt/audit without canonical job"
        );
    }
    #[test]
    fn exact_native_money_rows_are_required() {
        let (_path, store, binding) = setup();
        closure(&store, &binding).unwrap();
        store
            .conn
            .execute(
                "INSERT INTO index_state(key,value) VALUES('money:foreign',x'00')",
                [],
            )
            .unwrap();
        assert_eq!(
            closure(&store, &binding).unwrap_err().to_string(),
            "financial projection incident"
        );
    }
    #[test]
    fn corrupt_frontier_is_not_treated_as_absent() {
        let (_path, store, binding) = setup();
        closure(&store, &binding).unwrap();
        store
            .conn
            .execute(
                "INSERT INTO index_state(key,value) VALUES('external_origin_frontier',x'00')",
                [],
            )
            .unwrap();
        assert_eq!(
            closure(&store, &binding).unwrap_err().to_string(),
            "corrupt external frontier state"
        );
    }

    #[test]
    fn block_ordinal_aliases_are_native_duplicate_observations() {
        for overlap in [true, false] {
            let (_path, mut store, binding) = setup();
            let original = if overlap {
                pending(&mut store, &binding)
            } else {
                audit(&mut store, &binding)
            };
            closure(&store, &binding).unwrap(); // Genuine native positive first.
            let mut alias = original.clone();
            alias.block_ordinal += 1;
            assert_ne!(alias, original);
            let before = original.input().unwrap();
            let after = alias.input().unwrap();
            let before = decode_receipt(&before.raw, &before.context).unwrap();
            let after = decode_receipt(&after.raw, &after.context).unwrap();
            assert!(!before.events.is_empty());
            assert_eq!(before.events.len(), after.events.len());
            for (left, right) in before.events.iter().zip(&after.events) {
                assert_eq!(left.physical, right.physical);
                assert_eq!(left.observation, right.observation);
                assert_eq!(
                    super::super::classify_replay(left, right).unwrap(),
                    super::super::ReplayRelation::Duplicate
                );
            }
            let mut state = store.index_snapshot().unwrap();
            state.retractions.push(serde_json::to_vec(&alias).unwrap());
            put(&store.conn, "snapshot", &state).unwrap();
            assert_eq!(
                closure(&store, &binding).unwrap_err().to_string(),
                "audit receipt namespace duplication"
            );
        }
    }
    #[test]
    fn distinct_context_slots_are_not_observation_aliases() {
        let (_path, mut store, binding) = setup();
        let original = pending(&mut store, &binding);
        closure(&store, &binding).unwrap();
        let mut distinct = original.clone();
        distinct.context_slot += 1;
        let left = original.input().unwrap();
        let right = distinct.input().unwrap();
        let left = decode_receipt(&left.raw, &left.context).unwrap();
        let right = decode_receipt(&right.raw, &right.context).unwrap();
        assert_eq!(left.events[0].physical, right.events[0].physical);
        assert_ne!(left.events[0].observation, right.events[0].observation);
        assert_eq!(
            super::super::classify_replay(&left.events[0], &right.events[0]).unwrap(),
            super::super::ReplayRelation::PendingObservation
        );
        let mut state = store.index_snapshot().unwrap();
        state
            .retractions
            .push(serde_json::to_vec(&distinct).unwrap());
        put(&store.conn, "snapshot", &state).unwrap();
        closure(&store, &binding).unwrap();
    }
    #[test]
    fn native_fork_replacement_positive_and_return_conservative_refusal() {
        let (_path, mut store, binding) = setup();
        let original = pending(&mut store, &binding);
        closure(&store, &binding).unwrap();
        let mut replacement = original.input().unwrap();
        replacement.context.block_hash = Some([71; 32]);
        let (_, mut batch) = complete_local_batch();
        batch.receipts = vec![replacement];
        batch.jobs = vec![job(&original.signature, original.slot, false)];
        store.commit_index_batch(&binding, &batch).unwrap();
        let replaced = closure(&store, &binding).unwrap();
        assert_eq!(replaced.retractions.len(), 1);
        assert_eq!(replaced.pending_count, 1);
        // Native producer retains the first fork in audit on return. Supporting
        // that history requires a separate contract, not blanket physical keys.
        batch.receipts = vec![original.input().unwrap()];
        store.commit_index_batch(&binding, &batch).unwrap();
        assert_eq!(store.index_snapshot().unwrap().retractions.len(), 2);
        assert_eq!(
            closure(&store, &binding).unwrap_err().to_string(),
            "audit receipt namespace duplication"
        );
    }
}

/// Data reader inside the caller's existing transaction. No FULL admission.
pub(crate) fn owned_index_snapshot_in(
    c: &Connection,
    expected: &IndexBinding,
) -> Result<IndexSnapshot> {
    bound(c, expected)?;
    validated_snapshot(c)
}
