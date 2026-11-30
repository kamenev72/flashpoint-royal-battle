//! One bounded RPC parser for explicit loopback or fixed HTTPS devnet transport.
//!
//! Submission returns a receipt, not proof of execution. The caller owns packet
//! custody, source eligibility, finalized account identities and monotonic state.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{json, Map, Number, Value};
use std::collections::BTreeSet;
use std::fmt;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

pub type HashBytes = [u8; 32];
pub type PubkeyBytes = [u8; 32];
pub type SignatureBytes = [u8; 64];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RpcError {
    InvalidEndpoint,
    InvalidLimits,
    InvalidInput,
    Timeout,
    Io,
    HttpStatus(u16),
    HttpFraming,
    LimitExceeded,
    InvalidJson,
    InvalidResponse,
    StaleContext,
    Remote(i64),
}

impl fmt::Display for RpcError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Variants contain only local categories and numeric codes.
        write!(formatter, "RPC: {self:?}")
    }
}
impl std::error::Error for RpcError {}

#[derive(Clone, Copy, Debug)]
pub struct RpcLimits {
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
    pub write_timeout: Duration,
    pub exchange_timeout: Duration,
    pub max_header_bytes: usize,
    pub max_body_bytes: usize,
    pub max_chunks: usize,
    pub max_account_data_bytes: usize,
}

impl Default for RpcLimits {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(1),
            read_timeout: Duration::from_secs(1),
            write_timeout: Duration::from_secs(1),
            exchange_timeout: Duration::from_secs(3),
            max_header_bytes: 8192,
            max_body_bytes: 1_048_576,
            max_chunks: 1024,
            max_account_data_bytes: 65_536,
        }
    }
}

impl RpcLimits {
    fn validate(self) -> Result<Self, RpcError> {
        for duration in [
            self.connect_timeout,
            self.read_timeout,
            self.write_timeout,
            self.exchange_timeout,
        ] {
            if duration.is_zero() || duration > Duration::from_secs(60) {
                return Err(RpcError::InvalidLimits);
            }
        }
        if !(1..=65_536).contains(&self.max_header_bytes)
            || !(1..=8_388_608).contains(&self.max_body_bytes)
            || !(1..=4096).contains(&self.max_chunks)
            || !(1..=1_048_576).contains(&self.max_account_data_bytes)
            || self.max_account_data_bytes > self.max_body_bytes
        {
            return Err(RpcError::InvalidLimits);
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LatestBlockhash {
    pub context_slot: u64,
    pub blockhash: HashBytes,
    pub last_valid_block_height: u64,
}

/// Exact lifetime exchange issued only by the sole concrete RPC decoder.
/// Retention is not an independently authenticated Bank observation.
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalLatestBlockhash;
/// fn clone_original(x: NativeOriginalLatestBlockhash) { let _ = x.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalLatestBlockhash;
/// fn serialize(x: NativeOriginalLatestBlockhash) { let _ = serde_json::to_vec(&x); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::{NativeOriginalLatestBlockhash, LatestBlockhash};
/// fn dereference(x: NativeOriginalLatestBlockhash) { let _: &LatestBlockhash = &x; }
/// ```
pub struct NativeOriginalLatestBlockhash {
    endpoint:String, transport:RpcTransport, min_context_slot:u64,
    request_body:Vec<u8>, response_body:Vec<u8>, latest:LatestBlockhash,
}
impl NativeOriginalLatestBlockhash {
    pub fn endpoint(&self)->&str {&self.endpoint}
    pub fn transport(&self)->RpcTransport {self.transport}
    pub fn min_context_slot(&self)->u64 {self.min_context_slot}
    pub fn request_body(&self)->&[u8] {&self.request_body}
    pub fn response_body(&self)->&[u8] {&self.response_body}
    pub fn latest(&self)->&LatestBlockhash {&self.latest}
}
/// getBlockHeight has no response context slot. This capability preserves only
/// the actual request floor and the concrete decoded HEIGHT, never a made-up SLOT.
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalBlockHeight;
/// fn forge() { let _ = NativeOriginalBlockHeight { height: 1 }; }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalBlockHeight;
/// fn clone_original(x: NativeOriginalBlockHeight) { let _ = x.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalBlockHeight;
/// fn serialize(x: NativeOriginalBlockHeight) { let _ = serde_json::to_vec(&x); }
/// ```
pub struct NativeOriginalBlockHeight {
    endpoint:String, transport:RpcTransport, min_context_slot:u64,
    request_body:Vec<u8>, response_body:Vec<u8>, height:u64,
}
impl NativeOriginalBlockHeight {
    pub fn endpoint(&self)->&str {&self.endpoint}
    pub fn transport(&self)->RpcTransport {self.transport}
    pub fn min_context_slot(&self)->u64 {self.min_context_slot}
    pub fn request_body(&self)->&[u8] {&self.request_body}
    pub fn response_body(&self)->&[u8] {&self.response_body}
    pub fn height(&self)->u64 {self.height}
}

fn decode_latest_blockhash(result:&Value,minimum:u64)->Result<LatestBlockhash,RpcError> {
    let (context_slot,value)=response_context(result,minimum)?;
    let value=object(value,&["blockhash","lastValidBlockHeight"])?;
    Ok(LatestBlockhash {context_slot,blockhash:decode_base58(field(value,"blockhash")?)?,
        last_valid_block_height:unsigned(field(value,"lastValidBlockHeight")?)?})
}

impl fmt::Debug for NativeOriginalLatestBlockhash {
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result {
        f.debug_struct("NativeOriginalLatestBlockhash").field("transport",&self.transport)
            .field("min_context_slot",&self.min_context_slot).field("context_slot",&self.latest.context_slot).finish_non_exhaustive()
    }
}
impl fmt::Debug for NativeOriginalBlockHeight {
    fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result {
        f.debug_struct("NativeOriginalBlockHeight").field("transport",&self.transport)
            .field("min_context_slot",&self.min_context_slot).field("height",&self.height).finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RpcAccount {
    pub owner: PubkeyBytes,
    pub data: Vec<u8>,
    pub executable: bool,
    pub lamports: u64,
    pub rent_epoch: u64,
    pub space: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountSnapshot {
    pub context_slot: u64,
    pub accounts: Vec<Option<RpcAccount>>,
}


/// Decodes bounded account DATA only; no transport or Original provenance is issued.
/// Invalid limits are refused before request shape, response parsing or allocation.
pub(crate) fn decode_multiple_accounts_data(
    result: &Value,
    keys: &[PubkeyBytes],
    min_context_slot: u64,
    limits: RpcLimits,
) -> Result<AccountSnapshot, RpcError> {
    let limits = limits.validate()?;
    if keys.is_empty() || keys.len() > 100 {
        return Err(RpcError::InvalidInput);
    }
    let (context_slot, value) = response_context(result, min_context_slot)?;
    let values = value.as_array().ok_or(RpcError::InvalidResponse)?;
    if values.len() != keys.len() {
        return Err(RpcError::InvalidResponse);
    }
    let accounts = values
        .iter()
        .map(|value| {
            if value.is_null() {
                Ok(None)
            } else {
                decode_rpc_account_data(value, limits).map(Some)
            }
        })
        .collect::<Result<_, _>>()?;
    Ok(AccountSnapshot { context_slot, accounts })
}

pub(crate) fn decode_rpc_account_data(value: &Value, limits: RpcLimits) -> Result<RpcAccount, RpcError> {
    let limits = limits.validate()?;
    let value = object(
        value,
        &[
            "owner",
            "data",
            "executable",
            "lamports",
            "rentEpoch",
            "space",
        ],
    )?;
    let encoded = field(value, "data")?
        .as_array()
        .ok_or(RpcError::InvalidResponse)?;
    if encoded.len() != 2 || encoded[1].as_str() != Some("base64") {
        return Err(RpcError::InvalidResponse);
    }
    let encoded = encoded[0].as_str().ok_or(RpcError::InvalidResponse)?;
    let max_encoded = limits.max_account_data_bytes.div_ceil(3) * 4;
    if encoded.len() > max_encoded {
        return Err(RpcError::LimitExceeded);
    }
    let data = STANDARD
        .decode(encoded)
        .map_err(|_| RpcError::InvalidResponse)?;
    if data.len() > limits.max_account_data_bytes {
        return Err(RpcError::LimitExceeded);
    }
    if STANDARD.encode(&data) != encoded {
        return Err(RpcError::InvalidResponse);
    }
    let space = value.get("space").map(unsigned).transpose()?;
    if space.is_some_and(|space| space != data.len() as u64) {
        return Err(RpcError::InvalidResponse);
    }
    Ok(RpcAccount {
        owner: decode_base58(field(value, "owner")?)?,
        data,
        executable: field(value, "executable")?
            .as_bool()
            .ok_or(RpcError::InvalidResponse)?,
        lamports: unsigned(field(value, "lamports")?)?,
        rent_epoch: unsigned(field(value, "rentEpoch")?)?,
        space,
    })
}

/// Original bounded getMultipleAccounts JSON entity bytes from one concrete
/// transport exchange, with its request identity and parsed snapshot.
/// This is trusted-binary transport provenance only: no authenticated Bank,
/// historical prior-state, BankClock or source-authenticity claim is established.
/// Read-only getter data and public DTOs cannot reconstruct this capability.
///
/// ```compile_fail
/// use flashpoint_keeper::rpc::{AccountSnapshot, NativeOriginalAccountExchange};
/// let dto = AccountSnapshot { context_slot: 9, accounts: vec![None] };
/// let exchange: NativeOriginalAccountExchange = dto.into();
/// ```
///
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalAccountExchange;
/// let exchange: NativeOriginalAccountExchange = serde_json::from_slice(b"{}").unwrap();
/// ```
///
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalAccountExchange;
/// fn duplicate(exchange: NativeOriginalAccountExchange) { let _ = exchange.clone(); }
/// ```
///
/// ```compile_fail
/// use flashpoint_keeper::rpc::{AccountSnapshot, NativeOriginalAccountExchange, RpcTransport};
/// let exchange = NativeOriginalAccountExchange {
///     endpoint: "http://127.0.0.1:1/".into(), transport: RpcTransport::Loopback,
///     account_keys: vec![[3; 32]], min_context_slot: 9,
///     request_body: vec![], response_body: vec![],
///     snapshot: AccountSnapshot { context_slot: 9, accounts: vec![None] },
/// };
/// ```
pub struct NativeOriginalAccountExchange {
    endpoint: String,
    transport: RpcTransport,
    account_keys: Vec<PubkeyBytes>,
    min_context_slot: u64,
    request_body: Vec<u8>,
    response_body: Vec<u8>,
    snapshot: AccountSnapshot,
}

impl NativeOriginalAccountExchange {
    pub fn endpoint(&self) -> &str { &self.endpoint }
    pub fn transport(&self) -> RpcTransport { self.transport }
    pub fn account_keys(&self) -> &[PubkeyBytes] { &self.account_keys }
    pub fn min_context_slot(&self) -> u64 { self.min_context_slot }
    pub fn request_body(&self) -> &[u8] { &self.request_body }
    pub fn response_body(&self) -> &[u8] { &self.response_body }
    pub fn snapshot(&self) -> &AccountSnapshot { &self.snapshot }
}

impl fmt::Debug for NativeOriginalAccountExchange {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("NativeOriginalAccountExchange")
            .field("transport", &self.transport)
            .field("min_context_slot", &self.min_context_slot)
            .field("context_slot", &self.snapshot.context_slot)
            .field("account_count", &self.account_keys.len())
            .finish_non_exhaustive()
    }
}


// BEGIN FP005 OWNED USER TRANSACTION ORIGINALS.
/// Exact confirmed unsigned simulation through the existing bounded RPC owner.
/// Not Clone/serde/constructible; DATA getters establish no financial admission.
pub struct NativeOriginalUserSimulation {
    endpoint: String,
    transport: RpcTransport,
    minimum: u64,
    keys: Vec<PubkeyBytes>,
    packet: Vec<u8>,
    request_body: Vec<u8>,
    response_body: Vec<u8>,
    snapshot: AccountSnapshot,
}
impl NativeOriginalUserSimulation {
    pub fn endpoint(&self)->&str {&self.endpoint}
    pub fn transport(&self)->RpcTransport {self.transport}
    pub fn minimum(&self)->u64 {self.minimum}
    pub fn keys(&self)->&[PubkeyBytes] {&self.keys}
    pub fn packet(&self)->&[u8] {&self.packet}
    pub fn request_body(&self)->&[u8] {&self.request_body}
    pub fn response_body(&self)->&[u8] {&self.response_body}
    pub fn snapshot(&self)->&AccountSnapshot {&self.snapshot}
}
/// The actual fee message and each native rent call are retained independently.
pub struct NativeOriginalUserCosts {
    endpoint: String,
    transport: RpcTransport,
    minimum: u64,
    context_slot: u64,
    message: Vec<u8>,
    fee: u64,
    rents: Vec<(usize,u64)>,
    exchanges: Vec<(Vec<u8>,Vec<u8>)>,
}
impl NativeOriginalUserCosts {
    pub fn endpoint(&self)->&str {&self.endpoint}
    pub fn transport(&self)->RpcTransport {self.transport}
    pub fn minimum(&self)->u64 {self.minimum}
    pub fn context_slot(&self)->u64 {self.context_slot}
    pub fn message(&self)->&[u8] {&self.message}
    pub fn fee(&self)->u64 {self.fee}
    pub fn rents(&self)->&[(usize,u64)] {&self.rents}
    pub fn exchanges(&self)->&[(Vec<u8>,Vec<u8>)] {&self.exchanges}
}
/// Closed diagnostic projection; provider-controlled strings never escape.
pub(crate) fn closed_user_simulation_failure(error:&TransactionFailure)
    ->(&'static str,Option<u8>,Option<u32>) {
    match error.value().as_str() {
        Some("BlockhashNotFound")=>return ("blockhash-not-found",None,None),
        Some("AccountNotFound")=>return ("account-not-found",None,None),
        Some("InsufficientFundsForFee")=>return ("insufficient-fee",None,None),
        Some("InvalidAccountForFee")=>return ("invalid-fee-account",None,None),
        Some("AlreadyProcessed")=>return ("already-processed",None,None),
        _=>(),
    }
    if let Some(fields)=error.value().get("InstructionError").and_then(Value::as_array) {
        if fields.len()==2 {
            if let Some(index)=fields[0].as_u64().and_then(|v|u8::try_from(v).ok()) {
                let custom=fields[1].get("Custom").and_then(Value::as_u64)
                    .and_then(|v|u32::try_from(v).ok());
                return ("instruction-error",Some(index),custom);
            }
        }
    }
    ("other",None,None)
}
fn decode_user_simulation(result:&Value, keys:&[PubkeyBytes], minimum:u64,
    limits:RpcLimits)->Result<AccountSnapshot,RpcError> {
    let shape_error=|shape:&str,error:RpcError| {
        eprintln!("FP005_USER_SIMULATION_REFUSAL SHAPE={shape} CODE={error:?}");error
    };
    let (slot,value)=response_context(result,minimum).map_err(|e|shape_error("context",e))?;
    let value=value.as_object().ok_or_else(||shape_error("value",RpcError::InvalidResponse))?;
    if let Some(error)=parse_transaction_error(value).map_err(|e|shape_error("error",e))? {
        let (code,instruction,custom)=closed_user_simulation_failure(&error);
        eprintln!("FP005_USER_SIMULATION_REFUSAL SHAPE=transaction CODE={code} INSTRUCTION={instruction:?} CUSTOM={custom:?}");
        return Err(RpcError::InvalidResponse);
    }
    let accounts=field(value,"accounts").map_err(|e|shape_error("accounts-field",e))?;
    // Reuse the sole strict classic account decoder. This DATA wrapper does not
    // issue provenance; the original method below retains both actual entities.
    decode_multiple_accounts_data(&json!({"context":{"slot":slot},"value":accounts}),
        keys,minimum,limits).map_err(|e|shape_error("accounts-data",e))
}
// END FP005 OWNED USER TRANSACTION ORIGINALS.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Commitment {
    Processed,
    Confirmed,
    Finalized,
}

/// Opaque cursors retain all signatures at a shared slot boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SignaturePageConfig {
    pub before: Option<SignatureBytes>,
    pub until: Option<SignatureBytes>,
    pub min_context_slot: u64,
    pub limit: usize,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddressSignature {
    pub signature: SignatureBytes,
    pub slot: u64,
    pub err: Option<TransactionFailure>,
    pub block_time: Option<i64>,
    pub confirmation_status: Option<Commitment>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramAccount {
    pub pubkey: PubkeyBytes,
    pub account: RpcAccount,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgramAccountSnapshot {
    pub context_slot: u64,
    pub accounts: Vec<ProgramAccount>,
}

/// One actual bounded native RPC exchange, retaining exact JSON entity bytes.
/// Trusted-binary transport provenance only: no OwnedChild, authenticated Bank,
/// historical origin, complete index, financial admission or finality proof.
/// Read-only references cannot reconstruct or duplicate this capability.
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalSignaturePage;
/// fn mutate(x: &mut NativeOriginalSignaturePage) { x.response_body.clear(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalSignaturePage;
/// fn duplicate(x: NativeOriginalSignaturePage) { let _ = x.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalSignaturePage;
/// fn serialize(x: NativeOriginalSignaturePage) { let _ = serde_json::to_vec(&x); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalSignaturePage;
/// fn deserialize() { let _: NativeOriginalSignaturePage = serde_json::from_slice(b"{}").unwrap(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalSignaturePage;
/// use flashpoint_keeper::rpc::AddressSignature;
/// fn reconstruct(dto: Vec<AddressSignature>) { let _: NativeOriginalSignaturePage = dto.into(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalSignaturePage;
/// use flashpoint_keeper::rpc::AddressSignature;
/// fn dereference(x: NativeOriginalSignaturePage) { let _: &Vec<AddressSignature> = &x; }
/// ```
pub struct NativeOriginalSignaturePage {
    endpoint: String,
    transport: RpcTransport,
    request_body: Vec<u8>,
    response_body: Vec<u8>,
    address: PubkeyBytes,
    config: SignaturePageConfig,
    commitment: Commitment,
    entries: Vec<AddressSignature>,
}

impl NativeOriginalSignaturePage {
    pub fn endpoint(&self) -> &str { &self.endpoint }
    pub fn transport(&self) -> RpcTransport { self.transport }
    pub fn request_body(&self) -> &[u8] { &self.request_body }
    pub fn response_body(&self) -> &[u8] { &self.response_body }
    pub fn address(&self) -> &PubkeyBytes { &self.address }
    pub fn config(&self) -> &SignaturePageConfig { &self.config }
    pub fn commitment(&self) -> Commitment { self.commitment }
    pub fn min_context_slot(&self) -> u64 { self.config.min_context_slot }
    pub fn entries(&self) -> &[AddressSignature] { &self.entries }
}

impl fmt::Debug for NativeOriginalSignaturePage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("NativeOriginalSignaturePage")
            .field("transport", &self.transport)
            .finish_non_exhaustive()
    }
}

/// One actual bounded native RPC exchange, retaining exact JSON entity bytes.
/// Trusted-binary transport provenance only: no OwnedChild, authenticated Bank,
/// historical origin, complete index, financial admission or finality proof.
/// Read-only references cannot reconstruct or duplicate this capability.
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalTransactionReceipt;
/// fn mutate(x: &mut NativeOriginalTransactionReceipt) { x.response_body.clear(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalTransactionReceipt;
/// fn duplicate(x: NativeOriginalTransactionReceipt) { let _ = x.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalTransactionReceipt;
/// fn serialize(x: NativeOriginalTransactionReceipt) { let _ = serde_json::to_vec(&x); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalTransactionReceipt;
/// fn deserialize() { let _: NativeOriginalTransactionReceipt = serde_json::from_slice(b"{}").unwrap(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalTransactionReceipt;
/// use serde_json::Value;
/// fn reconstruct(dto: Option<Value>) { let _: NativeOriginalTransactionReceipt = dto.into(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalTransactionReceipt;
/// use serde_json::Value;
/// fn dereference(x: NativeOriginalTransactionReceipt) { let _: &Option<Value> = &x; }
/// ```
/// This RPC request has no minContextSlot or response context slot.
/// Null or unavailable metadata remains None with its original response retained.
pub struct NativeOriginalTransactionReceipt {
    endpoint: String,
    transport: RpcTransport,
    request_body: Vec<u8>,
    response_body: Vec<u8>,
    signature: SignatureBytes,
    commitment: Commitment,
    receipt: Option<Value>,
}

impl NativeOriginalTransactionReceipt {
    pub fn endpoint(&self) -> &str { &self.endpoint }
    pub fn transport(&self) -> RpcTransport { self.transport }
    pub fn request_body(&self) -> &[u8] { &self.request_body }
    pub fn response_body(&self) -> &[u8] { &self.response_body }
    pub fn signature(&self) -> &SignatureBytes { &self.signature }
    pub fn commitment(&self) -> Commitment { self.commitment }
    pub fn receipt(&self) -> Option<&Value> { self.receipt.as_ref() }
}

impl fmt::Debug for NativeOriginalTransactionReceipt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("NativeOriginalTransactionReceipt")
            .field("transport", &self.transport)
            .finish_non_exhaustive()
    }
}

/// One actual bounded native RPC exchange, retaining exact JSON entity bytes.
/// Trusted-binary transport provenance only: no OwnedChild, authenticated Bank,
/// historical origin, complete index, financial admission or finality proof.
/// Read-only references cannot reconstruct or duplicate this capability.
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalBlockReceipt;
/// fn mutate(x: &mut NativeOriginalBlockReceipt) { x.response_body.clear(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalBlockReceipt;
/// fn duplicate(x: NativeOriginalBlockReceipt) { let _ = x.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalBlockReceipt;
/// fn serialize(x: NativeOriginalBlockReceipt) { let _ = serde_json::to_vec(&x); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalBlockReceipt;
/// fn deserialize() { let _: NativeOriginalBlockReceipt = serde_json::from_slice(b"{}").unwrap(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalBlockReceipt;
/// use serde_json::Value;
/// fn reconstruct(dto: Option<Value>) { let _: NativeOriginalBlockReceipt = dto.into(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalBlockReceipt;
/// use serde_json::Value;
/// fn dereference(x: NativeOriginalBlockReceipt) { let _: &Option<Value> = &x; }
/// ```
/// This RPC request has no minContextSlot or response context slot.
/// Null or unavailable metadata remains None with its original response retained.
pub struct NativeOriginalBlockReceipt {
    endpoint: String,
    transport: RpcTransport,
    request_body: Vec<u8>,
    response_body: Vec<u8>,
    slot: u64,
    commitment: Commitment,
    receipt: Option<Value>,
}

impl NativeOriginalBlockReceipt {
    pub fn endpoint(&self) -> &str { &self.endpoint }
    pub fn transport(&self) -> RpcTransport { self.transport }
    pub fn request_body(&self) -> &[u8] { &self.request_body }
    pub fn response_body(&self) -> &[u8] { &self.response_body }
    pub fn slot(&self) -> u64 { self.slot }
    pub fn commitment(&self) -> Commitment { self.commitment }
    pub fn receipt(&self) -> Option<&Value> { self.receipt.as_ref() }
}

impl fmt::Debug for NativeOriginalBlockReceipt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("NativeOriginalBlockReceipt")
            .field("transport", &self.transport)
            .finish_non_exhaustive()
    }
}

