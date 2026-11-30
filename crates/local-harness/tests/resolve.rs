//! CP5 resolve controls over real local SBF transactions and classic SPL balances.

use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, ActiveSlot, Market, Position},
    ID,
};
use litesvm::{types::FailedTransactionMetadata, types::TransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction,
    program_fixture::{load_market, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, TOKEN},
    RoleKeys,
};
use solana_account::Account;
use solana_instruction::{AccountMeta, Instruction};
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const INITIAL: u64 = 1_500_000;
const GROSS: u64 = 400_001;
const RESOLUTION_REF: [u8; 32] = [91; 32];

#[derive(Clone, Copy)]
struct MarketKeys {
    market: Pubkey,
    slot: Pubkey,
    vault: Pubkey,
}

fn market_keys(args: &CreateMarketArgs) -> MarketKeys {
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
    MarketKeys {
        market,
        slot,
        vault,
    }
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn position_address(market: Pubkey, authority: Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[state::seeds::POSITION, market.as_ref(), authority.as_ref()],
        &ID,
    )
    .0
}

fn referral_address(market: Pubkey, referrer: Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[
            state::seeds::REFERRAL_ACCRUAL,
            market.as_ref(),
            referrer.as_ref(),
        ],
        &ID,
    )
    .0
}

#[allow(clippy::result_large_err)]
fn submit(
    svm: &mut LiteSVM,
    nonce: &mut u64,
    fee_payer: &Keypair,
    signers: &[&Keypair],
    ix: Instruction,
) -> Result<TransactionMetadata, FailedTransactionMetadata> {
    *nonce += 1;
    let checked = build_legacy_transaction(svm, fee_payer, signers, &[ix], 1_400_000, *nonce)
        .expect("signed local transaction fits the legacy packet");
    send_legacy_transaction(svm, checked)
}

fn assert_code(failure: FailedTransactionMetadata, expected: u32) {
    assert_eq!(
        &failure.err,
        &TransactionError::InstructionError(2, InstructionError::Custom(expected)),
        "exact program error after two ComputeBudget instructions: {failure:?}"
    );
}

fn event_count(meta: &TransactionMetadata) -> usize {
    meta.inner_instructions
        .iter()
        .flatten()
        .filter(|inner| {
            inner
                .instruction
                .data
                .starts_with(anchor_lang::event::EVENT_IX_TAG_LE)
        })
        .count()
}

