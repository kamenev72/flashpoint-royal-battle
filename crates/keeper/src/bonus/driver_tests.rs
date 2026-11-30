//! The driver against a small in-memory chain that applies the rule-1
//! instructions the way the program does: account addresses from literal seeds,
//! the program's check order and its error codes.
use super::*;
use crate::bonus::tests::{accounts, wallet};
use crate::rpc::SignatureStatus;
use anchor_lang::{
    solana_program::system_program, AccountSerialize, AnchorDeserialize, Discriminator, Space,
};
use market_client::{
    bonus::{BonusError, Frozen, PassProgress, Scalars},
    instruction, state, MarketError,
};
use serde_json::{json, Value};
use solana_keypair::Keypair;
use solana_signer::Signer;
use solana_transaction::Transaction;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

const GENESIS: [u8; 32] = [7; 32];

struct TestSigner(Keypair);

impl PacketSigner for TestSigner {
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

/// A wallet that signs another message than the one it was shown.
struct SwappingSigner(TestSigner);

impl PacketSigner for SwappingSigner {
    fn pubkey(&self) -> Pubkey {
        self.0.pubkey()
    }
    fn sign(&mut self, message: &Message) -> Result<Vec<u8>, BonusCliError> {
        let mut other = message.clone();
        other.recent_blockhash = [9; 32].into();
        self.0.sign(&other)
    }
}

fn signer() -> TestSigner {
    TestSigner(Keypair::new_from_array([3; 32]))
}

fn custom(code: u32) -> Value {
    json!({"InstructionError": [2, {"Custom": code}]})
}

fn failure(code: u32) -> TransactionFailure {
    TransactionFailure::from_test_value(custom(code))
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn market_pda(market_id: &[u8; 32]) -> Pubkey {
    Pubkey::find_program_address(&[b"market", market_id], &ID).0
}

fn pass_pda(market: &Pubkey, cranker: &Pubkey) -> (Pubkey, u8) {
    Pubkey::find_program_address(&[b"bonus_pass", market.as_ref(), cranker.as_ref()], &ID)
}

/// The program's `bonus_error`, one to one.
fn bonus_code(error: BonusError) -> u32 {
    u32::from(match error {
        BonusError::Overflow => MarketError::BonusOverflow,
        BonusError::InvalidRecord => MarketError::BonusInvalidRecord,
        BonusError::TooManyRecords => MarketError::BonusTooManyRecords,
        BonusError::ChainMismatch => MarketError::BonusChainMismatch,
        BonusError::LamTooHigh => MarketError::BonusLamTooHigh,
        BonusError::LamNotTight => MarketError::BonusLamNotTight,
        BonusError::InvalidLayout => MarketError::BonusInvalidLayout,
    })
}

type Hook = Box<dyn FnOnce(&Chain)>;

#[derive(Default)]
struct Chain {
    config: RefCell<state::Config>,
    market: RefCell<Market>,
    passes: RefCell<BTreeMap<Pubkey, (BonusPass, PassProgress)>>,
    /// Landed packets and their failure, as the node reports it.
    statuses: RefCell<BTreeMap<[u8; 64], Option<Value>>>,
    /// Issued blockhashes and their last valid height.
    issued: RefCell<BTreeMap<[u8; 32], u64>>,
    now: Cell<i64>,
    height: Cell<u64>,
    /// How far the finalized height moves per height read.
    height_step: Cell<u64>,
    /// Moves with every wait: the latest blockhash changes with it.
    slot: Cell<u64>,
    sends: Cell<usize>,
    simulations: Cell<usize>,
    batch_units: Cell<u64>,
    /// Another actor's transaction that lands just before our next send.
    before_send: RefCell<Option<Hook>>,
    /// Another actor's transaction that finalizes just before our next
    /// simulation.
    before_simulate: RefCell<Option<Hook>>,
    /// The next packet lands only once the height has moved this far; until
    /// then it has no status.
    land_after: Cell<Option<u64>>,
    held: RefCell<Option<(Transaction, u64)>>,
    /// The next landed packet's status is never shown, as if its confirmation
    /// were lost.
    hide_next_status: Cell<bool>,
    /// The next packet is dropped: it never executes and has no status.
    drop_next_send: Cell<bool>,
    /// The node's preflight refuses the next send; nothing executes.
    refuse_next_send: Cell<bool>,
    /// The node's preflight refuses every send.
    refuse_all_sends: Cell<bool>,
    /// The next send passes simulation but fails on chain with this code.
    fail_next_landing: Cell<Option<u32>>,
    /// The next send passes simulation but fails on chain with this failure.
    fail_next_landing_with: RefCell<Option<Value>>,
    /// The node answers the next simulation with BlockhashNotFound.
    expire_next_simulation: Cell<bool>,
    /// The node returns another signature from the next send.
    wrong_signature: Cell<bool>,
    /// The node forwards the next packet, then the send call fails.
    lose_next_send_reply: Cell<bool>,
    /// The next status poll fails.
    fail_next_status: Cell<bool>,
    /// Waiting no longer moves the slot: the node keeps serving one blockhash.
    stall: Cell<bool>,
    /// Polls that show each landed packet as confirmed before finalized.
    confirm_polls: Cell<u32>,
    /// Confirmed polls left for the last landed packet; an account read
    /// before they run out fails the test.
    unfinalized: Cell<u32>,
    /// Account reads the node answers with -32016 first.
    pending_reads: Cell<usize>,
    /// The pass address holds lamports but no data, as anyone can arrange.
    prefunded_pass: Cell<bool>,
    /// A closed pass shows up again as it was. The program cannot produce this;
    /// it stands for a node that keeps serving a dead pass.
    keep_closed_pass: Cell<bool>,
}

impl Chain {
    fn new(market: Market) -> Self {
        let chain = Self::default();
        *chain.market.borrow_mut() = Market {
            version: state::ACCOUNT_VERSION,
            alpha_q64: state::ALPHA_Q64,
            ..market
        };
        *chain.config.borrow_mut() = state::Config {
            version: state::ACCOUNT_VERSION,
            creator_authority: wallet(7),
            ..state::Config::default()
        };
        // About a measured 27-record batch (cu_profile, `bonus_batch_open_27`).
        chain.batch_units.set(104_000);
        chain.height.set(1_000);
        chain.height_step.set(40);
        chain
    }

    fn resolved() -> Self {
        let (market, _, _) = accounts(true);
        let chain = Self::new(market);
        chain
            .now
            .set(fields(&chain.market.borrow()).resolved_ts + 10);
        chain
    }

    fn paused() -> Self {
        Self::new(Market {
            status: status::PAUSED,
            k: 2,
            ..Market::default()
        })
    }

    fn before_send(&self, hook: impl FnOnce(&Chain) + 'static) {
        *self.before_send.borrow_mut() = Some(Box::new(hook));
    }

    fn before_simulate(&self, hook: impl FnOnce(&Chain) + 'static) {
        *self.before_simulate.borrow_mut() = Some(Box::new(hook));
    }

    fn run_hook(&self, hook: &RefCell<Option<Hook>>) {
        let hook = hook.borrow_mut().take();
        if let Some(hook) = hook {
            hook(self);
        }
    }

    /// The node's view of a packet before it executes: a blockhash it never
    /// issued or that is past its height, or a signature it already processed.
    fn preflight(&self, transaction: &Transaction) -> Option<&'static str> {
        let signature: [u8; 64] = transaction.signatures[0].into();
        let blockhash = transaction.message.recent_blockhash.to_bytes();
        match self.issued.borrow().get(&blockhash) {
            _ if self.statuses.borrow().contains_key(&signature) => Some("AlreadyProcessed"),
            Some(&last_valid) if self.height.get() <= last_valid => None,
            _ => Some("BlockhashNotFound"),
        }
    }

    /// Execute the packet and record what the node shows for it.
    fn land(&self, transaction: &Transaction) {
        let signature: [u8; 64] = transaction.signatures[0].into();
        let result = match (
            self.fail_next_landing_with.borrow_mut().take(),
            self.fail_next_landing.take(),
        ) {
            (Some(raw), _) => Some(raw),
            (None, Some(code)) => Some(custom(code)),
            (None, None) => self.execute(transaction, true).err().map(custom),
        };
        if !self.hide_next_status.replace(false) {
            self.statuses.borrow_mut().insert(signature, result);
            self.unfinalized.set(self.confirm_polls.get());
        }
    }

    /// A held packet lands once the chain has moved far enough.
    fn land_held(&self) {
        let due = matches!(&*self.held.borrow(), Some((_, at)) if self.height.get() >= *at);
        if due {
            let (transaction, _) = self.held.borrow_mut().take().unwrap();
            self.land(&transaction);
        }
    }

    fn account<T: AccountSerialize + Space>(value: &T) -> RpcAccount {
        let mut data = Vec::new();
        value.try_serialize(&mut data).unwrap();
        assert_eq!(data.len(), 8 + T::INIT_SPACE);
        RpcAccount {
            owner: ID.to_bytes(),
            space: Some(data.len() as u64),
            data,
            executable: false,
            lamports: 1,
            rent_epoch: 0,
        }
    }

    fn set_fields(&self, update: impl FnOnce(&mut MarketBonus)) {
        let mut market = self.market.borrow_mut();
        let mut value = fields(&market);
        update(&mut value);
        market._reserved = value.encode();
    }

    /// Apply one program instruction to the chain; `Err` is the program code.
    fn execute(&self, transaction: &Transaction, apply: bool) -> Result<u64, u32> {
        let code = |error: MarketError| u32::from(error);
        let message = &transaction.message;
        let ix = &message.instructions[2];
        let at =
            |index: u8| Pubkey::new_from_array(message.account_keys[usize::from(index)].to_bytes());
        let key = |n: usize| at(ix.accounts[n]);
        assert_eq!(at(ix.program_id_index), ID);
        let signer = at(0);
        let data = ix.data.as_slice();
        let market = self.market.borrow().clone();
        let address = market_pda(&market.market_id);
        let value = fields(&market);
        if let Some(mut args) = data.strip_prefix(instruction::BonusBatch::DISCRIMINATOR) {
            let args = instruction::BonusBatch::deserialize(&mut args).unwrap();
            let (pass_key, bump) = pass_pda(&address, &signer);
            assert_eq!(
                (0..6).map(key).collect::<Vec<_>>(),
                [
                    address,
                    pass_key,
                    signer,
                    system_program::ID,
                    event_authority(),
                    ID
                ]
            );
            if market.status != status::RESOLVED {
                return Err(code(MarketError::NotResolved));
            }
            if value.rule != bonus::RULE_LATE_BONUS {
                return Err(code(MarketError::BonusNotEnabled));
            }
            if value.final_state != bonus::FINAL_OPEN {
                return Err(code(MarketError::BonusAlreadyFinal));
            }
            let lam = bonus::clamp_lam(args.lam);
            let mut passes = self.passes.borrow_mut();
            let (mut pass, mut progress) = match passes.get(&signer) {
                Some((pass, progress)) => {
                    if pass.lam != lam || pass.count != args.expected_count {
                        return Err(code(MarketError::BonusPassMismatch));
                    }
                    (pass.clone(), *progress)
                }
                None if args.expected_count == 0 => {
                    let progress = PassProgress::new(lam);
                    let pass = BonusPass {
                        version: state::ACCOUNT_VERSION,
                        bump,
                        market: address,
                        cranker: signer,
                        lam: progress.lam,
                        ..BonusPass::default()
                    };
                    (pass, progress)
                }
                None => return Err(code(MarketError::BonusPassMismatch)),
            };
            let frozen = Frozen {
                winning_outcome: market.winning_outcome,
                r_final: market.r_final,
                s_winner: market.s_winner,
                answer_since: value.open_secs,
            };
            progress
                .feed(&args.records, &frozen, market.buy_count)
                .map_err(bonus_code)?;
            let mut scalars = None;
            if progress.count == market.buy_count {
                scalars = Some(
                    progress
                        .finish(&value.buy_chain, market.buy_count)
                        .map_err(bonus_code)?,
                );
            }
            if apply {
                pass.count = progress.count;
                pass.chain = progress.chain;
                passes.insert(signer, (pass, progress));
                if let Some(scalars) = scalars {
                    drop(passes);
                    self.set_fields(|value| {
                        value.final_state = bonus::FINAL_PASS;
                        value.scalars = scalars;
                    });
                }
            }
            return Ok(self.batch_units.get());
        }
        if data == instruction::CloseBonusPass::DISCRIMINATOR {
            assert_eq!(
                (0..5).map(key).collect::<Vec<_>>(),
                [
                    address,
                    pass_pda(&address, &signer).0,
                    signer,
                    event_authority(),
                    ID
                ]
            );
            if !self.passes.borrow().contains_key(&signer) {
                // Anchor's `Account` on a pass that is gone: AccountNotInitialized
                // at zero lamports, AccountOwnedByWrongProgram once refunded.
                return Err(if self.prefunded_pass.get() {
                    3007
                } else {
                    3012
                });
            }
            if apply && !self.keep_closed_pass.get() {
                self.passes.borrow_mut().remove(&signer);
            }
            return Ok(20_000);
        }
        if data == instruction::EnableLateBonus::DISCRIMINATOR {
            let config = Pubkey::find_program_address(&[b"config"], &ID).0;
            assert_eq!(
                (0..5).map(key).collect::<Vec<_>>(),
                [config, address, signer, event_authority(), ID]
            );
            if signer != self.config.borrow().creator_authority {
                return Err(code(MarketError::UnauthorizedCreator));
            }
            // As the program: only a paused market.
            if market.status != status::PAUSED {
                return Err(code(MarketError::InvalidStatus));
            }
            if value.rule == bonus::RULE_LATE_BONUS {
                return Err(code(MarketError::BonusAlreadyEnabled));
            }
            if market.buy_count != 0 {
                return Err(code(MarketError::BonusHasBuys));
            }
            if apply {
                let now = self.now.get();
                self.market.borrow_mut()._reserved = MarketBonus {
                    rule: bonus::RULE_LATE_BONUS,
                    last_resume_ts: now,
                    ..MarketBonus::default()
                }
                .encode();
            }
            // About the measured enable (cu_profile).
            return Ok(15_000);
        }
        if data == instruction::BonusFallback::DISCRIMINATOR {
            assert_eq!(
                (0..3).map(key).collect::<Vec<_>>(),
                [address, event_authority(), ID]
            );
            if market.status != status::RESOLVED {
                return Err(code(MarketError::NotResolved));
            }
            if value.rule != bonus::RULE_LATE_BONUS {
                return Err(code(MarketError::BonusNotEnabled));
            }
            if value.final_state != bonus::FINAL_OPEN {
                return Err(code(MarketError::BonusAlreadyFinal));
            }
            if self.now.get() < value.resolved_ts + bonus::FALLBACK_SECS {
                return Err(code(MarketError::BonusTooEarly));
            }
            if apply {
                self.set_fields(|value| {
                    value.final_state = bonus::FINAL_FALLBACK;
                    value.scalars = Scalars::default();
                });
            }
            return Ok(15_000);
        }
        panic!("unexpected instruction");
    }
}

fn fields(market: &Market) -> MarketBonus {
    MarketBonus::decode(&market._reserved).unwrap()
}

impl BonusRpc for Chain {
    fn genesis(&self) -> Result<[u8; 32], RpcError> {
        Ok(GENESIS)
    }
    fn read_accounts(&self, keys: &[[u8; 32]], floor: u64) -> Result<AccountSnapshot, RpcError> {
        self.land_held();
        if self.pending_reads.get() > 0 {
            self.pending_reads.set(self.pending_reads.get() - 1);
            return Err(RpcError::Remote(CONTEXT_PENDING));
        }
        assert_eq!(
            self.unfinalized.get(),
            0,
            "accounts read before the last packet finalized"
        );
        let market = self.market.borrow();
        let address = market_pda(&market.market_id);
        let config = Pubkey::find_program_address(&[b"config"], &ID).0;
        let accounts = keys
            .iter()
            .map(|key| {
                let key = Pubkey::new_from_array(*key);
                if key == address {
                    return Some(Self::account(&*market));
                }
                if key == config {
                    return Some(Self::account(&*self.config.borrow()));
                }
                let pass = self
                    .passes
                    .borrow()
                    .values()
                    .find(|(pass, _)| pass_pda(&address, &pass.cranker).0 == key)
                    .map(|(pass, _)| Self::account(pass));
                pass.or_else(|| {
                    self.prefunded_pass.get().then(|| RpcAccount {
                        owner: system_program::ID.to_bytes(),
                        space: Some(0),
                        data: Vec::new(),
                        executable: false,
                        lamports: 890_880,
                        rent_epoch: 0,
                    })
                })
            })
            .collect();
        Ok(AccountSnapshot {
            context_slot: floor.max(self.height.get()),
            accounts,
        })
    }
    fn fresh_blockhash(&self, _floor: u64) -> Result<LatestBlockhash, RpcError> {
        self.land_held();
        let mut blockhash = [0; 32];
        blockhash[..8].copy_from_slice(&self.slot.get().to_le_bytes());
        // A blockhash keeps the last valid height of its first issue.
        let last_valid_block_height = *self
            .issued
            .borrow_mut()
            .entry(blockhash)
            .or_insert(self.height.get() + 150);
        Ok(LatestBlockhash {
            context_slot: self.height.get(),
            blockhash,
            last_valid_block_height,
        })
    }
    fn simulate_packet(&self, packet: &[u8], floor: u64) -> Result<SimulationDetails, RpcError> {
        self.land_held();
        self.simulations.set(self.simulations.get() + 1);
        self.run_hook(&self.before_simulate);
        if self.expire_next_simulation.replace(false) {
            // The blockhash runs out between issue and simulation.
            self.height.set(self.height.get() + 200);
        }
        let transaction: Transaction = bincode::deserialize(packet).unwrap();
        if let Some(refusal) = self.preflight(&transaction) {
            return Ok(SimulationDetails {
                context_slot: floor,
                error: Some(TransactionFailure::from_test_value(json!(refusal))),
                compute_units_consumed: None,
                logs: Vec::new(),
            });
        }
        let (error, units) = match self.execute(&transaction, false) {
            Ok(units) => (None, Some(units)),
            Err(code) => (Some(failure(code)), Some(1_000)),
        };
        Ok(SimulationDetails {
            context_slot: floor,
            error,
            compute_units_consumed: units,
            logs: Vec::new(),
        })
    }
    fn send_packet(&self, packet: &[u8], _floor: u64) -> Result<[u8; 64], RpcError> {
        self.land_held();
        self.sends.set(self.sends.get() + 1);
        let transaction: Transaction = bincode::deserialize(packet).unwrap();
        self.run_hook(&self.before_send);
        if self.refuse_next_send.replace(false)
            || self.refuse_all_sends.get()
            || self.preflight(&transaction).is_some()
        {
            return Err(RpcError::Remote(-32002));
        }
        let signature: [u8; 64] = transaction.signatures[0].into();
        if self.drop_next_send.replace(false) {
            return Ok(signature);
        }
        match self.land_after.take() {
            Some(after) => {
                *self.held.borrow_mut() = Some((transaction, self.height.get() + after));
            }
            None => self.land(&transaction),
        }
        if self.wrong_signature.replace(false) {
            let mut other = signature;
            other[0] ^= 1;
            return Ok(other);
        }
        if self.lose_next_send_reply.replace(false) {
            return Err(RpcError::Timeout);
        }
        Ok(signature)
    }
    fn packet_status(&self, signature: &[u8; 64]) -> Result<SignatureSnapshot, RpcError> {
        self.land_held();
        if self.fail_next_status.replace(false) {
            return Err(RpcError::Timeout);
        }
        let status = self.statuses.borrow().get(signature).map(|error| {
            let left = self.unfinalized.get();
            let commitment = if left > 0 {
                self.unfinalized.set(left - 1);
                Commitment::Confirmed
            } else {
                Commitment::Finalized
            };
            SignatureStatus {
                slot: self.height.get(),
                confirmations: None,
                commitment: Some(commitment),
                error: error.clone().map(TransactionFailure::from_test_value),
            }
        });
        Ok(SignatureSnapshot {
            context_slot: self.height.get(),
            statuses: vec![status],
        })
    }
    fn finalized_height(&self, _floor: u64) -> Result<u64, RpcError> {
        // Time passes while the driver waits for a missing status. A held
        // packet becomes visible on the next status poll or read.
        self.height.set(self.height.get() + self.height_step.get());
        self.slot.set(self.slot.get() + 1);
        Ok(self.height.get())
    }
    fn pause(&self) {
        if !self.stall.get() {
            self.slot.set(self.slot.get() + 1);
        }
    }
}

impl Chain {
    fn resolved_failing(code: u32) -> Self {
        let chain = Self::resolved();
        chain.fail_next_landing.set(Some(code));
        chain
    }
}

fn crank(chain: &Chain, rows: &[([u8; 32], BuyRecord)]) -> Report {
    run_crank(chain, &mut signer(), GENESIS, market_id(chain), rows, 0)
}

fn rows() -> Vec<([u8; 32], BuyRecord)> {
    let (_, _, replayed) = accounts(true);
    replayed
        .iter()
        .map(|row| (row.authority.to_bytes(), row.record))
        .collect()
}

fn market_id(chain: &Chain) -> [u8; 32] {
    chain.market.borrow().market_id
}

fn kinds(report: &Report) -> Vec<&'static str> {
    report.sent.iter().map(|step| step.kind).collect()
}

