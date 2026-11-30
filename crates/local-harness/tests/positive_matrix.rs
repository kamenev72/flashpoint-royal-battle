//! CP4 positive and boundary paths through the actual market SBF program.

use anchor_lang::{
    AccountDeserialize, AnchorDeserialize, Discriminator, InstructionData, ToAccountMetas,
};
use flashpoint_market::{
    accounts,
    events::{Bought, MarketCreated},
    instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, Market, Position, ReferralAccrual},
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
    token_fixture::{create_classic_token_accounts, token_amount, transfer_checked_ix, TOKEN},
    RoleKeys,
};
use solana_instruction::{AccountMeta, Instruction};
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const INITIAL: u64 = 150_000_000;
const GROSS: u64 = 400_001;

#[derive(Clone, Copy)]
struct MarketKeys {
    market: Pubkey,
    slot: Pubkey,
    vault: Pubkey,
    position: Pubkey,
}

struct Scenario {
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
    created_events: Vec<MarketCreated>,
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn read<T: AccountDeserialize>(svm: &LiteSVM, key: Pubkey) -> T {
    let account = svm.get_account(&key).expect("created program account");
    T::try_deserialize(&mut account.data.as_slice()).expect("Anchor account data")
}

fn assert_custom(failure: FailedTransactionMetadata, code: u32) {
    assert_eq!(
        failure.err,
        TransactionError::InstructionError(2, InstructionError::Custom(code)),
        "exact market error after two ComputeBudget instructions: {failure:?}"
    );
}

fn bought_event(meta: &TransactionMetadata) -> Bought {
    let events = meta
        .inner_instructions
        .iter()
        .flatten()
        .filter_map(|inner| {
            let bytes = &inner.instruction.data;
            if bytes.len() >= 16 && bytes[8..16] == Bought::DISCRIMINATOR[..] {
                Bought::try_from_slice(&bytes[16..]).ok()
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 1, "one exact Bought CPI event");
    events.into_iter().next().unwrap()
}

fn created_event(meta: &TransactionMetadata) -> MarketCreated {
    let events = meta
        .inner_instructions
        .iter()
        .flatten()
        .filter_map(|inner| {
            let bytes = &inner.instruction.data;
            if bytes.len() >= 16 && bytes[8..16] == MarketCreated::DISCRIMINATOR[..] {
                MarketCreated::try_from_slice(&bytes[16..]).ok()
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 1, "one exact MarketCreated CPI event");
    events.into_iter().next().unwrap()
}

impl Scenario {
    fn new() -> Self {
        let (mut svm, _) = load_market();
        let roles = RoleKeys::new();
        let buyer = Keypair::new();
        for key in [
            roles.payer.pubkey(),
            roles.admin.pubkey(),
            roles.creator.pubkey(),
            roles.pauser.pubkey(),
            roles.resolver.pubkey(),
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
        let mut scenario = Self {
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
            created_events: Vec::new(),
        };
        scenario.init_config();
        scenario
    }

    #[allow(clippy::result_large_err)]
    fn send(
        &mut self,
        signer: &Keypair,
        instructions: &[Instruction],
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let tx = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[signer],
            instructions,
            1_400_000,
            self.nonce,
        )
        .expect("signed local packet fits 1232 bytes");
        send_legacy_transaction(&mut self.svm, tx)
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
        let signer = self.roles.admin.insecure_clone();
        self.send(&signer, &[ix]).expect("init_config succeeds");
    }

    fn market_keys(&self, args: &CreateMarketArgs) -> MarketKeys {
        let id = market_client::market_id(
            args.source_id,
            args.fixture_id,
            args.template_id,
            args.template_version,
            &args.question_key,
            &args.birth_ref,
        );
        let market = Pubkey::find_program_address(&[state::seeds::MARKET, &id], &ID).0;
        let slot = Pubkey::find_program_address(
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
        MarketKeys {
            market,
            slot,
            vault,
            position,
        }
    }

    fn add_market(&mut self, k: u8, id: u8, admission_deadline_slot: u64) -> MarketKeys {
        let args = CreateMarketArgs {
            source_id: 1,
            fixture_id: 77 + u64::from(id),
            template_id: 2,
            template_version: 1,
            question_key: [id; 32],
            birth_ref: [id.wrapping_add(1); 32],
            terms_hash: [id.wrapping_add(2); 32],
            k,
            admission_deadline_slot,
        };
        let keys = self.market_keys(&args);
        let create = Instruction {
            program_id: ID,
            accounts: accounts::CreateMarket {
                config: self.config,
                creator: self.roles.creator.pubkey(),
                payer: self.roles.payer.pubkey(),
                usdc_mint: self.mint,
                market: keys.market,
                active_slot: keys.slot,
                vault: keys.vault,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket { args }.data(),
        };
        let creator = self.roles.creator.insecure_clone();
        let created = self
            .send(&creator, &[create])
            .expect("create_market succeeds");
        let event = created_event(&created);
        assert_eq!(event.envelope.market, keys.market);
        self.created_events.push(event);
        let open = Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: self.roles.payer.pubkey(),
                market: keys.market,
                authority: self.buyer.pubkey(),
                position: keys.position,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        };
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, &[open]).expect("open_position succeeds");
        keys
    }

    fn market(&self, keys: MarketKeys) -> Market {
        read(&self.svm, keys.market)
    }

    fn position(&self, keys: MarketKeys) -> Position {
        read(&self.svm, keys.position)
    }

    fn buy_ix(
        &mut self,
        keys: MarketKeys,
        outcome: u8,
        gross: u64,
        expected_epoch: u32,
        referrer: Option<Pubkey>,
        referral_accrual: Option<Pubkey>,
    ) -> Instruction {
        self.buy_for_ix(
            keys,
            self.buyer.pubkey(),
            self.source,
            keys.position,
            outcome,
            gross,
            expected_epoch,
            referrer,
            referral_accrual,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn buy_for_ix(
        &mut self,
        keys: MarketKeys,
        buyer: Pubkey,
        buyer_token: Pubkey,
        position: Pubkey,
        outcome: u8,
        gross: u64,
        expected_epoch: u32,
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
                position,
                buyer,
                buyer_token,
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
                gross,
                min_shares: 1,
                expected_epoch,
                client_intent_id: [intent; 16],
                referrer,
            }
            .data(),
        }
    }

    #[allow(clippy::result_large_err)]
    fn buy(
        &mut self,
        keys: MarketKeys,
        outcome: u8,
        gross: u64,
        expected_epoch: u32,
    ) -> Result<TransactionMetadata, FailedTransactionMetadata> {
        let ix = self.buy_ix(keys, outcome, gross, expected_epoch, None, None);
        let buyer = self.buyer.insecure_clone();
        self.send(&buyer, &[ix])
    }

    fn pause(&mut self, keys: MarketKeys) {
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
        self.send(&pauser, &[ix]).expect("pause succeeds");
    }

    fn resume(&mut self, keys: MarketKeys, expected_lifecycle_seq: u64) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Resume {
                config: self.config,
                market: keys.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resume {
                expected_lifecycle_seq,
            }
            .data(),
        };
        let pauser = self.roles.pauser.insecure_clone();
        self.send(&pauser, &[ix]).expect("resume succeeds");
    }

    fn void_and_settle(&mut self, keys: MarketKeys) {
        self.pause(keys);
        let void = Instruction {
            program_id: ID,
            accounts: accounts::Void {
                config: self.config,
                market: keys.market,
                active_slot: keys.slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Void {
                expected_lifecycle_seq: 1,
                reason: state::void_reason::FALSE_PREMISE,
                resolution_ref: [0x66; 32],
            }
            .data(),
        };
        let resolver = self.roles.resolver.insecure_clone();
        self.send(&resolver, &[void]).expect("void succeeds");
        let settle = Instruction {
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
        self.send(&buyer, &[settle])
            .expect("settle_position refunds gross");
    }

    fn accrual_key(keys: MarketKeys, referrer: Pubkey) -> Pubkey {
        Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                keys.market.as_ref(),
                referrer.as_ref(),
            ],
            &ID,
        )
        .0
    }

    fn open_accrual_ix(&self, keys: MarketKeys, referrer: Pubkey) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: self.roles.payer.pubkey(),
                market: keys.market,
                referrer,
                referral_accrual: Self::accrual_key(keys, referrer),
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        }
    }

    fn second_buyer_source(&mut self, buyer: &Keypair, amount: u64) -> Pubkey {
        // Create a second classic SPL account for the *same* mint, then fund
        // it by a real token transfer from the first buyer's source.
        let token = Keypair::new();
        let mut create_data = vec![0_u8; 4]; // SystemInstruction::CreateAccount
        create_data.extend_from_slice(&3_000_000_u64.to_le_bytes());
        create_data.extend_from_slice(&165_u64.to_le_bytes());
        create_data.extend_from_slice(TOKEN.as_ref());
        let create = Instruction {
            program_id: SYSTEM,
            accounts: vec![
                AccountMeta::new(self.roles.payer.pubkey(), true),
                AccountMeta::new(token.pubkey(), true),
            ],
            data: create_data,
        };
        self.send(&token, &[create])
            .expect("create second classic SPL account");
        let mut initialize_data = vec![18_u8]; // TokenInstruction::InitializeAccount3
        initialize_data.extend_from_slice(buyer.pubkey().as_ref());
        let initialize = Instruction {
            program_id: TOKEN,
            accounts: vec![
                AccountMeta::new(token.pubkey(), false),
                AccountMeta::new_readonly(self.mint, false),
            ],
            data: initialize_data,
        };
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, &[initialize])
            .expect("initialize second source with distinct owner");
        let transfer = transfer_checked_ix(
            &self.source,
            &self.mint,
            &token.pubkey(),
            &self.buyer.pubkey(),
            amount,
            state::USDC_DECIMALS,
        );
        let first_buyer = self.buyer.insecure_clone();
        self.send(&first_buyer, &[transfer])
            .expect("fund second buyer via classic SPL transfer");
        token.pubkey()
    }

    fn open_position_for(&mut self, keys: MarketKeys, buyer: Pubkey) -> Pubkey {
        let position = Pubkey::find_program_address(
            &[state::seeds::POSITION, keys.market.as_ref(), buyer.as_ref()],
            &ID,
        )
        .0;
        let open = Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: self.roles.payer.pubkey(),
                market: keys.market,
                authority: buyer,
                position,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        };
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, &[open])
            .expect("open distinct buyer position");
        position
    }
}