struct Fixture {
    svm: LiteSVM,
    roles: RoleKeys,
    buyer: Keypair,
    mint: Pubkey,
    source: Pubkey,
    destination: Pubkey,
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
        for signer in [
            roles.payer.pubkey(),
            roles.admin.pubkey(),
            roles.creator.pubkey(),
            roles.pauser.pubkey(),
            roles.resolver.pubkey(),
            buyer.pubkey(),
        ] {
            svm.airdrop(&signer, 10_000_000_000)
                .expect("fund synthetic local signer");
        }
        let tokens = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &buyer,
            Some(&roles.payer.pubkey()),
            &buyer.pubkey(),
            INITIAL,
        );
        let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
        Self {
            svm,
            roles,
            buyer,
            mint: tokens.mint,
            source: tokens.source,
            destination: tokens.destination,
            config: Pubkey::find_program_address(&[state::seeds::CONFIG], &ID).0,
            referral_vault: Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID).0,
            program_data,
            nonce: 0,
        }
    }

    fn args(question: u8, birth: u8) -> CreateMarketArgs {
        CreateMarketArgs {
            source_id: 1,
            fixture_id: 77,
            template_id: 2,
            template_version: 1,
            question_key: [question; 32],
            birth_ref: [birth; 32],
            terms_hash: [question.wrapping_add(1); 32],
            k: 2,
            admission_deadline_slot: 0,
        }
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
                treasury_destination: self.destination,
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
        submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.payer,
            &[&self.roles.admin],
            ix,
        )
        .expect("ProgramData upgrade authority initializes Config");
    }

    fn create_ix(&self, args: &CreateMarketArgs) -> Instruction {
        let keys = market_keys(args);
        Instruction {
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
            data: instruction::CreateMarket { args: args.clone() }.data(),
        }
    }

    fn create(&mut self, args: &CreateMarketArgs) -> MarketKeys {
        let keys = market_keys(args);
        let ix = self.create_ix(args);
        submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.payer,
            &[&self.roles.creator],
            ix,
        )
        .expect("creator opens the market and ActiveSlot");
        keys
    }

    fn open_position(&mut self, keys: MarketKeys) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: self.roles.payer.pubkey(),
                market: keys.market,
                authority: self.buyer.pubkey(),
                position: position_address(keys.market, self.buyer.pubkey()),
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        };
        submit(&mut self.svm, &mut self.nonce, &self.roles.payer, &[], ix)
            .expect("payer opens the buyer's Position");
    }

    fn open_referral_accrual(&mut self, keys: MarketKeys, referrer: Pubkey) -> Pubkey {
        let referral_accrual = referral_address(keys.market, referrer);
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: self.roles.payer.pubkey(),
                market: keys.market,
                referrer,
                referral_accrual,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        };
        submit(&mut self.svm, &mut self.nonce, &self.roles.payer, &[], ix)
            .expect("open a real referral accrual account");
        referral_accrual
    }

    fn buy(&mut self, keys: MarketKeys, outcome: u8, referral_accrual: Option<Pubkey>) {
        let referrer = referral_accrual.map(|_| self.roles.random.pubkey());
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: keys.market,
                position: position_address(keys.market, self.buyer.pubkey()),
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
                client_intent_id: [17; 16],
                referrer,
            }
            .data(),
        };
        submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.payer,
            &[&self.buyer],
            ix,
        )
        .expect("buyer acquires shares in the local program");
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
        submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.payer,
            &[&self.roles.pauser],
            ix,
        )
        .expect("configured pauser halts purchases");
    }

    fn resolve_ix(
        &self,
        keys: MarketKeys,
        signer: Pubkey,
        rent_refund_to: Pubkey,
        expected_lifecycle_seq: u64,
        outcome: u8,
    ) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::Resolve {
                config: self.config,
                market: keys.market,
                active_slot: keys.slot,
                rent_refund_to,
                resolver: signer,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resolve {
                expected_lifecycle_seq,
                outcome,
                resolution_ref: RESOLUTION_REF,
            }
            .data(),
        }
    }

    fn resolve(&mut self, keys: MarketKeys, outcome: u8) {
        let expected = self.market(keys).lifecycle_seq;
        let ix = self.resolve_ix(
            keys,
            self.roles.resolver.pubkey(),
            self.roles.payer.pubkey(),
            expected,
            outcome,
        );
        let meta = submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.admin,
            &[&self.roles.resolver],
            ix,
        )
        .expect("configured resolver closes PAUSED market");
        assert_eq!(event_count(&meta), 1, "resolve emits exactly one CPI event");
    }

    fn void(&mut self, keys: MarketKeys) {
        let ix = Instruction {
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
                expected_lifecycle_seq: self.market(keys).lifecycle_seq,
                reason: state::void_reason::FALSE_PREMISE,
                resolution_ref: [37; 32],
            }
            .data(),
        };
        submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.payer,
            &[&self.roles.resolver],
            ix,
        )
        .expect("configured resolver voids PAUSED market");
    }

    fn settle(&mut self, keys: MarketKeys) {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: keys.market,
                position: position_address(keys.market, self.buyer.pubkey()),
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
        submit(
            &mut self.svm,
            &mut self.nonce,
            &self.roles.payer,
            &[&self.buyer],
            ix,
        )
        .expect("buyer settles the terminal position");
    }

    fn market(&self, keys: MarketKeys) -> Market {
        let account = self.svm.get_account(&keys.market).expect("market exists");
        Market::try_deserialize(&mut account.data.as_slice()).expect("Market account")
    }

    fn position(&self, keys: MarketKeys) -> Position {
        let address = position_address(keys.market, self.buyer.pubkey());
        let account = self.svm.get_account(&address).expect("Position exists");
        Position::try_deserialize(&mut account.data.as_slice()).expect("Position account")
    }

    fn active_slot(&self, keys: MarketKeys) -> ActiveSlot {
        let account = self.svm.get_account(&keys.slot).expect("ActiveSlot exists");
        ActiveSlot::try_deserialize(&mut account.data.as_slice()).expect("ActiveSlot account")
    }

    // Restore a hostile copy of a formerly closed slot to exercise the handler's
    // terminal-status guard independently of Anchor's missing-account rejection.
    fn restore_slot_for_negative_test(&mut self, keys: MarketKeys) {
        let mut data = Vec::new();
        let market = self.market(keys);
        let (_, bump) = Pubkey::find_program_address(
            &[
                state::seeds::ACTIVE_SLOT,
                &[market.source_id],
                &market.fixture_id.to_le_bytes(),
                &market.template_id.to_le_bytes(),
                &market.question_key,
            ],
            &ID,
        );
        ActiveSlot {
            version: state::ACCOUNT_VERSION,
            bump,
            market: keys.market,
            rent_refund_to: self.roles.payer.pubkey(),
            ..ActiveSlot::default()
        }
        .try_serialize(&mut data)
        .expect("serialize adversarial slot");
        self.svm
            .set_account(
                keys.slot,
                Account {
                    lamports: 5_000_000,
                    data,
                    owner: ID,
                    executable: false,
                    rent_epoch: 0,
                },
            )
            .expect("seed adversarial local account");
    }
}