fn planned_lam() -> u128 {
    let (market, _, replayed) = accounts(true);
    let records: Vec<BuyRecord> = replayed.iter().map(|row| row.record).collect();
    plan_crank(&market, &records, 27).unwrap().lam
}

fn planned_scalars() -> Scalars {
    let (market, _, replayed) = accounts(true);
    let records: Vec<BuyRecord> = replayed.iter().map(|row| row.record).collect();
    let mut progress = PassProgress::new(planned_lam());
    progress
        .feed(&records, &crate::bonus::frozen(&market).unwrap(), 9)
        .unwrap();
    progress.finish(&fields(&market).buy_chain, 9).unwrap()
}

/// A pass of the test signer at `lam`, four records in.
fn partial_pass(chain: &Chain, lam: u128) {
    let market = chain.market.borrow().clone();
    let key = signer().pubkey();
    let records: Vec<BuyRecord> = rows().iter().map(|(_, record)| *record).collect();
    let ix = crank::crank_instruction(
        &market,
        key,
        lam,
        &CrankStep::Batch {
            expected_count: 0,
            records: records[..4].to_vec(),
        },
    )
    .unwrap();
    let message = expected_message([1; 32].into(), &key, &[ix], 1_400_000, 0);
    let packet = signer().sign(&message).unwrap();
    chain
        .execute(&bincode::deserialize(&packet).unwrap(), true)
        .unwrap();
}

