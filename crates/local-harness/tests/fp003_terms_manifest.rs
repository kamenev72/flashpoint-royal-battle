//! Synthetic immutable terms exported without validator, signer, or network.
use anchor_lang::{AccountDeserialize, AccountSerialize};
use market_client::{state::Market, ID};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use solana_pubkey::Pubkey;
use std::process::Command;
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}
fn digest(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p);
    }
    h.finalize().into()
}
fn vector() -> Vec<u8> {
    let out = Command::new(env!("CARGO_BIN_EXE_web_fixture"))
        .arg("--terms-vectors")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "terms-vectors must run without validator: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty());
    out.stdout
}
#[test]
fn immutable_k8_manifest_binds_real_market_account() {
    let bytes = vector();
    assert_eq!(bytes, vector());
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v.as_object().unwrap().len(), 6);
    let canonical = v["canonical_json"].as_str().unwrap();
    assert!(canonical.is_ascii());
    let manifest: Value = serde_json::from_str(canonical).unwrap();
    let expected = json!({"schema":"flashpoint.synthetic-terms/v1","source_id":7,"fixture_id":"1000","template_id":3,"template_version":1,"question_key":hex(&[9;32]),"birth_ref":hex(&[10;32]),"k":8,"outcomes":(0..8).map(|i|json!({"index":i,"label":format!("Outcome {}",i+1)})).collect::<Vec<_>>(),"rules":"Local synthetic fixture: outcome selected only by the test harness; no sporting interpretation.","period":"Local test episode","question":"Which local test outcome will be selected?"});
    assert_eq!(manifest, expected);
    assert_eq!(canonical, serde_json::to_string(&expected).unwrap());
    let keys = manifest
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>();
    assert_eq!(
        keys,
        vec![
            "birth_ref",
            "fixture_id",
            "k",
            "outcomes",
            "period",
            "question",
            "question_key",
            "rules",
            "schema",
            "source_id",
            "template_id",
            "template_version"
        ]
    );
    assert!(canonical.contains("{\"index\":0,\"label\":\"Outcome 1\"}"));
    let terms = digest(&[b"flashpoint:terms:v1", canonical.as_bytes()]);
    assert_eq!(v["terms_hash"], hex(&terms));
    let id = digest(&[
        b"flashpoint:market:v1",
        &[7],
        &1000u64.to_le_bytes(),
        &3u16.to_le_bytes(),
        &1u16.to_le_bytes(),
        &[9; 32],
        &[10; 32],
    ]);
    assert_eq!(v["market_id"], hex(&id));
    assert_eq!(v["program"], ID.to_string());
    let (address, bump) = Pubkey::find_program_address(&[b"market", &id], &ID);
    assert_eq!(v["address"], address.to_string());
    let encoded = unhex(v["account_hex"].as_str().unwrap());
    let mut input = encoded.as_slice();
    let market = Market::try_deserialize(&mut input).unwrap();
    assert_eq!(market.version, 1);
    assert_eq!(market.bump, bump);
    assert_eq!(market.k, 8);
    assert_eq!(market.market_id, id);
    assert_eq!(market.source_id, 7);
    assert_eq!(market.fixture_id, 1000);
    assert_eq!(market.template_id, 3);
    assert_eq!(market.template_version, 1);
    assert_eq!(market.question_key, [9; 32]);
    assert_eq!(market.birth_ref, [10; 32]);
    assert_eq!(market.terms_hash, terms);
    let expected_market = Market {
        version: 1,
        bump,
        market_id: id,
        k: 8,
        alpha_q64: 1u128 << 64,
        source_id: 7,
        fixture_id: 1000,
        template_id: 3,
        template_version: 1,
        question_key: [9; 32],
        birth_ref: [10; 32],
        terms_hash: terms,
        ..Market::default()
    };
    let mut expected_encoded = Vec::new();
    expected_market
        .try_serialize(&mut expected_encoded)
        .unwrap();
    assert_eq!(encoded, expected_encoded);
    for outcome in market.outcomes {
        assert_eq!((outcome.r, outcome.s, outcome.p), (0, 0, 0));
    }
    let mut changed = manifest;
    changed["outcomes"][0]["label"] = json!("Changed");
    assert_ne!(
        terms,
        digest(&[
            b"flashpoint:terms:v1",
            serde_json::to_string(&changed).unwrap().as_bytes()
        ])
    );
}
