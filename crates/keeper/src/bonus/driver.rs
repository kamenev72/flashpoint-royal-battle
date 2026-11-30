//! IO driver of the rule-1 commands (plan FP-064): enable, crank and fallback.
//! One step per transaction: read finalized accounts, decide (`crank`), sign
//! through a `PacketSigner`, simulate, send, wait for Finalized, read again. No
//! local state survives a step, so a restarted run continues from the chain.

use super::{
    crank::{self, CrankStep, EnableStep, ErrorClass},
    market_records, plan_crank, wallet_records, BonusKeeperError,
};
use crate::rpc::{
    self, AccountSnapshot, Commitment, LatestBlockhash, LoopbackRpc, RpcAccount, RpcError,
    SignatureSnapshot, SimulationDetails, TransactionFailure,
};
use anchor_lang::{
    prelude::Pubkey,
    solana_program::{instruction::Instruction, system_program},
};
use market_client::{
    bonus::{self, BuyRecord, MarketBonus},
    cu,
    state::{seeds, status, BonusPass, Market},
    transaction::{expected_message, restore_legacy_transaction},
    BONUS_BATCH_RECORDS, ID,
};
use solana_message::Message;
use std::fmt;

/// Status polls per step before the driver gives up on finality.
const MAX_POLLS: usize = 300;
/// Retries of a read that the node cannot serve at the floor yet (-32016).
const MAX_PENDING_READS: usize = 150;
const CONTEXT_PENDING: i64 = -32016;
/// The node's preflight refused the packet; it was not forwarded.
const PREFLIGHT_REFUSED: i64 = -32002;

/// The RPC calls the driver makes; `LoopbackRpc` is the production one. The
/// names differ from the client's own methods so no call resolves back here.
pub trait BonusRpc {
    fn genesis(&self) -> Result<[u8; 32], RpcError>;
    fn read_accounts(&self, keys: &[[u8; 32]], floor: u64) -> Result<AccountSnapshot, RpcError>;
    fn fresh_blockhash(&self, floor: u64) -> Result<LatestBlockhash, RpcError>;
    fn simulate_packet(&self, packet: &[u8], floor: u64) -> Result<SimulationDetails, RpcError>;
    fn send_packet(&self, packet: &[u8], floor: u64) -> Result<[u8; 64], RpcError>;
    fn packet_status(&self, signature: &[u8; 64]) -> Result<SignatureSnapshot, RpcError>;
    fn finalized_height(&self, floor: u64) -> Result<u64, RpcError>;
    /// Wait before the next status poll or pending read.
    fn pause(&self);
}