/// One actual bounded native RPC exchange, retaining exact JSON entity bytes.
/// Trusted-binary transport provenance only: no OwnedChild, authenticated Bank,
/// historical origin, complete index, financial admission or finality proof.
/// Read-only references cannot reconstruct or duplicate this capability.
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalProgramAccountSnapshot;
/// fn mutate(x: &mut NativeOriginalProgramAccountSnapshot) { x.response_body.clear(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalProgramAccountSnapshot;
/// fn duplicate(x: NativeOriginalProgramAccountSnapshot) { let _ = x.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalProgramAccountSnapshot;
/// fn serialize(x: NativeOriginalProgramAccountSnapshot) { let _ = serde_json::to_vec(&x); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalProgramAccountSnapshot;
/// fn deserialize() { let _: NativeOriginalProgramAccountSnapshot = serde_json::from_slice(b"{}").unwrap(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalProgramAccountSnapshot;
/// use flashpoint_keeper::rpc::ProgramAccountSnapshot;
/// fn reconstruct(dto: ProgramAccountSnapshot) { let _: NativeOriginalProgramAccountSnapshot = dto.into(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::rpc::NativeOriginalProgramAccountSnapshot;
/// use flashpoint_keeper::rpc::ProgramAccountSnapshot;
/// fn dereference(x: NativeOriginalProgramAccountSnapshot) { let _: &ProgramAccountSnapshot = &x; }
/// ```
pub struct NativeOriginalProgramAccountSnapshot {
    endpoint: String,
    transport: RpcTransport,
    request_body: Vec<u8>,
    response_body: Vec<u8>,
    program: PubkeyBytes,
    min_context_slot: u64,
    snapshot: ProgramAccountSnapshot,
}

impl NativeOriginalProgramAccountSnapshot {
    pub fn endpoint(&self) -> &str { &self.endpoint }
    pub fn transport(&self) -> RpcTransport { self.transport }
    pub fn request_body(&self) -> &[u8] { &self.request_body }
    pub fn response_body(&self) -> &[u8] { &self.response_body }
    pub fn program(&self) -> &PubkeyBytes { &self.program }
    pub fn min_context_slot(&self) -> u64 { self.min_context_slot }
    pub fn snapshot(&self) -> &ProgramAccountSnapshot { &self.snapshot }
}

impl fmt::Debug for NativeOriginalProgramAccountSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("NativeOriginalProgramAccountSnapshot")
            .field("transport", &self.transport)
            .finish_non_exhaustive()
    }
}

/// A bounded opaque transaction error, never formatted as provider payload.
#[derive(Clone, PartialEq, Eq)]
pub struct TransactionFailure(Value);

impl TransactionFailure {
    pub fn value(&self) -> &Value {
        &self.0
    }
    /// A failure as a node would report it, for driver tests.
    #[cfg(test)]
    pub(crate) fn from_test_value(value: Value) -> Self {
        Self(value)
    }
}
impl fmt::Debug for TransactionFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("TransactionFailure")
    }
}
impl fmt::Display for TransactionFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("TransactionFailure")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureStatus {
    pub slot: u64,
    pub confirmations: Option<u64>,
    pub commitment: Option<Commitment>,
    pub error: Option<TransactionFailure>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureSnapshot {
    pub context_slot: u64,
    pub statuses: Vec<Option<SignatureStatus>>,
}

/// Caller-selected request data. These fields do not establish chain provenance.
pub struct NativeTerminalRead<'a> {
    pub endpoint: &'a str,
    pub transport: RpcTransport,
    pub genesis: HashBytes,
    pub program: PubkeyBytes,
    pub floor: u64,
    pub checked: &'a market_client::transaction::CheckedLegacyTransaction,
}

/// Issued only after concrete bounded transport reads and structural packet binding.
/// Trusted-binary provenance only: no authenticated chain, BankClock or history claim.
/// Serializing the getter data cannot reconstruct this non-Clone, non-serde value.
#[derive(Debug)]
pub struct NativeTerminalObservation {
    endpoint: String,
    transport: RpcTransport,
    genesis: HashBytes,
    program: PubkeyBytes,
    floor: u64,
    context_slot: u64,
    status_raw: Value,
    receipt: crate::indexer::store::ReceiptInput,
    packet_binding: Vec<u8>,
}
impl NativeTerminalObservation {
    pub(crate) fn endpoint(&self) -> &str { &self.endpoint }
    pub(crate) fn transport(&self) -> RpcTransport { self.transport }
    pub(crate) fn genesis(&self) -> HashBytes { self.genesis }
    pub(crate) fn program(&self) -> PubkeyBytes { self.program }
    pub(crate) fn floor(&self) -> u64 { self.floor }
    pub(crate) fn context_slot(&self) -> u64 { self.context_slot }
    pub(crate) fn status_raw(&self) -> &Value { &self.status_raw }
    pub(crate) fn receipt(&self) -> &crate::indexer::store::ReceiptInput { &self.receipt }
    pub(crate) fn packet_binding(&self) -> &[u8] { &self.packet_binding }
}

/// Cached scalar status and optional opaque proof from ONE transport capture.
pub struct NativeTerminalPoll {
    pub(crate) snapshot: SignatureSnapshot,
    pub(crate) observation: Option<NativeTerminalObservation>,
}
/// Finalized transaction measurements, without account postcondition proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FinalizedTransactionDetails {
    pub slot: u64,
    pub error: Option<TransactionFailure>,
    pub compute_units_consumed: Option<u64>,
}

/// Local preflight diagnostics, not signature or finalized account evidence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimulationDetails {
    pub context_slot: u64,
    pub error: Option<TransactionFailure>,
    pub compute_units_consumed: Option<u64>,
    pub logs: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct LoopbackRpc(RpcClient);

/// A configured HTTPS transport. This does not attest genesis, deployment,
/// mint, roles, or history; callers must admit those bindings before intents.
#[derive(Clone, Debug)]
pub struct DevnetRpc(RpcClient);

#[derive(Clone, Debug)]
enum Endpoint {
    Loopback(SocketAddr),
    Devnet(reqwest::blocking::Client),
}

/// Immutable transport selection, independent of any observed chain evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RpcTransport {
    Loopback,
    Devnet,
}

/// Both profiles use this sole response, account and receipt decoder.
#[derive(Clone, Debug)]
pub struct RpcClient {
    endpoint: Endpoint,
    limits: RpcLimits,
}

impl std::ops::Deref for LoopbackRpc {
    type Target = RpcClient;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::Deref for DevnetRpc {
    type Target = RpcClient;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

pub const DEVNET_RPC_URL: &str = "https://api.devnet.solana.com";

impl DevnetRpc {
    pub fn new(url: &str, limits: RpcLimits) -> Result<Self, RpcError> {
        // Refuse before initializing TLS or any provider interaction.
        if url != DEVNET_RPC_URL {
            return Err(RpcError::InvalidEndpoint);
        }
        let limits = limits.validate()?;
        if [
            limits.connect_timeout,
            limits.read_timeout,
            limits.write_timeout,
            limits.exchange_timeout,
        ]
        .into_iter()
        .any(|timeout| timeout > Duration::from_secs(10))
        {
            return Err(RpcError::InvalidLimits);
        }
        let client = reqwest::blocking::Client::builder()
            .https_only(true)
            .tls_backend_rustls()
            .tls_version_min(reqwest::tls::Version::TLS_1_2)
            .tls_sslkeylogfile(false)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .referer(false)
            .http1_only()
            .http1_max_headers(128)
            .pool_max_idle_per_host(0)
            .connect_timeout(limits.connect_timeout)
            .timeout(limits.exchange_timeout)
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .build()
            .map_err(https_error)?;
        Ok(Self(RpcClient {
            endpoint: Endpoint::Devnet(client),
            limits,
        }))
    }
    pub fn into_client(self) -> RpcClient {
        self.0
    }
}

impl LoopbackRpc {
    pub fn new(url: &str, limits: RpcLimits) -> Result<Self, RpcError> {
        let (host, port) = if let Some(port) = url.strip_prefix("http://127.0.0.1:") {
            (Ipv4Addr::LOCALHOST.into(), port)
        } else if let Some(port) = url.strip_prefix("http://[::1]:") {
            (Ipv6Addr::LOCALHOST.into(), port)
        } else {
            return Err(RpcError::InvalidEndpoint);
        };
        let port = port.strip_suffix('/').ok_or(RpcError::InvalidEndpoint)?;
        if port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(RpcError::InvalidEndpoint);
        }
        let parsed = port.parse::<u16>().map_err(|_| RpcError::InvalidEndpoint)?;
        if parsed == 0 || parsed.to_string() != port {
            return Err(RpcError::InvalidEndpoint);
        }
        Ok(Self(RpcClient {
            endpoint: Endpoint::Loopback(SocketAddr::new(host, parsed)),
            limits: limits.validate()?,
        }))
    }
    // Keep the existing UFCS adapter surface. Deref method lookup alone can
    // select SenderRpc's same-named trait method and recurse.
    pub fn genesis_hash(&self) -> Result<HashBytes, RpcError> {
        self.0.genesis_hash()
    }
    pub fn block_height(&self, floor: u64) -> Result<u64, RpcError> {
        self.0.block_height(floor)
    }
    pub fn slot(&self, floor: u64) -> Result<u64, RpcError> {
        self.0.slot(floor)
    }
    pub fn signature_statuses(
        &self,
        signatures: &[SignatureBytes],
    ) -> Result<SignatureSnapshot, RpcError> {
        self.0.signature_statuses(signatures)
    }
    pub fn send_transaction(&self, packet: &[u8], floor: u64) -> Result<SignatureBytes, RpcError> {
        self.0.send_transaction(packet, floor)
    }
    pub fn into_client(self) -> RpcClient {
        self.0
    }
}

impl RpcClient {
    pub fn transport(&self) -> RpcTransport {
        match &self.endpoint {
            Endpoint::Loopback(_) => RpcTransport::Loopback,
            Endpoint::Devnet(_) => RpcTransport::Devnet,
        }
    }

    /// Exact canonical URL selected at construction; no lookup or RPC call.
    pub fn endpoint(&self) -> String {
        match &self.endpoint {
            Endpoint::Loopback(address) => format!("http://{address}/"),
            Endpoint::Devnet(_) => DEVNET_RPC_URL.to_owned(),
        }
    }

    pub fn genesis_hash(&self) -> Result<HashBytes, RpcError> {
        decode_base58(&self.call("getGenesisHash", json!([]))?)
    }

