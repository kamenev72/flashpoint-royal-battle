//! Durable custody and recovery of caller-signed legacy packets.
//!
//! The caller owns instruction construction and the immutable expected message.
//! Account decoding remains the reconciler's responsibility: its callback must
//! validate one finalized, identity-checked snapshot at the supplied floor.
use crate::{
    planner::{command_id, decode_command, decode_overlay, CommandActionV1, CommandV1},
    rpc::{Commitment, LoopbackRpc, RpcError, SignatureSnapshot},
    store::{
        digest_bytes, Intent, IntentId, Observation, SignedSubmission, SourceEligibility, Store,
        StoreError, TransportState,
    },
};
use anchor_lang::{
    prelude::Pubkey, solana_program::instruction::Instruction, InstructionData, ToAccountMetas,
};
use market_client::{
    state::seeds,
    templates::FullTermsV1,
    transaction::{
        expected_message, restore_legacy_transaction, FenceContext, LegacyBuildError,
        FENCE_COMPUTE_UNIT_LIMIT,
    },
};
use serde::{Deserialize, Serialize};
use solana_message::Message;
use std::{fmt, str::FromStr};

#[derive(Debug)]
pub enum SenderError {
    Store(StoreError),
    Packet(LegacyBuildError),
    Rpc(RpcError),
    InvalidIntent,
    ChainMismatch,
    Ineligible,
    PacketMetadata,
    StaleContext,
    InvalidStatus,
    ReceiptMismatch,
    Demo(crate::store::DemoControlError),
}
impl fmt::Display for SenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "sender refused: {self:?}")
    }
}
impl std::error::Error for SenderError {}
impl From<StoreError> for SenderError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}
impl From<LegacyBuildError> for SenderError {
    fn from(e: LegacyBuildError) -> Self {
        Self::Packet(e)
    }
}
impl From<RpcError> for SenderError {
    fn from(e: RpcError) -> Self {
        Self::Rpc(e)
    }
}
impl From<crate::store::DemoControlError> for SenderError {
    fn from(error: crate::store::DemoControlError) -> Self {
        Self::Demo(error)
    }
}
type Result<T> = std::result::Result<T, SenderError>;

/// Persistable public identities for immutable command reconstruction.
/// Creation rent and terminal rent refunds retain their original payer identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicContext {
    pub fee_payer: [u8; 32],
    pub creation_payer: [u8; 32],
    pub creator: [u8; 32],
    pub resolver: [u8; 32],
    pub pauser: [u8; 32],
    pub usdc_mint: [u8; 32],
    pub rent_refund_to: [u8; 32],
    pub admin: [u8; 32],
    pub compute_unit_price_micro_lamports: u64,
}

/// Reconstruct an SDK message from the canonical command, public context and
/// stored blockhash. No signed packet, account read, signer or RPC is consulted.
pub fn command_message(
    command: &CommandV1,
    context: &PublicContext,
    blockhash: [u8; 32],
) -> Result<Message> {
    // This owner validates the identity, action policy and counter overflow.
    command_id(command).map_err(|_| SenderError::InvalidIntent)?;
    let terms =
        FullTermsV1::decode(&command.original_terms).map_err(|_| SenderError::InvalidIntent)?;
    let market_id = terms.market_id().map_err(|_| SenderError::InvalidIntent)?;
    let config = Pubkey::find_program_address(&[seeds::CONFIG], &market_client::ID).0;
    let market = Pubkey::find_program_address(&[seeds::MARKET, &market_id], &market_client::ID).0;
    let event_authority =
        Pubkey::find_program_address(&[b"__event_authority"], &market_client::ID).0;
    let pauser = Pubkey::new_from_array(context.pauser);
    let instruction = |accounts, data| Instruction {
        program_id: market_client::ID,
        accounts,
        data,
    };
    let pause = || {
        instruction(
            market_client::accounts::Pause {
                config,
                market,
                pauser,
                event_authority,
                program: market_client::ID,
            }
            .to_account_metas(None),
            market_client::instruction::Pause {}.data(),
        )
    };
    let expected_seq = || {
        command
            .expected
            .as_ref()
            .map(|expected| expected.lifecycle_seq)
            .ok_or(SenderError::InvalidIntent)
    };
    let resume = |expected_lifecycle_seq| {
        instruction(
            market_client::accounts::Resume {
                config,
                market,
                pauser,
                event_authority,
                program: market_client::ID,
            }
            .to_account_metas(None),
            market_client::instruction::Resume {
                expected_lifecycle_seq,
            }
            .data(),
        )
    };
    let (instructions, limit) = match command.action {
        CommandActionV1::CreateThenPause {
            admission_deadline_slot,
        } => {
            let active_slot = terms
                .active_slot_pda()
                .map_err(|_| SenderError::InvalidIntent)?
                .0;
            let vault =
                Pubkey::find_program_address(&[seeds::VAULT, market.as_ref()], &market_client::ID)
                    .0;
            let token_program = Pubkey::from_str("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA")
                .map_err(|_| SenderError::InvalidIntent)?;
            let create = instruction(
                market_client::accounts::CreateMarket {
                    config,
                    creator: Pubkey::new_from_array(context.creator),
                    payer: Pubkey::new_from_array(context.creation_payer),
                    usdc_mint: Pubkey::new_from_array(context.usdc_mint),
                    market,
                    active_slot,
                    vault,
                    token_program,
                    system_program: Pubkey::default(),
                    event_authority,
                    program: market_client::ID,
                }
                .to_account_metas(None),
                market_client::instruction::CreateMarket {
                    args: market_client::CreateMarketArgs {
                        source_id: terms.source_id,
                        fixture_id: terms.fixture_id,
                        template_id: terms.template_id,
                        template_version: terms.template_version,
                        question_key: terms
                            .question_key()
                            .map_err(|_| SenderError::InvalidIntent)?,
                        birth_ref: terms.birth_ref,
                        terms_hash: terms.terms_hash().map_err(|_| SenderError::InvalidIntent)?,
                        k: terms.k,
                        admission_deadline_slot,
                    },
                }
                .data(),
            );
            (vec![create, pause()], market_client::cu::CREATE_THEN_PAUSE)
        }
        CommandActionV1::Pause => (vec![pause()], market_client::cu::PAUSE),
        CommandActionV1::Fence => {
            let fence = FenceContext {
                config,
                market,
                pauser_authority: pauser,
                expected_lifecycle_seq: expected_seq()?,
            };
            (fence.instructions().to_vec(), FENCE_COMPUTE_UNIT_LIMIT)
        }
        CommandActionV1::ExtendThenResume {
            admission_deadline_slot,
        } => {
            let extend = instruction(
                market_client::accounts::ExtendAdmission {
                    config,
                    market,
                    pauser,
                    event_authority,
                    program: market_client::ID,
                }
                .to_account_metas(None),
                market_client::instruction::ExtendAdmission {
                    new_deadline_slot: admission_deadline_slot,
                }
                .data(),
            );
            // Extend increments only event_seq; Resume consumes the original CAS.
            (
                vec![extend, resume(expected_seq()?)],
                market_client::cu::EXTEND_THEN_RESUME,
            )
        }
        CommandActionV1::Resume => (vec![resume(expected_seq()?)], market_client::cu::RESUME),
        CommandActionV1::Resolve {
            index,
            resolution_ref,
        } => {
            let active_slot = terms
                .active_slot_pda()
                .map_err(|_| SenderError::InvalidIntent)?
                .0;
            let resolve = instruction(
                market_client::accounts::Resolve {
                    config,
                    market,
                    active_slot,
                    rent_refund_to: Pubkey::new_from_array(context.rent_refund_to),
                    resolver: Pubkey::new_from_array(context.resolver),
                    event_authority,
                    program: market_client::ID,
                }
                .to_account_metas(None),
                market_client::instruction::Resolve {
                    expected_lifecycle_seq: expected_seq()?,
                    outcome: index,
                    resolution_ref,
                }
                .data(),
            );
            (vec![resolve], market_client::cu::RESOLVE_RESOLVED)
        }
        CommandActionV1::Void {
            reason,
            resolution_ref,
        } => {
            let reason = match reason {
                crate::planner::VoidReasonV1::FalsePremise => {
                    market_client::state::void_reason::FALSE_PREMISE
                }
                _ => return Err(SenderError::InvalidIntent),
            };
            let active_slot = terms
                .active_slot_pda()
                .map_err(|_| SenderError::InvalidIntent)?
                .0;
            let void = instruction(
                market_client::accounts::Void {
                    config,
                    market,
                    active_slot,
                    rent_refund_to: Pubkey::new_from_array(context.rent_refund_to),
                    resolver: Pubkey::new_from_array(context.resolver),
                    event_authority,
                    program: market_client::ID,
                }
                .to_account_metas(None),
                market_client::instruction::Void {
                    expected_lifecycle_seq: expected_seq()?,
                    reason,
                    resolution_ref,
                }
                .data(),
            );
            (vec![void], market_client::cu::VOID)
        }
    };
    Ok(expected_message(
        blockhash.into(),
        &Pubkey::new_from_array(context.fee_payer),
        &instructions,
        limit,
        context.compute_unit_price_micro_lamports,
    ))
}

