//! FP-064 rule-1 market cycle on the SBF program in LiteSVM: enable, buys around
//! a VAR pause, resolve, the keeper's pass in batches, payouts with records and
//! with a cursor, the valve, the fallback and VOID. A money ledger runs after
//! every transaction: tokens are conserved and the vault holds exactly what the
//! market still owes, so it never goes below its obligations.

use anchor_lang::{
    event::EVENT_IX_TAG_LE, prelude::Clock, AccountDeserialize, AnchorDeserialize, Discriminator,
    InstructionData, ToAccountMetas,
};
use flashpoint_keeper::bonus::{
    crank::{self, CrankStep},
    frozen, market_records, plan_crank, position_records, wallet_records,
};
use flashpoint_market::{
    accounts,
    bonus::{self, BuyRecord, ClaimProgress, Frozen, MarketBonus, PassProgress, Scalars},
    events::{BonusBatchApplied, Bought, Settled, SettlementKind},
    instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, BonusPass, ClaimCursor, Market, Position},
    MarketError, ID,
};
use litesvm::{types::TransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction,
    program_fixture::{load_market, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{
        create_account_with_rent_ix, create_classic_token_accounts, init_account3_ix, mint_to_ix,
        token_amount, TOKEN,
    },
    RoleKeys,
};
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
/// Unix time of market creation; buys are placed at `T0 + seconds`.
const T0: i64 = 1_800_000_000;
const FUNDS: u64 = 50_000_000;
/// Records per batch in the cycle: small, so the pass takes several batches.
const BATCH: usize = 4;

type Sent = Result<TransactionMetadata, TransactionError>;

fn code(error: MarketError) -> u32 {
    error.into()
}

/// The program error of the first instruction after the two compute-budget ones.
fn assert_code(result: Sent, expected: MarketError) {
    assert_eq!(
        result.err(),
        Some(TransactionError::InstructionError(
            2,
            InstructionError::Custom(code(expected))
        ))
    );
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

/// The single `emit_cpi` event of type `E` in a transaction.
fn event<E: AnchorDeserialize + Discriminator>(meta: &TransactionMetadata) -> E {
    let mut found = meta
        .inner_instructions
        .iter()
        .flatten()
        .filter_map(|inner| {
            let data = &inner.instruction.data;
            (data.len() >= 16
                && data[..8] == EVENT_IX_TAG_LE[..]
                && data[8..16] == E::DISCRIMINATOR[..])
                .then(|| E::try_from_slice(&data[16..]).expect("event body"))
        });
    let event = found.next().expect("event emitted");
    assert!(found.next().is_none(), "one event of the kind");
    event
}

fn chain_of<'a>(records: impl IntoIterator<Item = &'a BuyRecord>) -> [u8; 32] {
    records
        .into_iter()
        .fold(bonus::EMPTY_CHAIN, |chain, record| {
            bonus::chain_step(&chain, record)
        })
}

struct Wallet {
    key: Keypair,
    token: Pubkey,
    position: Pubkey,
}

struct Cycle {
    svm: LiteSVM,
    roles: RoleKeys,
    cranker: Keypair,
    mint: Pubkey,
    treasury: Pubkey,
    config: Pubkey,
    market: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
    wallets: Vec<Wallet>,
    records: Vec<([u8; 32], BuyRecord)>,
    minted: u64,
    nonce: u64,
    intent: u8,
    /// Wallets whose buys carry the admin as referrer, which accrues cashback.
    referred: Vec<usize>,
}

impl Cycle {
    /// A config and one created k=2 market; `wallets` funded token accounts.
    fn new(wallets: usize) -> Self {
        let (mut svm, _) = load_market();
        let roles = RoleKeys::new();
        let cranker = Keypair::new();
        let keys: Vec<Keypair> = (0..wallets).map(|_| Keypair::new()).collect();
        for key in [
            roles.payer.pubkey(),
            roles.admin.pubkey(),
            roles.creator.pubkey(),
            roles.pauser.pubkey(),
            roles.resolver.pubkey(),
            roles.random.pubkey(),
            cranker.pubkey(),
        ]
        .into_iter()
        .chain(keys.iter().map(Signer::pubkey))
        {
            svm.airdrop(&key, 10_000_000_000)
                .expect("local test funding");
        }
        let token = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &keys[0],
            Some(&roles.payer.pubkey()),
            &roles.admin.pubkey(),
            FUNDS,
        );
        let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
        let config = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID).0;
        let referral_vault = Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID).0;
        let args = CreateMarketArgs {
            source_id: 1,
            fixture_id: 64,
            template_id: 2,
            template_version: 1,
            question_key: [3; 32],
            birth_ref: [4; 32],
            terms_hash: [5; 32],
            k: 2,
            admission_deadline_slot: 0,
        };
        let id = market_client::market_id(
            args.source_id,
            args.fixture_id,
            args.template_id,
            args.template_version,
            &args.question_key,
            &args.birth_ref,
        );
        let market = Pubkey::find_program_address(&[state::seeds::MARKET, &id], &ID).0;
        let active_slot = Pubkey::find_program_address(
            &[
                state::seeds::ACTIVE_SLOT,
                &[args.source_id],
                &args.fixture_id.to_le_bytes(),
                &args.template_id.to_le_bytes(),
                &args.question_key,
            ],
            &ID,
        )
        .0;
        let vault = Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID).0;
        let mut cycle = Self {
            svm,
            roles,
            cranker,
            mint: token.mint,
            treasury: token.destination,
            config,
            market,
            active_slot,
            vault,
            wallets: Vec::new(),
            records: Vec::new(),
            minted: FUNDS,
            nonce: 0,
            intent: 0,
            referred: Vec::new(),
        };
        let position = |key: &Keypair| {
            Pubkey::find_program_address(
                &[
                    state::seeds::POSITION,
                    market.as_ref(),
                    key.pubkey().as_ref(),
                ],
                &ID,
            )
            .0
        };
        let mut keys = keys.into_iter();
        let first = keys.next().expect("one wallet");
        cycle.wallets.push(Wallet {
            position: position(&first),
            key: first,
            token: token.source,
        });
        for key in keys {
            let account = Keypair::new();
            let payer = cycle.roles.payer.insecure_clone();
            let ixs = [
                create_account_with_rent_ix(&payer.pubkey(), &account.pubkey(), 165, 3_000_000),
                init_account3_ix(&account.pubkey(), &cycle.mint, &key.pubkey()),
                mint_to_ix(&cycle.mint, &account.pubkey(), &payer.pubkey(), FUNDS),
            ];
            cycle.minted += FUNDS;
            cycle.wallets.push(Wallet {
                position: position(&key),
                key,
                token: account.pubkey(),
            });
            cycle.send(&payer, &[&account], &ixs).expect("wallet token");
        }
        cycle.set_time(T0);
        let payer = cycle.roles.payer.insecure_clone();
        let admin = cycle.roles.admin.insecure_clone();
        let init = Instruction {
            program_id: ID,
            accounts: accounts::InitConfig {
                config,
                referral_vault,
                payer: payer.pubkey(),
                upgrade_authority: admin.pubkey(),
                program_data,
                usdc_mint: cycle.mint,
                treasury_destination: cycle.treasury,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::InitConfig {
                authorities: InitAuthorities {
                    admin: admin.pubkey(),
                    creator_authority: cycle.roles.creator.pubkey(),
                    resolver_authority: cycle.roles.resolver.pubkey(),
                    pauser_authority: cycle.roles.pauser.pubkey(),
                },
            }
            .data(),
        };
        cycle.send(&payer, &[&admin], &[init]).expect("config");
        let creator = cycle.roles.creator.insecure_clone();
        let create = Instruction {
            program_id: ID,
            accounts: accounts::CreateMarket {
                config,
                creator: creator.pubkey(),
                payer: payer.pubkey(),
                usdc_mint: cycle.mint,
                market,
                active_slot,
                vault,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket { args }.data(),
        };
        cycle.send(&payer, &[&creator], &[create]).expect("market");
        cycle
    }

    // ---------------------------------------------------------------- state

    fn set_time(&mut self, unix_timestamp: i64) {
        let mut clock = self.svm.get_sysvar::<Clock>();
        clock.unix_timestamp = unix_timestamp;
        self.svm.set_sysvar(&clock);
    }

    fn market_state(&self) -> Market {
        let account = self.svm.get_account(&self.market).expect("Market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("Market state")
    }

    fn fields(&self) -> MarketBonus {
        MarketBonus::decode(&self.market_state()._reserved).expect("market layout")
    }

    fn position(&self, wallet: usize) -> Position {
        let account = self
            .svm
            .get_account(&self.wallets[wallet].position)
            .expect("Position exists");
        Position::try_deserialize(&mut account.data.as_slice()).expect("Position state")
    }

    fn balance(&self, wallet: usize) -> u64 {
        token_amount(&self.svm, &self.wallets[wallet].token)
    }

    fn lamports(&self, key: &Pubkey) -> u64 {
        self.svm
            .get_account(key)
            .map_or(0, |account| account.lamports)
    }

    fn pass_address(&self, cranker: &Pubkey) -> Pubkey {
        crank::pass_address(&self.market, cranker).0
    }

    fn cursor_address(&self, wallet: usize) -> Pubkey {
        Pubkey::find_program_address(
            &[
                state::seeds::CLAIM_CURSOR,
                self.wallets[wallet].position.as_ref(),
            ],
            &ID,
        )
        .0
    }

    fn records_of(&self, wallet: usize) -> Vec<BuyRecord> {
        let owner = self.wallets[wallet].key.pubkey().to_bytes();
        self.records
            .iter()
            .filter(|(authority, _)| *authority == owner)
            .map(|(_, record)| *record)
            .collect()
    }

    /// The money ledger (AC-7.2). Tokens only move between the wallets, the
    /// treasury and the vault, and the vault equals what the market's counters
    /// say it still owes: a transfer that differs from its counter, or a payout
    /// beyond R or the accrued cashback, breaks it. `settle` checks each claim's
    /// exact amount.
    fn check_ledger(&self) {
        let held: u64 = self
            .wallets
            .iter()
            .map(|wallet| token_amount(&self.svm, &wallet.token))
            .sum::<u64>()
            + token_amount(&self.svm, &self.treasury);
        let Some(account) = self.svm.get_account(&self.market) else {
            assert_eq!(held, self.minted, "tokens are conserved");
            return;
        };
        let market = Market::try_deserialize(&mut account.data.as_slice()).expect("Market");
        let vault = token_amount(&self.svm, &self.vault);
        assert_eq!(held + vault, self.minted, "tokens are conserved");
        assert!(market.paid_winnings <= market.r_final, "winnings within R");
        assert!(market.paid_cashback <= market.cashback_accrued);
        let owed = match market.status {
            state::status::OPEN | state::status::PAUSED => u128::from(market.total_gross),
            state::status::RESOLVED => {
                u128::from(market.r_final - market.paid_winnings) + u128::from(market.fee_locked)
                    - u128::from(market.paid_cashback)
                    - u128::from(market.referral_swept)
                    - u128::from(market.treasury_withdrawn)
            }
            state::status::VOID => u128::from(market.total_gross - market.paid_refunds),
            other => panic!("unknown market status {other}"),
        };
        assert_eq!(
            u128::from(vault),
            owed,
            "the vault holds what the market owes"
        );
    }

    // ---------------------------------------------------------------- sending

    fn send(&mut self, payer: &Keypair, signers: &[&Keypair], ixs: &[Instruction]) -> Sent {
        self.nonce += 1;
        let checked =
            build_legacy_transaction(&self.svm, payer, signers, ixs, 1_400_000, self.nonce)
                .expect("packet fits 1232 bytes");
        let sent = send_legacy_transaction(&mut self.svm, checked).map_err(|failed| failed.err);
        self.check_ledger();
        sent
    }

    fn as_creator(&mut self, ix: Instruction) -> Sent {
        let creator = self.roles.creator.insecure_clone();
        self.send(&creator, &[], &[ix])
    }

    fn as_cranker(&mut self, cranker: &Keypair, ix: Instruction) -> Sent {
        self.send(cranker, &[], &[ix])
    }

    fn as_wallet(&mut self, wallet: usize, ixs: &[Instruction]) -> Sent {
        let key = self.wallets[wallet].key.insecure_clone();
        self.send(&key, &[], ixs)
    }

    // ---------------------------------------------------------------- instructions

    /// Enables rule 1 the only way the program allows: paused, then resumed at `at`.
    fn enable_paused(&mut self, at: i64) {
        self.pause(at);
        let creator = self.roles.creator.insecure_clone();
        let ix = self.enable_ix(creator.pubkey());
        self.as_creator(ix).expect("enable while paused");
        self.resume(at);
    }

    fn enable_ix(&self, creator: Pubkey) -> Instruction {
        market_client::enable_late_bonus(accounts::EnableLateBonus {
            config: self.config,
            market: self.market,
            creator,
            event_authority: event_authority(),
            program: ID,
        })
    }

    fn lifecycle_ix(&self, data: impl InstructionData) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market: self.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: data.data(),
        }
    }

    fn pause(&mut self, at: i64) {
        self.set_time(at);
        let pauser = self.roles.pauser.insecure_clone();
        let ix = self.lifecycle_ix(instruction::Pause {});
        self.send(&pauser, &[], &[ix]).expect("pause");
        assert_eq!(self.market_state().status, state::status::PAUSED);
    }

    fn resume(&mut self, at: i64) {
        self.set_time(at);
        let pauser = self.roles.pauser.insecure_clone();
        let ix = self.lifecycle_ix(instruction::Resume {
            expected_lifecycle_seq: self.market_state().lifecycle_seq,
        });
        self.send(&pauser, &[], &[ix]).expect("resume");
        assert_eq!(self.market_state().status, state::status::OPEN);
    }

    fn resolver_accounts(&self) -> Vec<solana_instruction::AccountMeta> {
        accounts::Resolve {
            config: self.config,
            market: self.market,
            active_slot: self.active_slot,
            rent_refund_to: self.roles.payer.pubkey(),
            resolver: self.roles.resolver.pubkey(),
            event_authority: event_authority(),
            program: ID,
        }
        .to_account_metas(None)
    }

    fn resolve(&mut self, outcome: u8, at: i64) {
        self.set_time(at);
        let resolver = self.roles.resolver.insecure_clone();
        let ix = Instruction {
            program_id: ID,
            accounts: self.resolver_accounts(),
            data: instruction::Resolve {
                expected_lifecycle_seq: self.market_state().lifecycle_seq,
                outcome,
                resolution_ref: [7; 32],
            }
            .data(),
        };
        self.send(&resolver, &[], &[ix]).expect("resolve");
        assert_eq!(self.market_state().status, state::status::RESOLVED);
    }

    fn void(&mut self, at: i64) {
        self.set_time(at);
        let resolver = self.roles.resolver.insecure_clone();
        let ix = Instruction {
            program_id: ID,
            accounts: self.resolver_accounts(),
            data: instruction::Void {
                expected_lifecycle_seq: self.market_state().lifecycle_seq,
                reason: state::void_reason::FALSE_PREMISE,
                resolution_ref: [8; 32],
            }
            .data(),
        };
        self.send(&resolver, &[], &[ix]).expect("void");
        assert_eq!(self.market_state().status, state::status::VOID);
    }

    fn open_ix(&self, wallet: usize) -> Instruction {
        let key = self.wallets[wallet].key.pubkey();
        Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: key,
                market: self.market,
                authority: key,
                position: self.wallets[wallet].position,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        }
    }

    fn accrual(&self) -> Pubkey {
        Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                self.market.as_ref(),
                self.roles.admin.pubkey().as_ref(),
            ],
            &ID,
        )
        .0
    }

    /// Opens the admin's referral accrual; `wallets` then buy with it.
    fn refer(&mut self, wallets: &[usize]) {
        let payer = self.roles.payer.insecure_clone();
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: payer.pubkey(),
                market: self.market,
                referrer: self.roles.admin.pubkey(),
                referral_accrual: self.accrual(),
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        };
        self.send(&payer, &[], &[ix]).expect("referral accrual");
        self.referred.extend_from_slice(wallets);
    }

    fn buy_ix(&mut self, wallet: usize, outcome: u8, gross: u64) -> Instruction {
        self.intent += 1;
        let referred = self.referred.contains(&wallet);
        let w = &self.wallets[wallet];
        Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: self.market,
                position: w.position,
                buyer: w.key.pubkey(),
                buyer_token: w.token,
                vault: self.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: referred.then(|| self.accrual()),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome,
                gross,
                min_shares: 1,
                expected_epoch: self.market_state().epoch,
                client_intent_id: [self.intent; 16],
                referrer: referred.then(|| self.roles.admin.pubkey()),
            }
            .data(),
        }
    }

    /// A buy at `T0 + at`; on a rule-1 market it keeps the record the program
    /// chains, built from the `Bought` event and the open-time clock.
    fn buy(&mut self, wallet: usize, outcome: u8, gross: u64, at: i64) -> Option<BuyRecord> {
        self.set_time(T0 + at);
        let before = self.fields();
        let mut ixs = Vec::new();
        if self
            .svm
            .get_account(&self.wallets[wallet].position)
            .is_none()
        {
            ixs.push(self.open_ix(wallet));
        }
        ixs.push(self.buy_ix(wallet, outcome, gross));
        let meta = self.as_wallet(wallet, &ixs).expect("buy");
        let bought: Bought = event(&meta);
        assert_eq!(
            (bought.authority, bought.outcome, bought.gross),
            (self.wallets[wallet].key.pubkey(), outcome, gross)
        );
        if before.rule != bonus::RULE_LATE_BONUS {
            assert_eq!(
                self.fields(),
                MarketBonus::default(),
                "rule-0 bytes stay zero"
            );
            return None;
        }
        let record = BuyRecord {
            outcome,
            since: bonus::open_secs_at(before.open_secs, before.last_resume_ts, T0 + at)
                .expect("open seconds"),
            shares: bought.shares,
            gross,
        };
        self.records
            .push((self.wallets[wallet].key.pubkey().to_bytes(), record));
        assert_eq!(
            self.fields().buy_chain,
            chain_of(self.records.iter().map(|(_, record)| record)),
            "market chain"
        );
        let position = self.position(wallet);
        assert_eq!(
            bonus::decode_position_chain(&position._reserved).expect("position layout"),
            chain_of(&self.records_of(wallet)),
            "position chain"
        );
        Some(record)
    }

    fn batch_ix(
        &self,
        cranker: &Keypair,
        lam: u128,
        expected_count: u64,
        records: Vec<BuyRecord>,
    ) -> Instruction {
        crank::crank_instruction(
            &self.market_state(),
            cranker.pubkey(),
            lam,
            &CrankStep::Batch {
                expected_count,
                records,
            },
        )
        .expect("batch instruction")
    }

    fn close_pass_ix(&self, cranker: &Keypair) -> Instruction {
        market_client::close_bonus_pass(accounts::CloseBonusPass {
            market: self.market,
            pass: self.pass_address(&cranker.pubkey()),
            cranker: cranker.pubkey(),
            event_authority: event_authority(),
            program: ID,
        })
    }

    fn fallback_ix(&self) -> Instruction {
        crank::fallback_instruction(&self.market_state())
    }

    fn settle_position_ix(&self, wallet: usize) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: self.settle_accounts(wallet).to_account_metas(None),
            data: instruction::SettlePosition {}.data(),
        }
    }

    fn settle_accounts(&self, wallet: usize) -> accounts::SettlePosition {
        let w = &self.wallets[wallet];
        accounts::SettlePosition {
            config: self.config,
            market: self.market,
            position: w.position,
            authority: w.key.pubkey(),
            vault: self.vault,
            destination: w.token,
            usdc_mint: self.mint,
            token_program: TOKEN,
            event_authority: event_authority(),
            program: ID,
        }
    }

    fn settle_bonus_ix(&self, wallet: usize, records: Vec<BuyRecord>, cursor: bool) -> Instruction {
        let w = &self.wallets[wallet];
        market_client::settle_bonus(
            accounts::SettleBonus {
                config: self.config,
                market: self.market,
                position: w.position,
                authority: w.key.pubkey(),
                vault: self.vault,
                destination: w.token,
                usdc_mint: self.mint,
                token_program: TOKEN,
                claim_cursor: cursor.then(|| self.cursor_address(wallet)),
                event_authority: event_authority(),
                program: ID,
            },
            records,
        )
    }

    fn feed_ix(&self, wallet: usize, expected_count: u32, records: Vec<BuyRecord>) -> Instruction {
        let w = &self.wallets[wallet];
        market_client::feed_claim_cursor(
            accounts::FeedClaimCursor {
                market: self.market,
                position: w.position,
                authority: w.key.pubkey(),
                claim_cursor: self.cursor_address(wallet),
                system_program: SYSTEM,
                event_authority: event_authority(),
                program: ID,
            },
            expected_count,
            records,
        )
    }

    fn valve_ix(&self, wallet: usize) -> Instruction {
        market_client::settle_bonus_valve(self.settle_accounts(wallet))
    }

    // ---------------------------------------------------------------- claims

    /// Settles `wallet` with `ix` and checks the paid amount and the vault: the
    /// wallet receives exactly `winnings` plus its cashback, and the vault loses
    /// exactly that.
    fn settle(&mut self, wallet: usize, ixs: &[Instruction], winnings: u64) -> u64 {
        let cashback = self.position(wallet).cashback_accrued;
        let (before, vault) = (self.balance(wallet), token_amount(&self.svm, &self.vault));
        let market = self.market_state();
        let meta = self.as_wallet(wallet, ixs).expect("settle");
        let settled: Settled = event(&meta);
        assert_eq!((settled.winnings, settled.cashback), (winnings, cashback));
        let paid = winnings + cashback;
        assert_eq!(
            self.balance(wallet) - before,
            paid,
            "wallet receives its claim"
        );
        assert_eq!(vault - token_amount(&self.svm, &self.vault), paid);
        let after = self.market_state();
        assert_eq!(after.paid_winnings, market.paid_winnings + winnings);
        assert!(self.position(wallet).settled);
        winnings
    }

    /// What the program must pay `wallet` from its records.
    fn records_claim(&self, wallet: usize, frozen: &Frozen, scalars: &Scalars) -> u64 {
        let position = self.position(wallet);
        let mut claim = ClaimProgress::default();
        claim
            .feed(
                &self.records_of(wallet),
                frozen,
                scalars,
                position.buy_count,
            )
            .expect("claim records");
        claim
            .finish(
                &bonus::decode_position_chain(&position._reserved).expect("position chain"),
                position.buy_count,
                position.shares[usize::from(frozen.winning_outcome)],
                frozen,
            )
            .expect("records claim")
    }

    /// Today's claim of `wallet`: its share of R by its winning shares.
    fn status_quo_claim(&self, wallet: usize) -> u64 {
        let market = self.market_state();
        let shares = self.position(wallet).shares[usize::from(market.winning_outcome)];
        if shares == 0 {
            return 0;
        }
        curve_math::claim_floor(market.r_final, shares, market.s_winner).expect("claim floor")
    }
}