    /// One native capture; missing/pruned/nonfinalized data stays unavailable.
    /// No retry, failover, send or SQL occurs in this producer.
    pub(crate) fn native_terminal_observation(&self, read: NativeTerminalRead<'_>)
        -> Result<Option<NativeTerminalObservation>, RpcError> {
        self.native_terminal_poll(read).map(|poll|poll.observation)
    }
    pub(crate) fn native_terminal_poll(
        &self, read: NativeTerminalRead<'_>,
    ) -> Result<NativeTerminalPoll, RpcError> {
        let endpoint = self.endpoint();
        let transport = self.transport();
        if endpoint != read.endpoint || transport != read.transport
            || read.program != market_client::ID.to_bytes()
        {
            return Err(RpcError::InvalidInput);
        }
        let genesis = self.genesis_hash()?;
        if genesis != read.genesis { return Err(RpcError::InvalidResponse); }
        let signature: SignatureBytes = read.checked.signature().as_ref()
            .try_into().map_err(|_| RpcError::InvalidInput)?;
        let (snapshot, status_raw) = self.signature_statuses_raw(&[signature])?;
        let Some(status) = snapshot.statuses.first().and_then(Option::as_ref) else {
            return Ok(NativeTerminalPoll {snapshot,observation:None});
        };
        if snapshot.context_slot < read.floor { return Err(RpcError::StaleContext); }
        if status.commitment != Some(Commitment::Finalized) || status.confirmations.is_some()
            || status.slot > snapshot.context_slot
        {
            return Ok(NativeTerminalPoll {snapshot,observation:None});
        }
        let Some(receipt) = crate::indexer::run::read_native_receipt(
            self, &genesis, &read.program, &signature, status.slot,
            Commitment::Finalized, snapshot.context_slot,
        ).map_err(|_| RpcError::InvalidResponse)? else { return Ok(NativeTerminalPoll {snapshot,observation:None}); };
        let expected_error = status.error.as_ref().map(TransactionFailure::value).unwrap_or(&Value::Null);
        if &receipt.raw["meta"]["err"] != expected_error { return Err(RpcError::InvalidResponse); }
        // Bind every original signature/message/outer field with the existing decoder.
        crate::indexer::transaction::decode_packet_bound_legacy_receipt(
            &receipt.raw, status.slot, &read.program, read.checked,
        ).map_err(|_| RpcError::InvalidResponse)?;
        Ok(NativeTerminalPoll { snapshot: snapshot.clone(), observation: Some(NativeTerminalObservation {
            endpoint, transport, genesis, program: read.program, floor: read.floor,
            context_slot: snapshot.context_slot, status_raw, receipt,
            packet_binding: read.checked.packet_bytes().to_vec(),
        }) })
    }

    pub fn latest_blockhash(&self, min_context_slot: u64) -> Result<LatestBlockhash, RpcError> {
        decode_latest_blockhash(&self.call("getLatestBlockhash",finalized_config(min_context_slot))?,min_context_slot)
    }
    /// One exchange through the existing transport and decoder; no DTO issuer.
    pub fn original_latest_blockhash(&self,minimum:u64)->Result<NativeOriginalLatestBlockhash,RpcError> {
        let call=self.call_exchange("getLatestBlockhash",finalized_config(minimum))?;
        let latest=decode_latest_blockhash(&call.result,minimum)?;
        Ok(NativeOriginalLatestBlockhash {endpoint:self.endpoint(),transport:self.transport(),min_context_slot:minimum,
            request_body:call.request_body,response_body:call.response_body,latest})
    }
    /// The RPC schema returns no context slot; minContextSlot is server enforced.
    pub fn block_height(&self,min_context_slot:u64)->Result<u64,RpcError> {
        unsigned(&self.call("getBlockHeight",finalized_config(min_context_slot))?)
    }
    pub fn original_block_height(&self,minimum:u64)->Result<NativeOriginalBlockHeight,RpcError> {
        let call=self.call_exchange("getBlockHeight",finalized_config(minimum))?;
        let height=unsigned(&call.result)?;
        Ok(NativeOriginalBlockHeight {endpoint:self.endpoint(),transport:self.transport(),min_context_slot:minimum,
            request_body:call.request_body,response_body:call.response_body,height})
    }

    pub fn slot(&self, min_context_slot: u64) -> Result<u64, RpcError> {
        self.slot_at(&Commitment::Finalized, min_context_slot)
    }

    pub fn slot_at(&self, commitment: &Commitment, min_context_slot: u64) -> Result<u64, RpcError> {
        let name = commitment_name(commitment)?;
        let slot = unsigned(&self.call(
            "getSlot",
            json!([{"commitment":name,"minContextSlot":min_context_slot}]),
        )?)?;
        if slot < min_context_slot {
            return Err(RpcError::StaleContext);
        }
        Ok(slot)
    }

    /// Retention evidence only; this does not prove a program's origin.
    pub fn first_available_block(&self) -> Result<u64, RpcError> {
        unsigned(&self.call("getFirstAvailableBlock", json!([]))?)
    }

    pub fn minimum_balance_for_rent_exemption(&self, data_len: usize) -> Result<u64, RpcError> {
        if data_len > self.limits.max_account_data_bytes {
            return Err(RpcError::InvalidInput);
        }
        unsigned(&self.call(
            "getMinimumBalanceForRentExemption",
            json!([data_len, {"commitment":"finalized"}]),
        )?)
    }

    /// Raw bounded receipt; absence and unavailable metadata remain unresolved.
    pub fn transaction_receipt(
        &self, signature: &SignatureBytes, commitment: &Commitment,
    ) -> Result<Option<Value>, RpcError> {
        let result = self.call("getTransaction", transaction_receipt_params(signature, commitment)?)?;
        decode_transaction_receipt(result, signature)
    }

    /// Block identity is the requested slot and returned block hashes; transaction order is retained.
    pub fn block_receipt(
        &self, slot: u64, commitment: &Commitment,
    ) -> Result<Option<Value>, RpcError> {
        let result = self.call("getBlock", block_receipt_params(slot, commitment)?)?;
        decode_block_receipt(result, slot)
    }

    pub fn signatures_for_address(
        &self,
        address: &PubkeyBytes,
        config: SignaturePageConfig,
    ) -> Result<Vec<AddressSignature>, RpcError> {
        self.signatures_for_address_at(address, config, &Commitment::Finalized)
    }

    pub fn signatures_for_address_at(
        &self, address: &PubkeyBytes, config: SignaturePageConfig, commitment: &Commitment,
    ) -> Result<Vec<AddressSignature>, RpcError> {
        let result = self.call("getSignaturesForAddress", signature_page_params(address, config, commitment)?)?;
        decode_signature_page(&result, config, commitment)
    }

    pub fn program_accounts(
        &self, program: &PubkeyBytes, min_context_slot: u64,
    ) -> Result<ProgramAccountSnapshot, RpcError> {
        let result = self.call("getProgramAccounts", program_accounts_params(program, min_context_slot))?;
        self.decode_program_accounts(&result, program, min_context_slot)
    }

    /// Captures an original page. Request minimum is not a historical Bank claim.
    pub fn native_signature_page(
        &self, address: &PubkeyBytes, config: SignaturePageConfig, commitment: &Commitment,
    ) -> Result<NativeOriginalSignaturePage, RpcError> {
        let call = self.call_exchange("getSignaturesForAddress", signature_page_params(address, config, commitment)?)?;
        let entries = decode_signature_page(&call.result, config, commitment)?;
        Ok(NativeOriginalSignaturePage {
            endpoint: self.endpoint(), transport: self.transport(), address: *address,
            config, commitment: *commitment, entries,
            request_body: call.request_body, response_body: call.response_body,
        })
    }

    /// Retains an actual receipt exchange, including null or unavailable metadata.
    pub fn native_transaction_receipt(
        &self, signature: &SignatureBytes, commitment: &Commitment,
    ) -> Result<NativeOriginalTransactionReceipt, RpcError> {
        let call = self.call_exchange("getTransaction", transaction_receipt_params(signature, commitment)?)?;
        let receipt = decode_transaction_receipt(call.result, signature)?;
        Ok(NativeOriginalTransactionReceipt {
            endpoint: self.endpoint(), transport: self.transport(), signature: *signature,
            commitment: *commitment, receipt,
            request_body: call.request_body, response_body: call.response_body,
        })
    }

    /// Requested block identity and returned order remain raw, without an ordinal.
    pub fn native_block_receipt(
        &self, slot: u64, commitment: &Commitment,
    ) -> Result<NativeOriginalBlockReceipt, RpcError> {
        let call = self.call_exchange("getBlock", block_receipt_params(slot, commitment)?)?;
        let receipt = decode_block_receipt(call.result, slot)?;
        Ok(NativeOriginalBlockReceipt {
            endpoint: self.endpoint(), transport: self.transport(), slot,
            commitment: *commitment, receipt,
            request_body: call.request_body, response_body: call.response_body,
        })
    }

    /// Original finalized census exchange; a later context is not a pinned Bank.
    pub fn native_program_accounts(
        &self, program: &PubkeyBytes, min_context_slot: u64,
    ) -> Result<NativeOriginalProgramAccountSnapshot, RpcError> {
        let call = self.call_exchange("getProgramAccounts", program_accounts_params(program, min_context_slot))?;
        let snapshot = self.decode_program_accounts(&call.result, program, min_context_slot)?;
        Ok(NativeOriginalProgramAccountSnapshot {
            endpoint: self.endpoint(), transport: self.transport(), program: *program,
            min_context_slot, snapshot,
            request_body: call.request_body, response_body: call.response_body,
        })
    }

    fn decode_program_accounts(&self, result: &Value, program: &PubkeyBytes, min_context_slot: u64) -> Result<ProgramAccountSnapshot, RpcError> {
        let (context_slot, value) = response_context(result, min_context_slot)?;
        let values = value.as_array().ok_or(RpcError::InvalidResponse)?;
        // The common JSON frame bounds both census count and aggregate bytes.
        let mut seen = BTreeSet::new();
        let mut accounts = Vec::with_capacity(values.len());
        for value in values {
            let value = object(value, &["pubkey", "account"])?;
            let pubkey = decode_base58(field(value, "pubkey")?)?;
            let account = self.account(field(value, "account")?)?;
            if !seen.insert(pubkey) || account.owner != *program {
                return Err(RpcError::InvalidResponse);
            }
            accounts.push(ProgramAccount { pubkey, account });
        }
        Ok(ProgramAccountSnapshot {
            context_slot,
            accounts,
        })
    }

    /// Measurement only: does not reconcile transport or finalized accounts.
    pub fn finalized_transaction_details(
        &self,
        signature: &SignatureBytes,
    ) -> Result<Option<FinalizedTransactionDetails>, RpcError> {
        let result = self.call(
            "getTransaction",
            json!([bs58::encode(signature).into_string(), {
                "commitment":"finalized","encoding":"json",
                "maxSupportedTransactionVersion":1
            }]),
        )?;
        if result.is_null() {
            return Ok(None);
        }
        // The common decoder bounds all fields. Only measurement fields survive.
        let result = result.as_object().ok_or(RpcError::InvalidResponse)?;
        if let Some(version) = result.get("version") {
            if version.as_str() != Some("legacy") && !matches!(version.as_u64(), Some(0 | 1)) {
                return Err(RpcError::InvalidResponse);
            }
        }
        let meta = field(result, "meta")?
            .as_object()
            .ok_or(RpcError::InvalidResponse)?;
        Ok(Some(FinalizedTransactionDetails {
            slot: unsigned(field(result, "slot")?)?,
            error: parse_transaction_error(meta)?,
            compute_units_consumed: meta.get("computeUnitsConsumed").map(unsigned).transpose()?,
        }))
    }


    /// Local rehearsal entry points retain their transport and original bytes.
    pub fn native_confirmed_user_accounts(&self,keys:&[PubkeyBytes],minimum:u64)
        ->Result<NativeOriginalAccountExchange,RpcError> {
        if self.transport()!=RpcTransport::Loopback {return Err(RpcError::InvalidInput);}
        self.confirmed_user_accounts_core(keys,minimum)
    }
    pub fn original_confirmed_user_latest(&self,minimum:u64)->Result<NativeOriginalLatestBlockhash,RpcError> {
        if self.transport()!=RpcTransport::Loopback {return Err(RpcError::InvalidInput);}
        self.confirmed_user_latest_core(minimum)
    }
    pub fn original_confirmed_user_height(&self,minimum:u64)->Result<NativeOriginalBlockHeight,RpcError> {
        if self.transport()!=RpcTransport::Loopback {return Err(RpcError::InvalidInput);}
        self.confirmed_user_height_core(minimum)
    }
    pub fn native_confirmed_user_simulation(&self,packet:&[u8],wallet:&PubkeyBytes,
        keys:&[PubkeyBytes],minimum:u64)->Result<NativeOriginalUserSimulation,RpcError> {
        if self.transport()!=RpcTransport::Loopback {return Err(RpcError::InvalidInput);}
        self.confirmed_user_simulation_core(packet,wallet,keys,minimum)
    }
    pub fn native_confirmed_user_costs(&self,packet:&[u8],wallet:&PubkeyBytes,
        spaces:&[usize],minimum:u64)->Result<NativeOriginalUserCosts,RpcError> {
        if self.transport()!=RpcTransport::Loopback {return Err(RpcError::InvalidInput);}
        self.confirmed_user_costs_core(packet,wallet,spaces,minimum)
    }

    fn check_confirmed_devnet_admission(&self,profile:&crate::reconcile::DevnetProfile,
        admitted:&crate::reconcile::AdmittedDevnet,minimum:u64)->Result<(),RpcError> {
        if self.transport()!=RpcTransport::Devnet || self.endpoint()!=profile.endpoint()
            || admitted.profile_digest()!=profile.digest() || admitted.deploy_slot()==0
            || admitted.context_slot()<admitted.deploy_slot() || minimum<admitted.context_slot() {
            return Err(RpcError::InvalidInput);
        }
        Ok(())
    }
    /// The explicit sealed profile and admitted deployment are checked before
    /// any exchange. Genesis surrounds each read; these originals issue no finality.
    fn read_confirmed_devnet<T>(&self,profile:&crate::reconcile::DevnetProfile,
        admitted:&crate::reconcile::AdmittedDevnet,minimum:u64,
        read:impl FnOnce(&Self)->Result<T,RpcError>)->Result<T,RpcError> {
        self.check_confirmed_devnet_admission(profile,admitted,minimum)?;
        let genesis=self.genesis_hash()?;
        if genesis!=profile.bindings().genesis {return Err(RpcError::InvalidResponse);}
        let original=read(self)?;
        if self.genesis_hash()?!=genesis {return Err(RpcError::InvalidResponse);}
        Ok(original)
    }
    pub fn native_confirmed_devnet_user_accounts(&self,profile:&crate::reconcile::DevnetProfile,
        admitted:&crate::reconcile::AdmittedDevnet,keys:&[PubkeyBytes],minimum:u64)
        ->Result<NativeOriginalAccountExchange,RpcError> {
        self.read_confirmed_devnet(profile,admitted,minimum,|rpc|rpc.confirmed_user_accounts_core(keys,minimum))
    }
    pub fn native_confirmed_devnet_user_latest(&self,profile:&crate::reconcile::DevnetProfile,
        admitted:&crate::reconcile::AdmittedDevnet,minimum:u64)->Result<NativeOriginalLatestBlockhash,RpcError> {
        self.read_confirmed_devnet(profile,admitted,minimum,|rpc|rpc.confirmed_user_latest_core(minimum))
    }
    pub fn native_confirmed_devnet_user_height(&self,profile:&crate::reconcile::DevnetProfile,
        admitted:&crate::reconcile::AdmittedDevnet,minimum:u64)->Result<NativeOriginalBlockHeight,RpcError> {
        self.read_confirmed_devnet(profile,admitted,minimum,|rpc|rpc.confirmed_user_height_core(minimum))
    }
    pub fn native_confirmed_devnet_user_simulation(&self,profile:&crate::reconcile::DevnetProfile,
        admitted:&crate::reconcile::AdmittedDevnet,packet:&[u8],wallet:&PubkeyBytes,
        keys:&[PubkeyBytes],minimum:u64)->Result<NativeOriginalUserSimulation,RpcError> {
        self.read_confirmed_devnet(profile,admitted,minimum,|rpc|rpc.confirmed_user_simulation_core(packet,wallet,keys,minimum))
    }
    pub fn native_confirmed_devnet_user_costs(&self,profile:&crate::reconcile::DevnetProfile,
        admitted:&crate::reconcile::AdmittedDevnet,packet:&[u8],wallet:&PubkeyBytes,
        spaces:&[usize],minimum:u64)->Result<NativeOriginalUserCosts,RpcError> {
        self.read_confirmed_devnet(profile,admitted,minimum,|rpc|rpc.confirmed_user_costs_core(packet,wallet,spaces,minimum))
    }

    fn confirmed_user_accounts_core(&self,keys:&[PubkeyBytes],minimum:u64)
        ->Result<NativeOriginalAccountExchange,RpcError> {
        if keys.is_empty() || keys.len()>100
            || keys.iter().collect::<std::collections::BTreeSet<_>>().len()!=keys.len() {
            return Err(RpcError::InvalidInput);
        }
        let keys_encoded=keys.iter().map(|key|bs58::encode(key).into_string()).collect::<Vec<_>>();
        let call=self.call_exchange("getMultipleAccounts",json!([keys_encoded,
            {"commitment":"confirmed","minContextSlot":minimum,"encoding":"base64"}]))?;
        let snapshot=decode_multiple_accounts_data(&call.result,keys,minimum,self.limits)?;
        Ok(NativeOriginalAccountExchange {endpoint:self.endpoint(),transport:self.transport(),
            account_keys:keys.to_vec(),min_context_slot:minimum,
            request_body:call.request_body,response_body:call.response_body,snapshot})
    }
    fn confirmed_user_latest_core(&self,minimum:u64)
        ->Result<NativeOriginalLatestBlockhash,RpcError> {
        let call=self.call_exchange("getLatestBlockhash",json!([{"commitment":"confirmed","minContextSlot":minimum}]))?;
        let latest=decode_latest_blockhash(&call.result,minimum)?;
        Ok(NativeOriginalLatestBlockhash {endpoint:self.endpoint(),transport:self.transport(),min_context_slot:minimum,
            request_body:call.request_body,response_body:call.response_body,latest})
    }
    fn confirmed_user_height_core(&self,minimum:u64)
        ->Result<NativeOriginalBlockHeight,RpcError> {
        let call=self.call_exchange("getBlockHeight",json!([{"commitment":"confirmed","minContextSlot":minimum}]))?;
        let height=unsigned(&call.result)?;
        Ok(NativeOriginalBlockHeight {endpoint:self.endpoint(),transport:self.transport(),min_context_slot:minimum,
            request_body:call.request_body,response_body:call.response_body,height})
    }
    /// Exact original unsigned wire, no signer, replacement blockhash or send.
    fn confirmed_user_simulation_core(&self,packet:&[u8],wallet:&PubkeyBytes,
        keys:&[PubkeyBytes],minimum:u64)->Result<NativeOriginalUserSimulation,RpcError> {
        if keys.is_empty() || keys.len()>100
            || keys.iter().collect::<std::collections::BTreeSet<_>>().len()!=keys.len() {
            return Err(RpcError::InvalidInput);
        }
        market_client::transaction::check_unsigned_legacy_transaction(packet,&(*wallet).into())
            .map_err(|_|RpcError::InvalidInput)?;
        let addresses=keys.iter().map(|key|bs58::encode(key).into_string()).collect::<Vec<_>>();
        let call=self.call_exchange("simulateTransaction",json!([STANDARD.encode(packet),
            {"encoding":"base64","commitment":"confirmed","minContextSlot":minimum,
             "sigVerify":false,"replaceRecentBlockhash":false,"innerInstructions":true,
             "accounts":{"encoding":"base64","addresses":addresses}}]))?;
        let snapshot=decode_user_simulation(&call.result,keys,minimum,self.limits)?;
        Ok(NativeOriginalUserSimulation {endpoint:self.endpoint(),transport:self.transport(),minimum,
            keys:keys.to_vec(),packet:packet.to_vec(),request_body:call.request_body,
            response_body:call.response_body,snapshot})
    }
    /// The existing bounded transport owns exact fee/rent response entities.
    fn confirmed_user_costs_core(&self,packet:&[u8],wallet:&PubkeyBytes,
        spaces:&[usize],minimum:u64)->Result<NativeOriginalUserCosts,RpcError> {
        use anchor_lang::Space;
        let position=8+market_client::state::Position::INIT_SPACE;
        let referral=8+market_client::state::ReferralAccrual::INIT_SPACE;
        if spaces.len()>2
            || spaces.iter().any(|space|*space!=position && *space!=referral)
            || spaces.iter().collect::<std::collections::BTreeSet<_>>().len()!=spaces.len() {
            return Err(RpcError::InvalidInput);
        }
        let checked=market_client::transaction::check_unsigned_legacy_transaction(packet,&(*wallet).into())
            .map_err(|_|RpcError::InvalidInput)?;
        let message=checked.transaction().message.serialize();
        let call=self.call_exchange("getFeeForMessage",json!([STANDARD.encode(&message),
            {"commitment":"confirmed","minContextSlot":minimum}]))?;
        let (context_slot,value)=response_context(&call.result,minimum)?;
        let fee=unsigned(value).map_err(|error| {
            let shape=if value.is_null(){"fee-null"}else{"fee-type"};
            eprintln!("FP005_USER_COSTS_REFUSAL SHAPE={shape} CODE={error:?}");error
        })?;
        let mut exchanges=vec![(call.request_body,call.response_body)];let mut rents=Vec::new();
        for space in spaces {
            let call=self.call_exchange("getMinimumBalanceForRentExemption",json!([space,{"commitment":"confirmed"}]))?;
            let rent=unsigned(&call.result)?;
            rents.push((*space,rent));exchanges.push((call.request_body,call.response_body));
        }
        Ok(NativeOriginalUserCosts {endpoint:self.endpoint(),transport:self.transport(),minimum,
            context_slot,message,fee,rents,exchanges})
    }

    /// Diagnostic preflight only; simulation never establishes finalization.
    pub fn simulate_transaction(
        &self,
        packet: &[u8],
        minimum: u64,
    ) -> Result<SimulationDetails, RpcError> {
        if packet.is_empty() || packet.len() > 1232 {
            return Err(RpcError::InvalidInput);
        }
        let result = self.call(
            "simulateTransaction",
            json!([STANDARD.encode(packet), {
                "encoding":"base64", "commitment":"finalized", "minContextSlot":minimum,
                "sigVerify":true, "replaceRecentBlockhash":false
            }]),
        )?;
        let (slot, value) = response_context(&result, minimum)?;
        let value = value.as_object().ok_or(RpcError::InvalidResponse)?;
        let logs = match value.get("logs") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(logs)) if logs.len() <= 256 => logs
                .iter()
                .map(|v| {
                    let line = v.as_str().ok_or(RpcError::InvalidResponse)?;
                    if line.len() > 4096 {
                        return Err(RpcError::LimitExceeded);
                    }
                    Ok(line.to_owned())
                })
                .collect::<Result<Vec<_>, RpcError>>()?,
            _ => return Err(RpcError::InvalidResponse),
        };
        Ok(SimulationDetails {
            context_slot: slot,
            error: parse_transaction_error(value)?,
            logs,
            compute_units_consumed: value.get("unitsConsumed").map(unsigned).transpose()?,
        })
    }

    pub fn multiple_accounts(
        &self,
        keys: &[PubkeyBytes],
        min_context_slot: u64,
    ) -> Result<AccountSnapshot, RpcError> {
        self.native_multiple_accounts(keys, min_context_slot)
            .map(|exchange| exchange.snapshot)
    }

    /// Captures one finalized account request and its original bounded entity.
    /// No DTO admission, retry, second request or independent Bank proof.
    pub fn native_multiple_accounts(
        &self,
        keys: &[PubkeyBytes],
        min_context_slot: u64,
    ) -> Result<NativeOriginalAccountExchange, RpcError> {
        if keys.is_empty() || keys.len() > 100 {
            return Err(RpcError::InvalidInput);
        }
        let encoded_keys: Vec<_> = keys
            .iter()
            .map(|key| bs58::encode(key).into_string())
            .collect();
        let call = self.call_exchange(
            "getMultipleAccounts",
            json!([encoded_keys, {"commitment":"finalized","minContextSlot":min_context_slot,"encoding":"base64"}]),
        )?;
        let AccountSnapshot { context_slot, accounts } =
            decode_multiple_accounts_data(&call.result, keys, min_context_slot, self.limits)?;
        Ok(NativeOriginalAccountExchange {
            endpoint: self.endpoint(),
            transport: self.transport(),
            account_keys: keys.to_vec(),
            min_context_slot,
            request_body: call.request_body,
            response_body: call.response_body,
            snapshot: AccountSnapshot { context_slot, accounts },
        })
    }

    /// Returns only the node's submission receipt. Does not retry or re-sign.
    pub fn send_transaction(
        &self,
        packet: &[u8],
        min_context_slot: u64,
    ) -> Result<SignatureBytes, RpcError> {
        self.send_transaction_inner(packet, min_context_slot, false)
    }

    /// Submits only an independently validated local failure-probe packet.
    ///
    /// Skipping preflight lets the acceptance caller observe an actual failed
    /// receipt. That caller owns immutable original-packet validation, finalized
    /// meta.err and rollback/account/SPL proof. This returns only the node's
    /// signature receipt and never retries, re-signs or proves execution.
    pub fn send_transaction_failure_probe(
        &self,
        packet: &[u8],
        min_context_slot: u64,
    ) -> Result<SignatureBytes, RpcError> {
        self.send_transaction_inner(packet, min_context_slot, true)
    }

    fn send_transaction_inner(
        &self,
        packet: &[u8],
        min_context_slot: u64,
        skip_preflight: bool,
    ) -> Result<SignatureBytes, RpcError> {
        if packet.is_empty() || packet.len() > 1232 {
            return Err(RpcError::InvalidInput);
        }
        decode_base58(&self.call(
            "sendTransaction",
            json!([STANDARD.encode(packet), {
                "encoding":"base64","skipPreflight":skip_preflight,
                "preflightCommitment":"finalized","maxRetries":0,
                "minContextSlot":min_context_slot
            }]),
        )?)
    }

    pub fn signature_statuses(
        &self,
        signatures: &[SignatureBytes],
    ) -> Result<SignatureSnapshot, RpcError> {
        self.signature_statuses_raw(signatures).map(|(snapshot, _)| snapshot)
    }

    fn signature_statuses_raw(
        &self,
        signatures: &[SignatureBytes],
    ) -> Result<(SignatureSnapshot, Value), RpcError> {
        if signatures.is_empty() || signatures.len() > 256 {
            return Err(RpcError::InvalidInput);
        }
        let signatures: Vec<_> = signatures
            .iter()
            .map(|signature| bs58::encode(signature).into_string())
            .collect();
        let result = self.call(
            "getSignatureStatuses",
            json!([signatures, {"searchTransactionHistory":true}]),
        )?;
        let snapshot=decode_signature_snapshot(&result,signatures.len())?;
        Ok((snapshot,result))
    }

    fn account(&self, value: &Value) -> Result<RpcAccount, RpcError> {
        decode_rpc_account_data(value, self.limits)
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.call_exchange(method, params).map(|call| call.result)
    }

    fn call_exchange(&self, method: &str, params: Value) -> Result<RpcCallExchange, RpcError> {
        let start = Instant::now();
        let limits = match &self.endpoint {
            Endpoint::Devnet(_) => devnet_method_limits(self.limits, method),
            Endpoint::Loopback(_) => self.limits,
        };
        // A new connection has exactly one request, hence no cross-call id reuse.
        let request = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string();
        if request.len() > limits.max_body_bytes {
            return Err(RpcError::LimitExceeded);
        }
        let body = match &self.endpoint {
            Endpoint::Loopback(endpoint) => {
                let timeout = remaining(start, self.limits.exchange_timeout)?
                    .min(self.limits.connect_timeout);
                let stream = TcpStream::connect_timeout(endpoint, timeout).map_err(io_error)?;
                let mut exchange = Exchange {
                    stream,
                    start,
                    limits: self.limits,
                };
                let header = format!(
                    "POST / HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    endpoint, request.len()
                );
                exchange.write_all(header.as_bytes())?;
                exchange.write_all(request.as_bytes())?;
                exchange.response()?
            }
            Endpoint::Devnet(client) => {
                // Exactly one send: no redirect, proxy, cookies, environment
                // cluster, automatic retry or alternate endpoint.
                let response = client
                    .post(DEVNET_RPC_URL)
                    .header(reqwest::header::CONTENT_TYPE, "application/json")
                    .header(reqwest::header::ACCEPT, "application/json")
                    .body(request.clone())
                    .send()
                    .map_err(https_error)?;
                bounded_https_body(response, start, limits)?
            }
        };
        let result=decode_rpc_response_data(&body,limits)?;
        Ok(RpcCallExchange {result,request_body:request.into_bytes(),response_body:body})
    }
}