/// Implementations must request signature history, including archived statuses.
pub trait SenderRpc {
    fn native_terminal_observation(&self,read:crate::rpc::NativeTerminalRead<'_>)
        ->std::result::Result<crate::rpc::NativeTerminalPoll,RpcError> {
        // Ordinary adapters can track status, but cannot issue terminal proof.
        if self.genesis_hash()? != read.genesis { return Err(RpcError::InvalidResponse); }
        let signature: [u8;64] = read.checked.signature().as_ref().try_into().map_err(|_|RpcError::InvalidInput)?;
        let snapshot = self.signature_statuses(&[signature])?;
        Ok(crate::rpc::NativeTerminalPoll { snapshot, observation: None })
    }

    fn genesis_hash(&self) -> std::result::Result<[u8; 32], RpcError>;
    fn block_height(&self, min_context_slot: u64) -> std::result::Result<u64, RpcError>;
    fn slot(&self, min_context_slot: u64) -> std::result::Result<u64, RpcError>;
    fn signature_statuses(
        &self,
        signatures: &[[u8; 64]],
    ) -> std::result::Result<SignatureSnapshot, RpcError>;
    fn send_transaction(
        &self,
        packet: &[u8],
        min_context_slot: u64,
    ) -> std::result::Result<[u8; 64], RpcError>;
}
impl SenderRpc for LoopbackRpc {
    fn native_terminal_observation(&self,read:crate::rpc::NativeTerminalRead<'_>)
        ->std::result::Result<crate::rpc::NativeTerminalPoll,RpcError> { self.native_terminal_poll(read) }

    fn genesis_hash(&self) -> std::result::Result<[u8; 32], RpcError> {
        LoopbackRpc::genesis_hash(self)
    }
    fn block_height(&self, floor: u64) -> std::result::Result<u64, RpcError> {
        LoopbackRpc::block_height(self, floor)
    }
    fn slot(&self, floor: u64) -> std::result::Result<u64, RpcError> {
        LoopbackRpc::slot(self, floor)
    }
    fn signature_statuses(
        &self,
        s: &[[u8; 64]],
    ) -> std::result::Result<SignatureSnapshot, RpcError> {
        LoopbackRpc::signature_statuses(self, s)
    }
    fn send_transaction(&self, p: &[u8], floor: u64) -> std::result::Result<[u8; 64], RpcError> {
        LoopbackRpc::send_transaction(self, p, floor)
    }
}

impl SenderRpc for crate::rpc::RpcClient {
    fn native_terminal_observation(&self,read:crate::rpc::NativeTerminalRead<'_>)
        ->std::result::Result<crate::rpc::NativeTerminalPoll,RpcError> { crate::rpc::RpcClient::native_terminal_poll(self,read) }

    fn genesis_hash(&self) -> std::result::Result<[u8; 32], RpcError> {
        crate::rpc::RpcClient::genesis_hash(self)
    }
    fn block_height(&self, floor: u64) -> std::result::Result<u64, RpcError> {
        crate::rpc::RpcClient::block_height(self, floor)
    }
    fn slot(&self, floor: u64) -> std::result::Result<u64, RpcError> {
        crate::rpc::RpcClient::slot(self, floor)
    }
    fn signature_statuses(
        &self,
        signatures: &[[u8; 64]],
    ) -> std::result::Result<SignatureSnapshot, RpcError> {
        crate::rpc::RpcClient::signature_statuses(self, signatures)
    }
    fn send_transaction(
        &self,
        packet: &[u8],
        floor: u64,
    ) -> std::result::Result<[u8; 64], RpcError> {
        crate::rpc::RpcClient::send_transaction(self, packet, floor)
    }
}

/// Trusted finalized reconciliation result, distinct from signature success.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountEvidence {
    Pending,
    Satisfied { context_slot: u64 },
    Conflict { context_slot: u64 },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendOutcome {
    Pending,
    ReceiptAccepted,
    FinalizedSuccess,
    FinalizedError,
    FinalizedAccountsSatisfied,
    ExpiredUnresolved,
    Conflict,
}

/// The same immutable identity owner is used by Sender and protected SQL adapters.
pub(crate) fn validate_intent(
    intent: &Intent,
    binding: Option<([u8; 32], [u8; 32])>,
    program: [u8; 32],
) -> Result<CommandV1> {
    let c = decode_command(&intent.command).map_err(|_| SenderError::InvalidIntent)?;
    if command_id(&c).map_err(|_| SenderError::InvalidIntent)? != intent.id
        || c.basis.source != intent.source_revision.source
        || c.basis.fixture != intent.source_revision.fixture
        || c.basis.seq != intent.source_revision.seq
        || c.basis.projection_digest != intent.causal_digest
    {
        return Err(SenderError::InvalidIntent);
    }
    if program != market_client::ID.to_bytes()
        || c.basis.program != program
        || binding != Some((c.basis.genesis, program))
    {
        return Err(SenderError::ChainMismatch);
    }
    Ok(c)
}

pub(crate) fn validate_eligibility(
    intent: &Intent,
    c: &CommandV1,
    facts: &crate::store::SenderFacts,
    program: [u8; 32],
) -> Result<()> {
    if !matches!(intent.eligibility, SourceEligibility::Eligible)
        || intent.finalized_accounts_satisfied
        || !matches!(
            intent.transport,
            TransportState::Planned
                | TransportState::Signed
                | TransportState::Unknown
                | TransportState::ObservedPending
        )
    {
        return Err(SenderError::Ineligible);
    }
    let p = facts.projection.as_ref().ok_or(SenderError::Ineligible)?;
    let overlay = facts.overlay.as_ref().ok_or(SenderError::Ineligible)?;
    let fault = facts.fault;
    let safety = matches!(c.action, CommandActionV1::Pause | CommandActionV1::Fence);
    if (!safety && (p.cursor != intent.source_revision || p.digest != c.basis.projection_digest))
        || (safety
            && (p.cursor.source != c.basis.source
                || p.cursor.fixture != c.basis.fixture
                || p.cursor.seq < c.basis.seq))
        || digest_bytes(&p.bytes) != p.digest
        || !overlay.is_anchored_to(&p)
        || overlay.source_fault != fault
        || overlay.basis.genesis != c.basis.genesis
        || overlay.basis.program != program
        || overlay.basis.context_slot < c.basis.context_slot
        || digest_bytes(&overlay.bytes) != overlay.digest
    {
        return Err(SenderError::Ineligible);
    }
    let plan = decode_overlay(&overlay.bytes).map_err(|_| SenderError::InvalidIntent)?;
    if plan.snapshot.genesis != c.basis.genesis
        || plan.snapshot.program != program
        || plan.snapshot.source != c.basis.source
        || plan.snapshot.fixture != c.basis.fixture
        || plan.snapshot.context_slot != overlay.basis.context_slot
        || plan.source_fault != fault
        || !plan.incidents.is_empty()
        || !plan.plans.iter().any(|p| p.intent == Some(intent.id))
    {
        return Err(SenderError::Ineligible);
    }
    if !matches!(c.action, CommandActionV1::Pause | CommandActionV1::Fence)
        && (!plan.healthy || fault.is_some())
    {
        return Err(SenderError::Ineligible);
    }
    Ok(())
}

pub(crate) fn validate_packet(p: &SignedSubmission, m: &Message, c: &CommandV1) -> Result<()> {
    let checked = restore_legacy_transaction(&p.bytes, m)?;
    if checked.signature().as_ref() != p.signature
        || checked.transaction().message.recent_blockhash.to_bytes() != p.blockhash
        || p.context_slot < c.basis.context_slot
    {
        return Err(SenderError::PacketMetadata);
    }
    Ok(())
}

/// Block HEIGHT and admission SLOT are different native observations.
pub(crate) fn validate_send_time(
    c: &CommandV1,
    packet: &SignedSubmission,
    slot: u64,
    height: u64,
) -> Result<()> {
    let deadline = match c.action {
        CommandActionV1::CreateThenPause {
            admission_deadline_slot,
        }
        | CommandActionV1::ExtendThenResume {
            admission_deadline_slot,
        } => Some(admission_deadline_slot),
        CommandActionV1::Resume => c
            .expected
            .as_ref()
            .map(|market| market.admission_deadline_slot)
            .filter(|slot| *slot != 0),
        _ => None,
    };
    if height > packet.last_valid_block_height || deadline.is_some_and(|deadline| slot > deadline) {
        return Err(SenderError::Ineligible);
    }
    Ok(())
}


/// Results are deliberately separate: neither ACK nor a submit error cancels
/// the existing finalized-account reconciliation obligation.
pub struct OwnedFlightResult {
    pub submitted: Result<SendOutcome>,
    pub reconciled: Result<AccountEvidence>,
}

/// Simulated response loss/corruption after a matching, concrete native ACK.
/// This Rust-only diagnostic does not change the RPC request or issue another send.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OwnedPostResponseFault {
    TimeoutAfterRealAck,
    WrongAckAfterRealAck,
}

/// Data from this flight's concrete RPC ACK and any simulated response fault.
/// An ACK is not a receipt, finality proof, or current-source admission.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct OwnedPostResponseFaultReport {
    pub native_ack: Option<[u8; 64]>,
    pub injected: Option<OwnedPostResponseFault>,
}

/// Submission and account reconciliation retain their independent native results.
pub struct OwnedPostResponseFaultFlight {
    pub flight: OwnedFlightResult,
    pub post_response: OwnedPostResponseFaultReport,
}

#[derive(Default)]
pub(crate) struct OwnedPostResponseFaultState {
    requested: Option<OwnedPostResponseFault>,
    report: OwnedPostResponseFaultReport,
}
impl OwnedPostResponseFaultState {
    pub(crate) fn new(fault: OwnedPostResponseFault) -> Self {
        Self { requested: Some(fault), report: OwnedPostResponseFaultReport::default() }
    }
    pub(crate) fn report(&self) -> OwnedPostResponseFaultReport { self.report }
    pub(crate) fn map_response(&mut self,
        result: std::result::Result<[u8; 64], RpcError>, expected_signature: [u8; 64],
    ) -> Result<[u8; 64]> {
        let ack = result?;
        self.report.native_ack = Some(ack);
        if ack != expected_signature { return Ok(ack); }
        let Some(fault) = self.requested.take() else { return Ok(ack); };
        self.report.injected = Some(fault);
        match fault {
            OwnedPostResponseFault::TimeoutAfterRealAck => Err(SenderError::Rpc(RpcError::Timeout)),
            OwnedPostResponseFault::WrongAckAfterRealAck => {
                let mut wrong_ack = ack;
                wrong_ack[0] ^= 1;
                Ok(wrong_ack)
            }
        }
    }
}

// Mutation and observation ports of the same Sender algorithm. This private
// core never accepts a second RPC issuer or a caller-written proof token.
pub(crate) trait SenderCuts {
    fn genesis_hash(&mut self, _store: &mut Store) -> Result<[u8;32]> { Err(SenderError::InvalidIntent) }
    fn block_height(&mut self, _store: &mut Store, _floor:u64) -> Result<u64> { Err(SenderError::InvalidIntent) }
    fn slot(&mut self, _store:&mut Store, _floor:u64) -> Result<u64> { Err(SenderError::InvalidIntent) }
    fn signature_statuses(&mut self, _store:&mut Store, _signatures:&[[u8;64]]) -> Result<SignatureSnapshot> { Err(SenderError::InvalidIntent) }
    fn native_terminal_observation(&mut self, _store:&mut Store, _read:crate::rpc::NativeTerminalRead<'_>)
        -> Result<crate::rpc::NativeTerminalPoll> { Err(SenderError::InvalidIntent) }
    fn send_transaction(&mut self, _store:&mut Store, _packet:&[u8], _floor:u64) -> Result<[u8;64]> { Err(SenderError::InvalidIntent) }
    fn terminal_legacy_tracking(&mut self, store:&mut Store,id:IntentId) -> Result<bool> { Ok(store.terminal_legacy_tracking(id)?) }
    fn capture_terminal(&mut self, store:&mut Store,id:IntentId,m:&Message) -> Result<Option<crate::store::TerminalCapture>> { Ok(store.capture_terminal_preimage(id,m)?) }
    fn commit_terminal(&mut self, store:&mut Store,capture:crate::store::TerminalCapture,native:crate::rpc::NativeTerminalObservation) -> Result<bool> { Ok(store.commit_native_terminal(capture,native)?) }
    fn advance_floor(&mut self, store:&mut Store, slot:u64) -> Result<()> { store.advance_context_floor(slot)?;Ok(()) }
    fn observe(&mut self, store:&mut Store,id:IntentId,o:Observation) -> Result<()> { store.record_observation(id,o)?;Ok(()) }
    fn accounts(&mut self, store:&mut Store,intent:&Intent,floor:u64) -> Result<AccountEvidence>;
    fn last_attempt(&mut self, _store:&mut Store,_id:IntentId,_slot:u64,_height:u64) -> Result<crate::store::ProtectedAttempt> { Err(SenderError::InvalidIntent) }
    fn before_send(&mut self, _store:&mut Store,_id:IntentId,_attempt:&crate::store::ProtectedAttempt) -> Result<()> { Ok(()) }
}
struct LegacySenderCuts<'a,R,F> {
    rpc:&'a R, accounts:&'a mut F,
    last_attempt:&'a mut dyn FnMut(&mut Store,IntentId,u64,u64)->Result<crate::store::ProtectedAttempt>,
}
impl<R:SenderRpc,F:FnMut(&mut Store,&Intent,u64)->Result<AccountEvidence>> SenderCuts for LegacySenderCuts<'_,R,F> {
    fn genesis_hash(&mut self,_:&mut Store)->Result<[u8;32]> { Ok(self.rpc.genesis_hash()?) }
    fn block_height(&mut self,_:&mut Store,f:u64)->Result<u64> { Ok(self.rpc.block_height(f)?) }
    fn slot(&mut self,_:&mut Store,f:u64)->Result<u64> { Ok(self.rpc.slot(f)?) }
    fn signature_statuses(&mut self,_:&mut Store,s:&[[u8;64]])->Result<SignatureSnapshot> { Ok(self.rpc.signature_statuses(s)?) }
    fn native_terminal_observation(&mut self,_:&mut Store,r:crate::rpc::NativeTerminalRead<'_>)->Result<crate::rpc::NativeTerminalPoll> { Ok(self.rpc.native_terminal_observation(r)?) }
    fn send_transaction(&mut self,_:&mut Store,p:&[u8],f:u64)->Result<[u8;64]> { Ok(self.rpc.send_transaction(p,f)?) }
    fn accounts(&mut self,s:&mut Store,i:&Intent,f:u64)->Result<AccountEvidence> { (self.accounts)(s,i,f) }
    fn last_attempt(&mut self,s:&mut Store,i:IntentId,f:u64,h:u64)->Result<crate::store::ProtectedAttempt> { (self.last_attempt)(s,i,f,h) }
}
struct AccountsSenderCuts<'a,F> { accounts:&'a mut F }
impl<F:FnMut(&mut Store,&Intent,u64)->Result<AccountEvidence>> SenderCuts for AccountsSenderCuts<'_,F> {
    fn accounts(&mut self,s:&mut Store,i:&Intent,f:u64)->Result<AccountEvidence> { (self.accounts)(s,i,f) }
}