/// Wallets of the cycle: A wins early and is held late, B and C win and lose,
/// D wins late but inside the cutoff, E wins below 1x inside the hold and
/// loses its records, F only loses.
const A: usize = 0;
const B: usize = 1;
const C: usize = 2;
const D: usize = 3;
const E: usize = 4;
const F: usize = 5;

/// Buys of the cycle: wallet, outcome, gross and seconds after creation. A VAR
/// pause runs from 400 to 700, the final pause is at 1500 and outcome 1 wins.
/// A and E buy with a referrer, so their claims include cashback.
const PLAN: [(usize, u8, u64, i64); 10] = [
    (A, 1, 1_000_000, 10),
    (B, 0, 1_500_000, 60),
    (C, 1, 1_000_000, 200),
    (A, 0, 900_000, 300),
    (B, 1, 1_000_000, 800),
    (F, 0, 700_000, 900),
    (C, 0, 2_000_000, 1_000),
    (D, 1, 900_000, 1_300),
    (A, 1, 1_000_000, 1_450),
    (E, 1, 3_000_000, 1_490),
];

#[test]
fn rule1_cycle_pays_from_records_and_conserves_the_vault() {
    let mut cycle = Cycle::new(6);
    // An open market refuses the switch: a buy quoted under rule 0 must not
    // land under rule 1. Paused, it switches; the resume starts open time.
    let creator = cycle.roles.creator.insecure_clone();
    let ix = cycle.enable_ix(creator.pubkey());
    assert_code(cycle.as_creator(ix), MarketError::InvalidStatus);
    // A buy built against the rule-0 market before the pause...
    let stale = [cycle.open_ix(A), cycle.buy_ix(A, 1, 1_000_000)];
    cycle.pause(T0);
    let ix = cycle.enable_ix(creator.pubkey());
    cycle.as_creator(ix).expect("enable while paused");
    assert_eq!(
        cycle.fields(),
        MarketBonus {
            rule: bonus::RULE_LATE_BONUS,
            last_resume_ts: T0,
            ..MarketBonus::default()
        }
    );
    cycle.resume(T0);
    // ...cannot land under rule 1: the resume moved the epoch.
    assert_eq!(
        cycle.as_wallet(A, &stale).err(),
        Some(TransactionError::InstructionError(
            3,
            InstructionError::Custom(code(MarketError::StaleEpoch))
        ))
    );
    cycle.refer(&[A, E]);
    for (index, &(wallet, outcome, gross, at)) in PLAN.iter().enumerate() {
        if index == 4 {
            cycle.pause(T0 + 400);
            // No buy while paused; paused seconds do not count as open time.
            cycle.set_time(T0 + 500);
            let ix = cycle.buy_ix(wallet, outcome, gross);
            let refused = cycle.as_wallet(wallet, &[ix]);
            assert_code(refused, MarketError::NotOpen);
            cycle.resume(T0 + 700);
        }
        cycle
            .buy(wallet, outcome, gross, at)
            .expect("rule-1 record");
    }
    let since: Vec<u32> = cycle.records.iter().map(|(_, r)| r.since).collect();
    assert_eq!(
        since,
        [10, 60, 200, 300, 500, 600, 700, 1_000, 1_150, 1_190]
    );
    cycle.pause(T0 + 1_500);
    assert_eq!(cycle.fields().open_secs, 1_200);
    cycle.resolve(1, T0 + 1_600);
    assert_eq!(cycle.fields().resolved_ts, T0 + 1_600);

    // Before the pass: no rule-1 claim and no status-quo claim for a winner; a
    // wallet without winning shares takes its cashback.
    let a_records = cycle.records_of(A);
    let ix = cycle.settle_bonus_ix(A, a_records.clone(), false);
    assert_code(cycle.as_wallet(A, &[ix]), MarketError::BonusNotFinal);
    let ix = cycle.feed_ix(A, 0, a_records[..1].to_vec());
    assert_code(cycle.as_wallet(A, &[ix]), MarketError::BonusNotFinal);
    let ix = cycle.settle_position_ix(A);
    assert_code(cycle.as_wallet(A, &[ix]), MarketError::BonusNotFinal);
    let ix = cycle.settle_position_ix(F);
    cycle.settle(F, &[ix], 0);

    // The keeper's plan from the replayed records, checked against the chain.
    let market = cycle.market_state();
    let wallet = wallet_records(&cycle.records);
    let records = market_records(&market, &wallet).expect("market records");
    let plan = plan_crank(&market, &records, BATCH).expect("crank plan");
    assert_eq!(plan.batches.len(), 3);
    let frozen = frozen(&market).expect("frozen");
    let mut expected = PassProgress::new(plan.lam);
    expected
        .feed(&records, &frozen, market.buy_count)
        .expect("pass");
    let scalars = expected
        .finish(&cycle.fields().buy_chain, market.buy_count)
        .expect("scalars");
    assert!(
        plan.lam > 0 && scalars.tau > 0,
        "the cycle has a bonus to pay"
    );
    // E's late buy is below 1x and the pot pays its floor in full.
    assert!(expected.sums.need > 0 && scalars.k == bonus::ONE);

    // A second cranker's pass at too high a level dies at its last batch and
    // blocks nobody.
    let other = cycle.roles.random.insecure_clone();
    assert!(plan.lam < bonus::CAP_Q, "the pot limits the level");
    {
        let mut fed = 0;
        for (index, batch) in plan.batches.iter().enumerate() {
            let ix = cycle.batch_ix(&other, bonus::CAP_Q, fed, batch.clone());
            let sent = cycle.as_cranker(&other, ix);
            if index + 1 == plan.batches.len() {
                assert_code(sent, MarketError::BonusLamTooHigh);
            } else {
                sent.expect("early batch at any level");
                fed += batch.len() as u64;
            }
        }
    }

    // The cranker's first pass carries a tampered record: accepted until the
    // last batch fails on the chain, then the dead pass is closed for its rent.
    let cranker = cycle.cranker.insecure_clone();
    let lamports = cycle.lamports(&cranker.pubkey());
    let mut tampered = plan.batches.clone();
    tampered[0][1].gross += 1;
    let mut fed = 0;
    for (index, batch) in tampered.iter().enumerate() {
        let ix = cycle.batch_ix(&cranker, plan.lam, fed, batch.clone());
        let sent = cycle.as_cranker(&cranker, ix);
        if index + 1 == tampered.len() {
            assert_code(sent, MarketError::BonusChainMismatch);
        } else {
            sent.expect("batch before the chain check");
            fed += batch.len() as u64;
        }
    }
    let ix = cycle.batch_ix(&cranker, plan.lam, 0, plan.batches[0].clone());
    assert_code(
        cycle.as_cranker(&cranker, ix),
        MarketError::BonusPassMismatch,
    );
    let ix = cycle.close_pass_ix(&cranker);
    cycle.as_cranker(&cranker, ix).expect("close the dead pass");
    assert!(cycle
        .svm
        .get_account(&cycle.pass_address(&cranker.pubkey()))
        .is_none());

    // The real pass, in the plan's batches; the last one finalizes the market.
    let mut fed = 0;
    for (index, batch) in plan.batches.iter().enumerate() {
        let ix = cycle.batch_ix(&cranker, plan.lam, fed, batch.clone());
        let meta = cycle.as_cranker(&cranker, ix).expect("batch");
        fed += batch.len() as u64;
        let applied: BonusBatchApplied = event(&meta);
        assert_eq!((applied.lam, applied.count), (plan.lam, fed));
        let last = index + 1 == plan.batches.len();
        assert_eq!(applied.finalized, last);
        if last {
            assert_eq!((applied.tau, applied.k), (scalars.tau, scalars.k));
        }
    }
    let fields = cycle.fields();
    assert_eq!(fields.final_state, bonus::FINAL_PASS);
    assert_eq!(fields.scalars, scalars);
    let pass_key = cycle.pass_address(&cranker.pubkey());
    let account = cycle.svm.get_account(&pass_key).expect("pass");
    let pass = BonusPass::try_deserialize(&mut account.data.as_slice()).expect("pass state");
    assert_eq!(
        (pass.lam, pass.count, pass.chain),
        (plan.lam, market.buy_count, fields.buy_chain)
    );
    let ix = cycle.close_pass_ix(&cranker);
    cycle.as_cranker(&cranker, ix).expect("close the pass");
    // Both passes paid and returned the same rent; only fees were spent.
    let spent = lamports - cycle.lamports(&cranker.pubkey());
    assert!(spent < 100_000, "cranker spent only fees: {spent}");
    let ix = cycle.close_pass_ix(&other);
    cycle
        .as_cranker(&other, ix)
        .expect("the dead pass closes on a final market");

    // A final market takes no more batches and no fallback; a winner must claim
    // with records.
    let ix = cycle.batch_ix(&cranker, plan.lam, 0, plan.batches[0].clone());
    assert_code(
        cycle.as_cranker(&cranker, ix),
        MarketError::BonusAlreadyFinal,
    );
    cycle.set_time(T0 + 1_600 + bonus::FALLBACK_SECS);
    let ix = cycle.fallback_ix();
    assert_code(
        cycle.as_cranker(&cranker, ix),
        MarketError::BonusAlreadyFinal,
    );
    let ix = cycle.settle_position_ix(A);
    assert_code(cycle.as_wallet(A, &[ix]), MarketError::BonusRecordsRequired);
    // Foreign records do not match a position's chain.
    let ix = cycle.settle_bonus_ix(E, cycle.records_of(D), false);
    assert_code(cycle.as_wallet(E, &[ix]), MarketError::BonusChainMismatch);

    // Every wallet's records claim, against today's claim.
    let claims: Vec<u64> = (0..6)
        .map(|wallet| cycle.records_claim(wallet, &frozen, &scalars))
        .collect();
    let today: Vec<u64> = (0..6)
        .map(|wallet| cycle.status_quo_claim(wallet))
        .collect();
    assert_eq!((claims[F], today[F]), (0, 0));
    assert!(claims[A] < today[A], "the early buyer pays the tax");
    assert!(claims[D] > today[D], "the late buyer gains");
    assert!(claims.iter().sum::<u64>() <= today.iter().sum::<u64>());
    assert!(today.iter().sum::<u64>() <= market.r_final);
    // The 1x floor: every winning wallet gets back at least what it paid for
    // its winning buys, less one micro of rounding per buy.
    for wallet in [A, B, C, D, E] {
        let winning: Vec<BuyRecord> = cycle
            .records_of(wallet)
            .into_iter()
            .filter(|record| record.outcome == 1)
            .collect();
        let gross: u64 = winning.iter().map(|record| record.gross).sum();
        assert!(claims[wallet] + winning.len() as u64 >= gross, "1x floor");
    }
    assert!(today[E] < 3_000_000 && claims[E] >= 3_000_000 - 1);

    // Payouts. A claims through a cursor fed twice: its first, taxed record,
    // then its losing one, then settles its held record with the cursor; its
    // claim includes cashback. B and C claim with records in one transaction,
    // D with the keeper's records; a second claim is refused.
    assert!(cycle.position(A).cashback_accrued > 0 && cycle.position(E).cashback_accrued > 0);
    let a_lamports = cycle.lamports(&cycle.wallets[A].key.pubkey());
    let ix = cycle.feed_ix(A, 1, a_records[..1].to_vec());
    assert_code(cycle.as_wallet(A, &[ix]), MarketError::BonusPassMismatch);
    let ix = cycle.feed_ix(A, 0, a_records[..1].to_vec());
    cycle.as_wallet(A, &[ix]).expect("open the cursor");
    let ix = cycle.feed_ix(A, 0, a_records[1..2].to_vec());
    assert_code(cycle.as_wallet(A, &[ix]), MarketError::BonusPassMismatch);
    let ix = cycle.feed_ix(A, 1, a_records[1..2].to_vec());
    cycle.as_wallet(A, &[ix]).expect("feed the open cursor");
    let account = cycle
        .svm
        .get_account(&cycle.cursor_address(A))
        .expect("cursor");
    let cursor = ClaimCursor::try_deserialize(&mut account.data.as_slice()).expect("cursor state");
    let mut prefix = ClaimProgress::default();
    prefix
        .feed(
            &a_records[..2],
            &frozen,
            &scalars,
            cycle.position(A).buy_count,
        )
        .expect("prefix");
    assert_eq!(
        (
            cursor.count,
            cursor.chain,
            cursor.adjustment,
            cursor.winning_shares
        ),
        (
            prefix.count,
            prefix.chain,
            prefix.adjustment,
            prefix.winning_shares
        )
    );
    assert!(cursor.adjustment < 0, "the cursor carries A's tax");
    let ix = cycle.settle_bonus_ix(A, a_records[2..].to_vec(), true);
    cycle.settle(A, &[ix], claims[A]);
    assert!(cycle.svm.get_account(&cycle.cursor_address(A)).is_none());
    let spent = a_lamports - cycle.lamports(&cycle.wallets[A].key.pubkey());
    assert!(spent < 100_000, "the cursor rent came back: {spent}");
    let ix = cycle.settle_bonus_ix(A, cycle.records_of(A), false);
    assert_code(cycle.as_wallet(A, &[ix]), MarketError::AlreadySettled);
    for wallet in [B, C] {
        let own = cycle.records_of(wallet);
        let ix = cycle.settle_bonus_ix(wallet, own, false);
        cycle.settle(wallet, &[ix], claims[wallet]);
    }
    let d_records = position_records(&cycle.market_state(), &cycle.position(D), &wallet)
        .expect("keeper records of D");
    let ix = cycle.settle_bonus_ix(D, d_records, false);
    cycle.settle(D, &[ix], claims[D]);

    // E lost its records: the valve after 30 days, never above the records claim.
    let ix = cycle.valve_ix(E);
    assert_code(cycle.as_wallet(E, &[ix]), MarketError::BonusTooEarly);
    cycle.set_time(T0 + 1_600 + bonus::VALVE_SECS - 1);
    let ix = cycle.valve_ix(E);
    assert_code(cycle.as_wallet(E, &[ix]), MarketError::BonusTooEarly);
    cycle.set_time(T0 + 1_600 + bonus::VALVE_SECS);
    let position = cycle.position(E);
    let valve = bonus::valve_winnings(position.shares[1], position.buy_count, &frozen, scalars.tau)
        .expect("valve");
    assert!(
        valve <= claims[E],
        "the valve never beats the records claim"
    );
    let ix = cycle.valve_ix(E);
    cycle.settle(E, &[ix], valve);

    // Rounding dust of the records claims stays in the vault, within the AC-7.4
    // bound; what the valve withheld from E stays there too.
    let records_total: u64 = claims.iter().sum();
    let dust = market.r_final - records_total;
    let winning_buys = records.iter().filter(|record| record.outcome == 1).count() as u64;
    let winners = (0..6).filter(|&w| cycle.position(w).shares[1] > 0).count() as u64;
    let profit_ceil = u64::try_from(expected.sums.profit.div_ceil(1 << 64)).unwrap();
    let bound = winning_buys + winners + profit_ceil;
    assert!(dust <= bound, "dust {dust} above {bound}");
}