/// Another cranker's final batch.
fn finish_elsewhere(chain: &Chain) {
    chain.set_fields(|value| {
        value.final_state = bonus::FINAL_PASS;
        value.scalars = Scalars {
            tau: 1,
            k: bonus::ONE,
            lam: 1,
        };
    });
}

#[test]
fn crank_finishes_the_pass_and_returns_the_rent() {
    let chain = Chain::resolved();
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(report.outcome.clone(), Ok(Outcome::Done));
    assert_eq!(kinds(&report), ["bonus_batch", "close_bonus_pass"]);
    let value = fields(&chain.market.borrow());
    assert_eq!(value.final_state, bonus::FINAL_PASS);
    assert_eq!(value.scalars, planned_scalars());
    assert!(chain.passes.borrow().is_empty());
    // A second run finds nothing to do and sends nothing.
    let again = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(
        (again.outcome.clone(), again.sent.len()),
        (Ok(Outcome::Done), 0)
    );
    assert_eq!(chain.sends.get(), 2);
}

#[test]
fn crank_resumes_its_own_partial_pass_and_restarts_a_dead_one() {
    let lam = planned_lam();
    let chain = Chain::resolved();
    partial_pass(&chain, lam);
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(kinds(&report), ["bonus_batch", "close_bonus_pass"]);
    assert_eq!(fields(&chain.market.borrow()).scalars, planned_scalars());

    // A pass at another level can never finish: closed, then a fresh pass.
    let chain = Chain::resolved();
    partial_pass(&chain, lam / 2);
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(
        kinds(&report),
        ["close_bonus_pass", "bonus_batch", "close_bonus_pass"]
    );
    assert_eq!(fields(&chain.market.borrow()).scalars, planned_scalars());

    // inventory: negative
    // A pass still dead after its restart close finalized stops the run.
    let chain = Chain::resolved();
    partial_pass(&chain, lam / 2);
    chain.keep_closed_pass.set(true);
    assert_eq!(
        run_crank(
            &chain,
            &mut signer(),
            GENESIS,
            market_id(&chain),
            &rows(),
            0
        )
        .outcome,
        Err(BonusCliError::Keeper(BonusKeeperError::PassState))
    );
    assert_eq!(chain.sends.get(), 1);
    assert_eq!(
        fields(&chain.market.borrow()).final_state,
        bonus::FINAL_OPEN
    );
}