pub struct Sender<'a> {
    store: &'a mut Store,
    program: [u8; 32],
}
impl<'a> Sender<'a> {
    pub fn new(store: &'a mut Store, program: [u8; 32]) -> Self {
        Self { store, program }
    }
    fn intent(&self, id: IntentId) -> Result<(Intent, CommandV1)> {
        let intent = self.store.intent(id)?.ok_or(SenderError::InvalidIntent)?;
        let command = validate_intent(&intent, self.store.chain_binding()?, self.program)?;
        Ok((intent, command))
    }
    fn eligible(&self, intent: &Intent, c: &CommandV1) -> Result<()> {
        validate_eligibility(intent, c, &self.store.sender_facts(intent)?, self.program)
    }
    fn check_packet(&self, p: &SignedSubmission, m: &Message, c: &CommandV1) -> Result<()> {
        validate_packet(p, m, c)
    }
    /// No signer or private key crosses this boundary. The Store commits before
    /// this method returns; every physical submission reloads those exact bytes.
    pub fn persist(&mut self, id: IntentId, p: &SignedSubmission, m: &Message) -> Result<bool> {
        let (intent, c) = self.intent(id)?;
        self.eligible(&intent, &c)?;
        self.check_packet(p, m, &c)?;
        if p.context_slot < self.store.context_floor()? {
            return Err(SenderError::StaleContext);
        }
        Ok(self.store.persist_signed(id, p)?)
    }
    fn floor(&self, i: &Intent, p: &SignedSubmission) -> Result<u64> {
        Ok(self
            .store
            .context_floor()?
            .max(p.context_slot)
            .max(i.observation_context_slot))
    }
    fn chain<R: SenderRpc>(&self, c: &CommandV1, rpc: &R) -> Result<()> {
        if rpc.genesis_hash()? != c.basis.genesis {
            return Err(SenderError::ChainMismatch);
        }
        Ok(())
    }
    fn observe(&mut self, id: IntentId, o: Observation) -> Result<()> {
        Ok(self.store.record_observation(id, o)?)
    }
    /// Polling remains available for quarantined and expired packets. Neither
    /// source invalidation nor expiry cancels an already attempted signature.
    pub fn poll<R: SenderRpc, F: FnMut(&mut Store, &Intent, u64) -> Result<AccountEvidence>>(
        &mut self, id: IntentId, m: &Message, rpc: &R, accounts: &mut F,
    ) -> Result<SendOutcome> {
        let mut unused = |_: &mut Store, _: IntentId, _: u64, _: u64| Err(SenderError::InvalidIntent);
        let mut cuts = LegacySenderCuts { rpc, accounts, last_attempt: &mut unused };
        self.poll_with_cuts(id, m, &mut cuts)
    }
    pub fn submit<R: SenderRpc, F: FnMut(&mut Store, &Intent, u64) -> Result<AccountEvidence>>(
        &mut self,
        id: IntentId,
        m: &Message,
        rpc: &R,
        accounts: &mut F,
    ) -> Result<SendOutcome> {
        self.submit_with_last_attempt(id, m, rpc, accounts, &mut |store, id, slot, _height| {
            Ok(crate::store::ProtectedAttempt {
                packet: store.begin_attempt(id)?,
                min_context_slot: slot,
            })
        })
    }

