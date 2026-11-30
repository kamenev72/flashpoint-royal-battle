use anchor_lang::{AnchorSerialize, Discriminator};
use flashpoint_keeper::indexer::codec::{
    decode_event, DecodeError, EventEnvelope, EventKind, ProgramEvent,
};
use flashpoint_keeper::indexer::transaction::{decode_transaction, InstructionPosition};
use market_client::events::*;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn encoded(bytes: &[u8]) -> String {
    bs58::encode(bytes).into_string()
}

fn bootstrap_transaction() -> Value {
    let loader = bs58::decode("BPFLoaderUpgradeab1e11111111111111111111111")
        .into_vec()
        .unwrap();
    let keys = [
        vec![1; 32],
        vec![2; 32],
        vec![3; 32],
        vec![4; 32],
        vec![5; 32],
        vec![6; 32],
        vec![7; 32],
        vec![8; 32],
        vec![0; 32],
        loader.clone(),
    ];
    let mut create = 0u32.to_le_bytes().to_vec();
    create.extend_from_slice(&1_000_000u64.to_le_bytes());
    create.extend_from_slice(&36u64.to_le_bytes());
    create.extend_from_slice(&loader);
    let mut deploy = 2u32.to_le_bytes().to_vec();
    deploy.extend_from_slice(&1024u64.to_le_bytes());
    json!({
        "version": "legacy", "slot": 42, "blockTime": null,
        "transaction": {
            "signatures": [encoded(&[11; 64]), encoded(&[12; 64]), encoded(&[13; 64])],
            "message": {
                "header": {"numRequiredSignatures": 3, "numReadonlySignedAccounts": 1,
                    "numReadonlyUnsignedAccounts": 4},
                "accountKeys": keys.iter().map(|key| encoded(key)).collect::<Vec<_>>(),
                "recentBlockhash": encoded(&[14; 32]),
                "instructions": [
                    {"programIdIndex": 8, "accounts": [0, 1], "data": encoded(&create), "stackHeight": null},
                    {"programIdIndex": 9, "accounts": [0, 4, 1, 3, 6, 7, 8, 2],
                        "data": encoded(&deploy), "stackHeight": 1}
                ]
            }
        },
        "meta": {"err": null, "innerInstructions": []}
    })
}

fn bootstrap_version(version: Value) -> Value {
    let mut transaction = bootstrap_transaction();
    transaction["version"] = version.clone();
    if version == 0 {
        transaction["transaction"]["message"]["addressTableLookups"] = json!([]);
        transaction["meta"]["loadedAddresses"] = json!({"writable": [], "readonly": []});
    } else if version == 1 {
        transaction["transaction"]["message"]["transactionConfig"] = json!({
            "computeUnitLimit": null, "heapSize": null,
            "loadedAccountsDataSizeLimit": null, "priorityFee": null
        });
    }
    transaction
}

fn assert_unknown_schema_refused(pointer: &str) {
    for version in [json!("legacy"), json!(0), json!(1)] {
        for failed in [false, true] {
            for unknown in [Value::Null, json!(true), json!({"version": 2})] {
                let mut transaction = bootstrap_version(version.clone());
                transaction["meta"]["innerInstructions"] = json!([
                    {"index": 0, "instructions": []}
                ]);
                if failed {
                    transaction["meta"]["err"] = json!({"InstructionError": [0, {"Custom": 7}]});
                }
                assert!(decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_ok());
                transaction
                    .pointer_mut(pointer)
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .insert("futureWireField".into(), unknown);
                assert!(
                    decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_err(),
                    "unknown schema at {pointer:?} must remain unresolved: version {version}, failed {failed}"
                );
            }
        }
    }
}

#[test]
fn canonical_transaction_rejects_unknown_receipt_and_transaction_fields() {
    for pointer in ["", "/transaction"] {
        assert_unknown_schema_refused(pointer);
    }
}

#[test]
fn canonical_transaction_rejects_unknown_message_and_header_fields() {
    for pointer in ["/transaction/message", "/transaction/message/header"] {
        assert_unknown_schema_refused(pointer);
    }
}

#[test]
fn canonical_transaction_rejects_unknown_metadata_and_inner_group_fields() {
    for pointer in ["/meta", "/meta/innerInstructions/0"] {
        assert_unknown_schema_refused(pointer);
    }
}

