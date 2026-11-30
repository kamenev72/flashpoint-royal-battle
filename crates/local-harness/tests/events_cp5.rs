//! CP5 event receipts are rebuilt from successful market self-CPIs only.

use anchor_lang::{
    event::EVENT_IX_TAG_LE, AccountDeserialize, AnchorDeserialize, Discriminator, InstructionData,
    ToAccountMetas,
};
use flashpoint_market::{
    accounts,
    events::{
        self, Bought, MarketCreated, MarketEnvelope, Paused, Resolved, Settled, SettlementKind,
        TreasuryWithdrawn,
    },
    instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, Market, Position},
    ID,
};
use litesvm::{
    types::{FailedTransactionMetadata, TransactionMetadata},
    LiteSVM,
};
use local_harness::{
    build_legacy_transaction,
    program_fixture::{load_market, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, TOKEN},
    RoleKeys,
};
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const INITIAL: u64 = 2_000_000;
const GROSS: u64 = 400_001;

#[derive(Clone, Copy)]
struct MarketKeys {
    market: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
    position: Pubkey,
}

#[derive(Debug)]
struct Receipt {
    meta: TransactionMetadata,
    account_keys: Vec<Pubkey>,
}

#[derive(Debug)]
struct FailedReceipt {
    failure: FailedTransactionMetadata,
    account_keys: Vec<Pubkey>,
}

enum MarketEvent {
    Created(MarketCreated),
    Bought(Bought),
    Paused(Paused),
    Resolved(Resolved),
    Settled(Settled),
    Treasury(TreasuryWithdrawn),
}

impl MarketEvent {
    fn envelope(&self) -> &MarketEnvelope {
        match self {
            Self::Created(event) => &event.envelope,
            Self::Bought(event) => &event.envelope,
            Self::Paused(event) => &event.envelope,
            Self::Resolved(event) => &event.envelope,
            Self::Settled(event) => &event.envelope,
            Self::Treasury(event) => &event.envelope,
        }
    }
}

// LiteSVM records compiled CPI instructions. Resolve their program ID against
// the exact signed packet's account keys before trusting an event discriminator.
fn market_events(meta: &TransactionMetadata, account_keys: &[Pubkey]) -> Vec<MarketEvent> {
    meta.inner_instructions
        .iter()
        .flatten()
        .filter_map(|inner| {
            let ix = &inner.instruction;
            let program = account_keys
                .get(usize::from(ix.program_id_index))
                .expect("CPI program index belongs to signed message");
            if *program != ID || !ix.data.starts_with(EVENT_IX_TAG_LE) {
                return None;
            }
            assert_eq!(inner.stack_height, 2, "direct market self-CPI");
            assert!(ix.data.len() >= 16, "self-CPI event has discriminator");
            let kind = &ix.data[8..16];
            let body = &ix.data[16..];
            let event = if kind == MarketCreated::DISCRIMINATOR {
                MarketEvent::Created(
                    MarketCreated::try_from_slice(body).expect("MarketCreated ABI"),
                )
            } else if kind == Bought::DISCRIMINATOR {
                MarketEvent::Bought(Bought::try_from_slice(body).expect("Bought ABI"))
            } else if kind == Paused::DISCRIMINATOR {
                MarketEvent::Paused(Paused::try_from_slice(body).expect("Paused ABI"))
            } else if kind == Resolved::DISCRIMINATOR {
                MarketEvent::Resolved(Resolved::try_from_slice(body).expect("Resolved ABI"))
            } else if kind == Settled::DISCRIMINATOR {
                MarketEvent::Settled(Settled::try_from_slice(body).expect("Settled ABI"))
            } else if kind == TreasuryWithdrawn::DISCRIMINATOR {
                MarketEvent::Treasury(
                    TreasuryWithdrawn::try_from_slice(body).expect("TreasuryWithdrawn ABI"),
                )
            } else {
                panic!("unexpected market event discriminator: {kind:?}");
            };
            Some(event)
        })
        .collect()
}