    /// The protected lifecycle relay supplies a fresh bank/read-only RPC then
    /// its private wallet-fenced Store adapter at this sole attempt boundary.
    /// Generic callers retain the original Store.begin_attempt behavior above.
    pub fn submit_with_last_attempt<R, F, A>(
        &mut self, id: IntentId, m: &Message, rpc: &R, accounts: &mut F, last_attempt: &mut A,
    ) -> Result<SendOutcome>
    where R: SenderRpc, F: FnMut(&mut Store, &Intent, u64) -> Result<AccountEvidence>,
        A: FnMut(&mut Store, IntentId, u64, u64) -> Result<crate::store::ProtectedAttempt>,
    {
        let mut cuts = LegacySenderCuts { rpc, accounts, last_attempt };
        self.submit_with_cuts(id, m, &mut cuts)
    }

    /// Explicit coordinator-owned finalized account step after polling, even
    /// when signature finality made poll return before its account callback.
    /// Account satisfaction is separate from transport and financial coverage.
    pub fn reconcile_after_poll<F>(
        &mut self, id: IntentId, accounts: &mut F,
    ) -> Result<AccountEvidence>
    where F: FnMut(&mut Store, &Intent, u64) -> Result<AccountEvidence>,
    {
        // This coordinator step performs no RPC; its supplied accounts callback
        // remains the original finalized-feedback owner.
        let mut cuts = AccountsSenderCuts { accounts };
        self.reconcile_with_cuts(id, &mut cuts)
    }

