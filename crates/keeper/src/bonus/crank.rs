//! Pure steps of the rule-1 enable and crank commands (plan FP-064). Each step
//! is decided from accounts read at finalized commitment, so a driver that sends
//! one step, waits for finality and reads again is idempotent across restarts:
//! the pass's on-chain count, not a local batch index, says what comes next.

use super::{chain_of, market_fields, BonusKeeperError};
use anchor_lang::{
    error::{ErrorCode as AnchorError, ERROR_CODE_OFFSET},
    prelude::Pubkey,
    solana_program::instruction::Instruction,
    solana_program::system_program,
};
use market_client::{
    accounts,
    bonus::{self, BuyRecord},
    state::{self, seeds, status, BonusPass, Market},
    MarketError, ID,
};

/// What `bonus enable` does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnableStep {
    Send,
    AlreadyEnabled,
}

/// Decide whether `signer` may switch `market` to rule 1 now: the program's rule,
/// only a PAUSED market without buys. The read is finalized, so a resume inside
/// the finality lag is not seen: enable before resuming and wait for the command
/// to finish.
pub fn enable_step(
    creator_authority: Pubkey,
    market: &Market,
    signer: Pubkey,
) -> Result<EnableStep, BonusKeeperError> {
    if signer != creator_authority {
        return Err(BonusKeeperError::Unauthorized);
    }
    let fields = bonus::MarketBonus::decode(&market._reserved)
        .map_err(|_| BonusKeeperError::NotLateBonus)?;
    if fields.rule == bonus::RULE_LATE_BONUS {
        return Ok(EnableStep::AlreadyEnabled);
    }
    if market.buy_count != 0 {
        return Err(BonusKeeperError::HasBuys);
    }
    if market.status != status::PAUSED {
        return Err(BonusKeeperError::NotPaused);
    }
    Ok(EnableStep::Send)
}

/// What `bonus crank` does next for one cranker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CrankStep {
    /// The market is not resolved yet.
    Wait,
    /// Feed the next records; `expected_count` is the pass's on-chain count.
    Batch {
        expected_count: u64,
        records: Vec<BuyRecord>,
    },
    /// Close this cranker's pass. `restart` is set when the pass can never
    /// finish (another level or other records): the next pass starts at zero.
    Close { restart: bool },
    /// The scalars are final and this cranker holds no pass.
    Done,
}

/// The market account's address.
pub fn market_address(market: &Market) -> Pubkey {
    Pubkey::find_program_address(&[seeds::MARKET, &market.market_id], &ID).0
}

/// This cranker's pass address and its canonical bump.
pub fn pass_address(market: &Pubkey, cranker: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[seeds::BONUS_PASS, market.as_ref(), cranker.as_ref()], &ID)
}

/// Decide the next crank step. `records` are the market's checked records
/// (`market_records`), `lam` the planned level (`plan_crank`) and `batch` the
/// records per packet. Records and level matter only while the pass is open: a
/// final market needs neither to close this cranker's pass.
pub fn crank_step(
    market: &Market,
    pass: Option<&BonusPass>,
    cranker: Pubkey,
    records: &[BuyRecord],
    lam: u128,
    batch: usize,
) -> Result<CrankStep, BonusKeeperError> {
    let fields = market_fields(market)?;
    match market.status {
        status::OPEN | status::PAUSED => return Ok(CrankStep::Wait),
        status::RESOLVED => {}
        _ => return Err(BonusKeeperError::NotResolved),
    }
    if batch == 0 {
        return Err(BonusKeeperError::Pass);
    }
    let address = market_address(market);
    if let Some(pass) = pass {
        let (_, bump) = pass_address(&address, &cranker);
        if pass.version != state::ACCOUNT_VERSION
            || pass.bump != bump
            || pass.market != address
            || pass.cranker != cranker
        {
            return Err(BonusKeeperError::PassState);
        }
    }
    if fields.final_state != bonus::FINAL_OPEN {
        return Ok(match pass {
            Some(_) => CrankStep::Close { restart: false },
            None => CrankStep::Done,
        });
    }
    if u64::try_from(records.len()).ok() != Some(market.buy_count) {
        return Err(BonusKeeperError::ChainMismatch);
    }
    let start = match pass {
        None => 0,
        Some(pass) => {
            // The program sets PASS in the batch that feeds the last record.
            if pass.count >= market.buy_count {
                return Err(BonusKeeperError::PassState);
            }
            let fed = usize::try_from(pass.count).map_err(|_| BonusKeeperError::PassState)?;
            if pass.lam != bonus::clamp_lam(lam) || pass.chain != chain_of(&records[..fed]) {
                return Ok(CrankStep::Close { restart: true });
            }
            fed
        }
    };
    let end = start.saturating_add(batch).min(records.len());
    Ok(CrankStep::Batch {
        expected_count: u64::try_from(start).map_err(|_| BonusKeeperError::PassState)?,
        records: records[start..end].to_vec(),
    })
}