fn ingest_success(result: &Result<Receipt, FailedReceipt>) -> Vec<MarketEvent> {
    match result {
        Ok(receipt) => market_events(&receipt.meta, &receipt.account_keys),
        Err(_) => Vec::new(),
    }
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn read<T: AccountDeserialize>(svm: &LiteSVM, key: Pubkey) -> T {
    let account = svm.get_account(&key).expect("program account exists");
    T::try_deserialize(&mut account.data.as_slice()).expect("Anchor account")
}

fn assert_market_error(failed: &FailedReceipt, ix_index: u8, code: u32) {
    assert_eq!(
        failed.failure.err,
        TransactionError::InstructionError(ix_index, InstructionError::Custom(code)),
        "exact failed market instruction: {:?}",
        failed.failure
    );
}

struct Fixture {
    svm: LiteSVM,
    roles: RoleKeys,
    buyer: Keypair,
    mint: Pubkey,
    source: Pubkey,
    treasury: Pubkey,
    config: Pubkey,
    referral_vault: Pubkey,
    program_data: Pubkey,
    nonce: u64,
}

impl Fixture {
    fn new() -> Self {
        let (mut svm, _) = load_market();
        let roles = RoleKeys::new();
        let buyer = Keypair::new();
        for key in [
            roles.payer.pubkey(),
            roles.admin.pubkey(),
            roles.creator.pubkey(),
            roles.resolver.pubkey(),
            roles.pauser.pubkey(),
            buyer.pubkey(),
        ] {
            svm.airdrop(&key, 10_000_000_000).expect("fund local role");
        }
        let tokens = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &buyer,
            Some(&roles.payer.pubkey()),
            &roles.admin.pubkey(),
            INITIAL,
        );
        let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
        let config = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID).0;
        let referral_vault = Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID).0;
        let mut fixture = Self {
            svm,
            roles,
            buyer,
            mint: tokens.mint,
            source: tokens.source,
            treasury: tokens.destination,
            config,
            referral_vault,
            program_data,
            nonce: 0,
        };
        fixture.init_config();
        fixture
    }

    #[allow(clippy::result_large_err)]
    fn send(
        &mut self,
        signer: &Keypair,
        instructions: &[Instruction],
    ) -> Result<Receipt, FailedReceipt> {
        self.nonce += 1;
        let checked = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[signer],
            instructions,
            1_400_000,
            self.nonce,
        )
        .expect("signed local packet fits 1232 bytes");
        let account_keys = checked.transaction().message.account_keys.clone();
        send_legacy_transaction(&mut self.svm, checked)
            .map(|meta| Receipt {
                meta,
                account_keys: account_keys.clone(),
            })
            .map_err(|failure| FailedReceipt {
                failure,
                account_keys,
            })
    }

    fn init_config(&mut self) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::InitConfig {
                config: self.config,
                referral_vault: self.referral_vault,
                payer: self.roles.payer.pubkey(),
                upgrade_authority: self.roles.admin.pubkey(),
                program_data: self.program_data,
                usdc_mint: self.mint,
                treasury_destination: self.treasury,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::InitConfig {
                authorities: InitAuthorities {
                    admin: self.roles.admin.pubkey(),
                    creator_authority: self.roles.creator.pubkey(),
                    resolver_authority: self.roles.resolver.pubkey(),
                    pauser_authority: self.roles.pauser.pubkey(),
                },
            }
            .data(),
        };
        let admin = self.roles.admin.insecure_clone();
        self.send(&admin, &[ix]).expect("init_config succeeds");
    }

    fn create_market(&mut self) -> (MarketKeys, Receipt) {
        let args = CreateMarketArgs {
            source_id: 1,
            fixture_id: 77,
            template_id: 2,
            template_version: 1,
            question_key: [7; 32],
            birth_ref: [8; 32],
            terms_hash: [9; 32],
            k: 2,
            admission_deadline_slot: 0,
        };
        let market_id = market_client::market_id(
            args.source_id,
            args.fixture_id,
            args.template_id,
            args.template_version,
            &args.question_key,
            &args.birth_ref,
        );
        let market = Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID).0;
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
        let position = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                self.buyer.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::CreateMarket {
                config: self.config,
                creator: self.roles.creator.pubkey(),
                payer: self.roles.payer.pubkey(),
                usdc_mint: self.mint,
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
        let creator = self.roles.creator.insecure_clone();
        let receipt = self.send(&creator, &[ix]).expect("create_market succeeds");
        let open = Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: self.roles.payer.pubkey(),
                market,
                authority: self.buyer.pubkey(),
                position,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        };
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, &[open]).expect("open_position succeeds");
        (
            MarketKeys {
                market,
                active_slot,
                vault,
                position,
            },
            receipt,
        )
    }

    fn open_referrer(&mut self, keys: MarketKeys, referrer: Pubkey) -> Pubkey {
        let accrual = Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                keys.market.as_ref(),
                referrer.as_ref(),
            ],
            &ID,
        )
        .0;
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: self.roles.payer.pubkey(),
                market: keys.market,
                referrer,
                referral_accrual: accrual,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        };
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, &[ix])
            .expect("open_referral_accrual succeeds");
        accrual
    }

    fn buy_ix(
        &mut self,
        keys: MarketKeys,
        outcome: u8,
        referrer: Option<Pubkey>,
        referral_accrual: Option<Pubkey>,
    ) -> Instruction {
        self.nonce += 1;
        let intent = u8::try_from(self.nonce).expect("small local scenario");
        Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: keys.market,
                position: keys.position,
                buyer: self.buyer.pubkey(),
                buyer_token: self.source,
                vault: keys.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome,
                gross: GROSS,
                min_shares: 1,
                expected_epoch: 0,
                client_intent_id: [intent; 16],
                referrer,
            }
            .data(),
        }
    }

    fn buy(
        &mut self,
        keys: MarketKeys,
        outcome: u8,
        referrer: Option<Pubkey>,
        referral_accrual: Option<Pubkey>,
    ) -> Receipt {
        let ix = self.buy_ix(keys, outcome, referrer, referral_accrual);
        let buyer = self.buyer.insecure_clone();
        self.send(&buyer, &[ix]).expect("buy succeeds")
    }

    fn pause(&mut self, keys: MarketKeys) -> Receipt {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market: keys.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        };
        let pauser = self.roles.pauser.insecure_clone();
        self.send(&pauser, &[ix]).expect("pause succeeds")
    }

    fn resolve(&mut self, keys: MarketKeys, outcome: u8) -> Receipt {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Resolve {
                config: self.config,
                market: keys.market,
                active_slot: keys.active_slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resolve {
                expected_lifecycle_seq: 1,
                outcome,
                resolution_ref: [0x66; 32],
            }
            .data(),
        };
        let resolver = self.roles.resolver.insecure_clone();
        self.send(&resolver, &[ix]).expect("resolve succeeds")
    }

    fn settle(&mut self, keys: MarketKeys) -> Receipt {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: keys.market,
                position: keys.position,
                authority: self.buyer.pubkey(),
                vault: keys.vault,
                destination: self.source,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SettlePosition {}.data(),
        };
        let buyer = self.buyer.insecure_clone();
        self.send(&buyer, &[ix]).expect("settle_position succeeds")
    }

    fn withdraw(&mut self, keys: MarketKeys, amount: u64) -> Receipt {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::WithdrawTreasury {
                config: self.config,
                market: keys.market,
                admin: self.roles.admin.pubkey(),
                vault: keys.vault,
                destination: self.treasury,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::WithdrawTreasury { amount }.data(),
        };
        let admin = self.roles.admin.insecure_clone();
        self.send(&admin, &[ix])
            .expect("withdraw_treasury succeeds")
    }
}