/// Pure DATA from the sole native JsonSeed/envelope owner; no provenance is issued.
pub(crate) fn decode_rpc_response_data(body:&[u8],limits:RpcLimits)->Result<Value,RpcError> {
    let limits=limits.validate()?;
    if body.len()>limits.max_body_bytes {return Err(RpcError::LimitExceeded);}
    let mut deserializer = serde_json::Deserializer::from_slice(&body);
    let value = JsonSeed(0)
        .deserialize(&mut deserializer)
        .map_err(|_| RpcError::InvalidJson)?;
    deserializer.end().map_err(|_| RpcError::InvalidJson)?;
    let value = object(&value, &["jsonrpc", "id", "result", "error"])?;
    if field(value, "jsonrpc")?.as_str() != Some("2.0") || unsigned(field(value, "id")?)? != 1 {
        return Err(RpcError::InvalidResponse);
    }
    match (value.get("result"), value.get("error")) {
        (Some(result), None) => Ok(result.clone()),
        (None, Some(error)) => {
            let error = object(error, &["code", "message", "data"])?;
            let code = field(error, "code")?
                .as_i64()
                .ok_or(RpcError::InvalidResponse)?;
            field(error, "message")?
                .as_str()
                .ok_or(RpcError::InvalidResponse)?;
            Err(RpcError::Remote(code))
        }
        _ => Err(RpcError::InvalidResponse),
    }
}

// Private output of the sole concrete exchange and JSON envelope decoder.
// It cannot be issued from an AccountSnapshot or caller-supplied response DTO.
struct RpcCallExchange {
    result: Value,
    request_body: Vec<u8>,
    response_body: Vec<u8>,
}

fn devnet_method_limits(mut limits: RpcLimits, method: &str) -> RpcLimits {
    // The archive receipt budget must not enlarge account/control responses.
    let cap = match method {
        "getTransaction" | "getBlock" => 8_388_608,
        _ => 1_048_576,
    };
    limits.max_body_bytes = limits.max_body_bytes.min(cap);
    limits
}

fn https_error(error: reqwest::Error) -> RpcError {
    if error.is_timeout() {
        RpcError::Timeout
    } else {
        RpcError::Io
    }
}

fn bounded_https_body(
    mut response: reqwest::blocking::Response,
    start: Instant,
    limits: RpcLimits,
) -> Result<Vec<u8>, RpcError> {
    remaining(start, limits.exchange_timeout)?;
    let declared = https_response_length(
        response.url().as_str(),
        response.status().as_u16(),
        response.headers(),
        limits,
    )?;
    read_https_body(&mut response, start, limits, declared)
}

// Reqwest owns TLS and HTTP decoding; these controls bound the admitted headers
// and decoded Read segments, not the number of original wire chunk frames.
fn https_response_length(
    url: &str,
    status: u16,
    headers: &reqwest::header::HeaderMap,
    limits: RpcLimits,
) -> Result<Option<usize>, RpcError> {
    if url != "https://api.devnet.solana.com/" {
        return Err(RpcError::InvalidEndpoint);
    }
    let mut header_bytes = 64usize;
    for (name, value) in headers {
        header_bytes = header_bytes
            .checked_add(name.as_str().len())
            .and_then(|size| size.checked_add(value.as_bytes().len() + 4))
            .ok_or(RpcError::LimitExceeded)?;
    }
    if header_bytes > limits.max_header_bytes {
        return Err(RpcError::LimitExceeded);
    }
    for name in [
        reqwest::header::CONTENT_LENGTH,
        reqwest::header::TRANSFER_ENCODING,
        reqwest::header::CONTENT_TYPE,
        reqwest::header::CONTENT_ENCODING,
    ] {
        if headers.get_all(name).iter().count() > 1 {
            return Err(RpcError::HttpFraming);
        }
    }
    if headers.contains_key(reqwest::header::CONTENT_LENGTH)
        && headers.contains_key(reqwest::header::TRANSFER_ENCODING)
    {
        return Err(RpcError::HttpFraming);
    }
    if headers
        .get(reqwest::header::CONTENT_ENCODING)
        .is_some_and(|value| value.as_bytes() != b"identity")
    {
        return Err(RpcError::HttpFraming);
    }
    if headers
        .get(reqwest::header::TRANSFER_ENCODING)
        .is_some_and(|value| value.as_bytes() != b"chunked")
    {
        return Err(RpcError::HttpFraming);
    }
    if status != 200 {
        return Err(RpcError::HttpStatus(status));
    }
    let content_type = headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .ok_or(RpcError::HttpFraming)?;
    if content_type != "application/json" && content_type != "application/json; charset=utf-8" {
        return Err(RpcError::HttpFraming);
    }
    let declared = headers
        .get(reqwest::header::CONTENT_LENGTH)
        .map(|value| {
            let text = value.to_str().map_err(|_| RpcError::HttpFraming)?;
            let size = text.parse::<usize>().map_err(|_| RpcError::HttpFraming)?;
            if size.to_string() != text {
                return Err(RpcError::HttpFraming);
            }
            if size > limits.max_body_bytes {
                return Err(RpcError::LimitExceeded);
            }
            Ok(size)
        })
        .transpose()?;
    Ok(declared)
}

fn read_https_body(
    reader: &mut impl Read,
    start: Instant,
    limits: RpcLimits,
    declared: Option<usize>,
) -> Result<Vec<u8>, RpcError> {
    let mut body = Vec::new();
    let mut chunk = [0u8; 32768];
    let mut reads = 0usize;
    loop {
        remaining(start, limits.exchange_timeout)?;
        let length = reader.read(&mut chunk).map_err(io_error)?;
        if length == 0 {
            break;
        }
        reads += 1;
        if reads > limits.max_chunks || length > limits.max_body_bytes - body.len() {
            return Err(RpcError::LimitExceeded);
        }
        body.extend_from_slice(&chunk[..length]);
    }
    remaining(start, limits.exchange_timeout)?;
    if declared.is_some_and(|length| length != body.len()) {
        return Err(RpcError::HttpFraming);
    }
    Ok(body)
}

fn transaction_receipt_params(signature: &SignatureBytes, commitment: &Commitment) -> Result<Value, RpcError> {
    Ok(json!([bs58::encode(signature).into_string(), receipt_config(commitment)?]))
}
fn block_receipt_params(slot: u64, commitment: &Commitment) -> Result<Value, RpcError> {
    let mut config = receipt_config(commitment)?;
    config["transactionDetails"] = json!("full");
    // Match getTransaction's complete metadata view for strict receipt admission.
    config["rewards"] = json!(true);
    Ok(json!([slot, config]))
}
fn signature_page_params(address: &PubkeyBytes, config: SignaturePageConfig, commitment: &Commitment) -> Result<Value, RpcError> {
    let name = commitment_name(commitment)?;
    if !(1..=1000).contains(&config.limit) {
        return Err(RpcError::InvalidInput);
    }
    let mut options = json!({"commitment":name,"minContextSlot":config.min_context_slot,"limit":config.limit});
    for (name, cursor) in [("before", config.before), ("until", config.until)] {
        if let Some(cursor) = cursor {
            options[name] = json!(bs58::encode(cursor).into_string());
        }
    }
    Ok(json!([bs58::encode(address).into_string(), options]))
}
fn program_accounts_params(program: &PubkeyBytes, min_context_slot: u64) -> Value {
    json!([bs58::encode(program).into_string(), {"commitment":"finalized","minContextSlot":min_context_slot,"encoding":"base64","withContext":true}])
}

fn decode_transaction_receipt(result: Value, signature: &SignatureBytes) -> Result<Option<Value>, RpcError> {
        if result.is_null() {
            return Ok(None);
        }
        let receipt = result.as_object().ok_or(RpcError::InvalidResponse)?;
        unsigned(field(receipt, "slot")?)?;
        validate_receipt_transaction(receipt, Some(signature))?;
        if field(receipt, "meta")?.is_null() {
            return Ok(None);
        }
        Ok(Some(result))
    }

fn decode_block_receipt(result: Value, slot: u64) -> Result<Option<Value>, RpcError> {
        if result.is_null() {
            return Ok(None);
        }
        let block = result.as_object().ok_or(RpcError::InvalidResponse)?;
        if block.get("slot").is_some_and(|v| v.as_u64() != Some(slot)) {
            return Err(RpcError::InvalidResponse);
        }
        decode_base58::<32>(field(block, "blockhash")?)?;
        decode_base58::<32>(field(block, "previousBlockhash")?)?;
        if unsigned(field(block, "parentSlot")?)? >= slot {
            return Err(RpcError::InvalidResponse);
        }
        nullable_time(field(block, "blockTime")?)?;
        let transactions = field(block, "transactions")?
            .as_array()
            .ok_or(RpcError::InvalidResponse)?;
        let mut seen = BTreeSet::new();
        let mut unresolved = false;
        for transaction in transactions {
            let transaction = transaction.as_object().ok_or(RpcError::InvalidResponse)?;
            let signature = validate_receipt_transaction(transaction, None)?;
            if !seen.insert(signature) {
                return Err(RpcError::InvalidResponse);
            }
            unresolved |= field(transaction, "meta")?.is_null();
        }
        if unresolved {
            return Ok(None);
        }
        Ok(Some(result))
    }

fn decode_signature_page(result: &Value, config: SignaturePageConfig, commitment: &Commitment) -> Result<Vec<AddressSignature>, RpcError> {
        let values = result.as_array().ok_or(RpcError::InvalidResponse)?;
        if values.len() > config.limit {
            return Err(RpcError::InvalidResponse);
        }
        let mut seen = BTreeSet::new();
        let mut previous = u64::MAX;
        let mut entries = Vec::with_capacity(values.len());
        for value in values {
            let value = value.as_object().ok_or(RpcError::InvalidResponse)?;
            let signature = decode_base58(field(value, "signature")?)?;
            let slot = unsigned(field(value, "slot")?)?;
            if slot > previous
                || !seen.insert(signature)
                || Some(signature) == config.before
                || Some(signature) == config.until
            {
                return Err(RpcError::InvalidResponse);
            }
            previous = slot;
            let confirmation_status = match field(value, "confirmationStatus")? {
                Value::Null => None,
                Value::String(s) if s == "finalized" => Some(Commitment::Finalized),
                Value::String(s) if s == "confirmed" && *commitment == Commitment::Confirmed => {
                    Some(Commitment::Confirmed)
                }
                _ => return Err(RpcError::InvalidResponse),
            };
            entries.push(AddressSignature {
                signature,
                slot,
                err: parse_transaction_error(value)?,
                block_time: nullable_time(field(value, "blockTime")?)?,
                confirmation_status,
            });
        }
        Ok(entries)
    }

fn receipt_config(commitment: &Commitment) -> Result<Value, RpcError> {
    let commitment = commitment_name(commitment)?;
    Ok(json!({"commitment":commitment,"encoding":"json","maxSupportedTransactionVersion":1}))
}
fn commitment_name(commitment: &Commitment) -> Result<&'static str, RpcError> {
    Ok(match commitment {
        Commitment::Confirmed => "confirmed",
        Commitment::Finalized => "finalized",
        Commitment::Processed => return Err(RpcError::InvalidInput),
    })
}
fn nullable_time(value: &Value) -> Result<Option<i64>, RpcError> {
    if value.is_null() {
        Ok(None)
    } else {
        value.as_i64().map(Some).ok_or(RpcError::InvalidResponse)
    }
}
fn validate_receipt_transaction(
    receipt: &Map<String, Value>,
    expected: Option<&SignatureBytes>,
) -> Result<SignatureBytes, RpcError> {
    let version = field(receipt, "version")?;
    if version.as_str() != Some("legacy") && !matches!(version.as_u64(), Some(0 | 1)) {
        return Err(RpcError::InvalidResponse);
    }
    let transaction = field(receipt, "transaction")?
        .as_object()
        .ok_or(RpcError::InvalidResponse)?;
    field(transaction, "message")?
        .as_object()
        .ok_or(RpcError::InvalidResponse)?;
    let signatures = field(transaction, "signatures")?
        .as_array()
        .ok_or(RpcError::InvalidResponse)?;
    if signatures.is_empty() || signatures.len() > 64 {
        return Err(RpcError::InvalidResponse);
    }
    let mut seen = BTreeSet::new();
    for value in signatures {
        if !seen.insert(decode_base58::<64>(value)?) {
            return Err(RpcError::InvalidResponse);
        }
    }
    let signature = decode_base58(&signatures[0])?;
    if expected.is_some_and(|expected| expected != &signature) {
        return Err(RpcError::InvalidResponse);
    }
    let meta = field(receipt, "meta")?;
    if !meta.is_null() {
        parse_transaction_error(meta.as_object().ok_or(RpcError::InvalidResponse)?)?;
    }
    if let Some(time) = receipt.get("blockTime") {
        nullable_time(time)?;
    }
    Ok(signature)
}

fn finalized_config(min_context_slot: u64) -> Value {
    json!([{"commitment":"finalized","minContextSlot":min_context_slot}])
}

fn object<'a>(value: &'a Value, allowed: &[&str]) -> Result<&'a Map<String, Value>, RpcError> {
    let object = value.as_object().ok_or(RpcError::InvalidResponse)?;
    if object.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(RpcError::InvalidResponse);
    }
    Ok(object)
}
fn field<'a>(value: &'a Map<String, Value>, key: &str) -> Result<&'a Value, RpcError> {
    value.get(key).ok_or(RpcError::InvalidResponse)
}
fn unsigned(value: &Value) -> Result<u64, RpcError> {
    value.as_u64().ok_or(RpcError::InvalidResponse)
}
fn response_context(result: &Value, minimum: u64) -> Result<(u64, &Value), RpcError> {
    let result = object(result, &["context", "value"])?;
    let context = object(field(result, "context")?, &["slot", "apiVersion"])?;
    if let Some(version) = context.get("apiVersion") {
        version.as_str().ok_or(RpcError::InvalidResponse)?;
    }
    let slot = unsigned(field(context, "slot")?)?;
    if slot < minimum {
        return Err(RpcError::StaleContext);
    }
    Ok((slot, field(result, "value")?))
}
fn decode_base58<const N: usize>(value: &Value) -> Result<[u8; N], RpcError> {
    let encoded = value.as_str().ok_or(RpcError::InvalidResponse)?;
    if encoded.is_empty() || encoded.len() > N * 2 {
        return Err(RpcError::InvalidResponse);
    }
    let mut result = [0; N];
    let length = bs58::decode(encoded)
        .onto(&mut result)
        .map_err(|_| RpcError::InvalidResponse)?;
    if length != N || bs58::encode(result).into_string() != encoded {
        return Err(RpcError::InvalidResponse);
    }
    Ok(result)
}

fn parse_status(value: &Value, context_slot: u64) -> Result<SignatureStatus, RpcError> {
    let value = object(
        value,
        &[
            "slot",
            "confirmations",
            "confirmationStatus",
            "err",
            "status",
        ],
    )?;
    let slot = unsigned(field(value, "slot")?)?;
    if slot > context_slot {
        return Err(RpcError::InvalidResponse);
    }
    let confirmations = match field(value, "confirmations")? {
        Value::Null => None,
        value => Some(unsigned(value)?),
    };
    let commitment = match value.get("confirmationStatus") {
        None | Some(Value::Null) => None,
        Some(Value::String(value)) => Some(match value.as_str() {
            "processed" => Commitment::Processed,
            "confirmed" => Commitment::Confirmed,
            "finalized" => Commitment::Finalized,
            _ => return Err(RpcError::InvalidResponse),
        }),
        _ => return Err(RpcError::InvalidResponse),
    };
    if commitment == Some(Commitment::Finalized) && confirmations.is_some() {
        return Err(RpcError::InvalidResponse);
    }
    Ok(SignatureStatus {
        slot,
        confirmations,
        commitment,
        error: parse_transaction_error(value)?,
    })
}

fn parse_transaction_error(
    value: &Map<String, Value>,
) -> Result<Option<TransactionFailure>, RpcError> {
    let error_value = field(value, "err")?;
    let error = if error_value.is_null() {
        None
    } else {
        let valid_tag = |tag: &str| {
            !tag.is_empty()
                && tag.len() <= 128
                && tag
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        };
        let valid = match error_value {
            Value::String(tag) => valid_tag(tag),
            Value::Object(value) => value.len() == 1 && value.keys().all(|tag| valid_tag(tag)),
            _ => false,
        };
        if !valid {
            return Err(RpcError::InvalidResponse);
        }
        Some(TransactionFailure(error_value.clone()))
    };
    if let Some(status) = value.get("status") {
        let status = object(status, &["Ok", "Err"])?;
        let consistent = match (status.get("Ok"), status.get("Err"), &error) {
            (Some(Value::Null), None, None) => true,
            (None, Some(value), Some(error)) => value == error.value(),
            _ => false,
        };
        if !consistent {
            return Err(RpcError::InvalidResponse);
        }
    }
    Ok(error)
}

fn io_error(error: std::io::Error) -> RpcError {
    match error.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => RpcError::Timeout,
        _ => RpcError::Io,
    }
}
fn remaining(start: Instant, budget: Duration) -> Result<Duration, RpcError> {
    budget
        .checked_sub(start.elapsed())
        .filter(|left| !left.is_zero())
        .ok_or(RpcError::Timeout)
}

