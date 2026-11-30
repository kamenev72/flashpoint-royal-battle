//! `keeper bonus enable|crank|fallback` (plan FP-064): the operator's rule-1
//! commands. Arguments are checked before any file or network access; the
//! crank's records come from the local index, whose writer lock is released
//! before the first RPC call; a local keypair file signs. The run's report goes
//! to stdout, also when the run ends with an error; refusals before the run go
//! to stderr.

use super::driver::{self, BonusCliError, FailedStep, Outcome, PacketSigner, Report, SentStep};
use crate::{
    indexer::{accounting, store::IndexSnapshot},
    rpc::{LoopbackRpc, RpcLimits},
    store::Store,
};
use anchor_lang::prelude::Pubkey;
use market_client::{bonus::BuyRecord, cu};
use serde_json::{json, Value};
use solana_keypair::Keypair;
use solana_message::Message;
use solana_signer::Signer;
use solana_transaction::Transaction;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

/// One buy record with its buyer, as `late_bonus_records` gives it.
pub type Row = ([u8; 32], BuyRecord);

/// The most priority fee one packet may pay, in lamports (0.0003 SOL). The
/// fee is charged on the requested compute-unit limit, not on the units used.
pub const MAX_PRIORITY_FEE_LAMPORTS: u64 = 300_000;

const fn max_u32(a: u32, b: u32) -> u32 {
    if a > b {
        a
    } else {
        b
    }
}

/// The largest compute-unit limit the driver signs.
pub const MAX_SIGNED_LIMIT: u32 = max_u32(
    max_u32(cu::BONUS_BATCH, cu::ENABLE_LATE_BONUS),
    max_u32(cu::CLOSE_BONUS_PASS, cu::BONUS_FALLBACK),
);

/// The highest compute-unit price the command accepts, in micro-lamports:
/// at the largest signed limit a packet then pays at most
/// `MAX_PRIORITY_FEE_LAMPORTS` above the base fee.
pub const MAX_CU_PRICE: u64 = MAX_PRIORITY_FEE_LAMPORTS * 1_000_000 / MAX_SIGNED_LIMIT as u64;

/// The priority fee of one packet in lamports, rounded up as the runtime does.
pub fn priority_fee(cu_price: u64, limit: u32) -> u128 {
    (u128::from(cu_price) * u128::from(limit)).div_ceil(1_000_000)
}

/// A Solana CLI keypair file is a JSON array of 64 bytes, well under this.
const MAX_KEYPAIR_FILE_BYTES: u64 = 1_024;
/// Every SQLite database file starts with this header.
const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";

/// Refusals before the driver runs; they name a category, never a path or a
/// file's contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliError {
    Arguments,
    Keypair,
    Storage,
    /// The index is not bound to this program on some chain.
    Binding,
}

/// The crank's records: from the index, or unavailable there. Without them the
/// driver can still close this cranker's pass on a final market; an open pass
/// refuses (`ChainMismatch`) before anything is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Records {
    NotNeeded,
    Index(Vec<Row>),
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Enable,
    Crank,
    Fallback,
}

/// Where the chain identity comes from: an explicit genesis hash, or the
/// binding of a local index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChainSource {
    Genesis([u8; 32]),
    Index(PathBuf),
}

pub struct Args {
    pub command: Command,
    pub rpc: LoopbackRpc,
    pub market_id: [u8; 32],
    pub keypair: PathBuf,
    pub chain: ChainSource,
    pub cu_price: u64,
}

fn hex32(value: &str) -> Result<[u8; 32], CliError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(CliError::Arguments);
    }
    let mut out = [0; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte =
            u8::from_str_radix(&value[2 * i..2 * i + 2], 16).map_err(|_| CliError::Arguments)?;
    }
    Ok(out)
}

fn canonical_u64(value: &str) -> Result<u64, CliError> {
    let parsed = value.parse::<u64>().map_err(|_| CliError::Arguments)?;
    if parsed.to_string() != value {
        return Err(CliError::Arguments);
    }
    Ok(parsed)
}