#[test]
fn an_expired_restart_close_is_not_counted_as_a_restart() {
    let chain = Chain::resolved();
    partial_pass(&chain, planned_lam() / 2);
    chain.drop_next_send.set(true);
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    // The dropped close expired and was signed again with a fresh blockhash.
    assert_eq!(
        kinds(&report),
        ["close_bonus_pass", "bonus_batch", "close_bonus_pass"]
    );
    assert_eq!(chain.sends.get(), 4);
    assert_eq!(fields(&chain.market.borrow()).scalars, planned_scalars());
}

#[test]
fn a_prefunded_pass_address_is_a_fresh_pass() {
    // Anyone can send lamports to the pass address; the program treats a
    // system-owned address without data as vacant and the crank must too.
    let chain = Chain::resolved();
    chain.prefunded_pass.set(true);
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(
        (report.outcome.clone(), kinds(&report)),
        (Ok(Outcome::Done), vec!["bonus_batch", "close_bonus_pass"])
    );
    assert_eq!(fields(&chain.market.borrow()).scalars, planned_scalars());
}

#[test]
fn a_final_market_closes_this_crankers_pass_without_records() {
    let chain = Chain::resolved();
    partial_pass(&chain, planned_lam());
    chain
        .now
        .set(fields(&chain.market.borrow()).resolved_ts + bonus::FALLBACK_SECS);
    run_fallback(&chain, &mut signer(), GENESIS, market_id(&chain), 0);
    // The index can no longer rebuild the records; closing the pass needs none.
    let report = run_crank(&chain, &mut signer(), GENESIS, market_id(&chain), &[], 0);
    assert_eq!(
        (report.outcome.clone(), kinds(&report)),
        (Ok(Outcome::Done), vec!["close_bonus_pass"])
    );
    assert!(chain.passes.borrow().is_empty());
}