// inventory: positive
#[test]
fn k2_k3_k8_markets() {
    let mut f = Scenario::new();
    let mut markets = Vec::new();
    for (k, id) in [(2, 2), (3, 3), (8, 8)] {
        let keys = f.add_market(k, id, 0);
        let market = f.market(keys);
        assert_eq!(market.k, k);
        assert_eq!(market.event_seq, 1);
        f.buy(keys, k - 1, GROSS, 0)
            .expect("highest valid outcome buys on its real market");
        let after = f.market(keys);
        let position = f.position(keys);
        assert_eq!(after.buy_count, 1);
        assert_eq!(after.reserve_r, GROSS - GROSS.div_ceil(50));
        assert_eq!(
            after.outcomes[usize::from(k - 1)].s,
            position.shares[usize::from(k - 1)]
        );
        assert!(position.shares[usize::from(k - 1)] > 0);
        assert!(position.shares[usize::from(k)..]
            .iter()
            .all(|shares| *shares == 0));
        assert_eq!(token_amount(&f.svm, &keys.vault), GROSS);
        markets.push(keys);
    }
    let k8 = markets[2];
    assert!(f.position(k8).shares[7] > 0);
    f.void_and_settle(k8);
    assert_eq!(f.market(k8).status, state::status::VOID);
    assert!(f.position(k8).settled);
    assert!(f.svm.get_account(&k8.slot).is_none());
    assert_eq!(token_amount(&f.svm, &k8.vault), 0);
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL - 2 * GROSS);
    assert_eq!(token_amount(&f.svm, &markets[0].vault), GROSS);
    assert_eq!(token_amount(&f.svm, &markets[1].vault), GROSS);
}