impl BonusRpc for LoopbackRpc {
    fn genesis(&self) -> Result<[u8; 32], RpcError> {
        LoopbackRpc::genesis_hash(self)
    }
    fn read_accounts(&self, keys: &[[u8; 32]], floor: u64) -> Result<AccountSnapshot, RpcError> {
        (**self).multiple_accounts(keys, floor)
    }
    fn fresh_blockhash(&self, floor: u64) -> Result<LatestBlockhash, RpcError> {
        (**self).latest_blockhash(floor)
    }
    fn simulate_packet(&self, packet: &[u8], floor: u64) -> Result<SimulationDetails, RpcError> {
        (**self).simulate_transaction(packet, floor)
    }
    fn send_packet(&self, packet: &[u8], floor: u64) -> Result<[u8; 64], RpcError> {
        LoopbackRpc::send_transaction(self, packet, floor)
    }
    fn packet_status(&self, signature: &[u8; 64]) -> Result<SignatureSnapshot, RpcError> {
        LoopbackRpc::signature_statuses(self, &[*signature])
    }
    fn finalized_height(&self, floor: u64) -> Result<u64, RpcError> {
        LoopbackRpc::block_height(self, floor)
    }
    fn pause(&self) {
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
}

/// Signs exactly the message the driver built. A local key and an external
/// wallet both fit; the driver checks the packet against the message.
pub trait PacketSigner {
    fn pubkey(&self) -> Pubkey;
    /// The canonical signed legacy packet of `message`.
    fn sign(&mut self, message: &Message) -> Result<Vec<u8>, BonusCliError>;
}

/// Refusals carry only local categories and numeric codes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BonusCliError {
    Rpc(RpcError),
    Genesis,
    Account(&'static str),
    Keeper(BonusKeeperError),
    Signing,
    Packet,
    /// The node returned another signature for our packet, which it may have
    /// forwarded: `sent` is ours.
    SignatureMismatch {
        sent: [u8; 64],
    },
    /// The simulation failed outside the program instruction; nothing was sent.
    Simulation(&'static str),
    /// A sent packet landed and failed outside the program instruction.
    Landed(&'static str),
    CuHeadroom {
        consumed: u64,
        limit: u32,
    },
    Program {
        code: u32,
        class: ErrorClass,
    },
    /// The packet may have been sent and its fate is unknown: the node failed
    /// during or after the send (`cause`), or the polls ran out (`None`). It
    /// may still land; a new run reads the chain before it sends again.
    Unconfirmed {
        signature: [u8; 64],
        cause: Option<RpcError>,
    },
    Steps,
    /// The node served no new blockhash for the whole wait.
    Stalled,
}

impl fmt::Display for BonusCliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for BonusCliError {}
impl From<RpcError> for BonusCliError {
    fn from(error: RpcError) -> Self {
        Self::Rpc(error)
    }
}
impl From<BonusKeeperError> for BonusCliError {
    fn from(error: BonusKeeperError) -> Self {
        Self::Keeper(error)
    }
}

/// One finalized transaction the driver sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentStep {
    pub kind: &'static str,
    pub signature: [u8; 64],
    /// Simulated compute units of this packet (simulated, n=1).
    pub simulated_units: u64,
    pub limit: u32,
}

/// A sent packet that landed, paid its fee and failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FailedStep {
    pub kind: &'static str,
    pub signature: [u8; 64],
    /// The program code; `None` when it failed outside the program instruction.
    pub code: Option<u32>,
}

/// How a command ended without an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The work is done: the pass is final and this cranker holds no pass,
    /// the rule is on, or the fallback is applied.
    Done,
    /// Nothing to do yet: the market is not resolved, or the fallback deadline
    /// (inclusive, by the chain's clock) has not passed.
    Waiting,
}

/// What a run sent, and how it ended. An error keeps everything sent before
/// it, so the operator sees every transaction that paid a fee.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub outcome: Result<Outcome, BonusCliError>,
    pub sent: Vec<SentStep>,
    pub failed: Vec<FailedStep>,
}

enum Sent {
    Finalized(SentStep),
    /// The packet did not land: its blockhash expired, or the node's preflight
    /// refused it. Read again.
    NotLanded,
    /// The program refused in simulation; nothing was sent.
    Refused {
        code: u32,
    },
    /// The packet landed and failed; its fee is paid.
    Failed {
        signature: [u8; 64],
        code: Option<u32>,
        category: &'static str,
    },
}

/// What a run has sent so far.
#[derive(Default)]
struct Log {
    sent: Vec<SentStep>,
    failed: Vec<FailedStep>,
}

impl Log {
    fn report(self, outcome: Result<Outcome, BonusCliError>) -> Report {
        Report {
            outcome,
            sent: self.sent,
            failed: self.failed,
        }
    }