struct Exchange {
    stream: TcpStream,
    start: Instant,
    limits: RpcLimits,
}
impl Exchange {
    fn read(&mut self, bytes: &mut [u8]) -> Result<usize, RpcError> {
        let timeout =
            remaining(self.start, self.limits.exchange_timeout)?.min(self.limits.read_timeout);
        self.stream
            .set_read_timeout(Some(timeout))
            .map_err(io_error)?;
        let result = self.stream.read(bytes).map_err(io_error)?;
        remaining(self.start, self.limits.exchange_timeout)?;
        Ok(result)
    }
    fn write_all(&mut self, mut bytes: &[u8]) -> Result<(), RpcError> {
        while !bytes.is_empty() {
            let timeout =
                remaining(self.start, self.limits.exchange_timeout)?.min(self.limits.write_timeout);
            self.stream
                .set_write_timeout(Some(timeout))
                .map_err(io_error)?;
            let written = self.stream.write(bytes).map_err(io_error)?;
            if written == 0 {
                return Err(RpcError::Io);
            }
            bytes = &bytes[written..];
        }
        remaining(self.start, self.limits.exchange_timeout)?;
        Ok(())
    }
    fn exact(&mut self, mut bytes: &mut [u8]) -> Result<(), RpcError> {
        while !bytes.is_empty() {
            let read = self.read(bytes)?;
            if read == 0 {
                return Err(RpcError::HttpFraming);
            }
            bytes = &mut bytes[read..];
        }
        Ok(())
    }
    fn line(&mut self, limit: usize) -> Result<Vec<u8>, RpcError> {
        let mut line = Vec::new();
        loop {
            if line.len() >= limit {
                return Err(RpcError::LimitExceeded);
            }
            let mut byte = [0];
            self.exact(&mut byte)?;
            line.push(byte[0]);
            if byte[0] == b'\n' {
                if !line.ends_with(b"\r\n") {
                    return Err(RpcError::HttpFraming);
                }
                line.truncate(line.len() - 2);
                return Ok(line);
            }
        }
    }
    fn response(&mut self) -> Result<Vec<u8>, RpcError> {
        let status = self.line(self.limits.max_header_bytes)?;
        let mut consumed = status.len() + 2;
        if !status.is_ascii() || status.iter().any(|byte| byte.is_ascii_control()) {
            return Err(RpcError::HttpFraming);
        }
        let status = std::str::from_utf8(&status).map_err(|_| RpcError::HttpFraming)?;
        let mut fields = status.splitn(3, ' ');
        if !matches!(fields.next(), Some("HTTP/1.1" | "HTTP/1.0")) {
            return Err(RpcError::HttpFraming);
        }
        let code = fields.next().ok_or(RpcError::HttpFraming)?;
        if code.len() != 3
            || !code.bytes().all(|byte| byte.is_ascii_digit())
            || fields.next().is_none()
        {
            return Err(RpcError::HttpFraming);
        }
        let code = code.parse::<u16>().map_err(|_| RpcError::HttpFraming)?;
        if code != 200 {
            return Err(RpcError::HttpStatus(code));
        }
        let mut names = BTreeSet::new();
        let mut length = None;
        let mut chunked = false;
        loop {
            let available = self
                .limits
                .max_header_bytes
                .checked_sub(consumed)
                .ok_or(RpcError::LimitExceeded)?;
            let line = self.line(available)?;
            consumed += line.len() + 2;
            if line.is_empty() {
                break;
            }
            if names.len() >= 128
                || !line.is_ascii()
                || line.iter().any(|byte| byte.is_ascii_control())
            {
                return Err(RpcError::HttpFraming);
            }
            let line = std::str::from_utf8(&line).map_err(|_| RpcError::HttpFraming)?;
            let (name, value) = line.split_once(':').ok_or(RpcError::HttpFraming)?;
            if name.is_empty() || !name.bytes().all(header_token) {
                return Err(RpcError::HttpFraming);
            }
            let name = name.to_ascii_lowercase();
            if !names.insert(name.clone()) {
                return Err(RpcError::HttpFraming);
            }
            let value = value.trim_matches(' ');
            match name.as_str() {
                "content-length" => {
                    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                        return Err(RpcError::HttpFraming);
                    }
                    let parsed = value.parse::<usize>().map_err(|_| RpcError::HttpFraming)?;
                    if parsed.to_string() != value {
                        return Err(RpcError::HttpFraming);
                    }
                    if parsed > self.limits.max_body_bytes {
                        return Err(RpcError::LimitExceeded);
                    }
                    length = Some(parsed);
                }
                "transfer-encoding" => {
                    if !value.eq_ignore_ascii_case("chunked") {
                        return Err(RpcError::HttpFraming);
                    }
                    chunked = true;
                }
                "content-encoding" => return Err(RpcError::HttpFraming),
                _ => {}
            }
        }
        let body = match (length, chunked) {
            (Some(length), false) => {
                let mut body = vec![0; length];
                self.exact(&mut body)?;
                body
            }
            (None, true) => self.chunks()?,
            _ => return Err(RpcError::HttpFraming),
        };
        // Connection:close makes EOF the framing boundary; trailing bytes fail.
        if self.read(&mut [0])? != 0 {
            return Err(RpcError::HttpFraming);
        }
        Ok(body)
    }
    fn chunks(&mut self) -> Result<Vec<u8>, RpcError> {
        let mut body = Vec::new();
        let mut chunks = 0;
        loop {
            let line = self.line(32)?;
            if line.is_empty() || !line.iter().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(RpcError::HttpFraming);
            }
            let size = usize::from_str_radix(
                std::str::from_utf8(&line).map_err(|_| RpcError::HttpFraming)?,
                16,
            )
            .map_err(|_| RpcError::HttpFraming)?;
            if size == 0 {
                if !self.line(2)?.is_empty() {
                    return Err(RpcError::HttpFraming);
                }
                return Ok(body);
            }
            chunks += 1;
            if chunks > self.limits.max_chunks {
                return Err(RpcError::LimitExceeded);
            }
            let end = body
                .len()
                .checked_add(size)
                .ok_or(RpcError::LimitExceeded)?;
            if end > self.limits.max_body_bytes {
                return Err(RpcError::LimitExceeded);
            }
            let old = body.len();
            body.resize(end, 0);
            self.exact(&mut body[old..])?;
            let mut suffix = [0; 2];
            self.exact(&mut suffix)?;
            if suffix != *b"\r\n" {
                return Err(RpcError::HttpFraming);
            }
        }
    }
}
fn header_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

// serde_json::Value would silently overwrite repeated keys. This single JSON
// decoder keeps exact integer variants and refuses repeats at every depth.
struct JsonSeed(u8);
impl<'de> DeserializeSeed<'de> for JsonSeed {
    type Value = Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        if self.0 >= 32 {
            return Err(serde::de::Error::custom("JSON depth bound"));
        }
        deserializer.deserialize_any(JsonVisitor(self.0))
    }
}
struct JsonVisitor(u8);
impl<'de> Visitor<'de> for JsonVisitor {
    type Value = Value;
    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("bounded JSON")
    }
    fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }
    fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }
    fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Value, E> {
        Ok(Value::Number(value.into()))
    }
    fn visit_f64<E: serde::de::Error>(self, value: f64) -> Result<Value, E> {
        Number::from_f64(value)
            .map(Value::Number)
            .ok_or_else(|| E::custom("finite number required"))
    }
    fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Value, E> {
        Ok(Value::String(value.to_owned()))
    }
    fn visit_string<E: serde::de::Error>(self, value: String) -> Result<Value, E> {
        Ok(Value::String(value))
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_none<E: serde::de::Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element_seed(JsonSeed(self.0 + 1))? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut values = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            if values.contains_key(&key) {
                return Err(serde::de::Error::custom("duplicate JSON field"));
            }
            values.insert(key, map.next_value_seed(JsonSeed(self.0 + 1))?);
        }
        Ok(Value::Object(values))
    }
}

#[cfg(test)]
mod selected_raw_data_codec_controls {
    use super::*;
    #[test] fn raw_owner_account_parity() {
        let body=br#"{"jsonrpc":"2.0","id":1,"result":{"context":{"slot":100},"value":[null,null]}}"#;
        let result=decode_rpc_response_data(body,RpcLimits::default()).expect("SELECTED_RPC_RAW_DATA_REQUIRED");
        let snapshot=decode_multiple_accounts_data(&result,&[[5;32],[6;32]],100,RpcLimits::default()).unwrap();
        assert_eq!(snapshot.context_slot,100);assert_eq!(snapshot.accounts,vec![None,None]);
        assert_eq!(result["context"]["slot"],100);assert_eq!(result["value"],json!([null,null]));
    }
    #[test] fn raw_remote_error_and_envelope_branches() {
        assert_eq!(decode_rpc_response_data(br#"{"jsonrpc":"2.0","id":1,"error":{"code":-32002,"message":"fixed","data":null}}"#,RpcLimits::default()),Err(RpcError::Remote(-32002)));
        for body in [br#"{"jsonrpc":"2.0","id":1}"#.as_slice(),
            br#"{"jsonrpc":"2.0","id":1,"result":null,"error":{"code":0,"message":"fixed"}}"#.as_slice(),
            br#"{"jsonrpc":"2.0","id":2,"result":null}"#.as_slice(),
            br#"{"jsonrpc":"2.0","id":1,"error":{"code":"bad","message":"fixed"}}"#.as_slice(),
            br#"{"jsonrpc":"2.0","id":1,"error":{"code":0,"message":null}}"#.as_slice(),
            br#"{"jsonrpc":"2.0","id":1,"result":null,"extra":0}"#.as_slice()] {
            assert_eq!(decode_rpc_response_data(body,RpcLimits::default()),Err(RpcError::InvalidResponse));
        }
    }
    #[test] fn raw_duplicate_and_trailing_refusal() {
        for body in [br#"{"jsonrpc":"2.0","id":1,"id":1,"result":null}"#.as_slice(),
            br#"{"jsonrpc":"2.0","id":1,"result":{"k":0,"k":1}}"#.as_slice(),
            br#"{"jsonrpc":"2.0","id":1,"result":null}{}"#.as_slice(),b"{"] {
            assert_eq!(decode_rpc_response_data(body,RpcLimits::default()),Err(RpcError::InvalidJson));
        }
    }
    #[test] fn raw_exact_integer_variants() {
        let result=decode_rpc_response_data(br#"{"jsonrpc":"2.0","id":1,"result":[18446744073709551615,-9223372036854775808,1.25]}"#,RpcLimits::default()).unwrap();
        assert_eq!(result[0].as_u64(),Some(u64::MAX));assert_eq!(result[1].as_i64(),Some(i64::MIN));assert_eq!(result[2].as_f64(),Some(1.25));
    }
    #[test] fn raw_existing_depth_boundary() {
        let make=|n:usize|format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}0{}}}","[".repeat(n),"]".repeat(n));
        assert!(decode_rpc_response_data(make(30).as_bytes(),RpcLimits::default()).is_ok());
        assert_eq!(decode_rpc_response_data(make(31).as_bytes(),RpcLimits::default()),Err(RpcError::InvalidJson));
    }
    #[test] fn raw_caps_and_limits_before_parser() {
        let body=br#"{"jsonrpc":"2.0","id":1,"result":null}"#;
        let at=RpcLimits {max_body_bytes:body.len(),max_account_data_bytes:body.len(),..RpcLimits::default()};
        assert!(decode_rpc_response_data(body,at).is_ok());
        let mut over=body.to_vec();over.push(b' ');assert_eq!(decode_rpc_response_data(&over,at),Err(RpcError::LimitExceeded));
        let invalid=RpcLimits {max_body_bytes:0,..RpcLimits::default()};assert_eq!(decode_rpc_response_data(b"not json",invalid),Err(RpcError::InvalidLimits));
    }
}

#[cfg(test)]
mod https_body_controls {
    use super::*;
    use reqwest::header::{
        HeaderMap, HeaderValue, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_TYPE, TRANSFER_ENCODING,
    };
    use std::io::Cursor;

    #[test]
    fn devnet_big_receipt_budget_does_not_expand_account_or_control_responses() {
        let configured = RpcLimits {
            max_body_bytes: 8_388_608,
            max_account_data_bytes: 1_048_576,
            ..RpcLimits::default()
        };
        for method in [
            "getMultipleAccounts",
            "getProgramAccounts",
            "getGenesisHash",
            "getSlot",
        ] {
            let limits = devnet_method_limits(configured, method);
            assert_eq!(limits.max_body_bytes, 1_048_576);
            let mut h = headers();
            h.insert(CONTENT_LENGTH, HeaderValue::from_static("1048577"));
            assert_eq!(admit(&h, limits), Err(RpcError::LimitExceeded));
        }
        for method in ["getTransaction", "getBlock"] {
            let limits = devnet_method_limits(configured, method);
            assert_eq!(limits.max_body_bytes, 8_388_608);
            let mut h = headers();
            h.insert(CONTENT_LENGTH, HeaderValue::from_static("1048577"));
            assert_eq!(admit(&h, limits), Ok(Some(1_048_577)));
        }
        let small = RpcLimits {
            max_body_bytes: 1024,
            ..RpcLimits::default()
        };
        assert_eq!(devnet_method_limits(small, "getBlock").max_body_bytes, 1024);
        assert_eq!(
            devnet_method_limits(small, "getMultipleAccounts").max_body_bytes,
            1024
        );
    }

    fn headers() -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers
    }
    fn admit(headers: &HeaderMap, limits: RpcLimits) -> Result<Option<usize>, RpcError> {
        https_response_length("https://api.devnet.solana.com/", 200, headers, limits)
    }
    #[test]
    fn https_fixed_endpoint_status_and_json_content_are_mandatory() {
        let h = headers();
        assert_eq!(admit(&h, RpcLimits::default()), Ok(None));
        assert_eq!(
            https_response_length("https://evil.example/", 200, &h, RpcLimits::default()),
            Err(RpcError::InvalidEndpoint)
        );
        assert_eq!(
            https_response_length(
                "https://api.devnet.solana.com/",
                302,
                &h,
                RpcLimits::default()
            ),
            Err(RpcError::HttpStatus(302))
        );
        assert_eq!(
            admit(&HeaderMap::new(), RpcLimits::default()),
            Err(RpcError::HttpFraming)
        );
        for value in [
            "text/html",
            "application/json; charset=ascii",
            "application/json, text/html",
        ] {
            let mut bad = h.clone();
            bad.insert(CONTENT_TYPE, HeaderValue::from_str(value).unwrap());
            assert_eq!(
                admit(&bad, RpcLimits::default()),
                Err(RpcError::HttpFraming)
            );
        }
    }
    #[test]
    fn https_duplicate_framing_and_encoded_bodies_are_refused() {
        for name in [
            CONTENT_TYPE,
            CONTENT_LENGTH,
            TRANSFER_ENCODING,
            CONTENT_ENCODING,
        ] {
            let mut bad = headers();
            bad.remove(&name);
            bad.append(&name, HeaderValue::from_static("1"));
            bad.append(&name, HeaderValue::from_static("1"));
            assert_eq!(
                admit(&bad, RpcLimits::default()),
                Err(RpcError::HttpFraming)
            );
        }
        let mut bad = headers();
        bad.insert(CONTENT_LENGTH, HeaderValue::from_static("1"));
        bad.insert(TRANSFER_ENCODING, HeaderValue::from_static("chunked"));
        assert_eq!(
            admit(&bad, RpcLimits::default()),
            Err(RpcError::HttpFraming)
        );
        for (name, value) in [
            (CONTENT_ENCODING, "gzip"),
            (TRANSFER_ENCODING, "gzip, chunked"),
        ] {
            let mut bad = headers();
            bad.insert(name, HeaderValue::from_static(value));
            assert_eq!(
                admit(&bad, RpcLimits::default()),
                Err(RpcError::HttpFraming)
            );
        }
    }
    #[test]
    fn https_declared_length_and_header_budget_are_bounded() {
        for length in ["01", "+1", "-1", "1, 1", "184467440737095516160"] {
            let mut bad = headers();
            bad.insert(CONTENT_LENGTH, HeaderValue::from_str(length).unwrap());
            assert_eq!(
                admit(&bad, RpcLimits::default()),
                Err(RpcError::HttpFraming)
            );
        }
        let mut bad = headers();
        bad.insert(CONTENT_LENGTH, HeaderValue::from_static("1048577"));
        assert_eq!(
            admit(&bad, RpcLimits::default()),
            Err(RpcError::LimitExceeded)
        );
        let mut limits = RpcLimits::default();
        limits.max_header_bytes = 64;
        assert_eq!(admit(&headers(), limits), Err(RpcError::LimitExceeded));
        let mut good = headers();
        good.insert(CONTENT_LENGTH, HeaderValue::from_static("2"));
        assert_eq!(admit(&good, RpcLimits::default()), Ok(Some(2)));
    }
    struct OneByte(Cursor<Vec<u8>>);
    impl Read for OneByte {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(&mut buf[..1])
        }
    }
    #[test]
    fn https_decoded_body_is_bounded_and_length_checked() {
        let limits = RpcLimits::default();
        assert_eq!(
            read_https_body(&mut Cursor::new(b"{}"), Instant::now(), limits, Some(2)),
            Ok(b"{}".to_vec())
        );
        assert_eq!(
            read_https_body(&mut Cursor::new(b"{}"), Instant::now(), limits, Some(3)),
            Err(RpcError::HttpFraming)
        );
        let mut small = limits;
        small.max_body_bytes = 1;
        assert_eq!(
            read_https_body(&mut Cursor::new(b"{}"), Instant::now(), small, None),
            Err(RpcError::LimitExceeded)
        );
        small.max_body_bytes = 10;
        small.max_chunks = 1;
        assert_eq!(
            read_https_body(
                &mut OneByte(Cursor::new(b"{}".to_vec())),
                Instant::now(),
                small,
                None
            ),
            Err(RpcError::LimitExceeded)
        );
        assert_eq!(
            read_https_body(
                &mut Cursor::new(b"{}"),
                Instant::now() - Duration::from_secs(4),
                limits,
                None
            ),
            Err(RpcError::Timeout)
        );
    }
}

#[cfg(test)]
pub(crate) mod native_terminal_tests {
    use super::*;
    use crate::indexer::{decode_receipt, run::read_native_receipt, transaction::{decode_packet_bound_legacy_receipt, decode_transaction}};
    use market_client::transaction::{restore_legacy_transaction, CheckedLegacyTransaction};
    use solana_hash::Hash;
    use solana_keypair::Keypair;
    use solana_message::{compiled_instruction::CompiledInstruction, Address, Message, MessageHeader};
    use solana_signer::Signer;
    use solana_transaction::Transaction;
    use std::net::TcpListener;
    use std::sync::{atomic::{AtomicBool, Ordering}, mpsc, Arc};
    use std::thread::{self, JoinHandle};