#[test]
fn a_lost_confirmation_is_read_back_from_the_chain() {
    let chain = Chain::resolved();
    chain.hide_next_status.set(true);
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(report.outcome.clone(), Ok(Outcome::Done));
    // The batch landed unseen; the next read showed the final pass, so only
    // the close is reported and nothing was sent twice.
    assert_eq!(kinds(&report), ["close_bonus_pass"]);
    assert_eq!(chain.sends.get(), 2);
    assert_eq!(fields(&chain.market.borrow()).scalars, planned_scalars());
}

#[test]
fn the_driver_reads_again_only_after_finality() {
    let chain = Chain::resolved();
    // Every account read asserts that no sent packet is still unfinalized.
    chain.confirm_polls.set(3);
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(kinds(&report), ["bonus_batch", "close_bonus_pass"]);
    assert_eq!(chain.sends.get(), 2);
}

#[test]
fn another_cranker_finishing_first_ends_the_run() {
    let chain = Chain::resolved();
    chain.before_send(finish_elsewhere);
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(
        (report.outcome.clone(), report.sent.len()),
        (Ok(Outcome::Done), 0)
    );
    // Our batch landed after theirs and paid its fee: the report says so.
    let failed: Vec<_> = report
        .failed
        .iter()
        .map(|step| (step.kind, step.code))
        .collect();
    assert_eq!(
        failed,
        [(
            "bonus_batch",
            Some(u32::from(MarketError::BonusAlreadyFinal))
        )]
    );
    assert_eq!(chain.sends.get(), 1);
    assert!(chain.passes.borrow().is_empty());
}

#[test]
fn a_send_refused_by_preflight_reads_again() {
    // The state moved between our simulation and our send: the node's preflight
    // refuses, nothing lands, and the next read decides.
    let chain = Chain::resolved();
    chain.before_send(finish_elsewhere);
    chain.refuse_next_send.set(true);
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(
        (report.outcome.clone(), report.sent.len()),
        (Ok(Outcome::Done), 0)
    );
    assert_eq!(chain.sends.get(), 1);
}

#[test]
fn a_close_that_finds_its_pass_gone_reads_again() {
    // An earlier close of the same pass was still unfinalized when we read.
    let chain = Chain::resolved();
    partial_pass(&chain, planned_lam());
    finish_elsewhere(&chain);
    chain.before_send(|chain| chain.passes.borrow_mut().clear());
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(
        (report.outcome.clone(), report.sent.len()),
        (Ok(Outcome::Done), 0)
    );
    assert_eq!(report.failed[0].code, Some(3012));
    assert_eq!(chain.sends.get(), 1);
}