#[test]
fn fallback_after_seven_days_pays_today_s_claims() {
    let mut cycle = Cycle::new(3);
    // The keeper's order: create, pause, enable, resume; paused time is not open.
    cycle.pause(T0 + 5);
    cycle.set_time(T0 + 30);
    let creator = cycle.roles.creator.insecure_clone();
    cycle
        .as_creator(cycle.enable_ix(creator.pubkey()))
        .expect("enable while paused");
    cycle.resume(T0 + 60);
    cycle.buy(0, 1, 1_000_000, 100).expect("record");
    cycle.buy(1, 0, 2_000_000, 200).expect("record");
    cycle.buy(2, 1, 1_500_000, 300).expect("record");
    assert_eq!(cycle.records[0].1.since, 40);
    cycle.pause(T0 + 900);
    cycle.resolve(1, T0 + 1_000);
    let resolved = T0 + 1_000;

    let ix = cycle.settle_position_ix(0);
    assert_code(cycle.as_wallet(0, &[ix]), MarketError::BonusNotFinal);
    cycle.set_time(resolved + bonus::FALLBACK_SECS - 1);
    let anyone = cycle.roles.random.insecure_clone();
    let ix = cycle.fallback_ix();
    assert_code(cycle.as_cranker(&anyone, ix), MarketError::BonusTooEarly);
    cycle.set_time(resolved + bonus::FALLBACK_SECS);
    let ix = cycle.fallback_ix();
    cycle.as_cranker(&anyone, ix).expect("fallback");
    let fields = cycle.fields();
    assert_eq!(
        (fields.final_state, fields.scalars),
        (bonus::FINAL_FALLBACK, Scalars::default())
    );
    let ix = cycle.fallback_ix();
    assert_code(
        cycle.as_cranker(&anyone, ix),
        MarketError::BonusAlreadyFinal,
    );
    let market = cycle.market_state();
    let wallet = wallet_records(&cycle.records);
    let records = market_records(&market, &wallet).expect("records");
    let lam = bonus::find_lam(&records, &frozen(&market).expect("frozen")).expect("level");
    let cranker = cycle.cranker.insecure_clone();
    let ix = cycle.batch_ix(&cranker, lam, 0, records);
    assert_code(
        cycle.as_cranker(&cranker, ix),
        MarketError::BonusAlreadyFinal,
    );

    // Today's payouts: a status-quo claim, and a records claim that pays the same.
    let today = [cycle.status_quo_claim(0), cycle.status_quo_claim(2)];
    let ix = cycle.settle_position_ix(0);
    cycle.settle(0, &[ix], today[0]);
    let own = cycle.records_of(2);
    let ix = cycle.settle_bonus_ix(2, own, false);
    cycle.settle(2, &[ix], today[1]);
    let ix = cycle.settle_position_ix(1);
    cycle.settle(1, &[ix], 0);
    let market = cycle.market_state();
    assert!(
        market.r_final - market.paid_winnings <= 2,
        "dust of two claims"
    );
}