fn bought_and_paused() -> (Fixture, MarketKeys) {
    let mut f = Fixture::new();
    f.init_config();
    let keys = f.create(&Fixture::args(3, 4));
    f.open_position(keys);
    f.buy(keys, 0, None);
    f.pause(keys);
    assert_eq!(f.market(keys).status, state::status::PAUSED);
    (f, keys)
}

#[test]
fn resolver_authority_and_terminal() {
    let (mut f, keys) = bought_and_paused();
    let before = f.market(keys);
    let bad = f.resolve_ix(
        keys,
        f.roles.creator.pubkey(),
        f.roles.payer.pubkey(),
        before.lifecycle_seq,
        0,
    );
    assert_code(
        submit(
            &mut f.svm,
            &mut f.nonce,
            &f.roles.payer,
            &[&f.roles.creator],
            bad,
        )
        .unwrap_err(),
        6507,
    );
    assert_eq!(f.market(keys).status, state::status::PAUSED);
    assert!(f.svm.get_account(&keys.slot).is_some());

    let slot_rent = f.svm.get_account(&keys.slot).unwrap().lamports;
    let recipient_before = f.svm.get_account(&f.roles.payer.pubkey()).unwrap().lamports;
    f.resolve(keys, 0);
    let terminal = f.market(keys);
    assert_eq!(terminal.status, state::status::RESOLVED);
    assert_eq!(terminal.winning_outcome, 0);
    assert_eq!(terminal.r_final, before.reserve_r);
    assert_eq!(terminal.s_winner, before.outcomes[0].s);
    assert!(terminal.s_winner > 0);
    assert_eq!(terminal.resolution_ref, RESOLUTION_REF);
    assert_eq!(terminal.lifecycle_seq, before.lifecycle_seq + 1);
    assert_eq!(terminal.event_seq, before.event_seq + 1);
    assert!(f.svm.get_account(&keys.slot).is_none());
    assert_eq!(
        f.svm.get_account(&f.roles.payer.pubkey()).unwrap().lamports,
        recipient_before + slot_rent
    );
    assert_eq!(token_amount(&f.svm, &keys.vault), GROSS);
    f.pause(keys);
    let after_idempotent_pause = f.market(keys);
    assert_eq!(after_idempotent_pause.status, terminal.status);
    assert_eq!(after_idempotent_pause.lifecycle_seq, terminal.lifecycle_seq);
    assert_eq!(after_idempotent_pause.event_seq, terminal.event_seq);
    assert_eq!(after_idempotent_pause.r_final, terminal.r_final);
    assert_eq!(after_idempotent_pause.s_winner, terminal.s_winner);
}

#[test]
fn creator_cannot_resolve() {
    let (mut f, keys) = bought_and_paused();
    let ix = f.resolve_ix(
        keys,
        f.roles.creator.pubkey(),
        f.roles.payer.pubkey(),
        f.market(keys).lifecycle_seq,
        0,
    );
    assert_code(
        submit(
            &mut f.svm,
            &mut f.nonce,
            &f.roles.payer,
            &[&f.roles.creator],
            ix,
        )
        .unwrap_err(),
        6507,
    );
    assert_eq!(f.market(keys).status, state::status::PAUSED);
    f.resolve(keys, 0);
    assert_eq!(f.market(keys).status, state::status::RESOLVED);
}