#[derive(Default)]
struct Rebuilt {
    status: u8,
    buy_count: u64,
    total_gross: u64,
    fee_locked: u64,
    reserve_r: u64,
    shares: [u128; 2],
    prices: [u128; 2],
    cashback_accrued: u64,
    referral_accrued: u64,
    r_final: u64,
    s_winner: u128,
    winning_outcome: u8,
    paid_winnings: u64,
    paid_cashback: u64,
    treasury_withdrawn: u64,
}

// inventory: positive
#[test]
fn events_reconstruct_state() {
    let mut f = Fixture::new();
    let (keys, created) = f.create_market();
    let referrer = Pubkey::new_unique();
    let accrual = f.open_referrer(keys, referrer);
    let first = f.buy(keys, 0, Some(referrer), Some(accrual));
    let second = f.buy(keys, 1, None, None);
    let paused = f.pause(keys);
    let resolved = f.resolve(keys, 0);
    let settled = f.settle(keys);
    let withdrawn = f.withdraw(keys, 1_000);
    let receipts = [created, first, second, paused, resolved, settled, withdrawn];

    let mut rebuilt = Rebuilt::default();
    let mut event_seq = 0;
    let mut count = 0;
    for receipt in &receipts {
        for event in market_events(&receipt.meta, &receipt.account_keys) {
            count += 1;
            event_seq += 1;
            let envelope = event.envelope();
            assert_eq!(envelope.schema_version, events::SCHEMA_VERSION);
            assert_eq!(envelope.market, keys.market);
            assert_eq!(
                envelope.event_seq, event_seq,
                "no missing or repeated event"
            );
            match event {
                MarketEvent::Created(created) => {
                    assert_eq!(event_seq, 1);
                    assert_eq!(
                        created.market_id,
                        read::<Market>(&f.svm, keys.market).market_id
                    );
                    rebuilt.status = state::status::OPEN;
                }
                MarketEvent::Bought(bought) => {
                    assert_eq!(bought.authority, f.buyer.pubkey());
                    assert_eq!(bought.fee, bought.gross.div_ceil(50));
                    assert_eq!(bought.net, bought.gross - bought.fee);
                    rebuilt.buy_count += 1;
                    rebuilt.total_gross += bought.gross;
                    rebuilt.fee_locked += bought.fee;
                    rebuilt.reserve_r = bought.post_r;
                    rebuilt.shares[usize::from(bought.outcome)] = bought.post_s;
                    rebuilt.prices[usize::from(bought.outcome)] = bought.post_p;
                    rebuilt.cashback_accrued += bought.cashback;
                    rebuilt.referral_accrued += bought.referral_amount;
                }
                MarketEvent::Paused(_) => rebuilt.status = state::status::PAUSED,
                MarketEvent::Resolved(resolved) => {
                    rebuilt.status = state::status::RESOLVED;
                    rebuilt.r_final = resolved.r_final;
                    rebuilt.s_winner = resolved.s_winner;
                    rebuilt.winning_outcome = resolved.outcome;
                    assert_eq!(resolved.resolution_ref, [0x66; 32]);
                }
                MarketEvent::Settled(settled) => {
                    assert!(settled.kind == SettlementKind::Win, "winner claim kind");
                    assert_eq!(settled.authority, f.buyer.pubkey());
                    assert_eq!(settled.destination, f.source);
                    assert_eq!(settled.refund, 0);
                    rebuilt.paid_winnings += settled.winnings;
                    rebuilt.paid_cashback += settled.cashback;
                }
                MarketEvent::Treasury(withdrawn) => {
                    assert_eq!(withdrawn.destination, f.treasury);
                    rebuilt.treasury_withdrawn += withdrawn.amount;
                }
            }
        }
    }
    let market: Market = read(&f.svm, keys.market);
    let position: Position = read(&f.svm, keys.position);
    assert_eq!(
        count, 7,
        "all seven market transitions emitted exactly once"
    );
    assert_eq!(
        event_seq, market.event_seq,
        "ingested tail matches on-chain tail"
    );
    assert_eq!(rebuilt.status, market.status);
    assert_eq!(rebuilt.buy_count, market.buy_count);
    assert_eq!(rebuilt.total_gross, market.total_gross);
    assert_eq!(rebuilt.fee_locked, market.fee_locked);
    assert_eq!(rebuilt.reserve_r, market.reserve_r);
    assert_eq!(rebuilt.shares, [market.outcomes[0].s, market.outcomes[1].s]);
    assert_eq!(rebuilt.prices, [market.outcomes[0].p, market.outcomes[1].p]);
    assert_eq!(rebuilt.cashback_accrued, market.cashback_accrued);
    assert_eq!(rebuilt.referral_accrued, market.referral_accrued);
    assert_eq!(rebuilt.r_final, market.r_final);
    assert_eq!(rebuilt.s_winner, market.s_winner);
    assert_eq!(rebuilt.winning_outcome, market.winning_outcome);
    assert_eq!(rebuilt.paid_winnings, market.paid_winnings);
    assert_eq!(rebuilt.paid_cashback, market.paid_cashback);
    assert_eq!(rebuilt.treasury_withdrawn, market.treasury_withdrawn);
    assert_eq!(market.status, state::status::RESOLVED);
    assert!(position.settled);
    assert!(rebuilt.paid_winnings > 0);
    assert!(rebuilt.paid_cashback > 0);
    assert_eq!(rebuilt.treasury_withdrawn, 1_000);
    assert_eq!(token_amount(&f.svm, &f.treasury), 1_000);
}