    const SLOT: u64 = 42;
    const CONTEXT: u64 = 50;
    const GENESIS: [u8; 32] = [11; 32];
    fn program() -> [u8; 32] { market_client::ID.to_bytes() }
    fn b(bytes: &[u8]) -> String { bs58::encode(bytes).into_string() }
    fn packet() -> CheckedLegacyTransaction {
        // Public synthetic RAM seed, never a keyfile or provider input.
        let payer = Keypair::new_from_array([21; 32]);
        let message = Message {
            header: MessageHeader { num_required_signatures: 1, num_readonly_signed_accounts: 0, num_readonly_unsigned_accounts: 1 },
            account_keys: vec![payer.pubkey(), Address::new_from_array([8; 32]), Address::new_from_array(program())],
            recent_blockhash: Hash::new_from_array([9; 32]),
            instructions: vec![CompiledInstruction { program_id_index: 2, accounts: vec![1, 0], data: vec![41, 42] }],
        };
        let hash = message.recent_blockhash;
        let mut tx = Transaction::new_unsigned(message);
        tx.try_sign(&[&payer], hash).unwrap();
        tx.verify().unwrap();
        restore_legacy_transaction(&bincode::serialize(&tx).unwrap(), &tx.message).unwrap()
    }
    fn signature(p: &CheckedLegacyTransaction) -> SignatureBytes { p.signature().as_ref().try_into().unwrap() }
    pub(crate) fn raw(p: &CheckedLegacyTransaction, error: Value) -> Value {
        let tx = p.transaction(); let m = &tx.message;
        json!({"slot":SLOT,"blockTime":123,"version":"legacy",
          "transaction":{"signatures":tx.signatures.iter().map(|s|b(s.as_ref())).collect::<Vec<_>>(),
            "message":{"header":{"numRequiredSignatures":m.header.num_required_signatures,
              "numReadonlySignedAccounts":m.header.num_readonly_signed_accounts,"numReadonlyUnsignedAccounts":m.header.num_readonly_unsigned_accounts},
              "accountKeys":m.account_keys.iter().map(|k|b(k.as_ref())).collect::<Vec<_>>(),"recentBlockhash":b(m.recent_blockhash.as_ref()),
              "instructions":m.instructions.iter().map(|i|json!({"programIdIndex":i.program_id_index,"accounts":i.accounts,"data":b(&i.data),"stackHeight":null})).collect::<Vec<_>>() }},
          "meta":{"err":error,"innerInstructions":[],"loadedAddresses":{"writable":[],"readonly":[]}}})
    }
    pub(crate) fn block(raw: &Value) -> Value {
        let mut entry = raw.clone(); entry.as_object_mut().unwrap().remove("slot"); entry.as_object_mut().unwrap().remove("blockTime");
        json!({"blockhash":b(&[12;32]),"previousBlockhash":b(&[13;32]),"parentSlot":41,"blockTime":123,"transactions":[entry]})
    }
    fn status(error: Value) -> Value {
        json!({"context":{"slot":CONTEXT},"value":[{"slot":SLOT,"confirmations":null,"confirmationStatus":"finalized","err":error}]})
    }
    fn script(raw: Value, status: Value) -> Vec<(&'static str, Value)> {
        vec![("getGenesisHash",json!(b(&GENESIS))), ("getSignatureStatuses",status), ("getTransaction",raw.clone()), ("getBlock",block(&raw))]
    }
    pub(crate) struct Fixture { url: String, stop: Arc<AtomicBool>, task: JoinHandle<Vec<Value>> }
    impl Fixture {
        fn new(script: Vec<(&'static str, Value)>) -> Self { Self::with_url(|_|script) }
        pub(crate) fn with_url(build:impl FnOnce(&str)->Vec<(&'static str,Value)>)->Self {
            Self::with_listener(TcpListener::bind("127.0.0.1:0").unwrap(),build)
        }
        pub(crate) fn at_endpoint(endpoint:&str,build:impl FnOnce(&str)->Vec<(&'static str,Value)>)->Self {
            let address=endpoint.strip_prefix("http://").unwrap().trim_end_matches('/');
            Self::with_listener(TcpListener::bind(address).unwrap(),build)
        }
        pub(crate) fn with_url_bounded(build:impl FnOnce(&str)->Vec<(&'static str,Value)>, max_body_bytes:usize)->Self {
            Self::with_listener_bounded(TcpListener::bind("127.0.0.1:0").unwrap(),build,max_body_bytes)
        }
        fn with_listener(listener:TcpListener,build:impl FnOnce(&str)->Vec<(&'static str,Value)>)->Self {
            Self::with_listener_bounded(listener,build,1_048_576)
        }
        fn with_listener_bounded(listener:TcpListener,build:impl FnOnce(&str)->Vec<(&'static str,Value)>,max_body_bytes:usize)->Self {
            assert!((1..=8_388_608).contains(&max_body_bytes));
            listener.set_nonblocking(true).unwrap();
            let url = format!("http://{}/",listener.local_addr().unwrap());
            let script=build(&url);
            let stop = Arc::new(AtomicBool::new(false)); let done = stop.clone();
            let task = thread::spawn(move || {
                let start = Instant::now(); let mut requests = Vec::new();
                for (method,result) in script {
                    let mut stream = loop {
                        if done.load(Ordering::SeqCst) { return requests; }
                        assert!(start.elapsed() < Duration::from_secs(3), "fixture deadline");
                        match listener.accept() { Ok((s,_))=>break s, Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>thread::sleep(Duration::from_millis(1)), Err(e)=>panic!("{e}") }
                    };
                    stream.set_nonblocking(false).unwrap(); // Darwin accepted socket inherits listener mode.
                    stream.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
                    stream.set_write_timeout(Some(Duration::from_secs(1))).unwrap();
                    let mut header=Vec::new();
                    while !header.ends_with(b"\r\n\r\n") { let mut byte=[0];stream.read_exact(&mut byte).unwrap();header.push(byte[0]);assert!(header.len()<=8192); }
                    let header=String::from_utf8(header).unwrap(); assert!(header.starts_with("POST / HTTP/1.1\r\n"));
                    let length: usize=header.lines().find_map(|l|l.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();assert!(length<=65536);
                    let mut body=vec![0;length];stream.read_exact(&mut body).unwrap();let request:Value=serde_json::from_slice(&body).unwrap();
                    assert_eq!(request["method"],method);assert_eq!(request["id"],1);requests.push(request);
                    let body=json!({"jsonrpc":"2.0","id":1,"result":result}).to_string();assert!(body.len()<=max_body_bytes);
                    write!(stream,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
                }
                requests
            });
            Self { url, stop, task }
        }
        pub(crate) fn client(&self) -> RpcClient { self.client_with_limits(RpcLimits::default()) }
        pub(crate) fn client_with_limits(&self,limits:RpcLimits)->RpcClient {
            LoopbackRpc::new(&self.url,limits).unwrap().into_client()
        }
        pub(crate) fn finish(self) -> Vec<Value> { self.stop.store(true,Ordering::SeqCst);self.task.join().unwrap() }
    }
    fn request<'a>(f: &'a Fixture, p: &'a CheckedLegacyTransaction) -> NativeTerminalRead<'a> {
        NativeTerminalRead { endpoint:&f.url,transport:RpcTransport::Loopback,genesis:GENESIS,program:program(),floor:CONTEXT,checked:p }
    }
    fn positive(error: Value) {
        let p=packet();let raw=raw(&p,error.clone());let status=status(error.clone());
        assert!(decode_packet_bound_legacy_receipt(&raw,SLOT,&program(),&p).is_ok());
        let f=Fixture::new(script(raw.clone(),status.clone()));let c=f.client();
        let o=c.native_terminal_observation(request(&f,&p)).unwrap().unwrap();
        assert_eq!(o.status_raw(),&status);assert_eq!(o.receipt().raw,raw);assert_eq!(o.packet_binding(),p.packet_bytes());
        assert_eq!(o.context_slot(),CONTEXT);assert_eq!(o.floor(),CONTEXT);assert_eq!(o.genesis(),GENESIS);assert_eq!(o.program(),program());
        assert_eq!(o.endpoint(),f.url);assert_eq!(o.transport(),RpcTransport::Loopback);assert_eq!(o.receipt().block_ordinal,0);
        assert_eq!(o.receipt().context.commitment,Commitment::Finalized);
        assert_eq!(decode_receipt(&o.receipt().raw,&o.receipt().context).unwrap().success,error.is_null());
        let requests=f.finish();assert_eq!(requests.len(),4);
        assert_eq!(requests[1]["params"],json!([[b(&signature(&p))],{"searchTransactionHistory":true}]));
        assert_eq!(requests[2]["params"][0],b(&signature(&p)));assert_eq!(requests[2]["params"][1]["commitment"],"finalized");
        assert_eq!(requests[3]["params"][0],SLOT);
    }
    #[test] fn coherent_native_terminal_success() { positive(Value::Null); }
    #[test] fn coherent_native_terminal_error_preserves_raw() { positive(json!({"InstructionError":[0,{"Custom":7}]})); }
    #[test] fn same_native_parseable_outer_and_message_mutations_refused() {
        positive(Value::Null);
        for mutate in 0..2 {
            let p=packet();let mut raw=raw(&p,Value::Null);
            if mutate==0 { raw["transaction"]["message"]["instructions"][0]["data"]=json!(b(&[41,43])); }
            else { raw["transaction"]["message"]["recentBlockhash"]=json!(b(&[14;32])); }
            // Preserve the original first signature and coherent transaction/block.
            assert_eq!(raw["transaction"]["signatures"][0],b(&signature(&p)));
            assert!(decode_transaction(&raw,&signature(&p),SLOT,&program()).is_ok());
            assert!(decode_packet_bound_legacy_receipt(&raw,SLOT,&program(),&p).is_err());
            let f=Fixture::new(script(raw,status(Value::Null)));let c=f.client();
            assert!(c.native_terminal_observation(request(&f,&p)).is_err(),"PACKET_BOUND_TERMINAL_REQUIRED");assert_eq!(f.finish().len(),4);
        }
    }
    #[test] fn status_meta_error_mismatch_refused() {
        positive(Value::Null);
        let p=packet();let raw=raw(&p,Value::Null);let f=Fixture::new(script(raw,status(json!({"InstructionError":[0,"InvalidArgument"]}))));let c=f.client();
        assert!(c.native_terminal_observation(request(&f,&p)).is_err());assert_eq!(f.finish().len(),4);
    }
    #[test] fn request_binding_and_status_context_refused() {
        positive(Value::Null);
        for case in 0..7 {
            let p=packet();let raw=raw(&p,Value::Null);let mut s=status(Value::Null);
            if case==4 {s["context"]["slot"]=json!(CONTEXT-1);} if case==5 {s["value"][0]["slot"]=json!(CONTEXT+1);} if case==6 {s["value"][0]["slot"]=json!(SLOT+1);}
            let f=Fixture::new(script(raw,s));let c=f.client();let mut r=request(&f,&p);
            if case==0 {r.endpoint="http://127.0.0.1:1/";}if case==1 {r.transport=RpcTransport::Devnet;}if case==2 {r.genesis=[15;32];}if case==3 {r.program=[16;32];}
            let outcome=c.native_terminal_observation(r);assert!(!matches!(outcome,Ok(Some(_))));
            let requests=f.finish();assert_eq!(requests.len(),[0,0,1,0,2,2,3][case]);
        }
    }
    #[test] fn null_nonfinalized_and_unsupported_status_refused() {
        positive(Value::Null);
        for case in 0..5 {
            let p=packet();let mut s=status(Value::Null);
            match case {0=>s["value"][0]=Value::Null,1=>s["value"][0]["confirmationStatus"]=json!("confirmed"),2=>s["value"][0]["confirmations"]=json!(1),3=>s["value"][0]["confirmationStatus"]=json!("unknown"),_=>s["value"]=json!([])}
            let f=Fixture::new(script(raw(&p,Value::Null),s));let c=f.client();assert!(!matches!(c.native_terminal_observation(request(&f,&p)),Ok(Some(_))));assert_eq!(f.finish().len(),2);
        }
    }
    #[test] fn null_pruned_and_native_transaction_parse_refused() {
        positive(Value::Null);
        for case in 0..4 {
            let p=packet();let mut raw=raw(&p,Value::Null);let mut responses=script(raw.clone(),status(Value::Null));
            match case {0=>responses[2].1=Value::Null,1=>responses[3].1=Value::Null,2=>{raw["version"]=json!(1);responses[2].1=raw;},_=>{raw["meta"]=Value::Null;responses[2].1=raw;}}
            let f=Fixture::new(responses);let c=f.client();assert!(!matches!(c.native_terminal_observation(request(&f,&p)),Ok(Some(_))));assert_eq!(f.finish().len(),if matches!(case, 1 | 2) {4}else{3});
        }
    }
    #[test] fn transaction_block_crossmatch_and_unrelated_null_meta_refused() {
        positive(Value::Null);
        for case in 0..4 {
            let p=packet();let mut responses=script(raw(&p,Value::Null),status(Value::Null));
            match case {0=>responses[3].1["transactions"][0]["transaction"]["message"]["recentBlockhash"]=json!(b(&[17;32])),1=>responses[3].1["blockTime"]=json!(124),2=>responses[3].1["transactions"][0]["meta"]=Value::Null,
                _=>{let mut unrelated=responses[3].1["transactions"][0].clone();
                    unrelated["transaction"]["signatures"][0]=json!(b(&[37;64]));unrelated["meta"]=Value::Null;
                    responses[3].1["transactions"].as_array_mut().unwrap().push(unrelated);}}
            let f=Fixture::new(responses);let c=f.client();assert!(!matches!(c.native_terminal_observation(request(&f,&p)),Ok(Some(_))));assert_eq!(f.finish().len(),4);
        }
    }
    #[test] fn extraction_receipt_positive_and_negative_parity() {
        // Runner's JobWire parsing remains before delegation; exercise the sole read owner.
        let p=packet();
        for commitment in [Commitment::Confirmed,Commitment::Finalized] {
            for changed in [false,true] {
                let raw=raw(&p,Value::Null);let mut b=block(&raw);if changed {b["blockTime"]=json!(124);}
                let f=Fixture::new(vec![("getTransaction",raw.clone()),("getBlock",b)]);let c=f.client();
                let input=read_native_receipt(&c,&GENESIS,&program(),&signature(&p),SLOT,commitment,CONTEXT).unwrap();
                assert_eq!(input.is_some(),!changed);
                if let Some(input)=input {assert_eq!(input.raw,raw);assert_eq!(input.context.commitment,commitment);assert_eq!(input.context.context_slot,Some(CONTEXT));assert_eq!(input.block_ordinal,0);}
                assert_eq!(f.finish().len(),2);
            }
        }
    }
}

pub(crate) fn decode_signature_snapshot(result:&Value,expected:usize)->Result<SignatureSnapshot,RpcError> {
        let (context_slot, value) = response_context(result, 0)?;
        let values = value.as_array().ok_or(RpcError::InvalidResponse)?;
        if values.len() != expected {
            return Err(RpcError::InvalidResponse);
        }
        let statuses = values
            .iter()
            .map(|value| {
                if value.is_null() {
                    Ok(None)
                } else {
                    parse_status(value, context_slot).map(Some)
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(SignatureSnapshot {context_slot,statuses})
}

#[cfg(test)]
mod original_lifetime_controls {
    use super::*;
    use std::{net::TcpListener,thread};
    fn one<T>(response:Vec<u8>,call:impl FnOnce(RpcClient)->T)->(T,Vec<u8>) {
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();let endpoint=format!("http://{}/",listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let worker=thread::spawn(move || {
            let began=Instant::now();let mut stream=loop {match listener.accept() {
                Ok((s,_))=>break s,Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=> {
                    assert!(began.elapsed()<Duration::from_secs(5));thread::sleep(Duration::from_millis(1));},Err(e)=>panic!("accept {e}"),
            }};
            stream.set_nonblocking(false).unwrap();stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();stream.set_write_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut header=vec![];while !header.ends_with(b"\r\n\r\n") {let mut b=[0];stream.read_exact(&mut b).unwrap();header.push(b[0]);assert!(header.len()<8192);}
            let header=String::from_utf8(header).unwrap();let n:usize=header.lines().find_map(|l|l.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();
            assert!(n<=16384);let mut request=vec![0;n];stream.read_exact(&mut request).unwrap();
            stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",response.len()).as_bytes()).unwrap();stream.write_all(&response).unwrap();request
        });
        let result=call(LoopbackRpc::new(&endpoint,RpcLimits::default()).unwrap().into_client());(result,worker.join().unwrap())
    }
    #[test]
    fn original_lifetime_exact_whitespace_one_exchange_and_height_has_no_context_slot() {
        let body=format!("{{\"jsonrpc\":\"2.0\", \"id\":1, \"result\":{{\"context\":{{\"slot\":101}},\"value\":{{\"blockhash\":\"{}\",\"lastValidBlockHeight\":150}}}}}}\n",bs58::encode([21;32]).into_string()).into_bytes();
        let (latest,request)=one(body.clone(),|rpc|rpc.original_latest_blockhash(100));let latest=latest.unwrap();
        assert_eq!(latest.request_body(),request);assert_eq!(latest.response_body(),body);assert_eq!(latest.min_context_slot(),100);
        assert_eq!(latest.latest().context_slot,101);assert_eq!(latest.latest().last_valid_block_height,150);assert_eq!(latest.transport(),RpcTransport::Loopback);
        let body=b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":20}  \n".to_vec();
        let (height,request)=one(body.clone(),|rpc|rpc.original_block_height(101));let height=height.unwrap();
        assert_eq!(height.request_body(),request);assert_eq!(height.response_body(),body);assert_eq!(height.min_context_slot(),101);assert_eq!(height.height(),20);
        let value:Value=serde_json::from_slice(height.response_body()).unwrap();assert!(value["result"].is_u64());assert!(value.get("context").is_none());
    }
    #[test]
    fn original_lifetime_native_and_legacy_use_identical_decoder() {
        let body=serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,"result":{"context":{"slot":101},"value":{
            "blockhash":bs58::encode([21;32]).into_string(),"lastValidBlockHeight":150}}})).unwrap();
        let (original,a)=one(body.clone(),|rpc|rpc.original_latest_blockhash(100));let (legacy,b)=one(body,|rpc|rpc.latest_blockhash(100));
        assert_eq!(original.unwrap().latest(),&legacy.unwrap());assert_eq!(a,b);
        let body=br#"{"jsonrpc":"2.0","id":1,"result":20}"#.to_vec();
        let (original,a)=one(body.clone(),|rpc|rpc.original_block_height(100));let (legacy,b)=one(body,|rpc|rpc.block_height(100));
        assert_eq!(original.unwrap().height(),legacy.unwrap());assert_eq!(a,b);
    }
    #[test]
    fn original_lifetime_malformed_stale_or_context_height_cannot_issue_capability() {
        for value in [json!({"context":{"slot":99},"value":{"blockhash":bs58::encode([21;32]).into_string(),"lastValidBlockHeight":150}}),
            json!({"context":{"slot":101},"value":{"blockhash":"bad","lastValidBlockHeight":150}}),
            json!({"context":{"slot":101},"value":{"blockhash":bs58::encode([21;32]).into_string(),"lastValidBlockHeight":"150"}})] {
            let (original,_)=one(serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,"result":value})).unwrap(),|rpc|rpc.original_latest_blockhash(100));
            assert!(original.is_err());
        }
        for value in [json!({"context":{"slot":101},"value":20}),json!("20"),json!(-1)] {
            let (height,_)=one(serde_json::to_vec(&json!({"jsonrpc":"2.0","id":1,"result":value})).unwrap(),|rpc|rpc.original_block_height(100));assert!(height.is_err());
        }
    }
    fn original_index_body(result: Value) -> Vec<u8> {
        format!(" {{\"jsonrpc\":\"2.0\", \"id\":1, \"result\":{result}}} \n\t").into_bytes()
    }
    fn original_index_signature_value() -> Value {
        json!([{"signature":bs58::encode([6;64]).into_string(),"slot":101,
            "err":null,"blockTime":123,"confirmationStatus":"finalized"}])
    }
    fn original_index_transaction_value() -> Value {
        json!({"slot":101,"version":"legacy","transaction":{
            "signatures":[bs58::encode([6;64]).into_string()],"message":{}},"meta":{"err":null}})
    }
    fn original_index_block_value() -> Value {
        let mut tx=original_index_transaction_value();tx.as_object_mut().unwrap().remove("slot");
        json!({"blockhash":bs58::encode([9;32]).into_string(),"previousBlockhash":bs58::encode([10;32]).into_string(),
            "parentSlot":100,"blockTime":123,"transactions":[tx]})
    }
    fn original_index_accounts_value() -> Value {
        json!({"context":{"slot":101},"value":[{"pubkey":bs58::encode([5;32]).into_string(),"account":{
            "owner":bs58::encode([4;32]).into_string(),"data":[STANDARD.encode(b"raw-account-only-marker"),"base64"],
            "executable":false,"lamports":7,"rentEpoch":1,"space":23}}]})
    }
    #[test]
    fn original_index_signature_exact_entities_and_request_identity() {
        let config=SignaturePageConfig {before:Some([7;64]),until:Some([8;64]),min_context_slot:100,limit:2};
        let body=original_index_body(original_index_signature_value());
        let (capture,request)=one(body.clone(),|rpc|rpc.native_signature_page(&[4;32],config,&Commitment::Confirmed));
        let capture=capture.unwrap();
        assert_eq!(capture.response_body(),body,"ORIGINAL_INDEX_RAW_RETENTION_REQUIRED signature");
        assert_eq!(capture.request_body(),request,"ORIGINAL_INDEX_REQUEST_RETENTION_REQUIRED signature");
        let request:Value=serde_json::from_slice(&request).unwrap();
        assert_eq!(request,json!({"jsonrpc":"2.0","id":1,"method":"getSignaturesForAddress","params":[
            bs58::encode([4;32]).into_string(),{"before":bs58::encode([7;64]).into_string(),
            "until":bs58::encode([8;64]).into_string(),"minContextSlot":100,"limit":2,"commitment":"confirmed"}]}));
        assert_eq!(capture.address(),&[4;32]);assert_eq!(capture.config(),&config);
        assert_eq!(capture.min_context_slot(),100);assert_eq!(capture.commitment(),Commitment::Confirmed);
        assert_eq!(capture.entries().len(),1);assert_eq!(capture.entries()[0].signature,[6;64]);
        assert_eq!(capture.entries()[0].slot,101);assert_eq!(capture.transport(),RpcTransport::Loopback);
        assert!(capture.endpoint().starts_with("http://127.0.0.1:"));
    }
    #[test]
    fn original_index_transaction_exact_entities_and_null_are_retained() {
        for value in [original_index_transaction_value(),Value::Null] {
            let body=original_index_body(value.clone());
            let (capture,request)=one(body.clone(),|rpc|rpc.native_transaction_receipt(&[6;64],&Commitment::Confirmed));
            let capture=capture.unwrap();
            assert_eq!(capture.response_body(),body,"ORIGINAL_INDEX_RAW_RETENTION_REQUIRED transaction");
            assert_eq!(capture.request_body(),request,"ORIGINAL_INDEX_REQUEST_RETENTION_REQUIRED transaction");
            assert_eq!(capture.receipt(),if value.is_null(){None}else{Some(&value)});
            assert_eq!(capture.signature(),&[6;64]);assert_eq!(capture.commitment(),Commitment::Confirmed);
            assert_eq!(capture.transport(),RpcTransport::Loopback);assert!(capture.endpoint().starts_with("http://127.0.0.1:"));
            let request:Value=serde_json::from_slice(&request).unwrap();
            assert_eq!(request,json!({"jsonrpc":"2.0","id":1,"method":"getTransaction","params":[
                bs58::encode([6;64]).into_string(),{"commitment":"confirmed","encoding":"json","maxSupportedTransactionVersion":1}]}));
        }
        let mut tx=original_index_transaction_value();tx["meta"]=Value::Null;
        let body=original_index_body(tx);
        let (capture,_)=one(body.clone(),|rpc|rpc.native_transaction_receipt(&[6;64],&Commitment::Finalized));
        let capture=capture.unwrap();assert!(capture.receipt().is_none());assert_eq!(capture.response_body(),body);
    }
    #[test]
    fn original_index_block_exact_entities_and_null_are_retained() {
        for value in [original_index_block_value(),Value::Null] {
            let body=original_index_body(value.clone());
            let (capture,request)=one(body.clone(),|rpc|rpc.native_block_receipt(101,&Commitment::Finalized));
            let capture=capture.unwrap();
            assert_eq!(capture.response_body(),body,"ORIGINAL_INDEX_RAW_RETENTION_REQUIRED block");
            assert_eq!(capture.request_body(),request,"ORIGINAL_INDEX_REQUEST_RETENTION_REQUIRED block");
            assert_eq!(capture.receipt(),if value.is_null(){None}else{Some(&value)});
            assert_eq!(capture.slot(),101);assert_eq!(capture.commitment(),Commitment::Finalized);
            assert_eq!(capture.transport(),RpcTransport::Loopback);assert!(capture.endpoint().starts_with("http://127.0.0.1:"));
            let request:Value=serde_json::from_slice(&request).unwrap();
            assert_eq!(request,json!({"jsonrpc":"2.0","id":1,"method":"getBlock","params":[101,
                {"commitment":"finalized","encoding":"json","maxSupportedTransactionVersion":1,"transactionDetails":"full","rewards":true}]}));
        }
        let mut block=original_index_block_value();block["transactions"][0]["meta"]=Value::Null;
        let body=original_index_body(block);
        let (capture,_)=one(body.clone(),|rpc|rpc.native_block_receipt(101,&Commitment::Finalized));
        let capture=capture.unwrap();assert!(capture.receipt().is_none());assert_eq!(capture.response_body(),body);
    }
    #[test]
    fn original_index_program_accounts_exact_entities_and_metadata_debug() {
        let body=original_index_body(original_index_accounts_value());
        let (capture,request)=one(body.clone(),|rpc|rpc.native_program_accounts(&[4;32],100));
        let capture=capture.unwrap();
        assert_eq!(capture.response_body(),body,"ORIGINAL_INDEX_RAW_RETENTION_REQUIRED accounts");
        assert_eq!(capture.request_body(),request,"ORIGINAL_INDEX_REQUEST_RETENTION_REQUIRED accounts");
        assert_eq!(capture.program(),&[4;32]);assert_eq!(capture.min_context_slot(),100);
        assert_eq!(capture.snapshot().context_slot,101);assert_eq!(capture.snapshot().accounts[0].account.data,b"raw-account-only-marker");
        assert_eq!(capture.transport(),RpcTransport::Loopback);assert!(capture.endpoint().starts_with("http://127.0.0.1:"));
        let request:Value=serde_json::from_slice(&request).unwrap();
        assert_eq!(request,json!({"jsonrpc":"2.0","id":1,"method":"getProgramAccounts","params":[
            bs58::encode([4;32]).into_string(),{"commitment":"finalized","minContextSlot":100,"encoding":"base64","withContext":true}]}));
        let debug=format!("{capture:?}");assert!(!debug.contains("raw-account-only-marker"));
        assert!(!debug.contains(&STANDARD.encode(b"raw-account-only-marker")));assert!(!debug.contains("lamports"));
    }
    #[test]
    fn original_index_native_and_legacy_positive_results_share_decoder() {
        let config=SignaturePageConfig {before:None,until:None,min_context_slot:100,limit:2};
        let body=original_index_body(original_index_signature_value());
        let (native,a)=one(body.clone(),|rpc|rpc.native_signature_page(&[4;32],config,&Commitment::Finalized));
        let (legacy,b)=one(body,|rpc|rpc.signatures_for_address_at(&[4;32],config,&Commitment::Finalized));
        assert_eq!(native.unwrap().entries(),legacy.unwrap().as_slice());assert_eq!(a,b);
        for value in [original_index_transaction_value(),Value::Null] {
            let body=original_index_body(value);
            let (native,a)=one(body.clone(),|rpc|rpc.native_transaction_receipt(&[6;64],&Commitment::Finalized));
            let (legacy,b)=one(body,|rpc|rpc.transaction_receipt(&[6;64],&Commitment::Finalized));
            assert_eq!(native.unwrap().receipt(),legacy.unwrap().as_ref());assert_eq!(a,b);
        }
        for value in [original_index_block_value(),Value::Null] {
            let body=original_index_body(value);
            let (native,a)=one(body.clone(),|rpc|rpc.native_block_receipt(101,&Commitment::Confirmed));
            let (legacy,b)=one(body,|rpc|rpc.block_receipt(101,&Commitment::Confirmed));
            assert_eq!(native.unwrap().receipt(),legacy.unwrap().as_ref());assert_eq!(a,b);
        }
        let body=original_index_body(original_index_accounts_value());
        let (native,a)=one(body.clone(),|rpc|rpc.native_program_accounts(&[4;32],100));
        let (legacy,b)=one(body,|rpc|rpc.program_accounts(&[4;32],100));
        assert_eq!(native.unwrap().snapshot(),&legacy.unwrap());assert_eq!(a,b);
    }
    #[test]
    fn original_index_native_and_legacy_errors_share_decoder() {
        let config=SignaturePageConfig {before:None,until:None,min_context_slot:100,limit:2};
        for (body,want) in [(original_index_body(json!({})),RpcError::InvalidResponse),
            (b"{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32002,\"message\":\"opaque\"}}".to_vec(),RpcError::Remote(-32002)),
            (b"{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{},\"result\":null}".to_vec(),RpcError::InvalidJson)] {
            let (native,a)=one(body.clone(),|rpc|rpc.native_signature_page(&[4;32],config,&Commitment::Finalized));
            let (legacy,b)=one(body.clone(),|rpc|rpc.signatures_for_address_at(&[4;32],config,&Commitment::Finalized));
            assert_eq!(native.err(),Some(want));assert_eq!(legacy.err(),Some(want));assert_eq!(a,b);
            let (native,a)=one(body.clone(),|rpc|rpc.native_transaction_receipt(&[6;64],&Commitment::Finalized));
            let (legacy,b)=one(body.clone(),|rpc|rpc.transaction_receipt(&[6;64],&Commitment::Finalized));
            assert_eq!(native.err(),Some(want));assert_eq!(legacy.err(),Some(want));assert_eq!(a,b);
            let (native,a)=one(body.clone(),|rpc|rpc.native_block_receipt(101,&Commitment::Finalized));
            let (legacy,b)=one(body.clone(),|rpc|rpc.block_receipt(101,&Commitment::Finalized));
            assert_eq!(native.err(),Some(want));assert_eq!(legacy.err(),Some(want));assert_eq!(a,b);
            let (native,a)=one(body.clone(),|rpc|rpc.native_program_accounts(&[4;32],100));
            let (legacy,b)=one(body,|rpc|rpc.program_accounts(&[4;32],100));
            assert_eq!(native.err(),Some(want));assert_eq!(legacy.err(),Some(want));assert_eq!(a,b);
        }
    }
    #[test]
    fn original_index_stale_malformed_oversized_cannot_issue() {
        let mut stale=original_index_accounts_value();stale["context"]["slot"]=json!(99);
        let (capture,_)=one(original_index_body(stale),|rpc|rpc.native_program_accounts(&[4;32],100));
        assert_eq!(capture.err(),Some(RpcError::StaleContext));
        let mut wrong_owner=original_index_accounts_value();wrong_owner["value"][0]["account"]["owner"]=json!(bs58::encode([11;32]).into_string());
        let (capture,_)=one(original_index_body(wrong_owner),|rpc|rpc.native_program_accounts(&[4;32],100));
        assert_eq!(capture.err(),Some(RpcError::InvalidResponse));
        let mut tx=original_index_transaction_value();tx["transaction"]["signatures"]=json!([bs58::encode([7;64]).into_string()]);
        let (capture,_)=one(original_index_body(tx),|rpc|rpc.native_transaction_receipt(&[6;64],&Commitment::Finalized));
        assert_eq!(capture.err(),Some(RpcError::InvalidResponse));
        let mut block=original_index_block_value();block["parentSlot"]=json!(101);
        let (capture,_)=one(original_index_body(block),|rpc|rpc.native_block_receipt(101,&Commitment::Finalized));
        assert_eq!(capture.err(),Some(RpcError::InvalidResponse));
        let config=SignaturePageConfig {before:None,until:None,min_context_slot:100,limit:1};
        let row=original_index_signature_value()[0].clone();
        let (capture,_)=one(original_index_body(json!([row.clone(),row])),|rpc|rpc.native_signature_page(&[4;32],config,&Commitment::Finalized));
        assert_eq!(capture.err(),Some(RpcError::InvalidResponse));
        let body=original_index_body(json!("x".repeat(512)));
        let (capture,_)=one(body,|mut rpc| {rpc.limits.max_body_bytes=256;rpc.limits.max_account_data_bytes=128;
            rpc.native_block_receipt(101,&Commitment::Finalized)});
        assert_eq!(capture.err(),Some(RpcError::LimitExceeded));
    }
    #[test]
    fn original_index_invalid_request_refused_before_transport() {
        let fixture=super::native_terminal_tests::Fixture::with_url(|_|vec![("getSignaturesForAddress",json!([]))]);
        let rpc=fixture.client();
        for limit in [0,1001] {
            let config=SignaturePageConfig {before:None,until:None,min_context_slot:100,limit};
            assert_eq!(rpc.native_signature_page(&[4;32],config,&Commitment::Finalized).err(),Some(RpcError::InvalidInput));
        }
        let config=SignaturePageConfig {before:None,until:None,min_context_slot:100,limit:1};
        assert_eq!(rpc.native_signature_page(&[4;32],config,&Commitment::Processed).err(),Some(RpcError::InvalidInput));
        assert_eq!(rpc.native_transaction_receipt(&[6;64],&Commitment::Processed).err(),Some(RpcError::InvalidInput));
        assert_eq!(rpc.native_block_receipt(101,&Commitment::Processed).err(),Some(RpcError::InvalidInput));
        assert!(fixture.finish().is_empty());
    }
}

#[cfg(test)]
mod multiple_accounts_data_controls {
    use super::*;