    /// Record one send; `Some` ends the run with that outcome, `None` reads
    /// again. A refused step is re-decided from the chain, never resent as is.
    fn settle(&mut self, kind: &'static str, sent: Sent) -> Result<Option<Outcome>, BonusCliError> {
        let code = match sent {
            Sent::Finalized(step) => {
                self.sent.push(step);
                return Ok(None);
            }
            Sent::NotLanded => return Ok(None),
            Sent::Refused { code } => code,
            Sent::Failed {
                signature,
                code,
                category,
            } => {
                self.failed.push(FailedStep {
                    kind,
                    signature,
                    code,
                });
                code.ok_or(BonusCliError::Landed(category))?
            }
        };
        match crank::classify_program_error(code) {
            ErrorClass::Final | ErrorClass::Resync => Ok(None),
            ErrorClass::RetryLater => Ok(Some(Outcome::Waiting)),
            class => Err(BonusCliError::Program { code, class }),
        }
    }
}

struct Session<'a, R: BonusRpc, S: PacketSigner> {
    rpc: &'a R,
    signer: &'a mut S,
    floor: u64,
    price: u64,
    /// The blockhash of the last packet this run signed.
    last_blockhash: Option<[u8; 32]>,
}

impl<R: BonusRpc, S: PacketSigner> Session<'_, R, S> {
    fn pending<T>(&self, mut read: impl FnMut(u64) -> Result<T, RpcError>) -> Result<T, RpcError> {
        for _ in 0..MAX_PENDING_READS {
            match read(self.floor) {
                Err(RpcError::Remote(CONTEXT_PENDING)) => self.rpc.pause(),
                other => return other,
            }
        }
        Err(RpcError::Remote(CONTEXT_PENDING))
    }

    fn accounts(&mut self, keys: &[Pubkey]) -> Result<Vec<Option<RpcAccount>>, BonusCliError> {
        let keys: Vec<[u8; 32]> = keys.iter().map(Pubkey::to_bytes).collect();
        let snapshot = self.pending(|floor| self.rpc.read_accounts(&keys, floor))?;
        if snapshot.accounts.len() != keys.len() {
            return Err(BonusCliError::Rpc(RpcError::InvalidResponse));
        }
        self.floor = self.floor.max(snapshot.context_slot);
        Ok(snapshot.accounts)
    }

    /// A blockhash no earlier packet of this run used: a repeated decision then
    /// never signs a packet the node already processed, and waiting for it
    /// paces the re-reads by the slot time.
    fn new_blockhash(&mut self) -> Result<LatestBlockhash, BonusCliError> {
        for _ in 0..MAX_PENDING_READS {
            let latest = self.pending(|floor| self.rpc.fresh_blockhash(floor))?;
            self.floor = self.floor.max(latest.context_slot);
            if self.last_blockhash != Some(latest.blockhash) {
                self.last_blockhash = Some(latest.blockhash);
                return Ok(latest);
            }
            self.rpc.pause();
        }
        Err(BonusCliError::Stalled)
    }

    /// The program code of a failure: the program instruction follows the two
    /// compute-budget ones.
    fn program_code(error: &TransactionFailure) -> (&'static str, Option<u32>) {
        match rpc::closed_user_simulation_failure(error) {
            (category, Some(2), code) => (category, code),
            (category, _, _) => (category, None),
        }
    }

    fn simulation_failure(error: &TransactionFailure) -> Result<Sent, BonusCliError> {
        match Self::program_code(error) {
            (_, Some(code)) => Ok(Sent::Refused { code }),
            ("blockhash-not-found" | "already-processed", None) => Ok(Sent::NotLanded),
            (category, None) => Err(BonusCliError::Simulation(category)),
        }
    }

    fn send(
        &mut self,
        kind: &'static str,
        instruction: Instruction,
        limit: u32,
    ) -> Result<Sent, BonusCliError> {
        let latest = self.new_blockhash()?;
        let message = expected_message(
            latest.blockhash.into(),
            &self.signer.pubkey(),
            &[instruction],
            limit,
            self.price,
        );
        let packet = self.signer.sign(&message)?;
        let checked =
            restore_legacy_transaction(&packet, &message).map_err(|_| BonusCliError::Packet)?;
        let simulation = self
            .rpc
            .simulate_packet(checked.packet_bytes(), self.floor)?;
        self.floor = self.floor.max(simulation.context_slot);
        if let Some(error) = &simulation.error {
            return Self::simulation_failure(error);
        }
        let consumed = simulation
            .compute_units_consumed
            .ok_or(BonusCliError::Simulation("units"))?;
        // Measured limits carry 25% headroom: never spend it, never raise them.
        if consumed.saturating_mul(5) > u64::from(limit).saturating_mul(4) {
            return Err(BonusCliError::CuHeadroom { consumed, limit });
        }
        let ours: [u8; 64] = (*checked.signature()).into();
        let signature = match self.rpc.send_packet(checked.packet_bytes(), self.floor) {
            Ok(signature) => signature,
            // The state moved between the simulation and the send; the node
            // refused before forwarding.
            Err(RpcError::Remote(PREFLIGHT_REFUSED)) => return Ok(Sent::NotLanded),
            Err(error) => {
                return Err(BonusCliError::Unconfirmed {
                    signature: ours,
                    cause: Some(error),
                })
            }
        };
        if signature != ours {
            return Err(BonusCliError::SignatureMismatch { sent: ours });
        }
        let step = SentStep {
            kind,
            signature,
            simulated_units: consumed,
            limit,
        };
        self.confirm(step, latest.last_valid_block_height)
            .map_err(|error| BonusCliError::Unconfirmed {
                signature,
                cause: Some(error),
            })?
            .ok_or(BonusCliError::Unconfirmed {
                signature,
                cause: None,
            })
    }

    /// Poll a sent packet until it finalizes or can no longer land; `None`
    /// when the polls run out first.
    fn confirm(&self, step: SentStep, last_valid: u64) -> Result<Option<Sent>, RpcError> {
        for _ in 0..MAX_POLLS {
            let snapshot = self.rpc.packet_status(&step.signature)?;
            match snapshot.statuses.first().cloned().flatten() {
                Some(status) if status.commitment == Some(Commitment::Finalized) => {
                    return Ok(Some(match &status.error {
                        None => Sent::Finalized(step),
                        Some(error) => {
                            let (category, code) = Self::program_code(error);
                            Sent::Failed {
                                signature: step.signature,
                                code,
                                category,
                            }
                        }
                    }));
                }
                Some(_) => {}
                None => {
                    // Past its last valid height the packet can no longer land.
                    let height = self.pending(|floor| self.rpc.finalized_height(floor))?;
                    if height > last_valid {
                        return Ok(Some(Sent::NotLanded));
                    }
                }
            }
            self.rpc.pause();
        }
        Ok(None)
    }
}

