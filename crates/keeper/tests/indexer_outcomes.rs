use anchor_lang::{
    prelude::Pubkey, AnchorSerialize, Discriminator, InstructionData, ToAccountMetas,
};
use flashpoint_keeper::indexer::{outcome::*, store::ReceiptInput, transaction::*, ReceiptContext};
use flashpoint_keeper::rpc::Commitment;
use serde_json::{json, Value};
fn input(kind: u8) -> ReceiptInput {
    let program = [40; 32];
    let payer = [1; 32];
    let market = [2; 32];
    let subject = [3; 32];
    let (data, keys, indices) = match kind {
        0 => {
            let target = Pubkey::find_program_address(
                &[market_client::state::seeds::POSITION, &market, &subject],
                &Pubkey::new_from_array(program),
            )
            .0
            .to_bytes();
            (
                (market_client::instruction::OpenPosition {}).data(),
                vec![
                    payer,
                    target,
                    market,
                    subject,
                    anchor_lang::system_program::ID.to_bytes(),
                    program,
                ],
                vec![0, 2, 3, 1, 4],
            )
        }
        1 => {
            let target = Pubkey::find_program_address(
                &[
                    market_client::state::seeds::REFERRAL_ACCRUAL,
                    &market,
                    &subject,
                ],
                &Pubkey::new_from_array(program),
            )
            .0
            .to_bytes();
            (
                (market_client::instruction::OpenReferralAccrual {}).data(),
                vec![
                    payer,
                    target,
                    market,
                    subject,
                    anchor_lang::system_program::ID.to_bytes(),
                    program,
                ],
                vec![0, 2, 3, 1, 4],
            )
        }
        _ => {
            let target = Pubkey::find_program_address(
                &[market_client::state::seeds::REFERRER_LEDGER, &subject],
                &Pubkey::new_from_array(program),
            )
            .0
            .to_bytes();
            (
                (market_client::instruction::OpenReferrerLedger {}).data(),
                vec![
                    payer,
                    target,
                    subject,
                    anchor_lang::system_program::ID.to_bytes(),
                    program,
                ],
                vec![0, 2, 1, 3],
            )
        }
    };
    let signature = [8; 64];
    let readonly = keys.len() - 2;
    let program_index = keys.len() - 1;
    let raw = json!({"version":"legacy","slot":77,"blockTime":1,"transaction":{"signatures":[bs58::encode(signature).into_string()],
            "message":{"header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":readonly},
            "accountKeys":keys.iter().map(|k|bs58::encode(k).into_string()).collect::<Vec<_>>(),"recentBlockhash":bs58::encode([5;32]).into_string(),
            "instructions":[{"programIdIndex":program_index,"accounts":indices,"data":bs58::encode(data).into_string()}]}},
            "meta":{"err":null,"innerInstructions":[]}});
    ReceiptInput {
        context: ReceiptContext {
            genesis: [9; 32],
            program,
            signature,
            slot: 77,
            block_hash: Some([6; 32]),
            context_slot: Some(80),
            commitment: Commitment::Finalized,
        },
        raw,
        block_ordinal: 2,
    }
}
fn pause_event_input() -> ReceiptInput {
    let mut i = input(0);
    let authority = Pubkey::find_program_address(
        &[b"__event_authority"],
        &Pubkey::new_from_array(i.context.program),
    )
    .0;
    i.raw["transaction"]["message"]["accountKeys"]
        .as_array_mut()
        .unwrap()
        .push(json!(bs58::encode(authority.to_bytes()).into_string()));
    i.raw["transaction"]["message"]["header"]["numReadonlyUnsignedAccounts"] = json!(5);
    i.raw["transaction"]["message"]["instructions"][0]["data"] =
        json!(bs58::encode((market_client::instruction::Pause {}).data()).into_string());
    let event = market_client::events::Paused {
        envelope: market_client::events::MarketEnvelope {
            schema_version: 1,
            market: Pubkey::new_from_array([2; 32]),
            event_seq: 1,
            slot: 77,
            unix_ts: 1,
        },
    };
    let mut data = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
    data.extend(market_client::events::Paused::DISCRIMINATOR);
    event.serialize(&mut data).unwrap();
    i.raw["meta"]["innerInstructions"] = json!([{"index":0,"instructions":[{"programIdIndex":5,"accounts":[6],"data":bs58::encode(data).into_string(),"stackHeight":2}]}]);
    i
}

