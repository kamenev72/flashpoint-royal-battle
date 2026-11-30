use serde_json::Value;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransactionVersion {
    Legacy,
    V0,
    V1,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventCpi {
    pub outer_index: u16,
    pub inner_ordinal: u16,
    pub data: Vec<u8>,
}
/// Privileges requested by the canonical transaction message. These are not
/// CPI AccountMeta flags, invoke_signed privileges, or bank-demoted write locks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedAccount {
    pub pubkey: [u8; 32],
    pub is_signer: bool,
    pub is_writable: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstructionPosition {
    pub outer_index: u16,
    pub inner_ordinal: Option<u16>,
}
/// One raw instruction, in outer order and CPI preorder. Account indexes refer
/// to TransactionReceipt::account_keys and retain duplicate references. Ancestry
/// identifies callers, not merely their program IDs, and excludes this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanonicalInstruction {
    pub outer_index: u16,
    pub inner_ordinal: Option<u16>,
    pub program_index: u8,
    pub account_indices: Vec<u8>,
    pub data: Vec<u8>,
    pub stack_height: u16,
    pub ancestors: Vec<InstructionPosition>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransactionReceipt {
    pub version: TransactionVersion,
    pub slot: u64,
    pub block_time: Option<i64>,
    pub recent_blockhash: [u8; 32],
    pub success: bool,
    pub events: Vec<EventCpi>,
    pub static_account_count: usize,
    pub account_keys: Vec<ResolvedAccount>,
    /// Failed receipts still expose attempted instructions; callers must check
    /// success before accepting any instruction as an applied effect.
    pub instructions: Vec<CanonicalInstruction>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactionErrorKind {
    UnsupportedEvidence,
    SlotMismatch,
    SignatureMismatch,
}
#[derive(Debug, PartialEq, Eq)]
pub struct TransactionError(pub &'static str, pub TransactionErrorKind);
fn err(message: &'static str) -> TransactionError {
    TransactionError(message, TransactionErrorKind::UnsupportedEvidence)
}
fn closed_object<'a>(
    value: &'a Value,
    fields: &[&str],
    failure: &'static str,
) -> Result<&'a serde_json::Map<String, Value>, TransactionError> {
    let object = value.as_object().ok_or(err(failure))?;
    if object.keys().any(|field| !fields.contains(&field.as_str())) {
        return Err(err(failure));
    }
    Ok(object)
}
fn array(v: &Value) -> Result<&Vec<Value>, TransactionError> {
    v.as_array().ok_or(err("required array"))
}
fn integer(v: &Value) -> Result<u64, TransactionError> {
    v.as_u64().ok_or(err("required unsigned integer"))
}
fn base58(v: &Value) -> Result<Vec<u8>, TransactionError> {
    let text = v.as_str().ok_or(err("required base58 string"))?;
    let bytes = bs58::decode(text)
        .into_vec()
        .map_err(|_| err("invalid base58"))?;
    if bs58::encode(&bytes).into_string() != text {
        return Err(err("noncanonical base58"));
    }
    Ok(bytes)
}
fn fixed<const N: usize>(v: &Value) -> Result<[u8; N], TransactionError> {
    base58(v)?
        .try_into()
        .map_err(|_| err("invalid base58 length"))
}
fn index(v: &Value, len: usize) -> Result<usize, TransactionError> {
    let n = integer(v)?;
    if n > 255 || n >= len as u64 {
        return Err(err("account index out of bounds"));
    }
    Ok(n as usize)
}
fn instruction(v: &Value, keys: &[[u8; 32]]) -> Result<(u8, Vec<u8>, Vec<u8>), TransactionError> {
    closed_object(
        v,
        &["programIdIndex", "accounts", "data", "stackHeight"],
        "unknown instruction schema",
    )?;
    let program = index(&v["programIdIndex"], keys.len())? as u8;
    let accounts = array(&v["accounts"])?
        .iter()
        .map(|a| index(a, keys.len()).map(|i| i as u8))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((program, accounts, base58(&v["data"])?))
}
/// Decode a raw JSON getTransaction result. Errors are unresolved observations,
/// never permission to advance a history cursor.
pub fn decode_transaction(
    value: &Value,
    expected_signature: &[u8; 64],
    expected_slot: u64,
    program: &[u8; 32],
) -> Result<TransactionReceipt, TransactionError> {
    closed_object(
        value,
        &["version", "slot", "blockTime", "transaction", "meta"],
        "unknown receipt schema",
    )?;
    let version = match value.get("version") {
        Some(Value::String(s)) if s == "legacy" => TransactionVersion::Legacy,
        Some(v) if v.as_u64() == Some(0) => TransactionVersion::V0,
        Some(v) if v.as_u64() == Some(1) => TransactionVersion::V1,
        _ => return Err(err("unsupported version")),
    };
    let slot = integer(&value["slot"])?;
    if slot != expected_slot {
        return Err(TransactionError(
            "slot mismatch",
            TransactionErrorKind::SlotMismatch,
        ));
    }
    let block_time = match value.get("blockTime") {
        Some(Value::Null) => None,
        Some(v) => Some(v.as_i64().ok_or(err("invalid block time"))?),
        None => return Err(err("missing block time")),
    };
    let transaction = closed_object(
        &value["transaction"],
        &["signatures", "message"],
        "unknown transaction schema",
    )?;
    let signatures = array(
        transaction
            .get("signatures")
            .ok_or(err("missing signatures"))?,
    )?;
    let sigs = signatures
        .iter()
        .map(fixed::<64>)
        .collect::<Result<Vec<_>, _>>()?;
    if sigs.first() != Some(expected_signature) {
        return Err(TransactionError(
            "signature mismatch",
            TransactionErrorKind::SignatureMismatch,
        ));
    }
    let message = transaction.get("message").ok_or(err("missing message"))?;
    closed_object(
        message,
        &[
            "header",
            "accountKeys",
            "recentBlockhash",
            "instructions",
            "addressTableLookups",
            "transactionConfig",
        ],
        "unknown message schema",
    )?;
    let static_keys = array(&message["accountKeys"])?;
    let mut keys = static_keys
        .iter()
        .map(fixed::<32>)
        .collect::<Result<Vec<_>, _>>()?;
    if keys.is_empty() || keys.len() > 64 {
        return Err(err("static account bound"));
    }
    let header = &message["header"];
    closed_object(
        header,
        &[
            "numRequiredSignatures",
            "numReadonlySignedAccounts",
            "numReadonlyUnsignedAccounts",
        ],
        "unknown header schema",
    )?;
    let required = usize::try_from(integer(&header["numRequiredSignatures"])?)
        .map_err(|_| err("header overflow"))?;
    let readonly_signed = usize::try_from(integer(&header["numReadonlySignedAccounts"])?)
        .map_err(|_| err("header overflow"))?;
    let readonly_unsigned = usize::try_from(integer(&header["numReadonlyUnsignedAccounts"])?)
        .map_err(|_| err("header overflow"))?;
    if required == 0
        || required != sigs.len()
        || required > keys.len()
        || readonly_signed >= required
        || readonly_unsigned > keys.len() - required
    {
        return Err(err("invalid header/signature counts"));
    }
    let recent_blockhash = fixed::<32>(&message["recentBlockhash"])?;
    // Known optional RPC metadata does not alter canonical instructions. The
    // non-null error payload remains opaque; only its presence/status is used.
    let meta = closed_object(
        &value["meta"],
        &[
            "err",
            "fee",
            "preBalances",
            "postBalances",
            "preTokenBalances",
            "postTokenBalances",
            "logMessages",
            "rewards",
            "returnData",
            "computeUnitsConsumed",
            "costUnits",
            "status",
            "innerInstructions",
            "loadedAddresses",
        ],
        "unknown metadata schema",
    )?;
    let success = meta
        .get("err")
        .ok_or(err("missing error status"))?
        .is_null();
    let static_account_count = keys.len();
    let mut loaded_writable = 0;
    match version {
        TransactionVersion::V1 => {
            if message.get("addressTableLookups").is_some() {
                return Err(err("v1 forbids lookup tables"));
            }
            let config = message["transactionConfig"]
                .as_object()
                .ok_or(err("missing v1 config"))?;
            if config.len() != 4 {
                return Err(err("unknown v1 config schema"));
            }
            for field in [
                "computeUnitLimit",
                "heapSize",
                "loadedAccountsDataSizeLimit",
                "priorityFee",
            ] {
                let v = config.get(field).ok_or(err("missing config field"))?;
                if !v.is_null() {
                    let n = integer(v)?;
                    if field != "priorityFee" && n > u32::MAX as u64 {
                        return Err(err("config overflow"));
                    }
                }
            }
        }
        TransactionVersion::V0 => {
            if message.get("transactionConfig").is_some() {
                return Err(err("config on pre-v1"));
            }
            let lookups = array(&message["addressTableLookups"])?;
            let mut writable = 0;
            let mut readonly = 0;
            for lookup in lookups {
                closed_object(
                    lookup,
                    &["accountKey", "writableIndexes", "readonlyIndexes"],
                    "unknown lookup schema",
                )?;
                fixed::<32>(&lookup["accountKey"])?;
                for (field, count) in [
                    ("writableIndexes", &mut writable),
                    ("readonlyIndexes", &mut readonly),
                ] {
                    let indexes = array(&lookup[field])?;
                    *count += indexes.len();
                    let mut seen = std::collections::HashSet::new();
                    for n in indexes {
                        let n = integer(n)?;
                        if n > 255 || !seen.insert(n) {
                            return Err(err("invalid lookup index"));
                        }
                    }
                }
            }
            let loaded = closed_object(
                meta.get("loadedAddresses")
                    .ok_or(err("missing loaded addresses"))?,
                &["writable", "readonly"],
                "unknown loaded addresses schema",
            )?;
            for (field, count) in [("writable", writable), ("readonly", readonly)] {
                let addresses = array(
                    loaded
                        .get(field)
                        .ok_or(err("missing loaded address class"))?,
                )?;
                if addresses.len() != count {
                    return Err(err("lookup loaded count mismatch"));
                }
                for address in addresses {
                    keys.push(fixed::<32>(address)?);
                }
            }
            loaded_writable = writable;
        }
        TransactionVersion::Legacy => {
            if message.get("transactionConfig").is_some() {
                return Err(err("config on pre-v1"));
            }
            if let Some(lookups) = message.get("addressTableLookups") {
                if !array(lookups)?.is_empty() {
                    return Err(err("legacy lookup tables"));
                }
            }
        }
    }
    if version != TransactionVersion::V0 {
        if let Some(loaded) = meta.get("loadedAddresses") {
            closed_object(
                loaded,
                &["writable", "readonly"],
                "unknown loaded addresses schema",
            )?;
            for field in ["writable", "readonly"] {
                if !array(&loaded[field])?.is_empty() {
                    return Err(err("loaded addresses on static version"));
                }
            }
        }
    }
    if keys.len() > 256 {
        return Err(err("runtime account bound"));
    }
    let mut unique = std::collections::HashSet::new();
    if keys.iter().any(|k| !unique.insert(*k)) {
        return Err(err("duplicate account key"));
    }
    let account_keys = keys
        .iter()
        .enumerate()
        .map(|(i, pubkey)| ResolvedAccount {
            pubkey: *pubkey,
            is_signer: i < required,
            is_writable: if i < required {
                i < required - readonly_signed
            } else if i < static_account_count {
                i < static_account_count - readonly_unsigned
            } else {
                i < static_account_count + loaded_writable
            },
        })
        .collect();
    let outers = array(&message["instructions"])?;
    if outers.len() > 256 {
        return Err(err("outer instruction bound"));
    }
    let parsed_outers = outers
        .iter()
        .map(|i| {
            let parsed = instruction(i, &keys)?;
            // Native messages cannot invoke their payer or a lookup-loaded
            // program as an outer instruction (solana-message 3.1.0 sanitizer).
            if parsed.0 == 0 || usize::from(parsed.0) >= static_account_count {
                return Err(err("invalid outer program index"));
            }
            match i.get("stackHeight") {
                None | Some(Value::Null) => (),
                Some(height) if height.as_u64() == Some(1) => (),
                _ => return Err(err("invalid outer stack height")),
            }
            Ok(parsed)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let groups = meta
        .get("innerInstructions")
        .and_then(Value::as_array)
        .ok_or(err("unresolved inner instructions"))?;
    let authority = anchor_lang::prelude::Pubkey::find_program_address(
        &[b"__event_authority"],
        &anchor_lang::prelude::Pubkey::new_from_array(*program),
    )
    .0
    .to_bytes();
    let mut groups_by_outer = vec![None; outers.len()];
    let mut seen = std::collections::HashSet::new();
    for group in groups {
        closed_object(
            group,
            &["index", "instructions"],
            "unknown inner instruction group schema",
        )?;
        let outer = integer(&group["index"])?;
        if outer >= outers.len() as u64 || !seen.insert(outer) {
            return Err(err("invalid or duplicate outer group"));
        }
        let inners = array(&group["instructions"])?;
        if inners.len() > u16::MAX as usize + 1 {
            return Err(err("inner instruction bound"));
        }
        groups_by_outer[outer as usize] = Some(inners);
    }
    let mut events = Vec::new();
    let mut instructions = Vec::new();
    for (outer, (invoked, accounts, data)) in parsed_outers.into_iter().enumerate() {
        let outer_position = InstructionPosition {
            outer_index: outer as u16,
            inner_ordinal: None,
        };
        instructions.push(CanonicalInstruction {
            outer_index: outer as u16,
            inner_ordinal: None,
            program_index: invoked,
            account_indices: accounts,
            data,
            stack_height: 1,
            ancestors: Vec::new(),
        });
        let mut stack = vec![(outer_position, invoked)];
        let Some(inners) = groups_by_outer[outer] else {
            continue;
        };
        for (ordinal, inner) in inners.iter().enumerate() {
            let (invoked, accounts, data) = instruction(inner, &keys)?;
            let height = integer(&inner["stackHeight"])?;
            // This observation bound covers native depths 5 and SIMD-0268's 9
            // without asserting the named cluster has enabled that feature.
            // Deeper or structurally unknown observations remain unresolved.
            if !(2..=9).contains(&height) || height > stack.len() as u64 + 1 {
                return Err(err("unresolved CPI ancestry"));
            }
            stack.truncate(height as usize - 1);
            let parent = stack.last().ok_or(err("missing CPI parent"))?.1;
            if keys[usize::from(invoked)] == *program
                && keys[usize::from(parent)] == *program
                && data.starts_with(anchor_lang::event::EVENT_IX_TAG_LE)
            {
                if accounts.first().map(|i| keys[usize::from(*i)]) != Some(authority) {
                    return Err(err("event authority mismatch"));
                }
                if success {
                    events.push(EventCpi {
                        outer_index: outer as u16,
                        inner_ordinal: ordinal as u16,
                        data: data.clone(),
                    });
                }
            }
            let position = InstructionPosition {
                outer_index: outer as u16,
                inner_ordinal: Some(ordinal as u16),
            };
            instructions.push(CanonicalInstruction {
                outer_index: outer as u16,
                inner_ordinal: Some(ordinal as u16),
                program_index: invoked,
                account_indices: accounts,
                data,
                stack_height: height as u16,
                ancestors: stack.iter().map(|(position, _)| *position).collect(),
            });
            stack.push((position, invoked));
        }
    }
    Ok(TransactionReceipt {
        version,
        slot,
        block_time,
        recent_blockhash,
        success,
        events,
        static_account_count,
        account_keys,
        instructions,
    })
}
/// Structural binding only; never origin, finality, history or applied-effect proof.
pub(crate) fn decode_packet_bound_legacy_receipt(
    value: &Value,
    expected_slot: u64,
    program: &[u8; 32],
    checked: &market_client::transaction::CheckedLegacyTransaction,
) -> Result<TransactionReceipt, TransactionError> {
    let mut expected_signature = [0; 64];
    expected_signature.copy_from_slice(checked.signature().as_ref());
    let receipt = decode_transaction(value, &expected_signature, expected_slot, program)?;
    if receipt.version != TransactionVersion::Legacy
        || receipt.static_account_count != receipt.account_keys.len()
    {
        return Err(err("unsupported packet receipt"));
    }

    let transaction = checked.transaction();
    let message = &transaction.message;
    // These fields were validated by decode_transaction, but the public DTO
    // deliberately does not retain the original header or signature vector.
    let header = &value["transaction"]["message"]["header"];
    if integer(&header["numRequiredSignatures"])?
        != u64::from(message.header.num_required_signatures)
        || integer(&header["numReadonlySignedAccounts"])?
            != u64::from(message.header.num_readonly_signed_accounts)
        || integer(&header["numReadonlyUnsignedAccounts"])?
            != u64::from(message.header.num_readonly_unsigned_accounts)
        || receipt.account_keys.len() != message.account_keys.len()
        || receipt.recent_blockhash != message.recent_blockhash.to_bytes()
    {
        return Err(err("packet message mismatch"));
    }
    let required = usize::from(message.header.num_required_signatures);
    let readonly_signed = usize::from(message.header.num_readonly_signed_accounts);
    let readonly_unsigned = usize::from(message.header.num_readonly_unsigned_accounts);
    for (index, (actual, expected)) in receipt
        .account_keys
        .iter()
        .zip(&message.account_keys)
        .enumerate()
    {
        // Compare requested header privileges, not runtime bank-demoted locks.
        let is_signer = index < required;
        let is_writable = if is_signer {
            index < required - readonly_signed
        } else {
            index < message.account_keys.len() - readonly_unsigned
        };
        if actual.pubkey != expected.to_bytes()
            || actual.is_signer != is_signer
            || actual.is_writable != is_writable
        {
            return Err(err("packet message mismatch"));
        }
    }

    // Inner CPI observations cannot stand in for any signed outer instruction.
    let mut outers = receipt
        .instructions
        .iter()
        .filter(|instruction| instruction.inner_ordinal.is_none());
    for (outer_index, expected) in message.instructions.iter().enumerate() {
        let actual = outers.next().ok_or(err("packet message mismatch"))?;
        if usize::from(actual.outer_index) != outer_index
            || actual.program_index != expected.program_id_index
            || actual.account_indices != expected.accounts
            || actual.data != expected.data
        {
            return Err(err("packet message mismatch"));
        }
    }
    if outers.next().is_some() {
        return Err(err("packet message mismatch"));
    }

    let signatures = array(&value["transaction"]["signatures"])?;
    if signatures.len() != transaction.signatures.len() {
        return Err(err("packet signature mismatch"));
    }
    for (actual, expected) in signatures.iter().zip(&transaction.signatures) {
        if fixed::<64>(actual)?.as_slice() != expected.as_ref() {
            return Err(err("packet signature mismatch"));
        }
    }
    // The original decoder owns err/status and attempted-instruction semantics.
    // A matching caller-supplied JSON value is not a native observation issuer.
    Ok(receipt)
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn b(bytes: &[u8]) -> String {
        bs58::encode(bytes).into_string()
    }
    fn fixture(version: Value) -> Value {
        let program = [2; 32];
        let authority = anchor_lang::prelude::Pubkey::find_program_address(
            &[b"__event_authority"],
            &anchor_lang::prelude::Pubkey::new_from_array(program),
        )
        .0
        .to_bytes();
        let mut frame = anchor_lang::event::EVENT_IX_TAG_LE.to_vec();
        frame.extend([7; 8]);
        let mut v = json!({"version":version,"slot":42,"blockTime":null,"transaction":{"signatures":[b(&[1;64])],"message":{"header":{"numRequiredSignatures":1,"numReadonlySignedAccounts":0,"numReadonlyUnsignedAccounts":2},"accountKeys":[b(&[3;32]),b(&program),b(&authority)],"recentBlockhash":b(&[4;32]),"instructions":[{"programIdIndex":1,"accounts":[2],"data":""}]}},"meta":{"err":null,"innerInstructions":[{"index":0,"instructions":[{"programIdIndex":1,"accounts":[2],"data":b(&frame),"stackHeight":2}]}],"logMessages":["Log truncated"]}});
        if v["version"] == 0 {
            v["transaction"]["message"]["addressTableLookups"] = json!([]);
            v["meta"]["loadedAddresses"] = json!({"writable":[],"readonly":[]});
        }
        if v["version"] == 1 {
            v["transaction"]["message"]["transactionConfig"] = json!({"computeUnitLimit":null,"heapSize":null,"loadedAccountsDataSizeLimit":null,"priorityFee":18446744073709551615u64});
        }
        v
    }
    fn decode(v: &Value) -> Result<TransactionReceipt, TransactionError> {
        decode_transaction(v, &[1; 64], 42, &[2; 32])
    }
    #[test]
    fn legacy_v0_v1_differentiated() {
        for (v, expected) in [
            (json!("legacy"), TransactionVersion::Legacy),
            (json!(0), TransactionVersion::V0),
            (json!(1), TransactionVersion::V1),
        ] {
            let r = decode(&fixture(v)).unwrap();
            assert_eq!(r.version, expected);
            assert_eq!(r.events.len(), 1);
        }
    }
    #[test]
    fn failed_tx_valid_cpi_ignored() {
        let mut v = fixture(json!("legacy"));
        v["meta"]["err"] = json!({"InstructionError":[0,"Custom"]});
        let r = decode(&v).unwrap();
        assert!(!r.success);
        assert!(r.events.is_empty());
        v["meta"]
            .as_object_mut()
            .unwrap()
            .remove("innerInstructions");
        assert!(decode(&v).is_err());
    }
    #[test]
    fn malformed_metadata_refused() {
        let base = fixture(json!("legacy"));
        for path in [
            vec!["meta"],
            vec!["transaction"],
            vec!["meta", "err"],
            vec!["meta", "innerInstructions"],
        ] {
            let mut v = base.clone();
            let mut at = &mut v;
            for key in &path[..path.len() - 1] {
                at = &mut at[*key];
            }
            at.as_object_mut().unwrap().remove(path[path.len() - 1]);
            assert!(decode(&v).is_err());
        }
    }
    #[test]
    fn version_and_identity_refused() {
        for version in [json!(null), json!(2), json!(0.0), json!("0")] {
            assert!(decode(&fixture(version)).is_err());
        }
        let mut v = fixture(json!("legacy"));
        v["slot"] = json!(43);
        assert!(decode(&v).is_err());
        v["slot"] = json!(42);
        v["transaction"]["signatures"][0] = json!(b(&[8; 64]));
        assert!(decode(&v).is_err());
    }
    #[test]
    fn nested_multiple_and_foreign() {
        let mut v = fixture(json!("legacy"));
        let event = v["meta"]["innerInstructions"][0]["instructions"][0].clone();
        let parent = json!({"programIdIndex":1,"accounts":[],"data":"","stackHeight":2});
        // The fee payer cannot be invoked as an outer program in a native message.
        v["transaction"]["message"]["accountKeys"]
            .as_array_mut()
            .unwrap()
            .push(json!(b(&[9; 32])));
        v["transaction"]["message"]["header"]["numReadonlyUnsignedAccounts"] = json!(3);
        v["transaction"]["message"]["instructions"][0]["programIdIndex"] = json!(3);
        let mut nested = event.clone();
        nested["stackHeight"] = json!(3);
        v["meta"]["innerInstructions"][0]["instructions"] = json!([parent, nested.clone(), nested]);
        let r = decode(&v).unwrap();
        assert_eq!(
            r.events.iter().map(|e| e.inner_ordinal).collect::<Vec<_>>(),
            vec![1, 2]
        );
        v["meta"]["innerInstructions"][0]["instructions"] = json!([event]);
        assert!(decode(&v).unwrap().events.is_empty());
    }
    #[test]
    fn invalid_indices_and_ancestry() {
        for field in ["programIdIndex", "stackHeight"] {
            let mut v = fixture(json!("legacy"));
            v["meta"]["innerInstructions"][0]["instructions"][0][field] = json!(99);
            assert!(decode(&v).is_err());
        }
        let mut v = fixture(json!("legacy"));
        v["meta"]["innerInstructions"][0]["instructions"][0]["accounts"] = json!([99]);
        assert!(decode(&v).is_err());
    }
    #[test]
    fn native_outer_payer_program_refused() {
        let mut v = fixture(json!("legacy"));
        v["transaction"]["message"]["instructions"][0]["programIdIndex"] = json!(0);
        assert!(decode(&v).is_err());
    }
    #[test]
    fn native_outer_alt_program_refused() {
        let mut v = fixture(json!(0));
        v["transaction"]["message"]["addressTableLookups"] =
            json!([{"accountKey":b(&[5;32]),"writableIndexes":[],"readonlyIndexes":[0]}]);
        v["meta"]["loadedAddresses"] = json!({"writable":[],"readonly":[b(&[6;32])]});
        v["transaction"]["message"]["instructions"][0]["programIdIndex"] = json!(3);
        assert!(decode(&v).is_err());
    }
    #[test]
    fn v1_config_and_alt_refused() {
        let mut v = fixture(json!(1));
        v["transaction"]["message"]["addressTableLookups"] = json!([]);
        assert!(decode(&v).is_err());
        let mut v = fixture(json!(1));
        v["transaction"]["message"]["transactionConfig"]
            .as_object_mut()
            .unwrap()
            .remove("heapSize");
        assert!(decode(&v).is_err());
    }
    #[test]
    fn empty_inner_proves_no_events() {
        let mut v = fixture(json!("legacy"));
        v["meta"]["innerInstructions"] = json!([]);
        assert!(decode(&v).unwrap().events.is_empty());
    }
    #[test]
    fn synthetic_fixture_files() {
        for source in [
            include_str!("../../tests/fixtures/indexer_rpc/legacy.json"),
            include_str!("../../tests/fixtures/indexer_rpc/v0.json"),
            include_str!("../../tests/fixtures/indexer_rpc/v1.json"),
        ] {
            let mut v: Value = serde_json::from_str(source).unwrap();
            assert!(v["transaction"]["signatures"][0] == "synthetic:signature:ones64");
            assert_eq!(decode(&v), Err(err("invalid base58")));
            // Only these synthetic files are hydrated; the runtime decoder stays strict.
            v["transaction"]["signatures"][0] = json!(b(&[1; 64]));
            let receipt = decode(&v).unwrap();
            assert_eq!(receipt.slot, 42);
            assert!(receipt.success);
            assert!(receipt.events.is_empty());
            assert_eq!(
                receipt.version,
                match v["version"].as_u64() {
                    Some(0) => TransactionVersion::V0,
                    Some(1) => TransactionVersion::V1,
                    _ => TransactionVersion::Legacy,
                }
            );
            assert_eq!(
                decode_transaction(&v, &[8; 64], 42, &[2; 32]),
                Err(TransactionError(
                    "signature mismatch",
                    TransactionErrorKind::SignatureMismatch
                ))
            );
            assert_eq!(
                decode_transaction(&v, &[1; 64], 43, &[2; 32]),
                Err(TransactionError(
                    "slot mismatch",
                    TransactionErrorKind::SlotMismatch
                ))
            );
        }
    }
    #[test]
    fn loaded_indexes_runtime_order() {
        let mut v = fixture(json!(0));
        let authority = v["transaction"]["message"]["accountKeys"]
            .as_array_mut()
            .unwrap()
            .pop()
            .unwrap();
        v["transaction"]["message"]["header"]["numReadonlyUnsignedAccounts"] = json!(1);
        v["transaction"]["message"]["addressTableLookups"] =
            json!([{"accountKey":b(&[5;32]),"writableIndexes":[0],"readonlyIndexes":[1]}]);
        v["meta"]["loadedAddresses"] = json!({"writable":[b(&[6;32])],"readonly":[authority]});
        v["transaction"]["message"]["instructions"][0]["accounts"] = json!([3]);
        v["meta"]["innerInstructions"][0]["instructions"][0]["accounts"] = json!([3]);
        assert_eq!(decode(&v).unwrap().events.len(), 1);
        v["meta"]["loadedAddresses"]["readonly"] = json!([]);
        assert!(decode(&v).is_err());
    }
    #[test]
    fn bounds_duplicates_authority_and_groups() {
        let base = fixture(json!(1));
        let mut v = base.clone();
        v["transaction"]["message"]["accountKeys"][2] =
            v["transaction"]["message"]["accountKeys"][1].clone();
        assert!(decode(&v).is_err());
        let mut v = base.clone();
        v["transaction"]["message"]["accountKeys"] =
            json!((0..65).map(|i| b(&[i; 32])).collect::<Vec<_>>());
        assert!(decode(&v).is_err());
        let mut v = base.clone();
        v["transaction"]["message"]["transactionConfig"]["computeUnitLimit"] = json!(4294967296u64);
        assert!(decode(&v).is_err());
        let mut v = base.clone();
        v["meta"]["innerInstructions"][0]["instructions"][0]["accounts"] = json!([0]);
        assert!(decode(&v).is_err());
        let mut v = base.clone();
        v["meta"]["innerInstructions"]
            .as_array_mut()
            .unwrap()
            .push(base["meta"]["innerInstructions"][0].clone());
        assert!(decode(&v).is_err());
        let mut v = base.clone();
        v["transaction"]["message"]["instructions"]
            .as_array_mut()
            .unwrap()
            .push(base["transaction"]["message"]["instructions"][0].clone());
        let mut group = base["meta"]["innerInstructions"][0].clone();
        group["index"] = json!(1);
        v["meta"]["innerInstructions"]
            .as_array_mut()
            .unwrap()
            .push(group);
        assert_eq!(
            decode(&v)
                .unwrap()
                .events
                .iter()
                .map(|e| e.outer_index)
                .collect::<Vec<_>>(),
            vec![0, 1]
        );
    }
    #[test]
    fn null_metadata_and_precision_refused() {
        let base = fixture(json!("legacy"));
        for field in ["meta", "transaction"] {
            let mut v = base.clone();
            v[field] = Value::Null;
            assert!(decode(&v).is_err());
        }
        let mut v = base.clone();
        v["meta"]["innerInstructions"] = Value::Null;
        assert!(decode(&v).is_err());
        let mut v = base.clone();
        v["transaction"]["message"]["header"]["numRequiredSignatures"] = json!(2);
        assert!(decode(&v).is_err());
        let mut v = base.clone();
        v["blockTime"] = json!(1.5);
        assert!(decode(&v).is_err());
        let mut v = base.clone();
        v["slot"] = json!(42.0);
        assert!(decode(&v).is_err());
        let mut v = base.clone();
        v["transaction"]["message"]["recentBlockhash"] = json!(b(&[0; 31]));
        assert!(decode(&v).is_err());
        let mut v = base.clone();
        v["meta"]["innerInstructions"][0]["instructions"][0]
            .as_object_mut()
            .unwrap()
            .remove("stackHeight");
        assert!(decode(&v).is_err());
    }

    mod packet_bound {
        use super::*;
        use market_client::transaction::{restore_legacy_transaction, CheckedLegacyTransaction};
        use solana_hash::Hash;
        use solana_keypair::Keypair;
        use solana_message::{
            compiled_instruction::CompiledInstruction, Address, Message, MessageHeader,
        };
        use solana_signer::Signer;
        use solana_transaction::Transaction;

        const SLOT: u64 = 42;
        const PROGRAM: [u8; 32] = [7; 32];

        fn message() -> Message {
            let payer = Keypair::new_from_array([21; 32]);
            let authority = Keypair::new_from_array([22; 32]);
            Message {
                header: MessageHeader {
                    num_required_signatures: 2,
                    num_readonly_signed_accounts: 0,
                    num_readonly_unsigned_accounts: 1,
                },
                account_keys: vec![
                    payer.pubkey(),
                    authority.pubkey(),
                    Address::new_from_array([8; 32]),
                    Address::new_from_array(PROGRAM),
                ],
                recent_blockhash: Hash::new_from_array([9; 32]),
                instructions: vec![
                    CompiledInstruction {
                        program_id_index: 3,
                        accounts: vec![2, 1, 2],
                        data: vec![41, 42],
                    },
                    CompiledInstruction {
                        program_id_index: 3,
                        accounts: vec![1],
                        data: vec![43],
                    },
                ],
            }
        }

        fn signed(message: Message) -> CheckedLegacyTransaction {
            // Public deterministic synthetic seeds, RAM only; never a keyfile.
            let payer = Keypair::new_from_array([21; 32]);
            let authority = Keypair::new_from_array([22; 32]);
            let blockhash = message.recent_blockhash;
            let mut transaction = Transaction::new_unsigned(message);
            transaction
                .try_sign(&[&payer, &authority], blockhash)
                .unwrap();
            transaction.verify().unwrap();
            let packet = bincode::serialize(&transaction).unwrap();
            restore_legacy_transaction(&packet, &transaction.message).unwrap()
        }

        fn signature(checked: &CheckedLegacyTransaction) -> [u8; 64] {
            checked.signature().as_ref().try_into().unwrap()
        }

        fn raw(checked: &CheckedLegacyTransaction) -> Value {
            let transaction = checked.transaction();
            let message = &transaction.message;
            let instructions: Vec<Value> = message
                .instructions
                .iter()
                .map(|instruction| {
                    json!({
                        "programIdIndex": instruction.program_id_index,
                        "accounts": instruction.accounts,
                        "data": b(&instruction.data),
                        "stackHeight": null,
                    })
                })
                .collect();
            json!({
                "version": "legacy", "slot": SLOT, "blockTime": 123,
                "transaction": {
                    "signatures": transaction.signatures.iter().map(|signature| b(signature.as_ref())).collect::<Vec<_>>(),
                    "message": {
                        "header": {
                            "numRequiredSignatures": message.header.num_required_signatures,
                            "numReadonlySignedAccounts": message.header.num_readonly_signed_accounts,
                            "numReadonlyUnsignedAccounts": message.header.num_readonly_unsigned_accounts,
                        },
                        "accountKeys": message.account_keys.iter().map(|key| b(key.as_ref())).collect::<Vec<_>>(),
                        "recentBlockhash": b(message.recent_blockhash.as_ref()),
                        "instructions": instructions,
                    },
                },
                "meta": {"err": null, "innerInstructions": [], "loadedAddresses": {"writable": [], "readonly": []}},
            })
        }

        fn positive() -> (CheckedLegacyTransaction, Value) {
            let checked = signed(message());
            let value = raw(&checked);
            let decoded = decode_transaction(&value, &signature(&checked), SLOT, &PROGRAM).unwrap();
            assert!(decoded.success);
            assert_eq!(
                decode_packet_bound_legacy_receipt(&value, SLOT, &PROGRAM, &checked).unwrap(),
                decoded
            );
            (checked, value)
        }

        fn domain_refused(
            value: &Value,
            checked: &CheckedLegacyTransaction,
            expected: &'static str,
        ) {
            // Structural mutations retain the original first signature, so this
            // must reach the new join after the native decoder accepts them.
            assert!(decode_transaction(value, &signature(checked), SLOT, &PROGRAM).is_ok());
            assert_eq!(
                decode_packet_bound_legacy_receipt(value, SLOT, &PROGRAM, checked),
                Err(err(expected)),
                "PACKET_STRUCTURAL_BINDING_REQUIRED"
            );
        }

        #[test]
        fn roundtrip_and_canonical_restoration() {
            let (checked, value) = positive();
            let restored =
                restore_legacy_transaction(checked.packet_bytes(), &checked.transaction().message)
                    .unwrap();
            assert_eq!(checked.packet_bytes(), restored.packet_bytes());
            let receipt =
                decode_packet_bound_legacy_receipt(&value, SLOT, &PROGRAM, &restored).unwrap();
            assert_eq!(receipt.slot, SLOT);
            assert_eq!(receipt.block_time, Some(123));
            assert_eq!(receipt.instructions.len(), 2);
            assert_eq!(receipt.instructions[0].account_indices, vec![2, 1, 2]);
        }

        #[test]
        fn coherent_other_signed_packets_are_not_the_original() {
            let (original, _) = positive();
            let mut alternatives = Vec::new();
            let mut m = message();
            m.header.num_readonly_signed_accounts = 1;
            alternatives.push(m);
            let mut m = message();
            m.header.num_readonly_unsigned_accounts = 2;
            alternatives.push(m);
            let mut m = message();
            m.account_keys[2] = Address::new_from_array([10; 32]);
            alternatives.push(m);
            let mut m = message();
            m.recent_blockhash = Hash::new_from_array([10; 32]);
            alternatives.push(m);
            let mut m = message();
            m.instructions[0].data.push(99);
            alternatives.push(m);
            let mut m = message();
            m.instructions.swap(0, 1);
            alternatives.push(m);
            for m in alternatives {
                let other = signed(m);
                let value = raw(&other);
                assert_ne!(other.signature(), original.signature());
                assert!(
                    decode_transaction(&value, &signature(&other), SLOT, &PROGRAM)
                        .unwrap()
                        .success
                );
                assert!(decode_packet_bound_legacy_receipt(&value, SLOT, &PROGRAM, &other).is_ok());
                assert!(
                    decode_packet_bound_legacy_receipt(&value, SLOT, &PROGRAM, &original).is_err()
                );
            }
        }

        #[test]
        fn every_signature_including_nonfirst_is_bound() {
            let (checked, mut value) = positive();
            let mut other_message = message();
            other_message.recent_blockhash = Hash::new_from_array([11; 32]);
            let other = signed(other_message);
            value["transaction"]["signatures"][1] =
                json!(b(other.transaction().signatures[1].as_ref()));
            domain_refused(&value, &checked, "packet signature mismatch");
        }

        #[test]
        fn all_header_counts_and_requested_privileges_are_bound() {
            let (checked, base) = positive();
            for (field, count) in [
                ("numRequiredSignatures", 3),
                ("numReadonlySignedAccounts", 1),
                ("numReadonlyUnsignedAccounts", 2),
            ] {
                let mut value = base.clone();
                value["transaction"]["message"]["header"][field] = json!(count);
                if field == "numRequiredSignatures" {
                    let synthetic = Keypair::new_from_array([23; 32])
                        .sign_message(b"synthetic alternate signature");
                    value["transaction"]["signatures"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!(b(synthetic.as_ref())));
                }
                domain_refused(&value, &checked, "packet message mismatch");
            }
        }

        #[test]
        fn static_pubkeys_order_and_count_are_bound() {
            let (checked, base) = positive();
            let mut value = base.clone();
            value["transaction"]["message"]["accountKeys"][2] = json!(b(&[10; 32]));
            domain_refused(&value, &checked, "packet message mismatch");
            let mut value = base.clone();
            value["transaction"]["message"]["accountKeys"]
                .as_array_mut()
                .unwrap()
                .swap(1, 2);
            domain_refused(&value, &checked, "packet message mismatch");
            let mut value = base;
            value["transaction"]["message"]["accountKeys"]
                .as_array_mut()
                .unwrap()
                .push(json!(b(&[11; 32])));
            domain_refused(&value, &checked, "packet message mismatch");
        }

        #[test]
        fn original_recent_blockhash_is_bound() {
            let (checked, mut value) = positive();
            value["transaction"]["message"]["recentBlockhash"] = json!(b(&[11; 32]));
            domain_refused(&value, &checked, "packet message mismatch");
        }

        #[test]
        fn every_outer_field_order_and_cardinality_are_bound() {
            let (checked, base) = positive();
            let mut variants = Vec::new();
            let mut v = base.clone();
            v["transaction"]["message"]["instructions"][0]["programIdIndex"] = json!(2);
            variants.push(v);
            let mut v = base.clone();
            v["transaction"]["message"]["instructions"][0]["accounts"] = json!([1, 2]);
            variants.push(v);
            let mut v = base.clone();
            v["transaction"]["message"]["instructions"][0]["data"] = json!(b(&[99]));
            variants.push(v);
            let mut v = base.clone();
            v["transaction"]["message"]["instructions"]
                .as_array_mut()
                .unwrap()
                .swap(0, 1);
            variants.push(v);
            let mut v = base.clone();
            v["transaction"]["message"]["instructions"]
                .as_array_mut()
                .unwrap()
                .push(base["transaction"]["message"]["instructions"][0].clone());
            variants.push(v);
            let mut v = base;
            v["transaction"]["message"]["instructions"]
                .as_array_mut()
                .unwrap()
                .pop();
            variants.push(v);
            for value in variants {
                domain_refused(&value, &checked, "packet message mismatch");
            }
        }

        #[test]
        fn inner_cpi_cannot_replace_original_outer_instruction() {
            let (checked, mut value) = positive();
            let mut inner = value["transaction"]["message"]["instructions"][0].clone();
            inner["stackHeight"] = json!(2);
            value["meta"]["innerInstructions"] = json!([{"index": 0, "instructions": [inner]}]);
            assert_eq!(
                decode_packet_bound_legacy_receipt(&value, SLOT, &PROGRAM, &checked)
                    .unwrap()
                    .instructions
                    .len(),
                3
            );
            value["transaction"]["message"]["instructions"][0]["data"] = json!(b(&[99]));
            domain_refused(&value, &checked, "packet message mismatch");
        }

        #[test]
        fn failed_receipt_is_still_failed_with_attempted_instructions() {
            let (checked, mut value) = positive();
            value["meta"]["err"] = json!({"InstructionError": [0, {"Custom": 42}]});
            let decoded = decode_transaction(&value, &signature(&checked), SLOT, &PROGRAM).unwrap();
            let bound =
                decode_packet_bound_legacy_receipt(&value, SLOT, &PROGRAM, &checked).unwrap();
            assert_eq!(bound, decoded);
            assert!(!bound.success);
            assert!(bound.events.is_empty());
            assert_eq!(bound.instructions.len(), 2);
        }

        #[test]
        fn versioned_loaded_and_invalid_native_receipts_are_conservative() {
            let (checked, base) = positive();
            let mut v0 = base.clone();
            v0["version"] = json!(0);
            v0["transaction"]["message"]["addressTableLookups"] = json!([]);
            domain_refused(&v0, &checked, "unsupported packet receipt");
            let mut v1 = base.clone();
            v1["version"] = json!(1);
            v1["transaction"]["message"]["transactionConfig"] = json!({"computeUnitLimit": null, "heapSize": null, "loadedAccountsDataSizeLimit": null, "priorityFee": null});
            domain_refused(&v1, &checked, "unsupported packet receipt");
            let mut invalid = Vec::new();
            let mut v = base.clone();
            v["meta"]["loadedAddresses"]["writable"] = json!([b(&[12; 32])]);
            invalid.push(v);
            let mut v = base.clone();
            v["slot"] = json!(43);
            invalid.push(v);
            let mut v = base.clone();
            v["transaction"]["signatures"][0] = json!("invalid!");
            invalid.push(v);
            let mut v = base;
            v["meta"]["innerInstructions"] = Value::Null;
            invalid.push(v);
            for value in invalid {
                let original_error =
                    decode_transaction(&value, &signature(&checked), SLOT, &PROGRAM).unwrap_err();
                assert_eq!(
                    decode_packet_bound_legacy_receipt(&value, SLOT, &PROGRAM, &checked),
                    Err(original_error)
                );
            }
        }
    }
}

/// Optional metadata is derived separately so canonical receipt equality is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureReason {
    UnknownTransactionError,
    InstructionFailure,
    CustomProgramError,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ExecutionFailure {
    pub reason: FailureReason,
    pub instruction_index: Option<u8>,
    pub custom_code: Option<u32>,
}
impl ExecutionFailure {
    pub const UNKNOWN: Self = Self {
        reason: FailureReason::UnknownTransactionError,
        instruction_index: None,
        custom_code: None,
    };
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeeUnknownReason {
    Missing,
    Null,
    InvalidRepresentation,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkFee {
    Known(u64),
    Unknown(FeeUnknownReason),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecutionMetadata {
    pub payer: [u8; 32],
    pub network_fee: NetworkFee,
    pub failure: Option<ExecutionFailure>,
}
/// Called only with the structurally verified transaction; never weakens admission.
pub fn execution_metadata(raw: &Value, parsed: &TransactionReceipt) -> ExecutionMetadata {
    let network_fee = match raw["meta"].get("fee") {
        None => NetworkFee::Unknown(FeeUnknownReason::Missing),
        Some(Value::Null) => NetworkFee::Unknown(FeeUnknownReason::Null),
        Some(value) => value
            .as_u64()
            .map(NetworkFee::Known)
            .unwrap_or(NetworkFee::Unknown(FeeUnknownReason::InvalidRepresentation)),
    };
    let failure = if parsed.success {
        None
    } else {
        Some(closed_execution_failure(&raw["meta"]["err"], parsed))
    };
    ExecutionMetadata {
        payer: parsed.account_keys[0].pubkey,
        network_fee,
        failure,
    }
}
fn closed_execution_failure(raw: &Value, parsed: &TransactionReceipt) -> ExecutionFailure {
    let unknown = ExecutionFailure::UNKNOWN;
    let Some(object) = raw.as_object().filter(|o| o.len() == 1) else {
        return unknown;
    };
    let Some(items) = object
        .get("InstructionError")
        .and_then(Value::as_array)
        .filter(|a| a.len() == 2)
    else {
        return unknown;
    };
    let Some(index) = items[0].as_u64().and_then(|n| u8::try_from(n).ok()) else {
        return unknown;
    };
    let outer_count = parsed
        .instructions
        .iter()
        .filter(|i| i.inner_ordinal.is_none())
        .count();
    if usize::from(index) >= outer_count {
        return unknown;
    }
    let (reason, custom_code) = if let Some(custom) = items[1].as_object().filter(|o| o.len() == 1)
    {
        let Some(code) = custom
            .get("Custom")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
        else {
            return unknown;
        };
        (FailureReason::CustomProgramError, Some(code))
    } else if items[1].as_str().is_some_and(|s| {
        matches!(
            s,
            "GenericError"
                | "InvalidArgument"
                | "InvalidInstructionData"
                | "InvalidAccountData"
                | "AccountDataTooSmall"
                | "InsufficientFunds"
                | "IncorrectProgramId"
                | "MissingRequiredSignature"
                | "AccountAlreadyInitialized"
                | "UninitializedAccount"
                | "NotEnoughAccountKeys"
                | "ComputationalBudgetExceeded"
                | "ProgramFailedToComplete"
                | "ProgramFailedToCompile"
                | "PrivilegeEscalation"
                | "ReadonlyDataModified"
                | "ReadonlyLamportChange"
                | "InvalidSeeds"
                | "InvalidRealloc"
                | "ArithmeticOverflow"
                | "UnsupportedProgramId"
                | "MaxAccountsExceeded"
        )
    }) {
        (FailureReason::InstructionFailure, None)
    } else {
        return unknown;
    };
    ExecutionFailure {
        reason,
        instruction_index: Some(index),
        custom_code,
    }
}