#[test]
fn resolve_only_from_paused() {
    let mut f = Fixture::new();
    f.init_config();
    let keys = f.create(&Fixture::args(6, 7));
    f.open_position(keys);
    f.buy(keys, 0, None);
    let open_ix = f.resolve_ix(
        keys,
        f.roles.resolver.pubkey(),
        f.roles.payer.pubkey(),
        0,
        0,
    );
    assert_code(
        submit(
            &mut f.svm,
            &mut f.nonce,
            &f.roles.payer,
            &[&f.roles.resolver],
            open_ix,
        )
        .unwrap_err(),
        6500,
    );
    assert_eq!(f.market(keys).status, state::status::OPEN);
    f.pause(keys);
    let stale_ix = f.resolve_ix(
        keys,
        f.roles.resolver.pubkey(),
        f.roles.payer.pubkey(),
        0,
        0,
    );
    assert_code(
        submit(
            &mut f.svm,
            &mut f.nonce,
            &f.roles.payer,
            &[&f.roles.resolver],
            stale_ix,
        )
        .unwrap_err(),
        6501,
    );
    assert_eq!(f.market(keys).lifecycle_seq, 1);
    assert!(f.svm.get_account(&keys.slot).is_some());
    f.resolve(keys, 0); // same account set with fresh CAS is accepted
    assert_eq!(f.market(keys).status, state::status::RESOLVED);
}

#[test]
fn lifecycle_cas_stale_seq_rejected_resolve() {
    let (mut f, keys) = bought_and_paused();
    let ix = f.resolve_ix(
        keys,
        f.roles.resolver.pubkey(),
        f.roles.payer.pubkey(),
        0,
        0,
    );
    assert_code(
        submit(
            &mut f.svm,
            &mut f.nonce,
            &f.roles.payer,
            &[&f.roles.resolver],
            ix,
        )
        .unwrap_err(),
        6501,
    );
    assert_eq!(f.market(keys).status, state::status::PAUSED);
    assert!(f.svm.get_account(&keys.slot).is_some());
    f.resolve(keys, 0);
    assert_eq!(f.market(keys).status, state::status::RESOLVED);
}

#[test]
fn resolve_outcome_out_of_range() {
    let (mut f, keys) = bought_and_paused();
    let before = f.market(keys);
    for outcome in [2, 8, u8::MAX] {
        let ix = f.resolve_ix(
            keys,
            f.roles.resolver.pubkey(),
            f.roles.payer.pubkey(),
            before.lifecycle_seq,
            outcome,
        );
        assert_code(
            submit(
                &mut f.svm,
                &mut f.nonce,
                &f.roles.payer,
                &[&f.roles.resolver],
                ix,
            )
            .unwrap_err(),
            6509,
        );
        let after = f.market(keys);
        assert_eq!(after.status, before.status);
        assert_eq!(after.lifecycle_seq, before.lifecycle_seq);
        assert_eq!(after.event_seq, before.event_seq);
        assert_eq!(after.reserve_r, before.reserve_r);
        assert!(f.svm.get_account(&keys.slot).is_some());
    }
    f.resolve(keys, 0);
    assert_eq!(f.market(keys).status, state::status::RESOLVED);
}

// inventory: positive
#[test]
fn winner_without_shares() {
    let mut f = Fixture::new();
    f.init_config();
    let keys = f.create(&Fixture::args(10, 11));
    f.open_position(keys);
    let referral = f.open_referral_accrual(keys, f.roles.random.pubkey());
    f.buy(keys, 0, Some(referral));
    let position = f.position(keys);
    assert!(position.shares[0] > 0);
    assert_eq!(position.shares[1], 0);
    assert_eq!(position.cashback_accrued, GROSS / 200);
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL - GROSS);
    f.pause(keys);
    let before = f.market(keys);
    f.resolve(keys, 1);
    let market = f.market(keys);
    assert_eq!(market.status, state::status::VOID);
    assert_eq!(market.void_reason, state::void_reason::WINNER_NO_SHARES);
    assert_eq!(market.resolution_ref, RESOLUTION_REF);
    assert_eq!(market.reserve_r, before.reserve_r);
    assert!(f.svm.get_account(&keys.slot).is_none());
    assert_eq!(token_amount(&f.svm, &keys.vault), GROSS);
    f.settle(keys);
    assert_eq!(token_amount(&f.svm, &f.source), INITIAL);
    assert_eq!(token_amount(&f.svm, &keys.vault), 0);
    assert_eq!(f.market(keys).paid_refunds, GROSS);
    assert_eq!(f.market(keys).paid_cashback, 0);
    assert!(f.position(keys).settled);
}