#[test]
fn void_refunds_gross_and_refuses_the_bonus() {
    let mut cycle = Cycle::new(2);
    cycle.enable_paused(T0);
    cycle.buy(0, 1, 1_000_000, 100).expect("record");
    cycle.buy(1, 0, 3_000_000, 200).expect("record");
    cycle.pause(T0 + 300);
    cycle.void(T0 + 400);
    let cranker = cycle.cranker.insecure_clone();
    let ix = cycle.batch_ix(&cranker, 0, 0, cycle.records_of(0));
    assert_code(cycle.as_cranker(&cranker, ix), MarketError::NotResolved);
    cycle.set_time(T0 + 400 + bonus::FALLBACK_SECS);
    let ix = cycle.fallback_ix();
    assert_code(cycle.as_cranker(&cranker, ix), MarketError::NotResolved);
    let ix = cycle.settle_bonus_ix(0, cycle.records_of(0), false);
    assert_code(cycle.as_wallet(0, &[ix]), MarketError::NotResolved);
    let ix = cycle.feed_ix(0, 0, cycle.records_of(0));
    assert_code(cycle.as_wallet(0, &[ix]), MarketError::NotResolved);
    for wallet in 0..2 {
        let gross = cycle.position(wallet).gross_paid;
        let before = cycle.balance(wallet);
        let ix = cycle.settle_position_ix(wallet);
        let meta = cycle.as_wallet(wallet, &[ix]).expect("refund");
        let settled: Settled = event(&meta);
        assert!(matches!(settled.kind, SettlementKind::Refund));
        assert_eq!(cycle.balance(wallet) - before, gross);
    }
    assert_eq!(token_amount(&cycle.svm, &cycle.vault), 0);
}