#[test]
fn failed_tx_logs_not_buy() {
    let mut f = Fixture::new();
    let (keys, _) = f.create_market();
    let before: Market = read(&f.svm, keys.market);
    let before_position: Position = read(&f.svm, keys.position);
    let before_source = token_amount(&f.svm, &f.source);
    let before_vault = token_amount(&f.svm, &keys.vault);

    // The first Buy emits a self-CPI, then the second Buy rejects an invalid
    // outcome. Failed-transaction logs and inner instructions are not a trade.
    let valid = f.buy_ix(keys, 0, None, None);
    let invalid = f.buy_ix(keys, 2, None, None);
    let buyer = f.buyer.insecure_clone();
    let failed = f.send(&buyer, &[valid, invalid]);
    let refusal = failed
        .as_ref()
        .expect_err("second Buy must reject the packet");
    assert_market_error(refusal, 3, 6403);
    assert!(
        !refusal.failure.meta.logs.is_empty(),
        "execution produced logs"
    );
    let raw = market_events(&refusal.failure.meta, &refusal.account_keys);
    assert_eq!(
        raw.len(),
        1,
        "first Buy self-CPI is present in failed metadata"
    );
    assert!(matches!(raw[0], MarketEvent::Bought(_)));
    assert!(
        ingest_success(&failed).is_empty(),
        "failed packet is not indexed"
    );

    let after: Market = read(&f.svm, keys.market);
    let after_position: Position = read(&f.svm, keys.position);
    assert_eq!(
        (after.event_seq, after.buy_count, after.total_gross),
        (before.event_seq, before.buy_count, before.total_gross)
    );
    assert_eq!(after.reserve_r, before.reserve_r);
    assert_eq!(after.outcomes[0].s, before.outcomes[0].s);
    assert_eq!(after_position.buy_count, before_position.buy_count);
    assert_eq!(after_position.shares, before_position.shares);
    assert_eq!(token_amount(&f.svm, &f.source), before_source);
    assert_eq!(token_amount(&f.svm, &keys.vault), before_vault);

    let positive = f.buy_ix(keys, 0, None, None);
    let buyer = f.buyer.insecure_clone();
    let success = f.send(&buyer, &[positive]);
    let events = ingest_success(&success);
    assert_eq!(events.len(), 1, "successful control is indexed");
    assert!(matches!(events[0], MarketEvent::Bought(_)));
    let committed: Market = read(&f.svm, keys.market);
    assert_eq!((committed.event_seq, committed.buy_count), (2, 1));
    assert_eq!(token_amount(&f.svm, &keys.vault), GROSS);
}