// inventory: positive
#[test]
fn winner_without_shares_closes_slot() {
    let mut f = Fixture::new();
    f.init_config();
    let keys = f.create(&Fixture::args(12, 13));
    f.pause(keys);
    let slot_rent = f.svm.get_account(&keys.slot).unwrap().lamports;
    let recipient_before = f.svm.get_account(&f.roles.payer.pubkey()).unwrap().lamports;
    f.resolve(keys, 1);
    assert_eq!(f.market(keys).status, state::status::VOID);
    assert_eq!(
        f.market(keys).void_reason,
        state::void_reason::WINNER_NO_SHARES
    );
    assert!(f.svm.get_account(&keys.slot).is_none());
    assert_eq!(
        f.svm.get_account(&f.roles.payer.pubkey()).unwrap().lamports,
        recipient_before + slot_rent
    );
}

// inventory: positive
#[test]
fn active_slot_closed_on_resolve() {
    let (mut f, keys) = bought_and_paused();
    assert!(f.svm.get_account(&keys.slot).is_some());
    f.resolve(keys, 0);
    assert_eq!(f.market(keys).status, state::status::RESOLVED);
    assert!(f.svm.get_account(&keys.slot).is_none());
}

#[test]
fn second_resolve_rejected() {
    let (mut f, keys) = bought_and_paused();
    f.resolve(keys, 0);
    let terminal = f.market(keys);
    let repeated = f.resolve_ix(
        keys,
        f.roles.resolver.pubkey(),
        f.roles.payer.pubkey(),
        terminal.lifecycle_seq,
        0,
    );
    assert!(
        submit(
            &mut f.svm,
            &mut f.nonce,
            &f.roles.payer,
            &[&f.roles.resolver],
            repeated,
        )
        .is_err(),
        "closed ActiveSlot makes a second resolution impossible"
    );
    assert_eq!(f.market(keys).status, state::status::RESOLVED);
    assert!(f.svm.get_account(&keys.slot).is_none());

    f.restore_slot_for_negative_test(keys);
    let repeated = f.resolve_ix(
        keys,
        f.roles.resolver.pubkey(),
        f.roles.payer.pubkey(),
        terminal.lifecycle_seq,
        0,
    );
    assert_code(
        submit(
            &mut f.svm,
            &mut f.nonce,
            &f.roles.payer,
            &[&f.roles.resolver],
            repeated,
        )
        .unwrap_err(),
        6500,
    );
    let after = f.market(keys);
    assert_eq!(after.status, terminal.status);
    assert_eq!(after.lifecycle_seq, terminal.lifecycle_seq);
    assert_eq!(after.event_seq, terminal.event_seq);
    assert_eq!(after.r_final, terminal.r_final);
}

#[test]
fn void_after_resolved_rejected() {
    let (mut f, keys) = bought_and_paused();
    f.resolve(keys, 0);
    let terminal = f.market(keys);
    f.restore_slot_for_negative_test(keys);
    let void = Instruction {
        program_id: ID,
        accounts: accounts::Void {
            config: f.config,
            market: keys.market,
            active_slot: keys.slot,
            rent_refund_to: f.roles.payer.pubkey(),
            resolver: f.roles.resolver.pubkey(),
            event_authority: event_authority(),
            program: ID,
        }
        .to_account_metas(None),
        data: instruction::Void {
            expected_lifecycle_seq: terminal.lifecycle_seq,
            reason: state::void_reason::FALSE_PREMISE,
            resolution_ref: [37; 32],
        }
        .data(),
    };
    assert_code(
        submit(
            &mut f.svm,
            &mut f.nonce,
            &f.roles.payer,
            &[&f.roles.resolver],
            void,
        )
        .unwrap_err(),
        6500,
    );
    let after = f.market(keys);
    assert_eq!(after.status, terminal.status);
    assert_eq!(after.lifecycle_seq, terminal.lifecycle_seq);
    assert_eq!(after.event_seq, terminal.event_seq);
    assert_eq!(after.r_final, terminal.r_final);
}

#[test]
fn resolve_after_void_rejected() {
    let (mut f, keys) = bought_and_paused();
    f.void(keys);
    assert!(f.svm.get_account(&keys.slot).is_none());
    let terminal = f.market(keys);
    f.restore_slot_for_negative_test(keys);
    let ix = f.resolve_ix(
        keys,
        f.roles.resolver.pubkey(),
        f.roles.payer.pubkey(),
        terminal.lifecycle_seq,
        0,
    );
    assert_code(
        submit(
            &mut f.svm,
            &mut f.nonce,
            &f.roles.payer,
            &[&f.roles.resolver],
            ix,
        )
        .unwrap_err(),
        6500,
    );
    assert_eq!(f.market(keys).status, state::status::VOID);
    assert_eq!(f.market(keys).void_reason, terminal.void_reason);
}