#[test]
fn canonical_transaction_rejects_unknown_lookup_and_loaded_address_fields() {
    for failed in [false, true] {
        for pointer in [
            "/transaction/message/addressTableLookups/0",
            "/meta/loadedAddresses",
        ] {
            let mut transaction = bootstrap_version(json!(0));
            transaction["transaction"]["message"]["addressTableLookups"] = json!([
                {"accountKey": encoded(&[20; 32]), "writableIndexes": [], "readonlyIndexes": []}
            ]);
            if failed {
                transaction["meta"]["err"] = json!({"InstructionError": [0, "InvalidArgument"]});
            }
            assert!(decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_ok());
            transaction
                .pointer_mut(pointer)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert("futureWireField".into(), Value::Null);
            assert!(
                decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_err(),
                "unknown runtime-address schema at {pointer} must remain unresolved"
            );
        }
    }
    for version in [json!("legacy"), json!(1)] {
        let mut transaction = bootstrap_version(version);
        transaction["meta"]["loadedAddresses"] = json!({"writable": [], "readonly": []});
        assert!(decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_ok());
        transaction["meta"]["loadedAddresses"]["futureWireField"] = Value::Null;
        assert!(decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_err());
    }
}

#[test]
fn canonical_transaction_accepts_known_full_native_metadata_without_changing_instructions() {
    for version in [json!("legacy"), json!(0), json!(1)] {
        for failed in [false, true] {
            let mut transaction = bootstrap_version(version.clone());
            let error = if failed {
                json!({"InstructionError": [0, {"Custom": 7}]})
            } else {
                Value::Null
            };
            transaction["meta"]["err"] = error.clone();
            let expected = decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).unwrap();
            let meta = transaction["meta"].as_object_mut().unwrap();
            for (key, value) in [
                ("fee", json!(5000)),
                ("preBalances", json!(vec![10000u64; 10])),
                ("postBalances", json!(vec![5000u64; 10])),
                ("preTokenBalances", json!([])),
                ("postTokenBalances", json!([])),
                (
                    "logMessages",
                    json!(["Program log: bounded native metadata"]),
                ),
                ("rewards", json!([])),
                ("computeUnitsConsumed", json!(u64::MAX)),
                ("costUnits", json!(u64::MAX)),
                (
                    "returnData",
                    json!({"programId": encoded(&[9; 32]), "data": ["AQI=", "base64"]}),
                ),
                (
                    "status",
                    if failed {
                        json!({"Err": error})
                    } else {
                        json!({"Ok": null})
                    },
                ),
            ] {
                meta.insert(key.into(), value);
            }
            assert_eq!(
                decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).unwrap(),
                expected
            );
            for key in [
                "logMessages",
                "rewards",
                "preTokenBalances",
                "postTokenBalances",
                "returnData",
            ] {
                transaction["meta"][key] = Value::Null;
            }
            assert_eq!(
                decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).unwrap(),
                expected
            );
        }
    }
}

#[test]
fn canonical_failed_metadata_error_remains_opaque() {
    let mut transaction = bootstrap_transaction();
    transaction["meta"]["err"] = json!({"FutureErrorVariant": {"opaque": [0, "detail"]}});
    let receipt = decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).unwrap();
    assert!(!receipt.success);
    assert_eq!(receipt.instructions.len(), 2);
    assert!(receipt.events.is_empty());
}

#[test]
fn canonical_metadata_requires_explicit_error_status() {
    let mut transaction = bootstrap_transaction();
    transaction["meta"].as_object_mut().unwrap().remove("err");
    assert!(decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_err());
}

#[test]
fn canonical_transaction_rejects_unknown_instruction_schema() {
    for field in [
        "programId",
        "parsed",
        "isSigner",
        "isWritable",
        "futureWireField",
    ] {
        let mut transaction = bootstrap_transaction();
        transaction["transaction"]["message"]["instructions"][0][field] = json!(true);
        assert!(
            decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_err(),
            "unknown raw instruction field {field} must not mint a canonical observation"
        );
    }
}

#[test]
fn canonical_transaction_rejects_non_outer_stack_heights() {
    for height in [json!(0), json!(2), json!(1.0), json!("1"), json!(u64::MAX)] {
        let mut transaction = bootstrap_transaction();
        transaction["transaction"]["message"]["instructions"][0]["stackHeight"] = height;
        assert!(decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_err());
    }
}

