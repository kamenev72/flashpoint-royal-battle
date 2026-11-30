//! Pure, versioned receipt data. Classification never issues native custody or write capabilities.
use super::transaction::{ExecutionFailure, ExecutionMetadata, TransactionReceipt};
use super::{DecodedReceipt, ReceiptContext, ReceiptError};
use serde_json::Value;
pub const OUTCOME_MODEL_VERSION: u16 = 2;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidationMode {
    StrictFlashpoint,
    GenericConfigured,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceReason {
    UnknownObservation,
    UnknownProgramInstruction,
    UnsupportedEventlessInstruction,
    MissingEffectEvent,
    NoProgramInvocation,
}
impl EvidenceReason {
    pub fn message(self) -> &'static str {
        match self {
            Self::UnknownObservation => "receipt observation unavailable",
            Self::UnknownProgramInstruction => "unknown program instruction",
            Self::UnsupportedEventlessInstruction => "unsupported successful eventless instruction",
            Self::MissingEffectEvent => "instruction lacks its canonical effect event",
            Self::NoProgramInvocation => "no canonical program invocation",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntegrityReason {
    WrongOpeningPda,
}
#[derive(Debug)]
pub enum ClassificationError {
    Receipt(ReceiptError),
    Integrity(IntegrityReason),
}
#[derive(Debug)]
pub struct ClassifiedReceipt {
    pub context: ReceiptContext,
    pub parsed: TransactionReceipt,
    pub decoded: DecodedReceipt,
    pub outcome: TransactionOutcome,
    pub openings: Vec<LocatedOpening>,
    pub metadata: ExecutionMetadata,
    pub model_version: u16,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventlessOpening {
    Position {
        market: [u8; 32],
        authority: [u8; 32],
        position: [u8; 32],
    },
    ReferralAccrual {
        market: [u8; 32],
        referrer: [u8; 32],
        referral_accrual: [u8; 32],
    },
    ReferrerLedger {
        referrer: [u8; 32],
        referrer_ledger: [u8; 32],
    },
}
impl EventlessOpening {
    pub fn subject(&self) -> [u8; 32] {
        match self {
            Self::Position { position, .. } => *position,
            Self::ReferralAccrual {
                referral_accrual, ..
            } => *referral_accrual,
            Self::ReferrerLedger {
                referrer_ledger, ..
            } => *referrer_ledger,
        }
    }
}
#[derive(Debug)]
pub enum TransactionOutcome {
    SucceededEvents {
        event_count: usize,
        openings: Vec<EventlessOpening>,
    },
    SucceededEventlessOpen {
        openings: Vec<EventlessOpening>,
    },
    FailedAttempt {
        error: ExecutionFailure,
    },
    Incomplete(EvidenceReason),
}
impl TransactionOutcome {
    pub fn openings(&self) -> Option<&[EventlessOpening]> {
        match self {
            Self::SucceededEvents { openings, .. } | Self::SucceededEventlessOpen { openings } => {
                Some(openings)
            }
            _ => None,
        }
    }
    pub fn complete(&self) -> bool {
        !matches!(self, Self::Incomplete(_))
    }
}
/// Generated account layouts are the minimum requested message privileges;
/// privileges merged with other instructions may be stronger, never weaker.
fn validate_eventless_opening(
    parsed: &super::transaction::TransactionReceipt,
    instruction: &super::transaction::CanonicalInstruction,
    program: [u8; 32],
) -> std::result::Result<Option<EventlessOpening>, IntegrityReason> {
    let validate = || -> Option<std::result::Result<EventlessOpening, IntegrityReason>> {
        use anchor_lang::{prelude::Pubkey, InstructionData, ToAccountMetas};
        if instruction.inner_ordinal.is_some()
            || instruction.stack_height != 1
            || !instruction.ancestors.is_empty()
        {
            return None;
        }
        let accounts = instruction
            .account_indices
            .iter()
            .map(|n| parsed.account_keys.get(usize::from(*n)))
            .collect::<Option<Vec<_>>>()?;
        let pk = |n: usize| accounts.get(n).map(|a| Pubkey::new_from_array(a.pubkey));
        let program = Pubkey::new_from_array(program);
        let (opening, metas) = if instruction.data
            == (market_client::instruction::OpenPosition {}).data()
            && accounts.len() == 5
        {
            let market = pk(1)?;
            let authority = pk(2)?;
            let position = pk(3)?;
            if position
                != Pubkey::find_program_address(
                    &[
                        market_client::state::seeds::POSITION,
                        market.as_ref(),
                        authority.as_ref(),
                    ],
                    &program,
                )
                .0
            {
                return Some(Err(IntegrityReason::WrongOpeningPda));
            }
            (
                EventlessOpening::Position {
                    market: market.to_bytes(),
                    authority: authority.to_bytes(),
                    position: position.to_bytes(),
                },
                market_client::accounts::OpenPosition {
                    payer: pk(0)?,
                    market,
                    authority,
                    position,
                    system_program: anchor_lang::system_program::ID,
                }
                .to_account_metas(None),
            )
        } else if instruction.data == (market_client::instruction::OpenReferralAccrual {}).data()
            && accounts.len() == 5
        {
            let market = pk(1)?;
            let referrer = pk(2)?;
            let referral_accrual = pk(3)?;
            if referral_accrual
                != Pubkey::find_program_address(
                    &[
                        market_client::state::seeds::REFERRAL_ACCRUAL,
                        market.as_ref(),
                        referrer.as_ref(),
                    ],
                    &program,
                )
                .0
            {
                return Some(Err(IntegrityReason::WrongOpeningPda));
            }
            (
                EventlessOpening::ReferralAccrual {
                    market: market.to_bytes(),
                    referrer: referrer.to_bytes(),
                    referral_accrual: referral_accrual.to_bytes(),
                },
                market_client::accounts::OpenReferralAccrual {
                    payer: pk(0)?,
                    market,
                    referrer,
                    referral_accrual,
                    system_program: anchor_lang::system_program::ID,
                }
                .to_account_metas(None),
            )
        } else if instruction.data == (market_client::instruction::OpenReferrerLedger {}).data()
            && accounts.len() == 4
        {
            let referrer = pk(1)?;
            let referrer_ledger = pk(2)?;
            if referrer_ledger
                != Pubkey::find_program_address(
                    &[
                        market_client::state::seeds::REFERRER_LEDGER,
                        referrer.as_ref(),
                    ],
                    &program,
                )
                .0
            {
                return Some(Err(IntegrityReason::WrongOpeningPda));
            }
            (
                EventlessOpening::ReferrerLedger {
                    referrer: referrer.to_bytes(),
                    referrer_ledger: referrer_ledger.to_bytes(),
                },
                market_client::accounts::OpenReferrerLedger {
                    payer: pk(0)?,
                    referrer,
                    referrer_ledger,
                    system_program: anchor_lang::system_program::ID,
                }
                .to_account_metas(None),
            )
        } else {
            return None;
        };
        if metas.iter().zip(&accounts).any(|(expected, actual)| {
            actual.pubkey != expected.pubkey.to_bytes()
                || expected.is_signer && !actual.is_signer
                || expected.is_writable && !actual.is_writable
        }) {
            return None;
        }
        Some(Ok(opening))
    };
    validate().transpose()
}
/// Supplemental direct openings reuse the same ABI/PDA owner without imposing
/// native direct-only admission on otherwise valid generic CPI receipts.
pub fn direct_openings(
    classified: &ClassifiedReceipt,
) -> Result<Vec<LocatedOpening>, IntegrityReason> {
    let parsed = &classified.parsed;
    if !parsed.success {
        return Ok(Vec::new());
    }
    let mut openings = Vec::new();
    for instruction in parsed.instructions.iter().filter(|instruction| {
        instruction.inner_ordinal.is_none()
            && instruction.stack_height == 1
            && instruction.ancestors.is_empty()
            && parsed
                .account_keys
                .get(usize::from(instruction.program_index))
                .is_some_and(|key| key.pubkey == classified.context.program)
            && !parsed
                .events
                .iter()
                .any(|event| event.outer_index == instruction.outer_index)
    }) {
        if let Some(opening) =
            validate_eventless_opening(parsed, instruction, classified.context.program)?
        {
            openings.push(LocatedOpening {
                outer_index: instruction.outer_index,
                payer: parsed.account_keys[usize::from(instruction.account_indices[0])].pubkey,
                opening,
            });
        }
    }
    Ok(openings)
}
fn expected_instruction_event(
    parsed: &TransactionReceipt,
    instruction: &super::transaction::CanonicalInstruction,
    event: &super::codec::ProgramEvent,
) -> bool {
    use super::codec::ProgramEvent;
    use anchor_lang::{AnchorDeserialize, Discriminator};
    let data = &instruction.data;
    if let Some(mut payload) = data.strip_prefix(market_client::instruction::Resolve::DISCRIMINATOR)
    {
        let Ok(args) = market_client::instruction::Resolve::deserialize(&mut payload) else {
            return false;
        };
        if !payload.is_empty() {
            return false;
        }
        return match event {
            ProgramEvent::Resolved(_) => true,
            ProgramEvent::Voided(voided) => {
                voided.reason == market_client::state::void_reason::WINNER_NO_SHARES
                    && voided.resolution_ref == args.resolution_ref
                    && instruction
                        .account_indices
                        .get(1)
                        .and_then(|index| parsed.account_keys.get(usize::from(*index)))
                        .is_some_and(|market| market.pubkey == voided.envelope.market.to_bytes())
            }
            _ => false,
        };
    }
    macro_rules! check {($($instruction:ident=>$variant:ident),* $(,)?)=>{$(
        if data.starts_with(market_client::instruction::$instruction::DISCRIMINATOR) {return matches!(event,ProgramEvent::$variant(_));}
    )*}}
    check!(InitConfig=>ConfigChanged,SetAuthorities=>ConfigChanged,CreateMarket=>MarketCreated,
        Buy=>Bought,Pause=>Paused,Resume=>Resumed,ExtendAdmission=>AdmissionExtended,
        Void=>Voided,SettlePosition=>Settled,WithdrawTreasury=>TreasuryWithdrawn,
        SweepReferral=>ReferralSwept,ClaimReferral=>ReferralClaimed,
        EnableLateBonus=>LateBonusEnabled,BonusBatch=>BonusBatchApplied,CloseBonusPass=>BonusPassClosed,
        BonusFallback=>BonusFallback,FeedClaimCursor=>ClaimCursorFed,CloseClaimCursor=>ClaimCursorClosed,
        SettleBonus=>Settled,SettleBonusValve=>Settled);
    false
}
pub fn classify_receipt(
    raw: &Value,
    context: &ReceiptContext,
    mode: ValidationMode,
) -> Result<ClassifiedReceipt, ClassificationError> {
    let decoded = super::decode_receipt(raw, context).map_err(ClassificationError::Receipt)?;
    let parsed = super::transaction::decode_transaction(
        raw,
        &context.signature,
        context.slot,
        &context.program,
    )
    .map_err(|e| ClassificationError::Receipt(super::ReceiptError::Transaction(e)))?;
    let metadata = super::transaction::execution_metadata(raw, &parsed);
    let (outcome, openings) = classify_parsed(&parsed, context.program, mode, &metadata)?;
    Ok(ClassifiedReceipt {
        context: context.clone(),
        parsed,
        decoded,
        outcome,
        openings,
        metadata,
        model_version: OUTCOME_MODEL_VERSION,
    })
}
fn classify_parsed(
    parsed: &TransactionReceipt,
    program: [u8; 32],
    mode: ValidationMode,
    metadata: &ExecutionMetadata,
) -> Result<(TransactionOutcome, Vec<LocatedOpening>), ClassificationError> {
    if !parsed.success {
        return Ok((
            TransactionOutcome::FailedAttempt {
                error: metadata.failure.unwrap_or(ExecutionFailure::UNKNOWN),
            },
            Vec::new(),
        ));
    }
    if mode == ValidationMode::GenericConfigured && !parsed.events.is_empty() {
        return Ok((
            TransactionOutcome::SucceededEvents {
                event_count: parsed.events.len(),
                openings: Vec::new(),
            },
            Vec::new(),
        ));
    }
    let mut count = 0;
    let mut openings = Vec::new();
    let mut located = Vec::new();
    for instruction in parsed.instructions.iter().filter(|i| {
        i.inner_ordinal.is_none()
            && parsed
                .account_keys
                .get(usize::from(i.program_index))
                .is_some_and(|k| k.pubkey == program)
    }) {
        count += 1;
        if !super::history::canonical_program_instruction(&instruction.data) {
            return Ok((
                TransactionOutcome::Incomplete(EvidenceReason::UnknownProgramInstruction),
                Vec::new(),
            ));
        }
        let events = parsed
            .events
            .iter()
            .filter(|e| e.outer_index == instruction.outer_index)
            .collect::<Vec<_>>();
        if events.is_empty() {
            let Some(opening) = validate_eventless_opening(parsed, instruction, program)
                .map_err(ClassificationError::Integrity)?
            else {
                return Ok((
                    TransactionOutcome::Incomplete(EvidenceReason::UnsupportedEventlessInstruction),
                    Vec::new(),
                ));
            };
            located.push(LocatedOpening {
                outer_index: instruction.outer_index,
                payer: parsed.account_keys[usize::from(instruction.account_indices[0])].pubkey,
                opening: opening.clone(),
            });
            openings.push(opening);
        } else if events.len() != 1
            || !events.iter().all(|e| {
                super::codec::decode_event(&e.data)
                    .is_ok_and(|e| expected_instruction_event(parsed, instruction, &e.event))
            })
        {
            return Ok((
                TransactionOutcome::Incomplete(EvidenceReason::MissingEffectEvent),
                Vec::new(),
            ));
        }
    }
    if count == 0 {
        return Ok((
            TransactionOutcome::Incomplete(EvidenceReason::NoProgramInvocation),
            Vec::new(),
        ));
    }
    let outcome = if parsed.events.is_empty() {
        TransactionOutcome::SucceededEventlessOpen { openings }
    } else {
        TransactionOutcome::SucceededEvents {
            event_count: parsed.events.len(),
            openings,
        }
    };
    Ok((outcome, located))
}

/// Identity supplied by already admitted accounting/census; Buy carries no market_id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdmittedMarketIdentity {
    pub market: [u8; 32],
    pub market_id: [u8; 32],
    pub k: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestedReach {
    BeforeFailure,
    AtFailure,
    AfterFailure,
    Unknown,
    Successful,
}
/// Requested message data only; token account/current-state semantics are unproved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestedBuy {
    pub outer_index: u16,
    pub market: [u8; 32],
    pub market_id: [u8; 32],
    pub buyer: [u8; 32],
    pub position: [u8; 32],
    pub outcome: u8,
    pub gross: u64,
    pub min_shares: u128,
    pub expected_epoch: u32,
    pub client_intent_id: [u8; 16],
    pub referrer: Option<[u8; 32]>,
    pub reached: RequestedReach,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocatedOpening {
    pub outer_index: u16,
    pub payer: [u8; 32],
    pub opening: EventlessOpening,
}
pub fn requested_buys(
    receipt: &ClassifiedReceipt,
    markets: &[AdmittedMarketIdentity],
    program: [u8; 32],
) -> Vec<RequestedBuy> {
    if receipt.context.program != program {
        return Vec::new();
    }
    receipt
        .parsed
        .instructions
        .iter()
        .filter_map(|i| requested_buy(receipt, i, markets, program))
        .collect()
}
fn requested_buy(
    receipt: &ClassifiedReceipt,
    i: &super::transaction::CanonicalInstruction,
    markets: &[AdmittedMarketIdentity],
    program: [u8; 32],
) -> Option<RequestedBuy> {
    use anchor_lang::{
        prelude::Pubkey, AnchorDeserialize, Discriminator, InstructionData, ToAccountMetas,
    };
    if i.inner_ordinal.is_some()
        || i.stack_height != 1
        || !i.ancestors.is_empty()
        || receipt
            .parsed
            .account_keys
            .get(usize::from(i.program_index))?
            .pubkey
            != program
        || !matches!(i.data.len(), 54 | 86)
        || !i
            .data
            .starts_with(market_client::instruction::Buy::DISCRIMINATOR)
    {
        return None;
    }
    let mut payload = &i.data[market_client::instruction::Buy::DISCRIMINATOR.len()..];
    let args = market_client::instruction::Buy::deserialize(&mut payload).ok()?;
    if !payload.is_empty() || args.data() != i.data {
        return None;
    }
    let accounts = i
        .account_indices
        .iter()
        .map(|n| receipt.parsed.account_keys.get(usize::from(*n)))
        .collect::<Option<Vec<_>>>()?;
    if accounts.len() != 11 {
        return None;
    }
    let pk = |n: usize| Pubkey::new_from_array(accounts[n].pubkey);
    let program = Pubkey::new_from_array(program);
    let market = markets.iter().find(|m| m.market == accounts[1].pubkey)?;
    let pda = |seeds: &[&[u8]]| Pubkey::find_program_address(seeds, &program).0;
    if !(market_client::state::K_MIN..=market_client::state::K_MAX).contains(&market.k)
        || args.outcome >= market.k
        || pk(1) != pda(&[market_client::state::seeds::MARKET, &market.market_id])
    {
        return None;
    }
    let buyer = pk(3);
    let position = pda(&[
        market_client::state::seeds::POSITION,
        pk(1).as_ref(),
        buyer.as_ref(),
    ]);
    let expected = market_client::accounts::Buy {
        config: pda(&[market_client::state::seeds::CONFIG]),
        market: pk(1),
        position,
        buyer,
        buyer_token: pk(4),
        vault: pda(&[market_client::state::seeds::VAULT, pk(1).as_ref()]),
        usdc_mint: pk(6),
        token_program: anchor_spl::token::ID,
        referral_accrual: args.referrer.map(|r| {
            pda(&[
                market_client::state::seeds::REFERRAL_ACCRUAL,
                pk(1).as_ref(),
                r.as_ref(),
            ])
        }),
        event_authority: pda(&[b"__event_authority"]),
        program,
    }
    .to_account_metas(None);
    if expected.len() != accounts.len()
        || expected.iter().zip(&accounts).any(|(e, a)| {
            a.pubkey != e.pubkey.to_bytes()
                || e.is_signer && !a.is_signer
                || e.is_writable && !a.is_writable
        })
    {
        return None;
    }
    let reached = if receipt.parsed.success {
        RequestedReach::Successful
    } else {
        match receipt.metadata.failure.and_then(|e| e.instruction_index) {
            Some(failed) if i.outer_index < u16::from(failed) => RequestedReach::BeforeFailure,
            Some(failed) if i.outer_index == u16::from(failed) => RequestedReach::AtFailure,
            Some(_) => RequestedReach::AfterFailure,
            None => RequestedReach::Unknown,
        }
    };
    Some(RequestedBuy {
        outer_index: i.outer_index,
        market: market.market,
        market_id: market.market_id,
        buyer: buyer.to_bytes(),
        position: position.to_bytes(),
        outcome: args.outcome,
        gross: args.gross,
        min_shares: args.min_shares,
        expected_epoch: args.expected_epoch,
        client_intent_id: args.client_intent_id,
        referrer: args.referrer.map(|p| p.to_bytes()),
        reached,
    })
}

#[cfg(test)]
mod resolve_event_tests {
    use super::*;
    use anchor_lang::{AnchorSerialize, Discriminator, InstructionData};
    use market_client::events::{MarketEnvelope, Paused, Resolved, Voided};
    use serde_json::json;

    const MARKET: [u8; 32] = [7; 32];
    const RESOLUTION_REF: [u8; 32] = [9; 32];

    fn encoded(bytes: &[u8]) -> String {
        bs58::encode(bytes).into_string()
    }

    fn wire<T: AnchorSerialize + Discriminator>(event: T) -> Vec<u8> {
        let mut bytes = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
        bytes.extend_from_slice(T::DISCRIMINATOR);
        event.serialize(&mut bytes).unwrap();
        bytes
    }

    fn envelope(market: [u8; 32]) -> MarketEnvelope {
        MarketEnvelope {
            schema_version: 1,
            market: market.into(),
            event_seq: 3,
            slot: 42,
            unix_ts: 123,
        }
    }

    fn voided(reason: u8, market: [u8; 32], resolution_ref: [u8; 32]) -> Vec<u8> {
        wire(Voided {
            envelope: envelope(market),
            reason,
            resolution_ref,
        })
    }

    fn resolve_instruction() -> Vec<u8> {
        market_client::instruction::Resolve {
            expected_lifecycle_seq: 1,
            outcome: 1,
            resolution_ref: RESOLUTION_REF,
        }
        .data()
    }

    fn receipt(instruction: Vec<u8>, event_wires: &[Vec<u8>]) -> serde_json::Value {
        let program = market_client::ID.to_bytes();
        let authority = anchor_lang::prelude::Pubkey::find_program_address(
            &[b"__event_authority"],
            &market_client::ID,
        )
        .0
        .to_bytes();
        let inners = event_wires
            .iter()
            .map(|wire| {
                json!({"programIdIndex":5,"accounts":[6],
                "data":encoded(wire),"stackHeight":2})
            })
            .collect::<Vec<_>>();
        json!({"version":"legacy","slot":42,"blockTime":123,
            "transaction":{"signatures":[encoded(&[1;64]),encoded(&[2;64])],"message":{
                "header":{"numRequiredSignatures":2,"numReadonlySignedAccounts":1,
                    "numReadonlyUnsignedAccounts":3},
                "accountKeys":[encoded(&[3;32]),encoded(&[10;32]),encoded(&MARKET),
                    encoded(&[8;32]),encoded(&[11;32]),encoded(&program),
                    encoded(&authority),encoded(&[6;32])],
                "recentBlockhash":encoded(&[4;32]),
                "instructions":[{"programIdIndex":5,"accounts":[7,2,3,4,1,6,5],
                    "data":encoded(&instruction)}]}},
            "meta":{"err":null,"innerInstructions":[{"index":0,"instructions":inners}]}})
    }

    fn outcome(instruction: Vec<u8>, events: &[Vec<u8>]) -> TransactionOutcome {
        let context = ReceiptContext {
            genesis: [12; 32],
            program: market_client::ID.to_bytes(),
            signature: [1; 64],
            slot: 42,
            block_hash: Some([13; 32]),
            context_slot: Some(42),
            commitment: crate::rpc::Commitment::Finalized,
        };
        classify_receipt(
            &receipt(instruction, events),
            &context,
            ValidationMode::StrictFlashpoint,
        )
        .unwrap()
        .outcome
    }

    #[test]
    fn resolve_with_no_winning_shares_accepts_canonical_void_event() {
        let actual = outcome(
            resolve_instruction(),
            &[voided(
                market_client::state::void_reason::WINNER_NO_SHARES,
                MARKET,
                RESOLUTION_REF,
            )],
        );
        assert!(matches!(
            actual,
            TransactionOutcome::SucceededEvents { event_count: 1, .. }
        ));
    }

    #[test]
    fn resolve_void_requires_canonical_reason_ref_market_and_single_event() {
        let resolved = wire(Resolved {
            envelope: envelope(MARKET),
            outcome: 1,
            r_final: 1,
            s_winner: 1,
            resolution_ref: RESOLUTION_REF,
        });
        assert!(matches!(
            outcome(resolve_instruction(), &[resolved]),
            TransactionOutcome::SucceededEvents { event_count: 1, .. }
        ));
        for reason in [0, 2, 4] {
            assert!(matches!(
                outcome(
                    resolve_instruction(),
                    &[voided(reason, MARKET, RESOLUTION_REF)]
                ),
                TransactionOutcome::Incomplete(EvidenceReason::MissingEffectEvent)
            ));
        }
        for event in [
            voided(1, MARKET, [14; 32]),
            voided(1, [15; 32], RESOLUTION_REF),
            wire(Paused {
                envelope: envelope(MARKET),
            }),
        ] {
            assert!(matches!(
                outcome(resolve_instruction(), &[event]),
                TransactionOutcome::Incomplete(EvidenceReason::MissingEffectEvent)
            ));
        }
        let canonical_void = voided(1, MARKET, RESOLUTION_REF);
        assert!(matches!(
            outcome(resolve_instruction(), &[]),
            TransactionOutcome::Incomplete(EvidenceReason::UnsupportedEventlessInstruction)
        ));
        assert!(matches!(
            outcome(
                market_client::instruction::Pause {}.data(),
                &[canonical_void.clone()]
            ),
            TransactionOutcome::Incomplete(EvidenceReason::MissingEffectEvent)
        ));
        assert!(matches!(
            outcome(
                resolve_instruction(),
                &[canonical_void.clone(), canonical_void]
            ),
            TransactionOutcome::Incomplete(EvidenceReason::MissingEffectEvent)
        ));
    }
}