#[test]
fn buy_admission_boundary_d_minus_1_d_d_plus_1() {
    let mut f = Scenario::new();
    let deadline = 1_002;
    let keys = f.add_market(2, 1, deadline);
    f.svm.warp_to_slot(deadline - 1);
    f.buy(keys, 0, GROSS, 0).expect("D-1 admits");
    f.svm.warp_to_slot(deadline);
    f.buy(keys, 1, GROSS, 0).expect("D admits");
    let before = f.market(keys);
    let source_before = token_amount(&f.svm, &f.source);
    let vault_before = token_amount(&f.svm, &keys.vault);
    f.svm.warp_to_slot(deadline + 1);
    assert_custom(f.buy(keys, 0, GROSS, 0).unwrap_err(), 6401);
    assert_eq!(f.market(keys).buy_count, before.buy_count);
    assert_eq!(f.market(keys).reserve_r, before.reserve_r);
    assert_eq!(token_amount(&f.svm, &f.source), source_before);
    assert_eq!(token_amount(&f.svm, &keys.vault), vault_before);
    assert_eq!(before.buy_count, 2);
}

#[test]
fn resume_invalidates_old_epoch() {
    let mut f = Scenario::new();
    let keys = f.add_market(2, 1, 0);
    f.pause(keys);
    assert_eq!(f.market(keys).lifecycle_seq, 1);
    f.resume(keys, 1);
    assert_eq!(f.market(keys).epoch, 1);
    let before = token_amount(&f.svm, &f.source);
    assert_custom(f.buy(keys, 0, GROSS, 0).unwrap_err(), 6402);
    assert_eq!(token_amount(&f.svm, &f.source), before);
    f.buy(keys, 0, GROSS, 1).expect("new epoch succeeds");
    assert_eq!(f.market(keys).epoch, 1);
    assert_eq!(f.market(keys).buy_count, 1);
    assert_eq!(token_amount(&f.svm, &keys.vault), GROSS);
}