#[test]
fn canonical_bootstrap_keeps_all_instructions_and_message_privileges() {
    for version in [json!("legacy"), json!(0), json!(1)] {
        let mut transaction = bootstrap_transaction();
        transaction["version"] = version.clone();
        if version == 0 {
            transaction["transaction"]["message"]["addressTableLookups"] = json!([]);
            transaction["meta"]["loadedAddresses"] = json!({"writable": [], "readonly": []});
        } else if version == 1 {
            transaction["transaction"]["message"]["transactionConfig"] = json!({
                "computeUnitLimit": null, "heapSize": null,
                "loadedAccountsDataSizeLimit": null, "priorityFee": null
            });
        }
        let receipt = decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).unwrap();
        assert!(receipt.success);
        assert!(receipt.events.is_empty());
        assert_eq!(receipt.static_account_count, 10);
        assert_eq!(receipt.account_keys.len(), 10);
        assert_eq!(
            receipt
                .account_keys
                .iter()
                .map(|key| (key.is_signer, key.is_writable))
                .collect::<Vec<_>>(),
            vec![
                (true, true),
                (true, true),
                (true, false),
                (false, true),
                (false, true),
                (false, true),
                (false, false),
                (false, false),
                (false, false),
                (false, false)
            ]
        );
        assert_eq!(receipt.account_keys[1].pubkey, [2; 32]);
        assert_eq!(receipt.account_keys[8].pubkey, [0; 32]);
        assert_eq!(receipt.instructions.len(), 2);
        let create = &receipt.instructions[0];
        let mut expected_create = 0u32.to_le_bytes().to_vec();
        expected_create.extend_from_slice(&1_000_000u64.to_le_bytes());
        expected_create.extend_from_slice(&36u64.to_le_bytes());
        expected_create.extend_from_slice(&receipt.account_keys[9].pubkey);
        assert_eq!(create.program_index, 8);
        assert_eq!(create.account_indices, vec![0, 1]);
        assert_eq!(create.data, expected_create);
        let deploy = &receipt.instructions[1];
        let mut expected_deploy = 2u32.to_le_bytes().to_vec();
        expected_deploy.extend_from_slice(&1024u64.to_le_bytes());
        assert_eq!(deploy.program_index, 9);
        assert_eq!(deploy.account_indices, vec![0, 4, 1, 3, 6, 7, 8, 2]);
        assert_eq!(deploy.data, expected_deploy);
        for (outer_index, instruction) in receipt.instructions.iter().enumerate() {
            assert_eq!(instruction.outer_index, outer_index as u16);
            assert_eq!(instruction.inner_ordinal, None);
            assert_eq!(instruction.stack_height, 1);
            assert!(instruction.ancestors.is_empty());
        }
    }
}

#[test]
fn canonical_alt_resolution_preserves_class_order_and_repeated_account_references() {
    let mut transaction = bootstrap_transaction();
    transaction["version"] = json!(0);
    transaction["transaction"]["message"]["addressTableLookups"] = json!([
        {"accountKey": encoded(&[20; 32]), "writableIndexes": [4], "readonlyIndexes": [2, 3]},
        {"accountKey": encoded(&[21; 32]), "writableIndexes": [9], "readonlyIndexes": [1]}
    ]);
    transaction["meta"]["loadedAddresses"] = json!({
        "writable": [encoded(&[22; 32]), encoded(&[23; 32])],
        "readonly": [encoded(&[24; 32]), encoded(&[25; 32]), encoded(&[26; 32])]
    });
    transaction["transaction"]["message"]["instructions"][0]["accounts"] =
        json!([0, 10, 12, 10, 14]);
    let receipt = decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).unwrap();
    assert_eq!(receipt.static_account_count, 10);
    assert_eq!(receipt.account_keys.len(), 15);
    for (index, expected) in [22, 23, 24, 25, 26].into_iter().enumerate() {
        let key = &receipt.account_keys[10 + index];
        assert_eq!(key.pubkey, [expected; 32]);
        assert!(!key.is_signer);
        assert_eq!(key.is_writable, index < 2);
    }
    assert_eq!(
        receipt.instructions[0].account_indices,
        vec![0, 10, 12, 10, 14]
    );
    transaction["meta"]["loadedAddresses"]["writable"][0] = json!({
        "pubkey": encoded(&[22; 32]), "signer": true, "writable": true
    });
    assert!(decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_err());
}