#[test]
fn an_expired_blockhash_in_simulation_signs_again() {
    let chain = Chain::resolved();
    chain.expire_next_simulation.set(true);
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(kinds(&report), ["bonus_batch", "close_bonus_pass"]);
    assert_eq!((chain.simulations.get(), chain.sends.get()), (3, 2));
}

#[test]
fn pending_reads_are_retried_then_refused() {
    let chain = Chain::resolved();
    chain.pending_reads.set(3);
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(report.outcome.clone(), Ok(Outcome::Done));
    // inventory: negative
    let chain = Chain::resolved();
    chain.pending_reads.set(MAX_PENDING_READS);
    assert_eq!(
        run_crank(
            &chain,
            &mut signer(),
            GENESIS,
            market_id(&chain),
            &rows(),
            0
        )
        .outcome,
        Err(BonusCliError::Rpc(RpcError::Remote(CONTEXT_PENDING)))
    );
    assert_eq!(chain.sends.get(), 0);
}

// inventory: negative
#[test]
fn the_packet_must_be_the_built_message_and_the_node_must_return_its_signature() {
    let chain = Chain::resolved();
    assert_eq!(
        run_crank(
            &chain,
            &mut SwappingSigner(signer()),
            GENESIS,
            market_id(&chain),
            &rows(),
            0
        )
        .outcome,
        Err(BonusCliError::Packet)
    );
    assert_eq!((chain.simulations.get(), chain.sends.get()), (0, 0));
    chain.wrong_signature.set(true);
    let report = crank(&chain, &rows());
    // The error names our packet, which the node did forward.
    let Err(BonusCliError::SignatureMismatch { sent }) = report.outcome else {
        panic!("{:?}", report.outcome);
    };
    assert!(chain.statuses.borrow().contains_key(&sent));
}

// inventory: negative
#[test]
fn a_landed_program_failure_stops_the_run_with_its_code() {
    let chain = Chain::resolved();
    let code = u32::from(MarketError::BonusLamNotTight);
    chain.fail_next_landing.set(Some(code));
    assert_eq!(
        run_crank(
            &chain,
            &mut signer(),
            GENESIS,
            market_id(&chain),
            &rows(),
            0
        )
        .outcome,
        Err(BonusCliError::Program {
            code,
            class: ErrorClass::Bug,
        })
    );
    assert_eq!(chain.sends.get(), 1);
    // The failed packet paid its fee, and the stopped run still reports it.
    let report = crank(&Chain::resolved_failing(code), &rows());
    let failed: Vec<_> = report
        .failed
        .iter()
        .map(|step| (step.kind, step.code))
        .collect();
    assert_eq!(failed, [("bonus_batch", Some(code))]);
    assert_eq!(
        fields(&chain.market.borrow()).final_state,
        bonus::FINAL_OPEN
    );
}

// inventory: negative
#[test]
fn a_cranker_that_cannot_pay_the_pass_rent_is_not_a_keeper_bug() {
    // The system transfer inside the pass creation fails with its own code 1.
    let chain = Chain::resolved();
    chain.fail_next_landing.set(Some(1));
    assert_eq!(
        run_crank(
            &chain,
            &mut signer(),
            GENESIS,
            market_id(&chain),
            &rows(),
            0
        )
        .outcome,
        Err(BonusCliError::Program {
            code: 1,
            class: ErrorClass::Runtime,
        })
    );
}

// inventory: negative
#[test]
fn crank_refuses_before_sending_what_it_cannot_prove() {
    let chain = Chain::resolved();
    assert_eq!(
        run_crank(
            &chain,
            &mut signer(),
            [8; 32],
            market_id(&chain),
            &rows(),
            0
        )
        .outcome,
        Err(BonusCliError::Genesis)
    );
    let mut wrong = rows();
    wrong[3].1.since += 1;
    assert_eq!(
        run_crank(&chain, &mut signer(), GENESIS, market_id(&chain), &wrong, 0).outcome,
        Err(BonusCliError::Keeper(BonusKeeperError::ChainMismatch))
    );
    assert_eq!(
        run_crank(&chain, &mut signer(), GENESIS, [9; 32], &rows(), 0).outcome,
        Err(BonusCliError::Account("market"))
    );
    // Limits keep 25% headroom: one unit above 80% is refused.
    let headroom = u64::from(cu::BONUS_BATCH) * 4 / 5;
    chain.batch_units.set(headroom + 1);
    assert_eq!(
        run_crank(
            &chain,
            &mut signer(),
            GENESIS,
            market_id(&chain),
            &rows(),
            0
        )
        .outcome,
        Err(BonusCliError::CuHeadroom {
            consumed: headroom + 1,
            limit: cu::BONUS_BATCH,
        })
    );
    assert_eq!(chain.sends.get(), 0);
    chain.batch_units.set(headroom);
    let report = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(report.sent[0].simulated_units, headroom);
    assert_eq!(report.outcome.clone(), Ok(Outcome::Done));
    let (paused, _, _) = accounts(false);
    let open = Chain::new(paused);
    let report = run_crank(&open, &mut signer(), GENESIS, market_id(&open), &rows(), 0);
    assert_eq!(
        (report.outcome.clone(), report.sent.len()),
        (Ok(Outcome::Waiting), 0)
    );
}