fn classify(i: &ReceiptInput) -> ClassifiedReceipt {
    classify_receipt(&i.raw, &i.context, ValidationMode::StrictFlashpoint).unwrap()
}
#[test]
fn eventless_success_uses_existing_opening_proof() {
    for n in 0..3 {
        assert!(matches!(
            classify(&input(n)).outcome,
            TransactionOutcome::SucceededEventlessOpen { .. }
        ));
    }
    let mut i = input(0);
    i.raw["transaction"]["message"]["instructions"][0]["data"] =
        json!(bs58::encode([255; 8]).into_string());
    assert!(matches!(
        classify(&i).outcome,
        TransactionOutcome::Incomplete(EvidenceReason::UnknownProgramInstruction)
    ));
}
#[test]
fn wrong_successful_opening_pda_is_integrity_refusal() {
    let mut i = input(0);
    i.raw["transaction"]["message"]["accountKeys"][1] = json!(bs58::encode([99; 32]).into_string());
    assert!(matches!(
        classify_receipt(&i.raw, &i.context, ValidationMode::StrictFlashpoint),
        Err(ClassificationError::Integrity(
            IntegrityReason::WrongOpeningPda
        ))
    ));
}
#[test]
fn attempted_cpi_before_failure_never_becomes_fill() {
    let mut i = pause_event_input();
    i.raw["meta"]["err"] = json!({"InstructionError":[0,{"Custom":7}]});
    let c = classify(&i);
    assert!(matches!(
        c.outcome,
        TransactionOutcome::FailedAttempt { .. }
    ));
    assert!(c.decoded.events.is_empty());
    assert!(c.parsed.events.is_empty());
    assert_eq!(c.parsed.instructions.len(), 2);
}
#[test]
fn fee_payer_is_not_position_owner() {
    let mut i = input(0);
    for (value, want) in [
        (json!(0), NetworkFee::Known(0)),
        (json!(u64::MAX), NetworkFee::Known(u64::MAX)),
        (Value::Null, NetworkFee::Unknown(FeeUnknownReason::Null)),
        (
            json!("12"),
            NetworkFee::Unknown(FeeUnknownReason::InvalidRepresentation),
        ),
        (
            json!(-1),
            NetworkFee::Unknown(FeeUnknownReason::InvalidRepresentation),
        ),
        (
            json!(true),
            NetworkFee::Unknown(FeeUnknownReason::InvalidRepresentation),
        ),
        (
            json!(1.0),
            NetworkFee::Unknown(FeeUnknownReason::InvalidRepresentation),
        ),
    ] {
        i.raw["meta"]["fee"] = value;
        let c = classify(&i);
        assert_eq!(c.metadata.network_fee, want);
        assert_eq!(c.metadata.payer, [1; 32]);
        assert_ne!(c.metadata.payer, [3; 32]);
        assert!(c.outcome.complete());
    }
    i.raw["meta"].as_object_mut().unwrap().remove("fee");
    assert_eq!(
        classify(&i).metadata.network_fee,
        NetworkFee::Unknown(FeeUnknownReason::Missing)
    );
    i.raw["meta"].as_object_mut().unwrap().remove("err");
    assert!(classify_receipt(&i.raw, &i.context, ValidationMode::StrictFlashpoint).is_err());
}
#[test]
fn unknown_nonnull_error_stays_failed_with_closed_details() {
    let mut i = input(0);
    for raw in [
        json!({"future":"secret InstructionError Custom"}),
        json!(false),
        json!({"InstructionError":[256,{"Custom":7}]}),
        json!({"InstructionError":[1,{"Custom":7}]}),
        json!({"InstructionError":[0,{"Custom":4294967296u64}]}),
        json!({"InstructionError":[0,{"Custom":7,"raw":"private"}]}),
        json!({"InstructionError":[0,{"Custom":7}],"extra":1}),
    ] {
        i.raw["meta"]["err"] = raw;
        let c = classify(&i);
        assert!(matches!(
            c.outcome,
            TransactionOutcome::FailedAttempt { .. }
        ));
        assert_eq!(c.metadata.failure, Some(ExecutionFailure::UNKNOWN));
    }
    i.raw["meta"]["err"] = json!({"InstructionError":[0,{"Custom":u32::MAX}]});
    assert_eq!(
        classify(&i).metadata.failure,
        Some(ExecutionFailure {
            reason: FailureReason::CustomProgramError,
            instruction_index: Some(0),
            custom_code: Some(u32::MAX)
        })
    );
}
#[test]
fn retained_legacy_receipts_reclassify_without_rewrite() {
    let i = pause_event_input();
    let raw = serde_json::to_vec(&i.raw).unwrap();
    let digest = flashpoint_keeper::store::digest_bytes(&raw);
    let c = classify(&i);
    assert_eq!(c.model_version, OUTCOME_MODEL_VERSION);
    assert!(c.outcome.complete());
    assert_eq!(
        c.metadata.network_fee,
        NetworkFee::Unknown(FeeUnknownReason::Missing)
    );
    assert_eq!(serde_json::to_vec(&i.raw).unwrap(), raw);
    assert_eq!(flashpoint_keeper::store::digest_bytes(&raw), digest);
    let mut bad = i.clone();
    bad.raw["future_schema"] = json!(1);
    assert!(classify_receipt(&bad.raw, &bad.context, ValidationMode::StrictFlashpoint).is_err());
}
fn buy_input(referrer: Option<Pubkey>) -> (ReceiptInput, AdmittedMarketIdentity) {
    let mut i = input(0);
    i.context.program = market_client::ID.to_bytes();
    let program = Pubkey::new_from_array(i.context.program);
    let buyer = Pubkey::new_from_array([3; 32]);
    let market_id = [91; 32];
    let market =
        Pubkey::find_program_address(&[market_client::state::seeds::MARKET, &market_id], &program)
            .0;
    let pda = |seeds: &[&[u8]]| Pubkey::find_program_address(seeds, &program).0;
    let position = pda(&[
        market_client::state::seeds::POSITION,
        market.as_ref(),
        buyer.as_ref(),
    ]);
    let metas = market_client::accounts::Buy {
        config: pda(&[market_client::state::seeds::CONFIG]),
        market,
        position,
        buyer,
        buyer_token: Pubkey::new_from_array([21; 32]),
        vault: pda(&[market_client::state::seeds::VAULT, market.as_ref()]),
        usdc_mint: Pubkey::new_from_array([22; 32]),
        token_program: anchor_spl::token::ID,
        referral_accrual: referrer.map(|r| {
            pda(&[
                market_client::state::seeds::REFERRAL_ACCRUAL,
                market.as_ref(),
                r.as_ref(),
            ])
        }),
        event_authority: pda(&[b"__event_authority"]),
        program,
    }
    .to_account_metas(None);
    // Message privileges are merged, with sponsor payer separate from buyer.
    let mut keys = vec![Pubkey::new_from_array([1; 32]), buyer];
    keys.extend(
        metas
            .iter()
            .filter(|m| m.is_writable && m.pubkey != buyer)
            .map(|m| m.pubkey),
    );
    keys.extend(
        metas
            .iter()
            .filter(|m| !m.is_writable && m.pubkey != buyer)
            .map(|m| m.pubkey),
    );
    let writable = 2 + metas
        .iter()
        .filter(|m| m.is_writable && m.pubkey != buyer)
        .count();
    let mut unique = std::collections::HashSet::new();
    keys.retain(|key| unique.insert(*key));
    let readonly = keys.len() - writable;
    let ix = market_client::instruction::Buy {
        outcome: 1,
        gross: 123,
        min_shares: 456,
        expected_epoch: 7,
        client_intent_id: [8; 16],
        referrer,
    };
    i.raw["transaction"]["signatures"] = json!([
        bs58::encode(i.context.signature).into_string(),
        bs58::encode([11; 64]).into_string()
    ]);
    let msg = &mut i.raw["transaction"]["message"];
    msg["header"] = json!({"numRequiredSignatures":2,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":readonly});
    msg["accountKeys"] = json!(keys
        .iter()
        .map(|k| bs58::encode(k.to_bytes()).into_string())
        .collect::<Vec<_>>());
    let index = |pk: Pubkey| keys.iter().position(|k| *k == pk).unwrap();
    msg["instructions"] = json!([{"programIdIndex":index(program),"accounts":metas.iter().map(|m|index(m.pubkey)).collect::<Vec<_>>(),"data":bs58::encode(ix.data()).into_string()}]);
    i.raw["meta"]["err"] = json!({"InstructionError":[0,{"Custom":7}]});
    (
        i,
        AdmittedMarketIdentity {
            market: market.to_bytes(),
            market_id,
            k: 2,
        },
    )
}
#[test]
fn requested_buy_validates_abi_identity_privileges_and_pdas() {
    for referrer in [None, Some(Pubkey::new_from_array([71; 32]))] {
        let (i, market) = buy_input(referrer);
        let c = classify(&i);
        let buys = requested_buys(&c, &[market], i.context.program);
        assert_eq!(buys.len(), 1);
        assert_eq!(buys[0].buyer, [3; 32]);
        assert_ne!(buys[0].buyer, c.metadata.payer);
        assert_eq!(buys[0].gross, 123);
        assert_eq!(buys[0].min_shares, 456);
        assert_eq!(buys[0].reached, RequestedReach::AtFailure);
        assert_eq!(buys[0].referrer, referrer.map(|p| p.to_bytes()));
        let mut wrong = market;
        wrong.market_id[0] ^= 1;
        assert!(requested_buys(&c, &[wrong], i.context.program).is_empty());
        for ordinal in [0, 1, 2, 5, 7, 8, 9, 10] {
            let mut bad = i.clone();
            let ix = &bad.raw["transaction"]["message"]["instructions"][0];
            let n = ix["accounts"][ordinal].as_u64().unwrap() as usize;
            bad.raw["transaction"]["message"]["accountKeys"][n] =
                json!(bs58::encode([119; 32]).into_string());
            if let Ok(c) =
                classify_receipt(&bad.raw, &bad.context, ValidationMode::StrictFlashpoint)
            {
                assert!(
                    requested_buys(&c, &[market], bad.context.program).is_empty(),
                    "ordinal {ordinal}"
                );
            }
        }
        let mut bad = i.clone();
        let ix = &mut bad.raw["transaction"]["message"]["instructions"][0];
        let mut data = bs58::decode(ix["data"].as_str().unwrap())
            .into_vec()
            .unwrap();
        data.push(0);
        ix["data"] = json!(bs58::encode(data).into_string());
        assert!(requested_buys(&classify(&bad), &[market], bad.context.program).is_empty());
        let mut unsigned = i.clone();
        unsigned.raw["transaction"]["signatures"]
            .as_array_mut()
            .unwrap()
            .pop();
        unsigned.raw["transaction"]["message"]["header"]["numRequiredSignatures"] = json!(1);
        assert!(
            requested_buys(&classify(&unsigned), &[market], unsigned.context.program).is_empty()
        );
    }
}
#[test]
fn requested_after_failure_is_retained_without_execution_claim() {
    let (mut i, market) = buy_input(None);
    let ix = i.raw["transaction"]["message"]["instructions"][0].clone();
    i.raw["transaction"]["message"]["instructions"] = json!([ix.clone(), ix.clone(), ix]);
    i.raw["meta"]["err"] = json!({"InstructionError":[1,"InvalidArgument"]});
    let c = classify(&i);
    assert_eq!(c.parsed.instructions.len(), 3);
    let buys = requested_buys(&c, &[market], i.context.program);
    assert_eq!(
        buys.iter().map(|b| b.reached).collect::<Vec<_>>(),
        vec![
            RequestedReach::BeforeFailure,
            RequestedReach::AtFailure,
            RequestedReach::AfterFailure
        ]
    );
    i.raw["meta"]["err"] = json!({"Unknown":1});
    assert!(requested_buys(&classify(&i), &[market], i.context.program)
        .iter()
        .all(|b| b.reached == RequestedReach::Unknown));
    i.raw["meta"]["innerInstructions"] = json!([{"index":0,"instructions":[{"programIdIndex":i.raw["transaction"]["message"]["instructions"][0]["programIdIndex"],"accounts":i.raw["transaction"]["message"]["instructions"][0]["accounts"],"data":i.raw["transaction"]["message"]["instructions"][0]["data"],"stackHeight":2}]}]);
    assert_eq!(
        requested_buys(&classify(&i), &[market], i.context.program).len(),
        3
    );
}

#[test]
fn mixed_success_opening_keeps_physical_order_and_separate_payer() {
    let mut i = pause_event_input();
    let mut opening = i.raw["transaction"]["message"]["instructions"][0].clone();
    opening["data"] =
        json!(bs58::encode((market_client::instruction::OpenPosition {}).data()).into_string());
    i.raw["transaction"]["message"]["instructions"]
        .as_array_mut()
        .unwrap()
        .push(opening);
    let c = classify(&i);
    assert!(matches!(
        c.outcome,
        TransactionOutcome::SucceededEvents { event_count: 1, .. }
    ));
    assert_eq!(c.openings.len(), 1);
    assert_eq!(c.openings[0].outer_index, 1);
    assert_eq!(c.openings[0].payer, [1; 32]);
    match c.openings[0].opening {
        EventlessOpening::Position { authority, .. } => assert_eq!(authority, [3; 32]),
        _ => panic!("position opening required"),
    }
    assert_eq!(c.decoded.events[0].physical.outer_index, 0);
}