fn branched_cpi_transaction() -> Value {
    let mut transaction = bootstrap_transaction();
    transaction["meta"]["innerInstructions"] = json!([
        {"index": 1, "instructions": [
            {"programIdIndex": 9, "accounts": [2, 3, 4], "data": encoded(&[0, 1]), "stackHeight": 2},
            {"programIdIndex": 8, "accounts": [0, 4], "data": encoded(&[0, 2]), "stackHeight": 3},
            {"programIdIndex": 9, "accounts": [3], "data": encoded(&[0, 3]), "stackHeight": 2},
            {"programIdIndex": 8, "accounts": [0, 1], "data": encoded(&[0, 4]), "stackHeight": 3},
            {"programIdIndex": 8, "accounts": [1], "data": encoded(&[0, 5]), "stackHeight": 2}
        ]},
        {"index": 0, "instructions": [
            {"programIdIndex": 8, "accounts": [0, 1], "data": encoded(&[0, 6]), "stackHeight": 2}
        ]}
    ]);
    transaction
}

#[test]
fn canonical_cpi_order_and_ancestry_keep_distinct_sibling_callers() {
    let receipt = decode_transaction(&branched_cpi_transaction(), &[11; 64], 42, &[2; 32]).unwrap();
    let position = |outer_index, inner_ordinal| InstructionPosition {
        outer_index,
        inner_ordinal,
    };
    assert_eq!(
        receipt
            .instructions
            .iter()
            .map(|instruction| position(instruction.outer_index, instruction.inner_ordinal))
            .collect::<Vec<_>>(),
        vec![
            position(0, None),
            position(0, Some(0)),
            position(1, None),
            position(1, Some(0)),
            position(1, Some(1)),
            position(1, Some(2)),
            position(1, Some(3)),
            position(1, Some(4))
        ]
    );
    assert_eq!(receipt.instructions[1].ancestors, vec![position(0, None)]);
    assert_eq!(receipt.instructions[3].ancestors, vec![position(1, None)]);
    assert_eq!(
        receipt.instructions[4].ancestors,
        vec![position(1, None), position(1, Some(0))]
    );
    assert_eq!(receipt.instructions[5].ancestors, vec![position(1, None)]);
    assert_eq!(
        receipt.instructions[6].ancestors,
        vec![position(1, None), position(1, Some(2))]
    );
    assert_eq!(receipt.instructions[7].ancestors, vec![position(1, None)]);
    assert_eq!(receipt.instructions[6].data, vec![0, 4]);
}

#[test]
fn canonical_cpi_refuses_unresolved_popped_or_jumped_ancestry() {
    for height in [json!(null), json!(1), json!(4), json!(3.0), json!(u64::MAX)] {
        let mut transaction = branched_cpi_transaction();
        transaction["meta"]["innerInstructions"][0]["instructions"][0]["stackHeight"] = height;
        assert!(decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_err());
    }
    let mut transaction = branched_cpi_transaction();
    transaction["meta"]["innerInstructions"][0]["instructions"][3]["stackHeight"] = json!(4);
    assert!(decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_err());
    let mut transaction = branched_cpi_transaction();
    transaction["meta"]["innerInstructions"][0]["instructions"][0]["isSigner"] = json!(true);
    assert!(decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_err());
}

#[test]
fn canonical_cpi_observation_depth_is_bounded() {
    let mut transaction = bootstrap_transaction();
    transaction["meta"]["innerInstructions"] = json!([{ "index": 0, "instructions":
        (2..=9).map(|height| json!({"programIdIndex": 8, "accounts": [0, 1],
            "data": "", "stackHeight": height})).collect::<Vec<_>>()
    }]);
    let receipt = decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).unwrap();
    assert_eq!(receipt.instructions[8].ancestors.len(), 8);
    transaction["meta"]["innerInstructions"][0]["instructions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"programIdIndex": 8, "accounts": [0, 1], "data": "", "stackHeight": 10}));
    assert!(decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_err());
}

#[test]
fn canonical_failed_receipt_keeps_attempts_without_successful_events() {
    let mut transaction = branched_cpi_transaction();
    transaction["meta"]["err"] = json!({"InstructionError": [1, "InvalidArgument"]});
    let receipt = decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).unwrap();
    assert!(!receipt.success);
    assert_eq!(receipt.instructions.len(), 8);
    assert!(receipt.events.is_empty());
}