    pub(crate) fn poll_with_cuts<C: SenderCuts>(&mut self, id: IntentId, m: &Message,
        cuts: &mut C) -> Result<SendOutcome> {
        let (i, c) = self.intent(id)?;
        let p = i.signed.as_ref().ok_or(SenderError::InvalidIntent)?;
        self.check_packet(p, m, &c)?;
        if cuts.terminal_legacy_tracking(self.store, id)? {
            return Ok(if i.transport==TransportState::FinalizedError {SendOutcome::FinalizedError}else{SendOutcome::FinalizedSuccess});
        }
        let capture=cuts.capture_terminal(self.store, id, m)?;
        let statuses=if let Some(capture)=capture {
            let poll=cuts.native_terminal_observation(self.store, capture.read())?;
            if let Some(native)=poll.observation {
                let failed=!native.receipt().raw["meta"]["err"].is_null();
                cuts.commit_terminal(self.store, capture, native)?;
                return Ok(if failed{SendOutcome::FinalizedError}else{SendOutcome::FinalizedSuccess});
            }
            // Missing archive cannot manufacture a protected terminal scalar.
            if poll.snapshot.statuses.iter().flatten().any(|s|s.commitment==Some(Commitment::Finalized)) {
                return Err(SenderError::ReceiptMismatch);
            }
            if matches!(i.transport,TransportState::FinalizedSuccess|TransportState::FinalizedError) {
                return Ok(if i.transport==TransportState::FinalizedError{SendOutcome::FinalizedError}else{SendOutcome::FinalizedSuccess});
            }
            poll.snapshot
        } else {if cuts.genesis_hash(self.store)? != c.basis.genesis { return Err(SenderError::ChainMismatch); } cuts.signature_statuses(self.store, &[p.signature])?};
        let floor = self.floor(&i, p)?;
        if statuses.context_slot < floor {
            return Err(SenderError::StaleContext);
        }
        if statuses.statuses.len() != 1 {
            return Err(SenderError::InvalidStatus);
        }
        if let Some(status) = &statuses.statuses[0] {
            if status.slot > statuses.context_slot
                || (status.commitment == Some(Commitment::Finalized)
                    && status.confirmations.is_some())
            {
                return Err(SenderError::InvalidStatus);
            }
            if status.commitment == Some(Commitment::Finalized) {
                if let Some(error) = &status.error {
                    cuts.observe(self.store,
                        id,
                        Observation::FinalizedError {
                            context_slot: statuses.context_slot,
                            error: error.to_string(),
                        },
                    )?;
                    return Ok(SendOutcome::FinalizedError);
                }
                cuts.observe(self.store,
                    id,
                    Observation::FinalizedSuccess {
                        context_slot: statuses.context_slot,
                    },
                )?;
                return Ok(SendOutcome::FinalizedSuccess);
            }
        }
        // A getSignatureStatuses response context is the node's processed head,
        // including a null or merely confirmed signature. It is not a proved
        // finalized account bank and cannot raise that bank's minimum slot.
        // A terminal signature observation is durable even when history later
        // returns null. Accounts cannot turn a finalized error into success.
        match i.transport {
            TransportState::FinalizedSuccess => return Ok(SendOutcome::FinalizedSuccess),
            TransportState::FinalizedError => return Ok(SendOutcome::FinalizedError),
            TransportState::Conflict => return Ok(SendOutcome::Conflict),
            _ => {}
        }
        if i.finalized_accounts_satisfied {
            return Ok(SendOutcome::FinalizedAccountsSatisfied);
        }
        match cuts.accounts(self.store, &i, floor)? {
            AccountEvidence::Satisfied { context_slot } => {
                if context_slot < floor {
                    return Err(SenderError::StaleContext);
                }
                cuts.observe(self.store,id, Observation::FinalizedAccountsSatisfied { context_slot })?;
                return Ok(SendOutcome::FinalizedAccountsSatisfied);
            }
            AccountEvidence::Conflict { context_slot } => {
                if context_slot < floor {
                    return Err(SenderError::StaleContext);
                }
                cuts.observe(self.store,
                    id,
                    Observation::Conflict {
                        context_slot,
                        reason: "finalized account conflict".into(),
                    },
                )?;
                return Ok(SendOutcome::Conflict);
            }
            AccountEvidence::Pending => {}
        }
        let height_floor = self.store.context_floor()?;
        let height = cuts.block_height(self.store, height_floor)?;
        if height > p.last_valid_block_height || i.transport == TransportState::ExpiredUnresolved {
            // Expiry is durable custody evidence, not a physical send attempt.
            cuts.observe(self.store,
                id,
                Observation::ExpiredUnresolved {
                    context_slot: self.store.context_floor()?,
                },
            )?;
            return Ok(SendOutcome::ExpiredUnresolved);
        }
        if i.attempted {
            cuts.observe(self.store,
                id,
                if statuses.statuses[0].is_some() {
                    Observation::Pending {
                        context_slot: self.store.context_floor()?.max(floor),
                    }
                } else {
                    Observation::NullStatus {
                        context_slot: self.store.context_floor()?.max(floor),
                    }
                },
            )?;
        }
        Ok(SendOutcome::Pending)
    }
    pub(crate) fn submit_with_cuts<C: SenderCuts>(&mut self, id: IntentId, m: &Message,
        cuts: &mut C) -> Result<SendOutcome> {
        let outcome = self.poll_with_cuts(id, m, cuts)?;
        if outcome != SendOutcome::Pending {
            return Ok(outcome);
        }
        let (i, c) = self.intent(id)?;
        self.eligible(&i, &c)?;
        let p = i.signed.as_ref().ok_or(SenderError::InvalidIntent)?;
        let floor = self.floor(&i, p)?;
        let slot = cuts.slot(self.store, floor)?;
        if slot < floor {
            return Err(SenderError::StaleContext);
        }
        cuts.advance_floor(self.store, slot)?;
        let height = cuts.block_height(self.store, slot)?;
        validate_send_time(&c, p, slot, height)?;
        // Last read/check precedes the atomic Unknown+attempted commit. Even a
        // timeout, EOF or bad receipt after this point preserves uncertainty.
        self.eligible(&i, &c)?;
        let attempt = cuts.last_attempt(self.store, id, slot, height)?;
        let (current, current_command) = self.intent(id)?;
        if current_command != c
            || current.signed.as_ref() != Some(attempt.packet())
            || current.transport != TransportState::Unknown
            || !current.attempted
            || attempt.min_context_slot() < slot
            || attempt.min_context_slot() < self.store.context_floor()?
        {
            return Err(SenderError::PacketMetadata);
        }
        self.eligible(&current, &current_command)?;
        cuts.before_send(self.store, id, &attempt)?;
        let receipt = cuts.send_transaction(self.store, &attempt.packet().bytes, attempt.min_context_slot())?;
        if receipt != attempt.packet().signature {
            return Err(SenderError::ReceiptMismatch);
        }
        Ok(SendOutcome::ReceiptAccepted)
    }
    // Sole common flight ordering, shared by Local and Devnet adapters. The
    // selector changes only the existing submit versus poll operation.
    pub(crate) fn flight_with_cuts<C:SenderCuts>(&mut self,id:IntentId,m:&Message,cuts:&mut C,submit:bool)
        ->OwnedFlightResult {
        let submitted=if submit {self.submit_with_cuts(id,m,cuts)}else{self.poll_with_cuts(id,m,cuts)};
        let reconciled=self.reconcile_with_cuts(id,cuts);
        OwnedFlightResult {submitted,reconciled}
    }
    pub(crate) fn reconcile_with_cuts<C: SenderCuts>(&mut self, id: IntentId,
        cuts: &mut C) -> Result<AccountEvidence> {
        let (intent, _) = self.intent(id)?;
        let packet = intent.signed.as_ref().ok_or(SenderError::InvalidIntent)?;
        let floor = self.floor(&intent, packet)?;
        let evidence = cuts.accounts(self.store, &intent, floor)?;
        match evidence {
            AccountEvidence::Satisfied { context_slot } => {
                if context_slot < floor {
                    return Err(SenderError::StaleContext);
                }
                cuts.observe(self.store,id, Observation::FinalizedAccountsSatisfied { context_slot })?;
            }
            AccountEvidence::Conflict { context_slot } => {
                if context_slot < floor {
                    return Err(SenderError::StaleContext);
                }
                // Existing finalized signature evidence is never rewritten by
                // a late accounts callback, including FinalizedError.
                if !matches!(
                    intent.transport,
                    TransportState::FinalizedSuccess
                        | TransportState::FinalizedError
                        | TransportState::Conflict
                ) {
                    cuts.observe(self.store,
                        id,
                        Observation::Conflict {
                            context_slot,
                            reason: "finalized account conflict".into(),
                        },
                    )?;
                }
            }
            AccountEvidence::Pending => {}
        }
        Ok(evidence)
    }