    fn account(data: &[u8]) -> Value {
        json!({"owner":bs58::encode([4;32]).into_string(),
            "data":[STANDARD.encode(data),"base64"],"executable":false,
            "lamports":7,"rentEpoch":u64::MAX,"space":data.len()})
    }
    fn result(values: Vec<Value>) -> Value {
        json!({"context":{"slot":101,"apiVersion":"synthetic"},"value":values})
    }
    fn decode(value: &Value, count: usize) -> Result<AccountSnapshot, RpcError> {
        decode_multiple_accounts_data(value, &vec![[5;32];count], 100, RpcLimits::default())
    }
    #[test]
    fn valid_and_null_preserve_slot_order_and_complete_metadata() {
        let snapshot=decode(&result(vec![account(b"raw-data"),Value::Null]),2).unwrap();
        assert_eq!(snapshot.context_slot,101);
        assert_eq!(snapshot.accounts,vec![Some(RpcAccount {owner:[4;32],data:b"raw-data".to_vec(),
            executable:false,lamports:7,rent_epoch:u64::MAX,space:Some(8)}),None]);
        assert_eq!(decode_rpc_account_data(&account(b"raw-data"),RpcLimits::default()).unwrap(),
            snapshot.accounts[0].clone().unwrap());
    }
    #[test]
    fn requested_count_bounds_refuse_before_result_decoding() {
        for count in [0,101] {
            assert_eq!(decode(&Value::Null,count),Err(RpcError::InvalidInput));
        }
        assert_eq!(decode(&result(vec![Value::Null;100]),100).unwrap().accounts.len(),100);
    }
    #[test]
    fn cardinality_and_non_array_values_are_refused() {
        for value in [result(vec![]),result(vec![Value::Null,Value::Null]),
            json!({"context":{"slot":101},"value":null}),
            json!({"context":{"slot":101},"value":{}})] {
            assert_eq!(decode(&value,1),Err(RpcError::InvalidResponse));
        }
    }
    #[test]
    fn context_minimum_exact_integer_and_api_version_are_preserved() {
        let mut value=result(vec![Value::Null]);
        value["context"]["slot"]=json!(99);
        assert_eq!(decode(&value,1),Err(RpcError::StaleContext));
        value["context"]["slot"]=json!(100);
        assert_eq!(decode(&value,1).unwrap().context_slot,100);
        for slot in [json!("101"),json!(-1),json!(101.5),Value::Null] {
            value["context"]["slot"]=slot;
            assert_eq!(decode(&value,1),Err(RpcError::InvalidResponse));
        }
        value["context"]["slot"]=json!(101);
        value["context"]["apiVersion"]=json!(1);
        assert_eq!(decode(&value,1),Err(RpcError::InvalidResponse));
    }
    #[test]
    fn encoded_and_decoded_account_caps_remain_independent() {
        let limits=RpcLimits {max_account_data_bytes:4,..RpcLimits::default()};
        assert_eq!(decode_rpc_account_data(&account(b"1234"),limits).unwrap().data,b"1234");
        // Five bytes share the eight-character encoded bound with four bytes.
        assert_eq!(decode_rpc_account_data(&account(b"12345"),limits),Err(RpcError::LimitExceeded));
        assert_eq!(decode_rpc_account_data(&account(b"1234567"),limits),Err(RpcError::LimitExceeded));
        let value=result(vec![account(b"12345")]);
        assert_eq!(decode_multiple_accounts_data(&value,&[[5;32]],100,limits),Err(RpcError::LimitExceeded));
    }
    #[test]
    fn base64_canonical_spelling_and_encoding_tag_are_required() {
        for encoded in ["AQ","AR==","A?==","AQ==\n"] {
            let mut value=account(b"x");value["data"]=json!([encoded,"base64"]);
            assert_eq!(decode_rpc_account_data(&value,RpcLimits::default()),Err(RpcError::InvalidResponse));
        }
        for data in [json!(["AQ==","base58"]),json!(["AQ==","base64",0]),
            json!([1,"base64"]),json!("AQ==")] {
            let mut value=account(b"x");value["data"]=data;
            assert_eq!(decode_rpc_account_data(&value,RpcLimits::default()),Err(RpcError::InvalidResponse));
        }
        assert!(decode_rpc_account_data(&account(b""),RpcLimits::default()).unwrap().data.is_empty());
    }
    #[test]
    fn account_owner_and_required_metadata_types_are_exact() {
        for (field,value) in [("owner",json!(bs58::encode([4;31]).into_string())),
            ("owner",json!("bad")),("executable",json!(0)),("lamports",json!("7")),
            ("lamports",json!(-1)),("rentEpoch",json!(1.5))] {
            let mut row=account(b"x");row[field]=value;
            assert_eq!(decode_rpc_account_data(&row,RpcLimits::default()),Err(RpcError::InvalidResponse));
        }
        for field in ["owner","data","executable","lamports","rentEpoch"] {
            let mut row=account(b"x");row.as_object_mut().unwrap().remove(field);
            assert_eq!(decode_rpc_account_data(&row,RpcLimits::default()),Err(RpcError::InvalidResponse));
        }
    }
    #[test]
    fn optional_space_is_absent_or_exact_unsigned_data_length() {
        let mut row=account(b"123");row.as_object_mut().unwrap().remove("space");
        assert_eq!(decode_rpc_account_data(&row,RpcLimits::default()).unwrap().space,None);
        for space in [json!(2),json!("3"),json!(-1),Value::Null] {
            row["space"]=space;
            assert_eq!(decode_rpc_account_data(&row,RpcLimits::default()),Err(RpcError::InvalidResponse));
        }
        row["space"]=json!(3);
        assert_eq!(decode_rpc_account_data(&row,RpcLimits::default()).unwrap().space,Some(3));
    }
    #[test]
    fn unknown_fields_at_result_context_and_account_are_refused() {
        let mut value=result(vec![account(b"x")]);value["extra"]=json!(1);
        assert_eq!(decode(&value,1),Err(RpcError::InvalidResponse));
        let mut value=result(vec![account(b"x")]);value["context"]["extra"]=json!(1);
        assert_eq!(decode(&value,1),Err(RpcError::InvalidResponse));
        let mut value=result(vec![account(b"x")]);value["value"][0]["extra"]=json!(1);
        assert_eq!(decode(&value,1),Err(RpcError::InvalidResponse));
    }
    #[test]
    fn invalid_limits_refuse_before_invalid_input_or_data() {
        for limits in [RpcLimits {max_account_data_bytes:0,..RpcLimits::default()},
            RpcLimits {max_account_data_bytes:usize::MAX,..RpcLimits::default()},
            RpcLimits {max_body_bytes:1,max_account_data_bytes:2,..RpcLimits::default()}] {
            assert_eq!(decode_multiple_accounts_data(&Value::Null,&[],100,limits),Err(RpcError::InvalidLimits));
            assert_eq!(decode_rpc_account_data(&Value::Null,limits),Err(RpcError::InvalidLimits));
        }
    }
}

#[cfg(test)]
mod confirmed_user_simulation_controls {
    use super::*;
    fn row()->Value {json!({"owner":bs58::encode([0u8;32]).into_string(),
        "data":["","base64"],"executable":false,"lamports":10000u64,"rentEpoch":u64::MAX,"space":0})}
    fn result(slot:u64)->Value {json!({"context":{"slot":slot},"value":{"err":null,"accounts":[row()]}})}
    #[test]
    fn confirmed_user_failure_diagnostic_distinguishes_native_blockhash_and_instruction() {
        assert_eq!(closed_user_simulation_failure(&TransactionFailure(json!("BlockhashNotFound"))),
            ("blockhash-not-found",None,None));
        assert_eq!(closed_user_simulation_failure(&TransactionFailure(json!({"InstructionError":[2,{"Custom":3012}]}))),
            ("instruction-error",Some(2),Some(3012)));
    }
    #[test]
    fn confirmed_user_failure_diagnostic_never_formats_provider_payload() {
        for error in [json!("PRIVATE_PROVIDER_TOKEN"),json!({"PrivateProviderToken":"PRIVATE_PROVIDER_TOKEN"}),
            json!({"InstructionError":[2,"PRIVATE_PROVIDER_TOKEN"]}),
            json!({"InstructionError":[2,{"Custom":"PRIVATE_PROVIDER_TOKEN"}]})] {
            let closed=closed_user_simulation_failure(&TransactionFailure(error));
            assert!(!format!("{closed:?}").contains("PRIVATE_PROVIDER_TOKEN"));
            assert_eq!(closed.2,None);
        }
    }
    #[test]
    fn confirmed_user_failure_diagnostic_numeric_fields_are_bounded() {
        assert_eq!(closed_user_simulation_failure(&TransactionFailure(json!({"InstructionError":[256,{"Custom":7}]}))),
            ("other",None,None));
        assert_eq!(closed_user_simulation_failure(&TransactionFailure(json!({"InstructionError":[2,{"Custom":4294967296u64}]}))),
            ("instruction-error",Some(2),None));
    }
    #[test]
    fn confirmed_user_native_decoder_preserves_actual_successive_slot() {
        let actual=decode_user_simulation(&result(107),&[[4;32]],100,RpcLimits::default()).unwrap();
        assert_eq!(actual.context_slot,107);assert_eq!(actual.accounts[0].as_ref().unwrap().lamports,10000);
    }
    #[test]
    fn confirmed_user_simulation_stale_and_failed_refuse() {
        assert!(decode_user_simulation(&result(99),&[[4;32]],100,RpcLimits::default()).is_err());
        let mut failed=result(107);failed["value"]["err"]=json!({"InstructionError":[0,{"Custom":7}]});
        assert!(decode_user_simulation(&failed,&[[4;32]],100,RpcLimits::default()).is_err());
    }
    #[test]
    fn confirmed_user_simulation_exact_accounts_and_classic_codec_refuse() {
        let mut missing=result(107);missing["value"]["accounts"]=Value::Null;
        assert!(decode_user_simulation(&missing,&[[4;32]],100,RpcLimits::default()).is_err());
        assert!(decode_user_simulation(&result(107),&[[4;32],[5;32]],100,RpcLimits::default()).is_err());
        let mut wrong=result(107);wrong["value"]["accounts"][0]["space"]=json!(9);
        assert!(decode_user_simulation(&wrong,&[[4;32]],100,RpcLimits::default()).is_err());
    }
    #[test]
    fn confirmed_user_empty_and_duplicate_keys_refuse_before_network() {
        let rpc=LoopbackRpc::new("http://127.0.0.1:9/",RpcLimits::default()).unwrap();
        assert!(matches!(rpc.native_confirmed_user_accounts(&[],100),Err(RpcError::InvalidInput)));
        assert!(matches!(rpc.native_confirmed_user_accounts(&[[4;32],[4;32]],100),Err(RpcError::InvalidInput)));
        assert!(matches!(rpc.native_confirmed_user_simulation(&[],&[4;32],&[[4;32]],100),Err(RpcError::InvalidInput)));
        assert!(matches!(rpc.native_confirmed_user_costs(&[],&[4;32],&[999],100),Err(RpcError::InvalidInput)));
    }
}

#[cfg(test)]
mod confirmed_devnet_read_boundary_controls {
    use super::*;
    use anchor_lang::{prelude::Pubkey, AccountSerialize, solana_program::{bpf_loader_upgradeable, program_option::COption, program_pack::Pack, clock::Clock}};
    use anchor_spl::token::spl_token::state::{Account, AccountState, Mint};
    use market_client::{state::{self, ActiveSlot, Market, Outcome}, templates::{FullTermsV1, QuestionSpecV1}};
    use sha2::{Digest, Sha256};
    use crate::reconcile::{DevnetProfile, DevnetProfileBindings, ExpectedRoles, ReconcileRequest, AdmittedDevnet, DemoTransportMode, ReconcileError, demo_snapshot_keys, prove_devnet_admission, prove_confirmed_devnet_user_quote_snapshot};
    use crate::indexer::run::abi_digest;
fn fixture() -> (DevnetProfile, AccountSnapshot) {
    let program = market_client::ID.to_bytes();
    let (config, bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID);
    let (referral, referral_bump) =
        Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &market_client::ID);
    let pd = Pubkey::find_program_address(&[&program], &bpf_loader_upgradeable::ID).0;
    let mut elf = vec![0; 64];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    let b = DevnetProfileBindings {
        genesis: [9; 32],
        program,
        config: config.to_bytes(),
        program_data: pd.to_bytes(),
        mint: [5; 32],
        referral_vault: referral.to_bytes(),
        upgrade_authority: [6; 32],
        elf_digest: Sha256::digest(&elf).into(),
        elf_byte_length: 64,
        abi_digest: abi_digest(),
        roles: ExpectedRoles {
            admin: [1; 32],
            creator: [2; 32],
            resolver: [3; 32],
            pauser: [4; 32],
            usdc_mint: [5; 32],
            rent_refund_to: [7; 32],
        },
    };
    let c = state::Config {
        version: 1,
        bump,
        seq: 1,
        admin: b.roles.admin.into(),
        creator_authority: b.roles.creator.into(),
        resolver_authority: b.roles.resolver.into(),
        pauser_authority: b.roles.pauser.into(),
        usdc_mint: b.mint.into(),
        referral_vault: referral,
        referral_vault_bump: referral_bump,
        treasury_destination: b.roles.rent_refund_to.into(),
        ..state::Config::default()
    };
    let mut config_bytes = Vec::new();
    c.try_serialize(&mut config_bytes).unwrap();
    let mint = Mint {
        mint_authority: COption::None,
        supply: 1_000_000_000,
        decimals: 6,
        is_initialized: true,
        freeze_authority: COption::None,
    };
    let mut mint_bytes = vec![0; Mint::LEN];
    Mint::pack(mint, &mut mint_bytes).unwrap();
    let token = Account {
        mint: b.mint.into(),
        owner: config,
        state: AccountState::Initialized,
        ..Account::default()
    };
    let mut token_bytes = vec![0; Account::LEN];
    Account::pack(token, &mut token_bytes).unwrap();
    let mut program_bytes = 2u32.to_le_bytes().to_vec();
    program_bytes.extend(pd.as_ref());
    let mut pd_bytes = 3u32.to_le_bytes().to_vec();
    pd_bytes.extend(10u64.to_le_bytes());
    pd_bytes.push(1);
    pd_bytes.extend(b.upgrade_authority);
    pd_bytes.extend(elf);
    let row = |owner, data: Vec<u8>, executable| {
        Some(RpcAccount {
            owner,
            data,
            executable,
            lamports: 1,
            rent_epoch: 0,
            space: None,
        })
    };
    let snapshot = AccountSnapshot {
        context_slot: 12,
        accounts: vec![
            row(bpf_loader_upgradeable::ID.to_bytes(), program_bytes, true),
            row(bpf_loader_upgradeable::ID.to_bytes(), pd_bytes, false),
            row(program, config_bytes, false),
            row(anchor_spl::token::ID.to_bytes(), mint_bytes, false),
            row(anchor_spl::token::ID.to_bytes(), token_bytes, false),
        ],
    };
    (DevnetProfile::new(b).unwrap(), snapshot)
}

fn request(profile: &DevnetProfile, count: u64) -> ReconcileRequest {
        ReconcileRequest {
            genesis: profile.bindings().genesis,
            source: 7,
            fixture: 91,
            original_terms: (1..=count)
                .map(|id| {
                    FullTermsV1::new(
                        7,
                        91,
                        QuestionSpecV1::equalizer(1, 1).unwrap(),
                        id,
                        id,
                        15,
                        [0, 1],
                    )
                    .unwrap()
                    .canonical_bytes()
                    .unwrap()
                    .to_vec()
                })
                .collect(),
            persisted_floor: 11,
            observed_floor: 12,
            roles: flashpoint_keeper::reconcile::demo_market_roles(profile),
        }
    }

fn clock_row(slot: u64) -> RpcAccount {
        RpcAccount {
            owner: "Sysvar1111111111111111111111111111111111111"
                .parse::<Pubkey>()
                .unwrap()
                .to_bytes(),
            data: bincode::serialize(&Clock {
                slot,
                unix_timestamp: 1000,
                ..Clock::default()
            })
            .unwrap(),
            executable: false,
            lamports: 1,
            rent_epoch: 0,
            space: Some(40),
        }
    }

fn program_row<T: AccountSerialize>(value: &T) -> RpcAccount {
        let mut data = Vec::new();
        value.try_serialize(&mut data).unwrap();
        RpcAccount {
            owner: market_client::ID.to_bytes(),
            data,
            executable: false,
            lamports: 1,
            rent_epoch: 0,
            space: None,
        }
    }

fn joint_fixture() -> (DevnetProfile, ReconcileRequest, AccountSnapshot) {
        let (profile, mut snapshot) = fixture();
        let request = request(&profile, 1);
        let terms = FullTermsV1::decode(&request.original_terms[0]).unwrap();
        let (market, bump) = Pubkey::find_program_address(
            &[state::seeds::MARKET, &terms.market_id().unwrap()],
            &market_client::ID,
        );
        let (_, vault_bump) = Pubkey::find_program_address(
            &[state::seeds::VAULT, market.as_ref()],
            &market_client::ID,
        );
        snapshot
            .accounts
            .push(Some(clock_row(snapshot.context_slot)));
        snapshot.accounts.push(Some(program_row(&Market {
            version: 1,
            bump,
            vault_bump,
            market_id: terms.market_id().unwrap(),
            status: state::status::PAUSED,
            lifecycle_seq: 1,
            event_seq: 2,
            k: terms.k,
            alpha_q64: state::ALPHA_Q64,
            outcomes: [Outcome {
                r: 0,
                s: 0,
                p: state::P0_Q64,
            }; 8],
            source_id: 7,
            fixture_id: 91,
            template_id: terms.template_id,
            template_version: terms.template_version,
            question_key: terms.question_key().unwrap(),
            birth_ref: terms.birth_ref,
            terms_hash: terms.terms_hash().unwrap(),
            admission_deadline_slot: 150,
            ..Market::default()
        })));
        snapshot.accounts.push(Some(program_row(&ActiveSlot {
            version: 1,
            bump: terms.active_slot_pda().unwrap().1,
            market,
            rent_refund_to: request.roles.rent_refund_to.into(),
            ..ActiveSlot::default()
        })));
        (profile, request, snapshot)
    }
fn entity(snapshot: &AccountSnapshot) -> Vec<u8> {
            let rows: Vec<_> = snapshot.accounts.iter().map(|row| match row {
                None => Value::Null,
                Some(row) => {
                    let mut value = json!({
                        "owner": bs58::encode(row.owner).into_string(),
                        "data": [STANDARD.encode(&row.data), "base64"],
                        "executable": row.executable, "lamports": row.lamports,
                        "rentEpoch": row.rent_epoch,
                    });
                    if let Some(space) = row.space { value["space"] = json!(space); }
                    value
                },
            }).collect();
            // Keep original whitespace to detect accidental parse/re-encode.
            serde_json::to_vec_pretty(&json!({"jsonrpc":"2.0", "id":1,
                "result":{"context":{"slot":snapshot.context_slot}, "value":rows}})).unwrap()
        }