#[test]
fn canonical_account_index_255_is_preserved_and_256_is_refused() {
    let mut transaction = bootstrap_transaction();
    let addresses = (0u16..246)
        .map(|index| {
            let mut address = [77; 32];
            address[..2].copy_from_slice(&index.to_le_bytes());
            encoded(&address)
        })
        .collect::<Vec<_>>();
    transaction["version"] = json!(0);
    transaction["transaction"]["message"]["addressTableLookups"] = json!([
        {"accountKey": encoded(&[20; 32]), "writableIndexes": (0..246).collect::<Vec<_>>(),
            "readonlyIndexes": []}
    ]);
    transaction["meta"]["loadedAddresses"] = json!({"writable": addresses, "readonly": []});
    transaction["transaction"]["message"]["instructions"][0]["accounts"] = json!([0, 255, 255]);
    let receipt = decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).unwrap();
    assert_eq!(receipt.account_keys.len(), 256);
    assert_eq!(receipt.instructions[0].account_indices, vec![0, 255, 255]);
    transaction["transaction"]["message"]["instructions"][0]["accounts"] = json!([256]);
    assert!(decode_transaction(&transaction, &[11; 64], 42, &[2; 32]).is_err());
}

fn market() -> MarketEnvelope {
    MarketEnvelope {
        schema_version: 1,
        market: [7; 32].into(),
        event_seq: u64::MAX,
        slot: u64::MAX,
        unix_ts: i64::MIN,
    }
}
fn subject() -> GlobalEnvelope {
    GlobalEnvelope {
        schema_version: 1,
        subject: [8; 32].into(),
        subject_seq: u64::MAX,
        slot: u64::MAX,
        unix_ts: i64::MAX,
    }
}
fn frame<T: AnchorSerialize + Discriminator>(event: &T) -> Vec<u8> {
    let mut bytes = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
    bytes.extend_from_slice(T::DISCRIMINATOR);
    event.serialize(&mut bytes).unwrap();
    bytes
}
#[test]
fn malformed_frames_fail_closed() {
    assert_eq!(decode_event(&[]).unwrap_err(), DecodeError::InvalidPrefix);
    let mut bytes = frame(&Paused { envelope: market() });
    bytes[0] ^= 1;
    assert_eq!(
        decode_event(&bytes).unwrap_err(),
        DecodeError::InvalidPrefix
    );
    let mut bytes = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
    bytes.extend_from_slice(&[255; 8]);
    assert_eq!(
        decode_event(&bytes).unwrap_err(),
        DecodeError::UnknownDiscriminator
    );
}
#[test]
fn unknown_schema_trailing_bytes_refused() {
    let bytes = frame(&Paused { envelope: market() });
    for n in 8..bytes.len() {
        assert!(decode_event(&bytes[..n]).is_err());
    }
    let mut unknown = bytes.clone();
    unknown[16] = 2;
    assert_eq!(
        decode_event(&unknown).unwrap_err(),
        DecodeError::UnsupportedSchema(2)
    );
    let mut trailing = bytes;
    trailing.push(0);
    assert_eq!(
        decode_event(&trailing).unwrap_err(),
        DecodeError::TrailingBytes
    );
}
#[test]
fn all_generated_event_types_roundtrip() {
    macro_rules! check {
        ($event:expr, $kind:ident, $global:expr) => {{
            let source = $event;
            let bytes = frame(&source);
            let decoded = decode_event(&bytes).unwrap();
            assert_eq!(decoded.kind, EventKind::$kind);
            assert_eq!(
                decoded.payload_digest,
                <[u8; 32]>::from(Sha256::digest(&bytes))
            );
            match decoded.event {
                ProgramEvent::$kind(event) => assert_eq!(frame(&event), bytes),
                _ => panic!("wrong typed variant"),
            }
            assert_eq!(
                decoded.envelope,
                if $global {
                    EventEnvelope::Subject {
                        subject: [8; 32],
                        subject_seq: u64::MAX,
                        slot: u64::MAX,
                        unix_ts: i64::MAX,
                    }
                } else {
                    EventEnvelope::Market {
                        market: [7; 32],
                        event_seq: u64::MAX,
                        slot: u64::MAX,
                        unix_ts: i64::MIN,
                    }
                }
            );
        }};
    }
    check!(
        ConfigChanged {
            envelope: subject()
        },
        ConfigChanged,
        true
    );
    check!(
        MarketCreated {
            envelope: market(),
            market_id: [1; 32],
            source_id: 255,
            fixture_id: u64::MAX,
            k: 255,
            template_id: u16::MAX,
            template_version: u16::MAX,
            question_key: [2; 32],
            birth_ref: [3; 32],
            terms_hash: [4; 32],
            admission_deadline_slot: u64::MAX
        },
        MarketCreated,
        false
    );
    check!(Paused { envelope: market() }, Paused, false);
    check!(
        Resumed {
            envelope: market(),
            new_epoch: u32::MAX
        },
        Resumed,
        false
    );
    check!(
        AdmissionExtended {
            envelope: market(),
            slot: u64::MAX
        },
        AdmissionExtended,
        false
    );
    check!(
        Bought {
            envelope: market(),
            authority: [9; 32].into(),
            outcome: 255,
            gross: u64::MAX,
            fee: u64::MAX,
            net: u64::MAX,
            shares: u128::MAX,
            cashback: u64::MAX,
            referrer: Some([10; 32].into()),
            referral_amount: u64::MAX,
            epoch: u32::MAX,
            client_intent_id: [11; 16],
            post_r: u64::MAX,
            post_s: u128::MAX,
            post_p: u128::MAX
        },
        Bought,
        false
    );
    check!(
        Voided {
            envelope: market(),
            reason: 255,
            resolution_ref: [12; 32]
        },
        Voided,
        false
    );
    check!(
        Resolved {
            envelope: market(),
            outcome: 255,
            r_final: u64::MAX,
            s_winner: u128::MAX,
            resolution_ref: [13; 32]
        },
        Resolved,
        false
    );
    check!(
        TreasuryWithdrawn {
            envelope: market(),
            destination: [14; 32].into(),
            amount: u64::MAX
        },
        TreasuryWithdrawn,
        false
    );
    check!(
        ReferralSwept {
            envelope: market(),
            referrer: [15; 32].into(),
            amount: u64::MAX
        },
        ReferralSwept,
        false
    );
    check!(
        ReferralClaimed {
            envelope: subject(),
            referrer: [16; 32].into(),
            recipient: [17; 32].into(),
            amount: u64::MAX
        },
        ReferralClaimed,
        true
    );
    check!(
        Settled {
            envelope: market(),
            kind: SettlementKind::Refund,
            authority: [18; 32].into(),
            destination: [19; 32].into(),
            winnings: u64::MAX,
            cashback: u64::MAX,
            refund: u64::MAX
        },
        Settled,
        false
    );
}
#[test]
fn precision_option_and_enum_tags_preserved() {
    let mut bought = Bought {
        envelope: market(),
        authority: [9; 32].into(),
        outcome: 255,
        gross: u64::MAX,
        fee: u64::MAX,
        net: u64::MAX,
        shares: u128::MAX,
        cashback: u64::MAX,
        referrer: Some([10; 32].into()),
        referral_amount: u64::MAX,
        epoch: u32::MAX,
        client_intent_id: [11; 16],
        post_r: u64::MAX,
        post_s: u128::MAX,
        post_p: u128::MAX,
    };
    for referrer in [None, Some([10; 32].into())] {
        bought.referrer = referrer;
        let bytes = frame(&bought);
        let decoded = decode_event(&bytes).unwrap();
        if let ProgramEvent::Bought(event) = decoded.event {
            assert_eq!(event.referrer, referrer);
            assert_eq!(event.shares, u128::MAX);
            assert_eq!(event.gross, u64::MAX);
        } else {
            panic!("wrong event");
        }
    }
    let mut bytes = frame(&bought);
    bytes[16 + 57 + 32 + 1 + 8 * 3 + 16 + 8] = 2;
    assert_eq!(
        decode_event(&bytes).unwrap_err(),
        DecodeError::MalformedPayload
    );
    let mut settled = Settled {
        envelope: market(),
        kind: SettlementKind::Refund,
        authority: [18; 32].into(),
        destination: [19; 32].into(),
        winnings: u64::MAX,
        cashback: u64::MAX,
        refund: u64::MAX,
    };
    for kind in [
        SettlementKind::Win,
        SettlementKind::CashbackOnly,
        SettlementKind::Refund,
    ] {
        settled.kind = kind;
        let bytes = frame(&settled);
        assert_eq!(
            frame(&match decode_event(&bytes).unwrap().event {
                ProgramEvent::Settled(event) => event,
                _ => panic!("wrong event"),
            }),
            bytes
        );
    }
    let mut bytes = frame(&settled);
    bytes[16 + 57] = 3;
    assert_eq!(
        decode_event(&bytes).unwrap_err(),
        DecodeError::MalformedPayload
    );
}