    /// One existing Sender flight, retaining both results even on timeout or a
    /// bad ACK. Finalized accounts always run after the submission result.
    pub fn submit_owned_demo<C: FnMut() -> crate::auth::AuthResult<u64>>(
        &mut self, id: IntentId, m: &Message,
        history: &mut impl crate::store::OwnedDemoHistory,
        owner: &mut crate::local_run::ClosedOwnedRun,
        rpc: &crate::rpc::RpcClient,
        profile: &crate::reconcile::LocalRehearsalProfile,
        planner_policy: crate::planner::PlannerPolicy,
        policy: &crate::auth::ServerAuthPolicy,
        principal: &crate::auth::VerifiedWalletPrincipal,
        preparation_id: [u8;32], deploy_slot: u64, auth_clock: &mut C,
    ) -> OwnedFlightResult {
        self.submit_owned_demo_inner(id, m, history, owner, rpc, profile, planner_policy,
            policy, principal, preparation_id, deploy_slot, auth_clock, None).flight
    }

    /// Explicit Rust-only rehearsal of response loss/corruption AFTER a real ACK.
    /// The existing flight still reconciles actual accounts after either submit result.
    /// The fault is simulated; `post_response.native_ack` records the concrete response.
    pub fn submit_owned_demo_with_post_response_fault<C: FnMut() -> crate::auth::AuthResult<u64>>(
        &mut self, id: IntentId, m: &Message,
        history: &mut impl crate::store::OwnedDemoHistory,
        owner: &mut crate::local_run::ClosedOwnedRun,
        rpc: &crate::rpc::RpcClient,
        profile: &crate::reconcile::LocalRehearsalProfile,
        planner_policy: crate::planner::PlannerPolicy,
        policy: &crate::auth::ServerAuthPolicy,
        principal: &crate::auth::VerifiedWalletPrincipal,
        preparation_id: [u8;32], deploy_slot: u64, auth_clock: &mut C,
        fault: OwnedPostResponseFault,
    ) -> OwnedPostResponseFaultFlight {
        self.submit_owned_demo_inner(id, m, history, owner, rpc, profile, planner_policy,
            policy, principal, preparation_id, deploy_slot, auth_clock, Some(fault))
    }