/// `bonus <enable|crank|fallback> --rpc URL --market HEX --keypair PATH`, then
/// `--db PATH` (required for the crank) or `--genesis HEX` (enable and
/// fallback only), and an optional `--cu-price N`.
pub fn parse(args: Vec<OsString>) -> Result<Args, CliError> {
    let mut iter = args.into_iter();
    let command = match iter.next().as_ref().and_then(|value| value.to_str()) {
        Some("enable") => Command::Enable,
        Some("crank") => Command::Crank,
        Some("fallback") => Command::Fallback,
        _ => return Err(CliError::Arguments),
    };
    let rest: Vec<OsString> = iter.collect();
    if rest.len() % 2 != 0 {
        return Err(CliError::Arguments);
    }
    let mut fields = BTreeMap::new();
    for pair in rest.chunks_exact(2) {
        let name = pair[0].to_str().ok_or(CliError::Arguments)?;
        if !matches!(
            name,
            "--rpc" | "--market" | "--keypair" | "--db" | "--genesis" | "--cu-price"
        ) || fields.insert(name, pair[1].clone()).is_some()
        {
            return Err(CliError::Arguments);
        }
    }
    let text = |name: &str| -> Result<&str, CliError> {
        fields
            .get(name)
            .ok_or(CliError::Arguments)?
            .to_str()
            .ok_or(CliError::Arguments)
    };
    let rpc =
        LoopbackRpc::new(text("--rpc")?, RpcLimits::default()).map_err(|_| CliError::Arguments)?;
    let market_id = hex32(text("--market")?)?;
    let keypair = PathBuf::from(fields.get("--keypair").ok_or(CliError::Arguments)?);
    let chain = match (
        command,
        fields.get("--db"),
        fields.contains_key("--genesis"),
    ) {
        (_, Some(db), false) => ChainSource::Index(PathBuf::from(db)),
        (Command::Enable | Command::Fallback, None, true) => {
            let genesis = hex32(text("--genesis")?)?;
            if genesis == [0; 32] {
                return Err(CliError::Arguments);
            }
            ChainSource::Genesis(genesis)
        }
        _ => return Err(CliError::Arguments),
    };
    let cu_price = match fields.get("--cu-price") {
        None => 0,
        Some(_) => canonical_u64(text("--cu-price")?)?,
    };
    if cu_price > MAX_CU_PRICE {
        return Err(CliError::Arguments);
    }
    Ok(Args {
        command,
        rpc,
        market_id,
        keypair,
        chain,
        cu_price,
    })
}

/// A Solana CLI keypair file (a JSON array of the 64 secret and public bytes).
pub struct KeypairSigner(Keypair);

/// Opens a file that `lstat` shows as a regular file of at most `max` bytes,
/// never through a final symlink and never opening a device or a FIFO, then
/// checks that the opened handle is the inode `lstat` saw, still within `max`.
fn open_plain(path: &Path, max: u64) -> std::io::Result<File> {
    let refused = || std::io::Error::from(std::io::ErrorKind::InvalidInput);
    let seen = fs::symlink_metadata(path)?;
    if !seen.is_file() || seen.len() > max {
        return Err(refused());
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    let opened = file.metadata()?;
    if !opened.is_file() || opened.len() > max {
        return Err(refused());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (seen.dev(), seen.ino()) != (opened.dev(), opened.ino()) {
            return Err(refused());
        }
    }
    Ok(file)
}

impl KeypairSigner {
    /// Reads a regular file of at most 1 KiB, never through a symlink; the
    /// public half must match the secret half.
    pub fn read(path: &Path) -> Result<Self, CliError> {
        let file = open_plain(path, MAX_KEYPAIR_FILE_BYTES).map_err(|_| CliError::Keypair)?;
        let mut bytes = Vec::new();
        file.take(MAX_KEYPAIR_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| CliError::Keypair)?;
        if u64::try_from(bytes.len()).map_or(true, |len| len > MAX_KEYPAIR_FILE_BYTES) {
            return Err(CliError::Keypair);
        }
        let values: Vec<u8> = serde_json::from_slice(&bytes).map_err(|_| CliError::Keypair)?;
        Keypair::try_from(values.as_slice())
            .map(Self)
            .map_err(|_| CliError::Keypair)
    }
}

impl PacketSigner for KeypairSigner {
    fn pubkey(&self) -> Pubkey {
        Pubkey::new_from_array(self.0.pubkey().to_bytes())
    }
    fn sign(&mut self, message: &Message) -> Result<Vec<u8>, BonusCliError> {
        let mut transaction = Transaction::new_unsigned(message.clone());
        transaction
            .try_sign(&[&self.0], message.recent_blockhash)
            .map_err(|_| BonusCliError::Signing)?;
        bincode::serialize(&transaction).map_err(|_| BonusCliError::Signing)
    }
}

/// A market's records with their buyers from an index snapshot, looked up by
/// the market account the program derives from `market_id`.
pub fn market_rows(
    snapshot: &IndexSnapshot,
    market_id: &[u8; 32],
) -> Result<Vec<Row>, accounting::AccountingError> {
    accounting::late_bonus_records(snapshot, driver::market_key(market_id).to_bytes())
}

/// The genesis and, for the crank, the market's records from the local index.
/// The store is opened only when the path already holds a keeper store: an
/// SQLite file with the writer-lock file every `Store::open` leaves beside it.
/// So a mistyped path is not created, and neither another file nor another
/// tool's SQLite database gets a schema, a lock file or a journal-mode change.
/// `Store::open` opens the path again and refuses symlinks and hard links
/// itself. The store is dropped (with its writer lock) before returning.
pub fn chain_inputs(
    chain: &ChainSource,
    market_id: &[u8; 32],
    records: bool,
) -> Result<([u8; 32], Records), CliError> {
    let db = match chain {
        ChainSource::Genesis(genesis) => return Ok((*genesis, Records::NotNeeded)),
        ChainSource::Index(db) => db,
    };
    let mut header = [0; 16];
    open_plain(db, u64::MAX)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|_| CliError::Storage)?;
    let name = db.file_name().ok_or(CliError::Storage)?;
    let lock = db.with_file_name(format!("{}.writer-lock", name.to_string_lossy()));
    if &header != SQLITE_HEADER || !fs::symlink_metadata(lock).is_ok_and(|meta| meta.is_file()) {
        return Err(CliError::Storage);
    }
    let store = Store::open(db).map_err(|_| CliError::Storage)?;
    let snapshot = store.index_snapshot().map_err(|_| CliError::Storage)?;
    drop(store);
    let binding = snapshot.binding.as_ref().ok_or(CliError::Binding)?;
    if binding.program != market_client::ID.to_bytes() || binding.genesis == [0; 32] {
        return Err(CliError::Binding);
    }
    let rows = match records {
        false => Records::NotNeeded,
        true => market_rows(&snapshot, market_id).map_or(Records::Unavailable, Records::Index),
    };
    Ok((binding.genesis, rows))
}