fn check_genesis<R: BonusRpc>(rpc: &R, genesis: [u8; 32]) -> Result<(), BonusCliError> {
    if rpc.genesis()? != genesis {
        return Err(BonusCliError::Genesis);
    }
    Ok(())
}

pub(super) fn market_key(market_id: &[u8; 32]) -> Pubkey {
    Pubkey::find_program_address(&[seeds::MARKET, market_id], &ID).0
}

fn decode_market(
    account: Option<&RpcAccount>,
    market_id: &[u8; 32],
) -> Result<Market, BonusCliError> {
    let market =
        crate::reconcile::decode_user_market(account.ok_or(BonusCliError::Account("market"))?)
            .map_err(|_| BonusCliError::Account("market"))?;
    if market.market_id != *market_id {
        return Err(BonusCliError::Account("market"));
    }
    Ok(market)
}

/// This cranker's pass, read the way `bonus_batch` reads it: a system-owned
/// address without data is vacant (anyone can send it lamports, and the
/// program only tops its rent up); any other owner but the program is refused.
fn decode_pass(account: Option<&RpcAccount>) -> Result<Option<BonusPass>, BonusCliError> {
    match account {
        None => Ok(None),
        Some(account) if account.owner == system_program::ID.to_bytes() => {
            if account.data.is_empty() {
                Ok(None)
            } else {
                Err(BonusCliError::Account("pass"))
            }
        }
        Some(account) => crate::reconcile::decode::<BonusPass>(account)
            .map(Some)
            .map_err(|_| BonusCliError::Account("pass")),
    }
}