#[test]
fn enable_is_the_creator_s_before_the_first_buy_and_rule0_is_untouched() {
    let mut cycle = Cycle::new(2);
    let random = cycle.roles.random.insecure_clone();
    let ix = cycle.enable_ix(random.pubkey());
    assert_code(
        cycle.send(&random, &[], &[ix]),
        MarketError::UnauthorizedCreator,
    );

    // A rule-0 market with a buy can no longer switch, keeps zero rule bytes
    // and pays today's claims; the rule-1 instructions refuse it.
    assert!(cycle.buy(0, 1, 1_000_000, 100).is_none());
    let creator = cycle.roles.creator.insecure_clone();
    cycle.pause(T0 + 150);
    let ix = cycle.enable_ix(creator.pubkey());
    assert_code(cycle.as_creator(ix), MarketError::BonusHasBuys);
    cycle.resume(T0 + 160);
    assert!(cycle.buy(1, 0, 2_000_000, 200).is_none());
    cycle.pause(T0 + 300);
    cycle.resolve(1, T0 + 400);
    assert_eq!(cycle.fields(), MarketBonus::default());
    let cranker = cycle.cranker.insecure_clone();
    let ix = market_client::bonus_batch(
        accounts::BonusBatch {
            market: cycle.market,
            pass: cycle.pass_address(&cranker.pubkey()),
            cranker: cranker.pubkey(),
            system_program: SYSTEM,
            event_authority: event_authority(),
            program: ID,
        },
        0,
        0,
        Vec::new(),
    );
    assert_code(cycle.as_cranker(&cranker, ix), MarketError::BonusNotEnabled);
    let ix = cycle.settle_bonus_ix(0, Vec::new(), false);
    assert_code(cycle.as_wallet(0, &[ix]), MarketError::BonusNotEnabled);
    let today = cycle.status_quo_claim(0);
    let ix = cycle.settle_position_ix(0);
    cycle.settle(0, &[ix], today);
    assert_eq!(cycle.fields(), MarketBonus::default());

    // On a fresh market the creator switches once, and only while paused.
    let mut fresh = Cycle::new(1);
    let creator = fresh.roles.creator.insecure_clone();
    let ix = fresh.enable_ix(creator.pubkey());
    assert_code(fresh.as_creator(ix), MarketError::InvalidStatus);
    fresh.enable_paused(T0);
    fresh.pause(T0 + 10);
    let ix = fresh.enable_ix(creator.pubkey());
    assert_code(fresh.as_creator(ix), MarketError::BonusAlreadyEnabled);
}