#[test]
fn enable_switches_a_paused_market_once() {
    let chain = Chain::paused();
    let mut creator = signer();
    chain.config.borrow_mut().creator_authority = creator.pubkey();
    let report = run_enable(&chain, &mut creator, GENESIS, market_id(&chain), 0);
    assert_eq!(
        (report.outcome.clone(), kinds(&report)),
        (Ok(Outcome::Done), vec!["enable_late_bonus"])
    );
    assert_eq!(fields(&chain.market.borrow()).rule, bonus::RULE_LATE_BONUS);
    let again = run_enable(&chain, &mut creator, GENESIS, market_id(&chain), 0);
    assert_eq!(again.sent.len(), 0);
    // inventory: negative
    let other = Chain::paused();
    assert_eq!(
        run_enable(&other, &mut signer(), GENESIS, market_id(&other), 0).outcome,
        Err(BonusCliError::Keeper(BonusKeeperError::Unauthorized))
    );
    assert_eq!(other.sends.get(), 0);
}

#[test]
fn enable_loses_the_race_to_a_buy_or_to_another_enable() {
    // inventory: negative
    let chain = Chain::paused();
    chain.config.borrow_mut().creator_authority = signer().pubkey();
    chain.before_send(|chain| chain.market.borrow_mut().buy_count = 1);
    assert_eq!(
        run_enable(&chain, &mut signer(), GENESIS, market_id(&chain), 0).outcome,
        Err(BonusCliError::Program {
            code: u32::from(MarketError::BonusHasBuys),
            class: ErrorClass::Permanent,
        })
    );
    assert_eq!(fields(&chain.market.borrow()).rule, bonus::RULE_STATUS_QUO);

    let chain = Chain::paused();
    chain.config.borrow_mut().creator_authority = signer().pubkey();
    chain.before_send(|chain| chain.set_fields(|value| value.rule = bonus::RULE_LATE_BONUS));
    let report = run_enable(&chain, &mut signer(), GENESIS, market_id(&chain), 0);
    assert_eq!(
        (report.outcome.clone(), report.sent.len()),
        (Ok(Outcome::Done), 0)
    );
    assert_eq!(chain.sends.get(), 1);

    // A resume lands first: the program refuses, the re-read says not paused.
    let chain = Chain::paused();
    chain.config.borrow_mut().creator_authority = signer().pubkey();
    chain.before_send(|chain| chain.market.borrow_mut().status = status::OPEN);
    let report = run_enable(&chain, &mut signer(), GENESIS, market_id(&chain), 0);
    assert_eq!(
        report.outcome,
        Err(BonusCliError::Keeper(BonusKeeperError::NotPaused))
    );
    assert_eq!(fields(&chain.market.borrow()).rule, bonus::RULE_STATUS_QUO);

    // Another enable and a resume land first: the market is rule 1, so done.
    let chain = Chain::paused();
    chain.config.borrow_mut().creator_authority = signer().pubkey();
    chain.before_send(|chain| {
        chain.set_fields(|value| value.rule = bonus::RULE_LATE_BONUS);
        chain.market.borrow_mut().status = status::OPEN;
    });
    let report = run_enable(&chain, &mut signer(), GENESIS, market_id(&chain), 0);
    assert_eq!(
        (report.outcome.clone(), report.sent.len()),
        (Ok(Outcome::Done), 0)
    );
}

#[test]
fn fallback_waits_for_the_chain_clock_then_applies_once() {
    let chain = Chain::resolved();
    let report = run_fallback(&chain, &mut signer(), GENESIS, market_id(&chain), 0);
    assert_eq!(
        (report.outcome.clone(), report.sent.len()),
        (Ok(Outcome::Waiting), 0)
    );
    // A failed simulation never reaches the node.
    assert_eq!((chain.simulations.get(), chain.sends.get()), (1, 0));
    assert_eq!(
        fields(&chain.market.borrow()).final_state,
        bonus::FINAL_OPEN
    );
    chain
        .now
        .set(fields(&chain.market.borrow()).resolved_ts + bonus::FALLBACK_SECS);
    let report = run_fallback(&chain, &mut signer(), GENESIS, market_id(&chain), 0);
    assert_eq!(
        (report.outcome.clone(), kinds(&report)),
        (Ok(Outcome::Done), vec!["bonus_fallback"])
    );
    assert_eq!(
        fields(&chain.market.borrow()).final_state,
        bonus::FINAL_FALLBACK
    );
    // After the fallback the crank has nothing to pass.
    let crank = run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    assert_eq!(
        (crank.outcome.clone(), crank.sent.len()),
        (Ok(Outcome::Done), 0)
    );
    // A market whose pass finished needs no fallback.
    let chain = Chain::resolved();
    run_crank(
        &chain,
        &mut signer(),
        GENESIS,
        market_id(&chain),
        &rows(),
        0,
    );
    chain
        .now
        .set(fields(&chain.market.borrow()).resolved_ts + bonus::FALLBACK_SECS);
    let report = run_fallback(&chain, &mut signer(), GENESIS, market_id(&chain), 0);
    assert_eq!(
        (report.outcome.clone(), report.sent.len()),
        (Ok(Outcome::Done), 0)
    );
    assert_eq!(chain.sends.get(), 2);
}

#[test]
fn a_packet_that_lands_late_is_waited_for_until_its_last_valid_height() {
    // No status for two polls, then the batch lands: one send, no resend.
    let chain = Chain::resolved();
    chain.land_after.set(Some(80));
    let report = crank(&chain, &rows());
    assert_eq!(kinds(&report), ["bonus_batch", "close_bonus_pass"]);
    assert_eq!((chain.sends.get(), report.failed.len()), (2, 0));
    // It lands exactly at its last valid height, which still counts.
    let chain = Chain::resolved();
    chain.height_step.set(50);
    chain.land_after.set(Some(150));
    let report = crank(&chain, &rows());
    assert_eq!(kinds(&report), ["bonus_batch", "close_bonus_pass"]);
    assert_eq!(chain.sends.get(), 2);
}

#[test]
fn every_packet_of_a_run_has_its_own_blockhash() {
    // A restart sends two identical closes; the node would refuse the second
    // as already processed under the same blockhash.
    let chain = Chain::resolved();
    partial_pass(&chain, planned_lam() / 2);
    let report = crank(&chain, &rows());
    assert_eq!(
        kinds(&report),
        ["close_bonus_pass", "bonus_batch", "close_bonus_pass"]
    );
    let mut signatures: Vec<_> = report.sent.iter().map(|step| step.signature).collect();
    signatures.sort();
    signatures.dedup();
    assert_eq!(signatures.len(), 3);
}