/// Switch a freshly created, still PAUSED market without buys to rule 1. The
/// signer must be the config's creator authority.
pub fn run_enable<R: BonusRpc, S: PacketSigner>(
    rpc: &R,
    signer: &mut S,
    genesis: [u8; 32],
    market_id: [u8; 32],
    price: u64,
) -> Report {
    let mut log = Log::default();
    let outcome = enable_steps(&mut log, rpc, signer, genesis, market_id, price);
    log.report(outcome)
}

fn enable_steps<R: BonusRpc, S: PacketSigner>(
    log: &mut Log,
    rpc: &R,
    signer: &mut S,
    genesis: [u8; 32],
    market_id: [u8; 32],
    price: u64,
) -> Result<Outcome, BonusCliError> {
    check_genesis(rpc, genesis)?;
    let config = Pubkey::find_program_address(&[seeds::CONFIG], &ID).0;
    let market = market_key(&market_id);
    let mut session = Session {
        rpc,
        signer,
        floor: 0,
        price,
        last_blockhash: None,
    };
    for _ in 0..4 {
        let accounts = session.accounts(&[config, market])?;
        let config_account = crate::reconcile::decode_user_config(
            accounts[0]
                .as_ref()
                .ok_or(BonusCliError::Account("config"))?,
        )
        .map_err(|_| BonusCliError::Account("config"))?;
        let current = decode_market(accounts[1].as_ref(), &market_id)?;
        let creator = session.signer.pubkey();
        match crank::enable_step(config_account.creator_authority, &current, creator)? {
            EnableStep::AlreadyEnabled => return Ok(Outcome::Done),
            EnableStep::Send => {}
        }
        let instruction = crank::enable_instruction(&current, creator);
        let kind = "enable_late_bonus";
        let sent = session.send(kind, instruction, cu::ENABLE_LATE_BONUS)?;
        if let Some(outcome) = log.settle(kind, sent)? {
            return Ok(outcome);
        }
    }
    Err(BonusCliError::Steps)
}

/// Finish the bonus pass of a resolved rule-1 market with this signer as the
/// cranker, then close its pass. `rows` are the market's records with their
/// buyers from `indexer::accounting::late_bonus_records`; a final market needs
/// none to close the pass.
pub fn run_crank<R: BonusRpc, S: PacketSigner>(
    rpc: &R,
    signer: &mut S,
    genesis: [u8; 32],
    market_id: [u8; 32],
    rows: &[([u8; 32], BuyRecord)],
    price: u64,
) -> Report {
    let mut log = Log::default();
    let outcome = crank_steps(&mut log, rpc, signer, genesis, market_id, rows, price);
    log.report(outcome)
}