#[test]
fn active_slot_close_foreign_slot_rejected_resolve() {
    let (mut f, keys) = bought_and_paused();
    let foreign = f.create(&Fixture::args(20, 21));
    let mut wrong_slot = f.resolve_ix(
        keys,
        f.roles.resolver.pubkey(),
        f.roles.payer.pubkey(),
        f.market(keys).lifecycle_seq,
        0,
    );
    let slot_meta = wrong_slot
        .accounts
        .iter_mut()
        .find(|meta| meta.pubkey == keys.slot)
        .expect("Resolve carries the ActiveSlot");
    slot_meta.pubkey = foreign.slot;
    assert_code(
        submit(
            &mut f.svm,
            &mut f.nonce,
            &f.roles.payer,
            &[&f.roles.resolver],
            wrong_slot,
        )
        .unwrap_err(),
        2006,
    );
    assert!(f.svm.get_account(&keys.slot).is_some());
    assert!(f.svm.get_account(&foreign.slot).is_some());
    assert_eq!(f.market(keys).status, state::status::PAUSED);

    let wrong_recipient = f.resolve_ix(
        keys,
        f.roles.resolver.pubkey(),
        f.roles.admin.pubkey(),
        f.market(keys).lifecycle_seq,
        0,
    );
    assert_code(
        submit(
            &mut f.svm,
            &mut f.nonce,
            &f.roles.payer,
            &[&f.roles.resolver],
            wrong_recipient,
        )
        .unwrap_err(),
        2001,
    );
    assert!(f.svm.get_account(&keys.slot).is_some());
    assert!(f.svm.get_account(&foreign.slot).is_some());
    f.resolve(keys, 0);
    assert!(f.svm.get_account(&keys.slot).is_none());
    assert!(f.svm.get_account(&foreign.slot).is_some());
}

// inventory: positive
#[test]
fn resolve_ok_when_rent_refund_to_reassigned() {
    let (mut f, keys) = bought_and_paused();
    let mut assign_data = vec![1u8, 0, 0, 0]; // SystemInstruction::Assign
    assign_data.extend_from_slice(TOKEN.as_ref());
    let assign = Instruction {
        program_id: SYSTEM,
        accounts: vec![AccountMeta::new(f.roles.payer.pubkey(), true)],
        data: assign_data,
    };
    submit(
        &mut f.svm,
        &mut f.nonce,
        &f.roles.admin,
        &[&f.roles.payer],
        assign,
    )
    .expect("reassign recorded rent recipient from System to SPL Token");
    assert_eq!(
        f.svm.get_account(&f.roles.payer.pubkey()).unwrap().owner,
        TOKEN
    );
    let recipient_before = f.svm.get_account(&f.roles.payer.pubkey()).unwrap().lamports;
    let slot_rent = f.svm.get_account(&keys.slot).unwrap().lamports;
    let ix = f.resolve_ix(
        keys,
        f.roles.resolver.pubkey(),
        f.roles.payer.pubkey(),
        f.market(keys).lifecycle_seq,
        0,
    );
    submit(
        &mut f.svm,
        &mut f.nonce,
        &f.roles.admin,
        &[&f.roles.resolver],
        ix,
    )
    .expect("stored recipient accepts rent even after owner reassignment");
    assert_eq!(f.market(keys).status, state::status::RESOLVED);
    assert!(f.svm.get_account(&keys.slot).is_none());
    let recipient = f.svm.get_account(&f.roles.payer.pubkey()).unwrap();
    assert_eq!(recipient.owner, TOKEN);
    assert_eq!(recipient.lamports, recipient_before + slot_rent);
}

// inventory: positive
#[test]
fn create_same_key_after_resolve_ok() {
    let (mut f, first) = bought_and_paused();
    f.resolve(first, 0);
    let second_args = Fixture::args(3, 5); // same question, new birth reference
    let second = market_keys(&second_args);
    assert_eq!(first.slot, second.slot);
    assert_ne!(first.market, second.market);
    assert_ne!(first.vault, second.vault);
    f.create(&second_args);
    assert_eq!(f.active_slot(second).market, second.market);
    assert_eq!(f.market(second).status, state::status::OPEN);
    assert_eq!(f.market(first).status, state::status::RESOLVED);
    assert_eq!(token_amount(&f.svm, &first.vault), GROSS);
    assert_eq!(token_amount(&f.svm, &second.vault), 0);
    assert!(
        f.svm.get_account(&first.market).is_some(),
        "terminal market stays available for claims"
    );
}