fn signature(bytes: &[u8; 64]) -> String {
    bs58::encode(bytes).into_string()
}

fn error_value(error: &BonusCliError) -> Value {
    match error {
        BonusCliError::Unconfirmed {
            signature: sent,
            cause,
        } => json!({
            "error": "unconfirmed",
            "signature": signature(sent),
            "cause": cause.map(|cause| format!("{cause:?}")),
        }),
        BonusCliError::SignatureMismatch { sent } => json!({
            "error": "signature-mismatch",
            "signature": signature(sent),
        }),
        BonusCliError::Program { code, class } => json!({
            "error": "program",
            "code": code,
            "class": format!("{class:?}"),
        }),
        BonusCliError::CuHeadroom { consumed, limit } => json!({
            "error": "cu-headroom",
            "consumed": consumed,
            "limit": limit,
        }),
        other => json!({ "error": format!("{other:?}") }),
    }
}

/// One JSON line: how the run ended, every transaction that paid a fee and,
/// for the crank, where its records came from.
pub fn report_json(command: Command, records: &Records, report: &Report) -> String {
    let outcome = match &report.outcome {
        Ok(Outcome::Done) => json!("done"),
        Ok(Outcome::Waiting) => json!("waiting"),
        Err(error) => error_value(error),
    };
    let sent: Vec<Value> = report
        .sent
        .iter()
        .map(|step: &SentStep| {
            json!({
                "kind": step.kind,
                "signature": signature(&step.signature),
                "simulated_units": step.simulated_units,
                "limit": step.limit,
            })
        })
        .collect();
    let failed: Vec<Value> = report
        .failed
        .iter()
        .map(|step: &FailedStep| {
            json!({
                "kind": step.kind,
                "signature": signature(&step.signature),
                "code": step.code,
            })
        })
        .collect();
    let command = match command {
        Command::Enable => "enable",
        Command::Crank => "crank",
        Command::Fallback => "fallback",
    };
    let mut line = json!({
        "command": command,
        "outcome": outcome,
        "sent": sent,
        "failed": failed,
    });
    let source = match records {
        Records::NotNeeded => None,
        Records::Index(_) => Some("index"),
        Records::Unavailable => Some("unavailable"),
    };
    if let Some(source) = source {
        line["records"] = json!(source);
    }
    line.to_string()
}

/// How a command ended: a refusal before the run (stderr), or the run's
/// report (stdout), which failed when the run ended with an error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CliEnd {
    Refused(String),
    Report { line: String, failed: bool },
}

/// Runs one command.
pub fn cli(args: Vec<OsString>) -> CliEnd {
    let refused = |error: CliError| CliEnd::Refused(format!("keeper bonus refused: {error:?}"));
    let args = match parse(args) {
        Ok(args) => args,
        Err(error) => return refused(error),
    };
    let mut signer = match KeypairSigner::read(&args.keypair) {
        Ok(signer) => signer,
        Err(error) => return refused(error),
    };
    let (genesis, records) =
        match chain_inputs(&args.chain, &args.market_id, args.command == Command::Crank) {
            Ok(inputs) => inputs,
            Err(error) => return refused(error),
        };
    let report = match args.command {
        Command::Enable => driver::run_enable(
            &args.rpc,
            &mut signer,
            genesis,
            args.market_id,
            args.cu_price,
        ),
        Command::Crank => {
            let rows = match &records {
                Records::Index(rows) => rows.as_slice(),
                Records::NotNeeded | Records::Unavailable => &[],
            };
            driver::run_crank(
                &args.rpc,
                &mut signer,
                genesis,
                args.market_id,
                rows,
                args.cu_price,
            )
        }
        Command::Fallback => driver::run_fallback(
            &args.rpc,
            &mut signer,
            genesis,
            args.market_id,
            args.cu_price,
        ),
    };
    CliEnd::Report {
        line: report_json(args.command, &records, &report),
        failed: report.outcome.is_err(),
    }
}

#[cfg(test)]
#[path = "cli_tests.rs"]
mod tests;