/// The earliest second the program accepts `bonus_fallback`, inclusive.
pub fn fallback_deadline(market: &Market) -> Result<i64, BonusKeeperError> {
    let fields = market_fields(market)?;
    if market.status != status::RESOLVED {
        return Err(BonusKeeperError::NotResolved);
    }
    fields
        .resolved_ts
        .checked_add(bonus::FALLBACK_SECS)
        .ok_or(BonusKeeperError::Timeline)
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

/// The enable instruction; the creator authority signs.
pub fn enable_instruction(market: &Market, creator: Pubkey) -> Instruction {
    market_client::enable_late_bonus(accounts::EnableLateBonus {
        config: Pubkey::find_program_address(&[seeds::CONFIG], &ID).0,
        market: market_address(market),
        creator,
        event_authority: event_authority(),
        program: ID,
    })
}

/// The instruction for one crank step, or `None` for a step that sends nothing.
pub fn crank_instruction(
    market: &Market,
    cranker: Pubkey,
    lam: u128,
    step: &CrankStep,
) -> Option<Instruction> {
    let address = market_address(market);
    let (pass, _) = pass_address(&address, &cranker);
    match step {
        CrankStep::Wait | CrankStep::Done => None,
        CrankStep::Batch {
            expected_count,
            records,
        } => Some(market_client::bonus_batch(
            accounts::BonusBatch {
                market: address,
                pass,
                cranker,
                system_program: system_program::ID,
                event_authority: event_authority(),
                program: ID,
            },
            lam,
            *expected_count,
            records.clone(),
        )),
        CrankStep::Close { .. } => {
            Some(market_client::close_bonus_pass(accounts::CloseBonusPass {
                market: address,
                pass,
                cranker,
                event_authority: event_authority(),
                program: ID,
            }))
        }
    }
}

/// The fallback instruction; it has no signer, any fee payer sends it.
pub fn fallback_instruction(market: &Market) -> Instruction {
    market_client::bonus_fallback(accounts::BonusFallbackAccounts {
        market: market_address(market),
        event_authority: event_authority(),
        program: ID,
    })
}

/// How a driver treats a program error code from a simulation or a failed
/// transaction. The driver always reads the accounts again before deciding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorClass {
    /// The step is moot: the scalars are final, or the rule is already on.
    Final,
    /// The program will refuse this market for good.
    Permanent,
    /// A deadline has not passed yet.
    RetryLater,
    /// The accounts moved under the step: read again and decide again.
    Resync,
    /// The program refused what the keeper checked: a keeper bug or a wrong
    /// history.
    Bug,
    /// Not a decision of this program: a framework, account or funding failure
    /// (for example a cranker that cannot pay the pass rent). The code says which.
    Runtime,
}

pub fn classify_program_error(code: u32) -> ErrorClass {
    let is = |error: MarketError| code == u32::from(error);
    if is(MarketError::BonusAlreadyFinal) || is(MarketError::BonusAlreadyEnabled) {
        ErrorClass::Final
    } else if is(MarketError::BonusHasBuys) || is(MarketError::BonusNotEnabled) {
        ErrorClass::Permanent
    } else if is(MarketError::BonusTooEarly) {
        ErrorClass::RetryLater
    } else if is(MarketError::BonusPassMismatch)
        || is(MarketError::NotResolved)
        // An enable that a resume overtook: the re-read says NotPaused, or
        // AlreadyEnabled if another enable landed first.
        || is(MarketError::InvalidStatus)
        // A close whose pass an earlier, then unfinalized, close removed;
        // 3007 when someone has already sent lamports to the empty address.
        || code == u32::from(AnchorError::AccountNotInitialized)
        || code == u32::from(AnchorError::AccountOwnedByWrongProgram)
    {
        ErrorClass::Resync
    } else if code < ERROR_CODE_OFFSET {
        ErrorClass::Runtime
    } else {
        ErrorClass::Bug
    }
}

#[cfg(test)]
#[path = "crank_tests.rs"]
mod tests;