// inventory: positive
#[test]
fn ordinary_buy_keeps_epoch() {
    let mut f = Scenario::new();
    let keys = f.add_market(2, 1, 0);
    f.buy(keys, 0, GROSS, 0).expect("first ordinary buy");
    assert_eq!(f.market(keys).epoch, 0);
    f.buy(keys, 1, GROSS, 0).expect("second ordinary buy");
    let market = f.market(keys);
    assert_eq!(market.epoch, 0);
    assert_eq!(market.lifecycle_seq, 0);
    assert_eq!(market.buy_count, 2);
    assert_eq!(market.event_seq, 3);
    assert!(f.position(keys).shares[0] > 0);
    assert!(f.position(keys).shares[1] > 0);
    assert_eq!(token_amount(&f.svm, &keys.vault), 2 * GROSS);
}

#[test]
fn pause_ordering() {
    let mut f = Scenario::new();
    let keys = f.add_market(2, 1, 0);
    f.buy(keys, 0, GROSS, 0).expect("open buy precedes pause");
    f.pause(keys);
    assert_eq!(f.market(keys).status, state::status::PAUSED);
    assert_eq!(f.market(keys).lifecycle_seq, 1);
    f.pause(keys);
    assert_eq!(f.market(keys).lifecycle_seq, 1);
    let balance = token_amount(&f.svm, &f.source);
    assert_custom(f.buy(keys, 1, GROSS, 0).unwrap_err(), 6400);
    assert_eq!(token_amount(&f.svm, &f.source), balance);
    f.resume(keys, 1);
    f.buy(keys, 1, GROSS, 1)
        .expect("buy resumes with changed epoch");
    let market = f.market(keys);
    assert_eq!(market.status, state::status::OPEN);
    assert_eq!(market.lifecycle_seq, 2);
    assert_eq!(market.epoch, 1);
    assert_eq!(market.buy_count, 2);
    assert_eq!(token_amount(&f.svm, &keys.vault), 2 * GROSS);
}