fn crank_steps<R: BonusRpc, S: PacketSigner>(
    log: &mut Log,
    rpc: &R,
    signer: &mut S,
    genesis: [u8; 32],
    market_id: [u8; 32],
    rows: &[([u8; 32], BuyRecord)],
    price: u64,
) -> Result<Outcome, BonusCliError> {
    check_genesis(rpc, genesis)?;
    let market = market_key(&market_id);
    let cranker = signer.pubkey();
    let (pass, _) = crank::pass_address(&market, &cranker);
    let mut session = Session {
        rpc,
        signer,
        floor: 0,
        price,
        last_blockhash: None,
    };
    let mut records: Option<Vec<BuyRecord>> = None;
    let mut lam: Option<u128> = None;
    let mut restarted = false;
    // Every batch, one restart (close plus its batches), the closing steps and
    // a few packets that do not land.
    let steps = rows.len().div_ceil(BONUS_BATCH_RECORDS).saturating_mul(2) + 8;
    for _ in 0..steps {
        let accounts = session.accounts(&[market, pass])?;
        let current = decode_market(accounts[0].as_ref(), &market_id)?;
        let own_pass = decode_pass(accounts[1].as_ref())?;
        let passing = current.status == status::RESOLVED
            && MarketBonus::decode(&current._reserved)
                .is_ok_and(|value| value.final_state == bonus::FINAL_OPEN);
        let (checked, level) = if passing {
            if records.is_none() {
                records = Some(market_records(&current, &wallet_records(rows))?);
            }
            let checked = records.as_deref().ok_or(BonusCliError::Steps)?;
            let level = match lam {
                Some(lam) => lam,
                None => *lam.insert(plan_crank(&current, checked, BONUS_BATCH_RECORDS)?.lam),
            };
            (checked, level)
        } else {
            (&[][..], 0)
        };
        let step = crank::crank_step(
            &current,
            own_pass.as_ref(),
            cranker,
            checked,
            level,
            BONUS_BATCH_RECORDS,
        )?;
        let (kind, limit) = match &step {
            CrankStep::Wait => return Ok(Outcome::Waiting),
            CrankStep::Done => return Ok(Outcome::Done),
            CrankStep::Batch { .. } => ("bonus_batch", cu::BONUS_BATCH),
            // A pass still dead after one finalized restart: stop.
            CrankStep::Close { restart: true } if restarted => {
                return Err(BonusKeeperError::PassState.into())
            }
            CrankStep::Close { .. } => ("close_bonus_pass", cu::CLOSE_BONUS_PASS),
        };
        let instruction = crank::crank_instruction(&current, cranker, level, &step)
            .ok_or(BonusCliError::Steps)?;
        let sent = session.send(kind, instruction, limit)?;
        if matches!(step, CrankStep::Close { restart: true }) && matches!(sent, Sent::Finalized(_))
        {
            restarted = true;
        }
        if let Some(outcome) = log.settle(kind, sent)? {
            return Ok(outcome);
        }
    }
    Err(BonusCliError::Steps)
}

/// Apply the status-quo scalars to a resolved rule-1 market whose pass did not
/// finish in time. Only sent on the operator's explicit command; the chain's
/// clock decides the deadline.
pub fn run_fallback<R: BonusRpc, S: PacketSigner>(
    rpc: &R,
    signer: &mut S,
    genesis: [u8; 32],
    market_id: [u8; 32],
    price: u64,
) -> Report {
    let mut log = Log::default();
    let outcome = fallback_steps(&mut log, rpc, signer, genesis, market_id, price);
    log.report(outcome)
}

fn fallback_steps<R: BonusRpc, S: PacketSigner>(
    log: &mut Log,
    rpc: &R,
    signer: &mut S,
    genesis: [u8; 32],
    market_id: [u8; 32],
    price: u64,
) -> Result<Outcome, BonusCliError> {
    check_genesis(rpc, genesis)?;
    let market = market_key(&market_id);
    let mut session = Session {
        rpc,
        signer,
        floor: 0,
        price,
        last_blockhash: None,
    };
    for _ in 0..4 {
        let accounts = session.accounts(&[market])?;
        let current = decode_market(accounts[0].as_ref(), &market_id)?;
        crank::fallback_deadline(&current)?;
        let fields =
            MarketBonus::decode(&current._reserved).map_err(|_| BonusKeeperError::NotLateBonus)?;
        if fields.final_state != bonus::FINAL_OPEN {
            return Ok(Outcome::Done);
        }
        let instruction = crank::fallback_instruction(&current);
        let kind = "bonus_fallback";
        let sent = session.send(kind, instruction, cu::BONUS_FALLBACK)?;
        if let Some(outcome) = log.settle(kind, sent)? {
            return Ok(outcome);
        }
    }
    Err(BonusCliError::Steps)
}

#[cfg(test)]
#[path = "driver_tests.rs"]
mod tests;