#[test]
fn a_close_on_a_refunded_empty_pass_address_reads_again() {
    // An earlier close removed the pass and someone sent lamports to the
    // empty address before ours landed: Anchor answers 3007, not 3012.
    let chain = Chain::resolved();
    partial_pass(&chain, planned_lam());
    finish_elsewhere(&chain);
    chain.before_send(|chain| {
        chain.passes.borrow_mut().clear();
        chain.prefunded_pass.set(true);
    });
    let report = crank(&chain, &rows());
    assert_eq!(
        (report.outcome.clone(), report.sent.len()),
        (Ok(Outcome::Done), 0)
    );
    assert_eq!(report.failed[0].code, Some(3007));
}

#[test]
fn a_refusal_in_simulation_costs_nothing_and_is_not_reported_as_failed() {
    let chain = Chain::resolved();
    chain.before_simulate(finish_elsewhere);
    let report = crank(&chain, &rows());
    assert_eq!(
        (report.outcome.clone(), report.sent.len()),
        (Ok(Outcome::Done), 0)
    );
    assert!(report.failed.is_empty());
    assert_eq!(chain.sends.get(), 0);
}

// inventory: negative
#[test]
fn a_landed_failure_outside_the_program_is_reported_with_its_fee() {
    let chain = Chain::resolved();
    *chain.fail_next_landing_with.borrow_mut() =
        Some(json!({"InstructionError": [2, "ComputationalBudgetExceeded"]}));
    let report = crank(&chain, &rows());
    assert_eq!(
        report.outcome,
        Err(BonusCliError::Landed("instruction-error"))
    );
    let failed: Vec<_> = report
        .failed
        .iter()
        .map(|step| (step.kind, step.code))
        .collect();
    assert_eq!(failed, [("bonus_batch", None)]);
}

// inventory: negative
#[test]
fn runs_end_within_their_bounds_and_keep_what_they_sent() {
    // A node that refuses every send: the step budget ends the run.
    let chain = Chain::resolved();
    chain.refuse_all_sends.set(true);
    assert_eq!(crank(&chain, &rows()).outcome, Err(BonusCliError::Steps));
    assert_eq!(chain.sends.get(), 10);
    // The close never finalizes: the polls end the run, and the report keeps
    // the finalized batch and names the packet still in flight.
    let chain = Chain::resolved();
    chain.before_send(|chain| chain.before_send(|chain| chain.confirm_polls.set(1_000)));
    let report = crank(&chain, &rows());
    assert_eq!(kinds(&report), ["bonus_batch"]);
    assert_eq!(
        report.outcome,
        Err(BonusCliError::Unconfirmed {
            signature: in_flight(&chain, &signatures(&report)),
            cause: None,
        })
    );
    assert_eq!(chain.sends.get(), 2);
    // A node that serves one blockhash for the whole wait ends the run before
    // the close is signed.
    let chain = Chain::resolved();
    chain.stall.set(true);
    let report = crank(&chain, &rows());
    assert_eq!(
        (report.outcome.clone(), kinds(&report)),
        (Err(BonusCliError::Stalled), vec!["bonus_batch"])
    );
    assert_eq!(chain.sends.get(), 1);
    // Enable and fallback stop after four packets that do not land.
    let chain = Chain::paused();
    chain.config.borrow_mut().creator_authority = signer().pubkey();
    chain.refuse_all_sends.set(true);
    assert_eq!(
        run_enable(&chain, &mut signer(), GENESIS, market_id(&chain), 0).outcome,
        Err(BonusCliError::Steps)
    );
    assert_eq!(chain.sends.get(), 4);
    let chain = Chain::resolved();
    chain
        .now
        .set(fields(&chain.market.borrow()).resolved_ts + bonus::FALLBACK_SECS);
    chain.refuse_all_sends.set(true);
    assert_eq!(
        run_fallback(&chain, &mut signer(), GENESIS, market_id(&chain), 0).outcome,
        Err(BonusCliError::Steps)
    );
    assert_eq!(chain.sends.get(), 4);
}

fn signatures(report: &Report) -> Vec<[u8; 64]> {
    report.sent.iter().map(|step| step.signature).collect()
}

/// The one packet the chain processed that is not among `known`.
fn in_flight(chain: &Chain, known: &[[u8; 64]]) -> [u8; 64] {
    let mut rest = chain
        .statuses
        .borrow()
        .keys()
        .copied()
        .filter(|signature| !known.contains(signature))
        .collect::<Vec<_>>();
    assert_eq!(rest.len(), 1);
    rest.remove(0)
}

// inventory: negative
#[test]
fn a_node_failure_after_the_send_names_the_packet_in_flight() {
    // The send call fails after the node forwarded the batch: the run reports
    // the landed packet.
    let chain = Chain::resolved();
    chain.lose_next_send_reply.set(true);
    let report = crank(&chain, &rows());
    let batch = in_flight(&chain, &[]);
    assert_eq!(
        (report.outcome.clone(), report.sent.len()),
        (
            Err(BonusCliError::Unconfirmed {
                signature: batch,
                cause: Some(RpcError::Timeout),
            }),
            0
        )
    );
    // The next run resumes from the chain: it sends the close, not the batch
    // again, and a failed status poll names the close.
    chain.fail_next_status.set(true);
    let report = crank(&chain, &rows());
    assert_eq!(
        (report.outcome.clone(), report.sent.len()),
        (
            Err(BonusCliError::Unconfirmed {
                signature: in_flight(&chain, &[batch]),
                cause: Some(RpcError::Timeout),
            }),
            0
        )
    );
    // Both landed: the third run finds the work done and sends nothing.
    assert_eq!(crank(&chain, &rows()).outcome, Ok(Outcome::Done));
    assert_eq!(chain.sends.get(), 2);
}