#[test]
fn pause_wins_under_buy_stream() {
    let mut f = Scenario::new();
    let keys = f.add_market(2, 1, 0);
    let first = bought_event(&f.buy(keys, 0, GROSS, 0).expect("first pre-pause Buy"));
    let second = bought_event(&f.buy(keys, 1, GROSS, 0).expect("second pre-pause Buy"));
    assert_eq!(first.envelope.event_seq, 2);
    assert_eq!(second.envelope.event_seq, 3);
    assert_ne!(first.client_intent_id, second.client_intent_id);
    assert_eq!(f.market(keys).buy_count, 2);
    assert_eq!(token_amount(&f.svm, &keys.vault), 2 * GROSS);

    f.pause(keys);
    let paused = f.market(keys);
    let position = f.position(keys);
    let source_balance = token_amount(&f.svm, &f.source);
    let vault_balance = token_amount(&f.svm, &keys.vault);
    assert_eq!(paused.status, state::status::PAUSED);
    assert_eq!(paused.lifecycle_seq, 1);
    assert_eq!(paused.event_seq, 4);
    assert_eq!(paused.buy_count, 2);

    let late_buy = f.buy_ix(keys, 0, GROSS, 0, None, None);
    let late_intent = [u8::try_from(f.nonce).expect("small local scenario"); 16];
    assert_ne!(late_intent, first.client_intent_id);
    assert_ne!(late_intent, second.client_intent_id);
    let buyer = f.buyer.insecure_clone();
    assert_custom(f.send(&buyer, &[late_buy]).unwrap_err(), 6400);

    let after = f.market(keys);
    assert_eq!(after.status, paused.status);
    assert_eq!(after.epoch, paused.epoch);
    assert_eq!(after.lifecycle_seq, paused.lifecycle_seq);
    assert_eq!(after.event_seq, paused.event_seq);
    assert_eq!(after.buy_count, paused.buy_count);
    assert_eq!(after.total_gross, paused.total_gross);
    assert_eq!(after.reserve_r, paused.reserve_r);
    assert_eq!(after.outcomes[0].s, paused.outcomes[0].s);
    assert_eq!(after.outcomes[1].s, paused.outcomes[1].s);
    assert_eq!(f.position(keys).gross_paid, position.gross_paid);
    assert_eq!(f.position(keys).shares, position.shares);
    assert_eq!(token_amount(&f.svm, &f.source), source_balance);
    assert_eq!(token_amount(&f.svm, &keys.vault), vault_balance);
}

// inventory: positive
#[test]
fn event_seq_after_increment() {
    let mut f = Scenario::new();
    let keys = f.add_market(2, 1, 0);
    assert_eq!(f.created_events.len(), 1);
    let created = &f.created_events[0];
    assert_eq!(created.envelope.market, keys.market);
    assert_eq!(created.envelope.event_seq, 1);
    assert_eq!(f.market(keys).event_seq, 1);

    let first = bought_event(&f.buy(keys, 0, GROSS, 0).expect("first Buy succeeds"));
    assert_eq!(first.envelope.market, keys.market);
    assert_eq!(first.envelope.event_seq, 2);
    assert_eq!(f.market(keys).event_seq, 2);

    let second = bought_event(&f.buy(keys, 1, GROSS, 0).expect("second Buy succeeds"));
    assert_eq!(second.envelope.market, keys.market);
    assert_eq!(second.envelope.event_seq, 3);
    assert_eq!(f.market(keys).event_seq, 3);
    assert_eq!(f.market(keys).buy_count, 2);
}