    fn submit_owned_demo_inner<C: FnMut() -> crate::auth::AuthResult<u64>>(
        &mut self, id: IntentId, m: &Message,
        history: &mut impl crate::store::OwnedDemoHistory,
        owner: &mut crate::local_run::ClosedOwnedRun,
        rpc: &crate::rpc::RpcClient,
        profile: &crate::reconcile::LocalRehearsalProfile,
        planner_policy: crate::planner::PlannerPolicy,
        policy: &crate::auth::ServerAuthPolicy,
        principal: &crate::auth::VerifiedWalletPrincipal,
        preparation_id: [u8;32], deploy_slot: u64, auth_clock: &mut C,
        fault: Option<OwnedPostResponseFault>,
    ) -> OwnedPostResponseFaultFlight {
        let mut cuts = match crate::store::OwnedSenderCuts::new(history, owner, rpc, profile,
            planner_policy, policy, principal, preparation_id, deploy_slot, auth_clock) {
            Ok(cuts) => cuts,
            Err(_) => return OwnedPostResponseFaultFlight { flight: OwnedFlightResult { submitted: Err(crate::store::DemoControlError::Unavailable.into()),
                    reconciled: Err(crate::store::DemoControlError::Unavailable.into()) }, post_response: OwnedPostResponseFaultReport::default() },
        };
        if let Some(fault) = fault { cuts.enable_post_response_fault(fault); }
        let flight = self.flight_with_cuts(id, m, &mut cuts, true);
        OwnedPostResponseFaultFlight { flight,
            post_response: cuts.post_response_fault_report() }
    }
    /// One existing Sender flight over the consumed native devnet history.
    /// This grants no authority to deploy/fund; it accepts no replacement RPC.
    pub fn submit_devnet_original_history<C:FnMut()->crate::auth::AuthResult<u64>>(
        &mut self,id:IntentId,m:&Message,history:&mut crate::store::DevnetRelayOriginalHistory,
        planner_policy:crate::planner::PlannerPolicy,policy:&crate::auth::ServerAuthPolicy,
        principal:&crate::auth::VerifiedWalletPrincipal,preparation_id:[u8;32],auth_clock:&mut C)
        ->OwnedFlightResult {
        let mut cuts=match crate::store::OwnedSenderCuts::new_devnet(self.store,history,planner_policy,
            policy,principal,preparation_id,auth_clock) {
            Ok(cuts)=>cuts,Err(e)=>return OwnedFlightResult {submitted:Err(e.into()),
                reconciled:Err(crate::store::DemoControlError::Unavailable.into())},
        };
        if self.program!=cuts.program() {return OwnedFlightResult {submitted:Err(SenderError::ChainMismatch),
            reconciled:Err(SenderError::ChainMismatch)};}
        self.flight_with_cuts(id,m,&mut cuts,true)
    }
    /// Poll remains available for attempted, quarantined and expired packets;
    /// reconciliation always runs after either terminal-poll result.
    pub fn poll_devnet_original_history<C:FnMut()->crate::auth::AuthResult<u64>>(
        &mut self,id:IntentId,m:&Message,history:&mut crate::store::DevnetRelayOriginalHistory,
        planner_policy:crate::planner::PlannerPolicy,policy:&crate::auth::ServerAuthPolicy,
        principal:&crate::auth::VerifiedWalletPrincipal,preparation_id:[u8;32],auth_clock:&mut C)
        ->OwnedFlightResult {
        let mut cuts=match crate::store::OwnedSenderCuts::new_devnet(self.store,history,planner_policy,
            policy,principal,preparation_id,auth_clock) {
            Ok(cuts)=>cuts,Err(e)=>return OwnedFlightResult {submitted:Err(e.into()),
                reconciled:Err(crate::store::DemoControlError::Unavailable.into())},
        };
        if self.program!=cuts.program() {return OwnedFlightResult {submitted:Err(SenderError::ChainMismatch),
            reconciled:Err(SenderError::ChainMismatch)};}
        self.flight_with_cuts(id,m,&mut cuts,false)
    }
    pub fn poll_owned_demo<C: FnMut() -> crate::auth::AuthResult<u64>>(
        &mut self, id: IntentId, m: &Message,
        history: &mut impl crate::store::OwnedDemoHistory,
        owner: &mut crate::local_run::ClosedOwnedRun,
        rpc: &crate::rpc::RpcClient,
        profile: &crate::reconcile::LocalRehearsalProfile,
        planner_policy: crate::planner::PlannerPolicy,
        policy: &crate::auth::ServerAuthPolicy,
        principal: &crate::auth::VerifiedWalletPrincipal,
        preparation_id: [u8;32], deploy_slot: u64, auth_clock: &mut C,
    ) -> OwnedFlightResult {
        let mut cuts = match crate::store::OwnedSenderCuts::new(history, owner, rpc, profile,
            planner_policy, policy, principal, preparation_id, deploy_slot, auth_clock) {
            Ok(cuts) => cuts,
            Err(_) => return OwnedFlightResult { submitted: Err(crate::store::DemoControlError::Unavailable.into()),
                    reconciled: Err(crate::store::DemoControlError::Unavailable.into()) },
        };
        self.flight_with_cuts(id, m, &mut cuts, false)
    }
}