    fn admission(profile:&DevnetProfile,snapshot:&AccountSnapshot)->AdmittedDevnet {
        prove_devnet_admission(profile,profile.bindings().genesis,abi_digest(),10,12,
            &AccountSnapshot {context_slot:snapshot.context_slot,accounts:snapshot.accounts[..5].to_vec()}).unwrap()
    }
    // These synthetic originals are private cfg(test) DATA only. Production
    // NativeOriginal fields remain private and its sole native issuer is unchanged.
    fn original(profile:&DevnetProfile,request:&ReconcileRequest,snapshot:&AccountSnapshot)->NativeOriginalAccountExchange {
        let keys=demo_snapshot_keys(profile,request).unwrap();
        let minimum=request.persisted_floor.max(request.observed_floor);
        let request_body=json!({"jsonrpc":"2.0","id":1,"method":"getMultipleAccounts",
            "params":[keys.iter().map(|k|bs58::encode(k).into_string()).collect::<Vec<_>>(),
            {"commitment":"confirmed","minContextSlot":minimum,"encoding":"base64"}]}).to_string().into_bytes();
        let response_body=entity(snapshot);
        let decoded:Value=serde_json::from_slice(&response_body).unwrap();
        let snapshot=decode_multiple_accounts_data(&decoded["result"],&keys,minimum,RpcLimits::default()).unwrap();
        NativeOriginalAccountExchange {endpoint:profile.endpoint().into(),transport:RpcTransport::Devnet,
            account_keys:keys,min_context_slot:minimum,request_body,response_body,snapshot}
    }
    fn devnet()->RpcClient {DevnetRpc::new(DEVNET_RPC_URL,RpcLimits::default()).unwrap().into_client()}
    fn refusal(profile:&DevnetProfile,admitted:&AdmittedDevnet,request:&ReconcileRequest,original:&NativeOriginalAccountExchange)->ReconcileError {
        prove_confirmed_devnet_user_quote_snapshot(profile,admitted,request,original).err().expect("unsafe quote accepted")
    }

    #[test]
    fn confirmed_devnet_admission_fence_accepts_checked_binding_without_network() {
        let (profile,request,snapshot)=joint_fixture();let admitted=admission(&profile,&snapshot);
        assert_eq!(admitted.deploy_slot(),10);assert_eq!(admitted.context_slot(),12);
        assert_eq!(devnet().check_confirmed_devnet_admission(&profile,&admitted,12),Ok(()));
        // The existing Rust profile/admission types deliberately permit Clone.
        assert_eq!(devnet().check_confirmed_devnet_admission(&profile.clone(),&admitted.clone(),12),Ok(()));
        assert_eq!(request.persisted_floor.max(request.observed_floor),12);
    }
    #[test]
    fn confirmed_devnet_admission_fence_rejects_changed_profile_and_floor() {
        let (profile,_,snapshot)=joint_fixture();let admitted=admission(&profile,&snapshot);
        let mut b=profile.bindings().clone();b.genesis=[8;32];let other=DevnetProfile::new(b).unwrap();
        assert_eq!(devnet().check_confirmed_devnet_admission(&other,&admitted,12),Err(RpcError::InvalidInput));
        assert_eq!(devnet().check_confirmed_devnet_admission(&profile,&admitted,11),Err(RpcError::InvalidInput));
    }
    #[test]
    fn confirmed_devnet_quote_preserves_original_same_bank_config_clock_and_market_data() {
        let (profile,request,snapshot)=joint_fixture();let admitted=admission(&profile,&snapshot);
        let x=original(&profile,&request,&snapshot);let bytes=x.response_body.clone();
        let quote=prove_confirmed_devnet_user_quote_snapshot(&profile,&admitted,&request,&x).unwrap();
        assert_eq!(quote.context().mode(),DemoTransportMode::Devnet);
        assert_eq!(quote.context().profile_digest(),profile.digest());
        assert_eq!(quote.context().context_slot(),12);assert_eq!(quote.chain().context_slot,12);
        assert_eq!(quote.context().unix_ms(),1_000_000);assert_eq!(quote.context().config_seq(),1);
        assert_eq!(quote.chain().facts.len(),1);assert_eq!(x.response_body(),bytes);
        assert_eq!(crate::reconcile::prove_snapshot(&request,Commitment::Confirmed,snapshot).unwrap_err(),ReconcileError::Finality);
    }
    #[test]
    fn confirmed_devnet_quote_refuses_transport_endpoint_and_finalized_request() {
        let (profile,request,snapshot)=joint_fixture();let admitted=admission(&profile,&snapshot);
        let mut x=original(&profile,&request,&snapshot);x.transport=RpcTransport::Loopback;
        assert_eq!(refusal(&profile,&admitted,&request,&x),ReconcileError::Finality);
        let mut x=original(&profile,&request,&snapshot);x.endpoint="http://127.0.0.1:9/".into();
        assert_eq!(refusal(&profile,&admitted,&request,&x),ReconcileError::Finality);
        let mut x=original(&profile,&request,&snapshot);x.request_body=String::from_utf8(x.request_body).unwrap().replace("confirmed","finalized").into_bytes();
        assert_eq!(refusal(&profile,&admitted,&request,&x),ReconcileError::Finality);
    }
    #[test]
    fn confirmed_devnet_quote_refuses_missing_key_reordered_key_and_floor() {
        let (profile,request,snapshot)=joint_fixture();let admitted=admission(&profile,&snapshot);
        let mut x=original(&profile,&request,&snapshot);x.account_keys.pop();
        assert_eq!(refusal(&profile,&admitted,&request,&x),ReconcileError::Finality);
        let mut x=original(&profile,&request,&snapshot);x.account_keys.swap(0,1);
        assert_eq!(refusal(&profile,&admitted,&request,&x),ReconcileError::Finality);
        let mut x=original(&profile,&request,&snapshot);x.min_context_slot=11;
        assert_eq!(refusal(&profile,&admitted,&request,&x),ReconcileError::Finality);
    }
    #[test]
    fn confirmed_devnet_quote_refuses_other_admission_profile_genesis_and_source() {
        let (profile,request,snapshot)=joint_fixture();let admitted=admission(&profile,&snapshot);
        let mut b=profile.bindings().clone();b.genesis=[8;32];let other=DevnetProfile::new(b).unwrap();
        let x=original(&profile,&request,&snapshot);
        assert_eq!(refusal(&other,&admitted,&request,&x),ReconcileError::Identity);
        let mut changed=request.clone();changed.genesis=[8;32];
        assert_eq!(refusal(&profile,&admitted,&changed,&x),ReconcileError::Chain);
        let mut changed=request.clone();changed.source=1;
        assert_eq!(refusal(&profile,&admitted,&changed,&x),ReconcileError::Request);
    }
    #[test]
    fn confirmed_devnet_quote_refuses_admitted_deploy_slot_drift() {
        let (profile,request,snapshot)=joint_fixture();let admitted=admission(&profile,&snapshot);
        for slot in [0u64,11,13] {
            let mut bad=snapshot.clone();bad.accounts[1].as_mut().unwrap().data[4..12].copy_from_slice(&slot.to_le_bytes());
            let x=original(&profile,&request,&bad);
            assert!(prove_confirmed_devnet_user_quote_snapshot(&profile,&admitted,&request,&x).is_err());
        }
    }
    #[test]
    fn confirmed_devnet_quote_refuses_elf_and_upgrade_authority_drift() {
        let (profile,request,snapshot)=joint_fixture();let admitted=admission(&profile,&snapshot);
        for offset in [13usize,52] {
            let mut bad=snapshot.clone();bad.accounts[1].as_mut().unwrap().data[offset]^=1;
            let x=original(&profile,&request,&bad);assert_eq!(refusal(&profile,&admitted,&request,&x),ReconcileError::Account);
        }
    }
    #[test]
    fn confirmed_devnet_quote_refuses_config_roles_mint_supply_and_market_identity_drift() {
        let (profile,request,snapshot)=joint_fixture();let admitted=admission(&profile,&snapshot);
        for index in [2usize,3,6] {
            let mut bad=snapshot.clone();let row=bad.accounts[index].as_mut().unwrap();
            if index==2 {row.owner=[8;32];}else if index==3 {row.data[36]^=1;}else {row.data[0]^=1;}
            let x=original(&profile,&request,&bad);assert!(prove_confirmed_devnet_user_quote_snapshot(&profile,&admitted,&request,&x).is_err());
        }
    }
    #[test]
    fn confirmed_devnet_quote_refuses_clock_slot_and_context_floor_regression() {
        let (profile,request,snapshot)=joint_fixture();let admitted=admission(&profile,&snapshot);
        let mut bad=snapshot.clone();bad.accounts[5].as_mut().unwrap().data[..8].copy_from_slice(&13u64.to_le_bytes());
        let x=original(&profile,&request,&bad);assert_eq!(refusal(&profile,&admitted,&request,&x),ReconcileError::Account);
        let mut x=original(&profile,&request,&snapshot);x.snapshot.context_slot=11;
        assert_eq!(refusal(&profile,&admitted,&request,&x),ReconcileError::ContextPending);
    }
}

// Private synthetic original producer for Store mechanism controls only.
// Uses the existing bounded DATA decoders; no production observation port.
#[cfg(test)]
pub(crate) fn fp005_unsigned_history_test_exchange(endpoint:&str,transport:RpcTransport,
    keys:&[[u8;32]],minimum:u64,request_body:Vec<u8>,response_body:Vec<u8>)
    ->Result<NativeOriginalAccountExchange,RpcError> {
    let limits=RpcLimits {max_account_data_bytes:1_048_576,..RpcLimits::default()};
    let result=decode_rpc_response_data(&response_body,limits)?;
    let snapshot=decode_multiple_accounts_data(&result,keys,minimum,limits)?;
    Ok(NativeOriginalAccountExchange {endpoint:endpoint.into(),transport,account_keys:keys.to_vec(),
        min_context_slot:minimum,request_body,response_body,snapshot})
}

// Private synthetic lifetime originals for Store captured-core controls only.
// R136 synthetic mechanism fixture only. It is not a concrete provider exchange
// or genuine Devnet provenance, and has no production build visibility.
#[cfg(test)]
pub(crate) fn fp005_devnet_relay_test_terminal(read:NativeTerminalRead<'_>,endpoint:&str,
    transport:RpcTransport,genesis:[u8;32],status_body:&[u8],receipt_body:&[u8],
    context:crate::indexer::ReceiptContext,block_ordinal:u32)->Result<Option<NativeTerminalObservation>,RpcError> {
    if endpoint!=DEVNET_RPC_URL || transport!=RpcTransport::Devnet || endpoint!=read.endpoint
        || transport!=read.transport || genesis!=read.genesis || context.genesis!=genesis
        || read.program!=market_client::ID.to_bytes() || context.program!=read.program
        || context.commitment!=Commitment::Finalized || context.block_hash.is_none() {
        return Err(RpcError::InvalidInput);
    }
    let signature:SignatureBytes=read.checked.signature().as_ref().try_into().map_err(|_|RpcError::InvalidInput)?;
    if context.signature!=signature {return Err(RpcError::InvalidInput);}
    let status_raw=decode_rpc_response_data(status_body,RpcLimits::default())?;
    let statuses=decode_signature_snapshot(&status_raw,1)?;
    if statuses.context_slot<read.floor || context.context_slot!=Some(statuses.context_slot) {
        return Err(RpcError::StaleContext);
    }
    let Some(status)=statuses.statuses.first().and_then(Option::as_ref) else {return Ok(None);};
    if status.commitment!=Some(Commitment::Finalized) || status.confirmations.is_some() || status.slot>statuses.context_slot {
        return Ok(None);
    }
    if status.slot!=context.slot {return Err(RpcError::InvalidResponse);}
    let receipt_data=decode_rpc_response_data(receipt_body,RpcLimits::default())?;
    let Some(raw)=decode_transaction_receipt(receipt_data,&signature)? else {return Ok(None);};
    let expected_error=status.error.as_ref().map(TransactionFailure::value).unwrap_or(&Value::Null);
    if raw["slot"].as_u64()!=Some(status.slot) || &raw["meta"]["err"]!=expected_error {
        return Err(RpcError::InvalidResponse);
    }
    crate::indexer::decode_receipt(&raw,&context).map_err(|_|RpcError::InvalidResponse)?;
    crate::indexer::transaction::decode_packet_bound_legacy_receipt(&raw,status.slot,&read.program,read.checked)
        .map_err(|_|RpcError::InvalidResponse)?;
    Ok(Some(NativeTerminalObservation {endpoint:endpoint.into(),transport,genesis,program:read.program,
        floor:read.floor,context_slot:statuses.context_slot,status_raw,
        receipt:crate::indexer::store::ReceiptInput {context,raw,block_ordinal},
        packet_binding:read.checked.packet_bytes().to_vec()}))
}
// Production field privacy and sole concrete native issuers are unchanged.
#[cfg(test)]
pub(crate) fn fp005_preparation_test_latest(endpoint:&str,transport:RpcTransport,minimum:u64,
    request_body:Vec<u8>,response_body:Vec<u8>)->Result<NativeOriginalLatestBlockhash,RpcError> {
    let result=decode_rpc_response_data(&response_body,RpcLimits::default())?;
    let latest=decode_latest_blockhash(&result,minimum)?;
    Ok(NativeOriginalLatestBlockhash {endpoint:endpoint.into(),transport,min_context_slot:minimum,
        request_body,response_body,latest})
}
#[cfg(test)]
pub(crate) fn fp005_preparation_test_height(endpoint:&str,transport:RpcTransport,minimum:u64,
    request_body:Vec<u8>,response_body:Vec<u8>)->Result<NativeOriginalBlockHeight,RpcError> {
    let result=decode_rpc_response_data(&response_body,RpcLimits::default())?;
    let height=unsigned(&result)?;
    Ok(NativeOriginalBlockHeight {endpoint:endpoint.into(),transport,min_context_slot:minimum,
        request_body,response_body,height})
}