// inventory: positive
#[test]
fn concurrent_first_buys_same_referrer_both_execute() {
    let mut f = Scenario::new();
    let keys = f.add_market(2, 1, 0);
    let second_buyer = Keypair::new();
    let second_initial = 1_000_000;
    let second_source = f.second_buyer_source(&second_buyer, second_initial);
    let second_position = f.open_position_for(keys, second_buyer.pubkey());
    let referrer = Pubkey::new_unique();
    assert_ne!(referrer, f.buyer.pubkey());
    assert_ne!(referrer, second_buyer.pubkey());
    let accrual = Scenario::accrual_key(keys, referrer);
    assert!(f.svm.get_account(&accrual).is_none());
    let open = f.open_accrual_ix(keys, referrer);
    let payer = f.roles.payer.insecure_clone();
    f.send(&payer, &[open])
        .expect("shared referral accrual is opened before both buys");
    assert_eq!(read::<ReferralAccrual>(&f.svm, accrual).amount, 0);

    let first_ix = f.buy_for_ix(
        keys,
        f.buyer.pubkey(),
        f.source,
        keys.position,
        0,
        GROSS,
        0,
        Some(referrer),
        Some(accrual),
    );
    let first_buyer = f.buyer.insecure_clone();
    let first_event = bought_event(&f.send(&first_buyer, &[first_ix]).expect("first Buy"));
    let second_ix = f.buy_for_ix(
        keys,
        second_buyer.pubkey(),
        second_source,
        second_position,
        0,
        GROSS,
        0,
        Some(referrer),
        Some(accrual),
    );
    let second_event = bought_event(&f.send(&second_buyer, &[second_ix]).expect("second Buy"));

    let fee = GROSS.div_ceil(50);
    let net = GROSS - fee;
    let part = GROSS / 200;
    let market = f.market(keys);
    let first_position = f.position(keys);
    let second_position_state: Position = read(&f.svm, second_position);
    let shared_accrual: ReferralAccrual = read(&f.svm, accrual);
    assert_eq!(shared_accrual.market, keys.market);
    assert_eq!(shared_accrual.referrer, referrer);
    assert_eq!(shared_accrual.amount, 2 * part);
    assert_eq!(market.buy_count, 2);
    assert_eq!(market.total_gross, 2 * GROSS);
    assert_eq!(market.fee_locked, 2 * fee);
    assert_eq!(market.reserve_r, 2 * net);
    assert_eq!(market.cashback_accrued, 2 * part);
    assert_eq!(market.referral_accrued, 2 * part);
    assert_eq!(
        market.outcomes[0].s,
        first_event.shares + second_event.shares
    );
    for (position, event, authority, seq) in [
        (&first_position, &first_event, f.buyer.pubkey(), 2),
        (
            &second_position_state,
            &second_event,
            second_buyer.pubkey(),
            3,
        ),
    ] {
        assert_eq!(position.authority, authority);
        assert_eq!(position.gross_paid, GROSS);
        assert_eq!(position.cashback_accrued, part);
        assert_eq!(position.buy_count, 1);
        assert_eq!(position.shares[0], event.shares);
        assert_eq!(event.envelope.market, keys.market);
        assert_eq!(event.envelope.event_seq, seq);
        assert_eq!(event.authority, authority);
        assert_eq!(event.outcome, 0);
        assert_eq!(event.gross, GROSS);
        assert_eq!(event.fee, fee);
        assert_eq!(event.net, net);
        assert_eq!(event.referrer, Some(referrer));
        assert_eq!(event.cashback, part);
        assert_eq!(event.referral_amount, part);
        assert_eq!(event.epoch, 0);
    }
    assert_eq!(first_event.post_r, net);
    assert_eq!(first_event.post_s, first_event.shares);
    assert_eq!(first_event.post_p, state::P0_Q64);
    assert_eq!(second_event.post_r, 2 * net);
    assert_eq!(second_event.post_s, market.outcomes[0].s);
    assert_eq!(second_event.post_p, market.outcomes[0].p);
    assert_ne!(first_event.client_intent_id, second_event.client_intent_id);
    assert_eq!(
        token_amount(&f.svm, &f.source),
        INITIAL - second_initial - GROSS
    );
    assert_eq!(token_amount(&f.svm, &second_source), second_initial - GROSS);
    assert_eq!(token_amount(&f.svm, &keys.vault), 2 * GROSS);
}