#[cfg(test)]
mod owned_post_response_fault_controls {
    use super::*;

    #[test]
    fn matching_native_ack_is_mapped_once() {
        let signature = [11; 64];
        for fault in [OwnedPostResponseFault::TimeoutAfterRealAck,
            OwnedPostResponseFault::WrongAckAfterRealAck] {
            let mut state = OwnedPostResponseFaultState::new(fault);
            let first = state.map_response(Ok(signature), signature);
            match fault {
                OwnedPostResponseFault::TimeoutAfterRealAck => assert!(
                    matches!(first, Err(SenderError::Rpc(RpcError::Timeout))),
                    "OWNED_POST_RESPONSE_FAULT_REQUIRED"),
                OwnedPostResponseFault::WrongAckAfterRealAck => {
                    let mut wrong = signature;
                    wrong[0] ^= 1;
                    assert!(matches!(first, Ok(value) if value == wrong),
                        "OWNED_POST_RESPONSE_FAULT_REQUIRED");
                }
            }
            assert_eq!(state.report(), OwnedPostResponseFaultReport {
                native_ack: Some(signature), injected: Some(fault) });
            assert!(state.requested.is_none());
            assert!(matches!(state.map_response(Ok(signature), signature),
                Ok(value) if value == signature), "fault must be consumed exactly once");
            assert_eq!(state.report().injected, Some(fault));
        }
    }

    #[test]
    fn default_mode_preserves_ack() {
        let signature = [11; 64];
        let mut state = OwnedPostResponseFaultState::default();
        assert_eq!(state.report(), OwnedPostResponseFaultReport::default());
        assert!(matches!(state.map_response(Ok(signature), signature), Ok(value) if value == signature));
        assert_eq!(state.report(), OwnedPostResponseFaultReport {
            native_ack: Some(signature), injected: None });
    }

    #[test]
    fn native_wrong_ack_is_not_injected() {
        let signature = [11; 64];
        let native_wrong = [12; 64];
        for fault in [OwnedPostResponseFault::TimeoutAfterRealAck,
            OwnedPostResponseFault::WrongAckAfterRealAck] {
            let mut state = OwnedPostResponseFaultState::new(fault);
            assert!(matches!(state.map_response(Ok(native_wrong), signature),
                Ok(value) if value == native_wrong));
            assert_eq!(state.report(), OwnedPostResponseFaultReport {
                native_ack: Some(native_wrong), injected: None });
            assert_eq!(state.requested, Some(fault));
        }
    }

    #[test]
    fn native_error_is_not_injected() {
        for fault in [OwnedPostResponseFault::TimeoutAfterRealAck,
            OwnedPostResponseFault::WrongAckAfterRealAck] {
            for error in [RpcError::Timeout, RpcError::Io, RpcError::Remote(-32002)] {
                let expected = format!("{error:?}");
                let mut state = OwnedPostResponseFaultState::new(fault);
                let result = state.map_response(Err(error), [11; 64]);
                assert!(matches!(result, Err(SenderError::Rpc(value)) if format!("{value:?}") == expected));
                assert_eq!(state.report(), OwnedPostResponseFaultReport::default());
                assert_eq!(state.requested, Some(fault));
            }
        }
    }

    #[test]
    fn unknown_ack_remains_distinct_from_persisted_signature() {
        let signature = [11; 64];
        for index in 0..signature.len() {
            let mut native_wrong = signature;
            native_wrong[index] ^= 1;
            let mut state = OwnedPostResponseFaultState::new(OwnedPostResponseFault::WrongAckAfterRealAck);
            assert!(matches!(state.map_response(Ok(native_wrong), signature),
                Ok(value) if value == native_wrong));
            assert!(state.report().injected.is_none());
        }
    }
}