// inventory: positive
#[test]
fn first_buys_same_referrer_two_markets_use_separate_accruals() {
    let mut f = Scenario::new();
    let first = f.add_market(2, 1, 0);
    let second = f.add_market(2, 2, 0);
    let referrer = Pubkey::new_unique();
    assert_ne!(referrer, f.buyer.pubkey());
    let first_accrual = Scenario::accrual_key(first, referrer);
    let second_accrual = Scenario::accrual_key(second, referrer);
    assert_ne!(first_accrual, second_accrual);
    assert!(f.svm.get_account(&first_accrual).is_none());
    assert!(f.svm.get_account(&second_accrual).is_none());
    for (keys, accrual) in [(first, first_accrual), (second, second_accrual)] {
        let open = f.open_accrual_ix(keys, referrer);
        let buy = f.buy_ix(keys, 0, GROSS, 0, Some(referrer), Some(accrual));
        let buyer = f.buyer.insecure_clone();
        f.send(&buyer, &[open, buy])
            .expect("independent first referral open and buy both execute");
        let ledger: ReferralAccrual = read(&f.svm, accrual);
        assert_eq!(ledger.market, keys.market);
        assert_eq!(ledger.referrer, referrer);
        assert_eq!(ledger.amount, GROSS / 200);
        assert_eq!(f.position(keys).cashback_accrued, GROSS / 200);
        assert_eq!(token_amount(&f.svm, &keys.vault), GROSS);
    }
    assert_eq!(f.market(first).referral_accrued, GROSS / 200);
    assert_eq!(f.market(second).referral_accrued, GROSS / 200);
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL - 2 * GROSS);
}

// inventory: positive
#[test]
fn buy_bootstrap_curve_cap_crossing() {
    let mut f = Scenario::new();
    let keys = f.add_market(2, 1, 0);
    f.buy(keys, 0, 10_000_000, 0)
        .expect("bootstrap outcome zero");
    let bootstrap = f.market(keys);
    assert_eq!(bootstrap.reserve_r, 9_800_000);
    assert_eq!(bootstrap.outcomes[0].s, 361_556_183_844_707_211_673);
    assert_eq!(bootstrap.outcomes[0].p, state::P0_Q64);
    assert_eq!(bootstrap.outcomes[1].s, 0);
    f.buy(keys, 1, 50_000_000, 0)
        .expect("new outcome crosses moving cap");
    let crossed = f.market(keys);
    // Frozen alpha2_582.tsv near_cap outcomes_2 step_1, branch 3.
    assert_eq!(crossed.outcomes[1].s, 579_054_102_434_806_670_011);
    assert_eq!(crossed.outcomes[1].p, 34_553_944_252_910_060_924);
    assert_eq!(crossed.reserve_r, 58_800_000);
    assert_eq!(crossed.total_gross, 60_000_000);
    assert_eq!(crossed.fee_locked, 1_200_000);
    assert_eq!(crossed.buy_count, 2);
    assert_eq!(f.position(keys).shares[1], crossed.outcomes[1].s);
    assert_eq!(token_amount(&f.svm, &keys.vault), 60_000_000);
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL - 60_000_000);
}
