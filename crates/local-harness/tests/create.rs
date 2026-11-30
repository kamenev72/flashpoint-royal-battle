use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
use flashpoint_market::{accounts, instruction, state, ID};
use litesvm::LiteSVM;
use local_harness::program_fixture::load_market;
use local_harness::token_fixture::{create_classic_token_accounts, token_amount, TOKEN};
use local_harness::{build_legacy_transaction, send_legacy_transaction, RoleKeys};
use solana_account::Account;
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");

struct Fixture {
    svm: LiteSVM,
    roles: RoleKeys,
    mint: Pubkey,
    source: Pubkey,
    config: Pubkey,
}

impl Fixture {
    fn new() -> Self {
        let (mut svm, _) = load_market();
        let roles = RoleKeys::new();
        svm.airdrop(&roles.payer.pubkey(), 1_000_000_000).unwrap();
        svm.airdrop(&roles.creator.pubkey(), 100_000_000).unwrap();
        svm.airdrop(&roles.random.pubkey(), 100_000_000).unwrap();
        let token = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &roles.payer,
            Some(&roles.payer.pubkey()),
            &roles.payer.pubkey(),
            1_500_000,
        );
        let (config, bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID);
        let state = state::Config {
            version: state::ACCOUNT_VERSION,
            bump,
            admin: roles.admin.pubkey(),
            creator_authority: roles.creator.pubkey(),
            resolver_authority: roles.resolver.pubkey(),
            pauser_authority: roles.pauser.pubkey(),
            treasury_destination: token.destination,
            usdc_mint: token.mint,
            ..Default::default()
        };
        let mut data = Vec::new();
        state.try_serialize(&mut data).unwrap();
        svm.set_account(
            config,
            Account {
                lamports: 10_000_000,
                data,
                owner: ID,
                executable: false,
                rent_epoch: 0,
            },
        )
        .unwrap();
        Self {
            svm,
            roles,
            mint: token.mint,
            source: token.source,
            config,
        }
    }

    fn args(&self) -> flashpoint_market::instructions::create::CreateMarketArgs {
        flashpoint_market::instructions::create::CreateMarketArgs {
            source_id: 7,
            fixture_id: 17,
            template_id: 3,
            template_version: 1,
            question_key: [0x44; 32],
            birth_ref: [0x55; 32],
            terms_hash: [0x66; 32],
            k: 2,
            admission_deadline_slot: 0,
        }
    }

    fn addresses(
        args: &flashpoint_market::instructions::create::CreateMarketArgs,
    ) -> (Pubkey, Pubkey, Pubkey) {
        let id = market_client::market_id(
            args.source_id,
            args.fixture_id,
            args.template_id,
            args.template_version,
            &args.question_key,
            &args.birth_ref,
        );
        let (market, _) = Pubkey::find_program_address(&[state::seeds::MARKET, &id], &ID);
        let (slot, _) = Pubkey::find_program_address(
            &[
                state::seeds::ACTIVE_SLOT,
                &[args.source_id],
                &args.fixture_id.to_le_bytes(),
                &args.template_id.to_le_bytes(),
                &args.question_key,
            ],
            &ID,
        );
        let (vault, _) = Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID);
        (market, slot, vault)
    }

    fn ix(
        &self,
        args: &flashpoint_market::instructions::create::CreateMarketArgs,
        creator: Pubkey,
        config: Pubkey,
        mint: Pubkey,
    ) -> Instruction {
        let (market, active_slot, vault) = Self::addresses(args);
        let (event_authority, _) = Pubkey::find_program_address(&[b"__event_authority"], &ID);
        Instruction {
            program_id: ID,
            accounts: accounts::CreateMarket {
                config,
                creator,
                payer: self.roles.payer.pubkey(),
                usdc_mint: mint,
                market,
                active_slot,
                vault,
                token_program: TOKEN,
                system_program: SYSTEM,
                event_authority,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::CreateMarket { args: args.clone() }.data(),
        }
    }

    fn send(&mut self, ix: Instruction, signer: Pubkey) -> Result<(), TransactionError> {
        let others = if signer == self.roles.creator.pubkey() {
            vec![&self.roles.creator]
        } else if signer == self.roles.random.pubkey() {
            vec![&self.roles.random]
        } else {
            vec![]
        };
        let checked =
            build_legacy_transaction(&self.svm, &self.roles.payer, &others, &[ix], 500_000, 0)
                .unwrap();
        let result = send_legacy_transaction(&mut self.svm, checked);
        if let Ok(meta) = &result {
            let events = meta
                .inner_instructions
                .iter()
                .flatten()
                .filter(|inner| {
                    inner
                        .instruction
                        .data
                        .starts_with(anchor_lang::event::EVENT_IX_TAG_LE)
                })
                .count();
            assert_eq!(events, 1, "Create must emit one MarketCreated CPI event");
        }
        result.map(|_| ()).map_err(|failure| failure.err)
    }

    fn create(
        &mut self,
        args: &flashpoint_market::instructions::create::CreateMarketArgs,
    ) -> Result<(), TransactionError> {
        self.send(
            self.ix(args, self.roles.creator.pubkey(), self.config, self.mint),
            self.roles.creator.pubkey(),
        )
    }

    fn pause(&mut self, market: Pubkey) -> Result<(), TransactionError> {
        let (event_authority, _) = Pubkey::find_program_address(&[b"__event_authority"], &ID);
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market,
                pauser: self.roles.pauser.pubkey(),
                event_authority,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        };
        let checked = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[&self.roles.pauser],
            &[ix],
            1_400_000,
            0,
        )
        .unwrap();
        send_legacy_transaction(&mut self.svm, checked)
            .map(|_| ())
            .map_err(|failure| failure.err)
    }

    fn market(&self, address: Pubkey) -> state::Market {
        let account = self.svm.get_account(&address).unwrap();
        assert_eq!(account.owner, ID);
        state::Market::try_deserialize(&mut &account.data[..]).unwrap()
    }
}

fn custom(result: Result<(), TransactionError>, code: u32) {
    assert_eq!(
        result.unwrap_err(),
        TransactionError::InstructionError(2, InstructionError::Custom(code))
    );
}

// inventory: positive
#[test]
fn create_initial_state_zero() {
    let mut f = Fixture::new();
    let args = f.args();
    let (market, slot, vault) = Fixture::addresses(&args);
    let original_balance = token_amount(&f.svm, &f.source);
    f.create(&args).unwrap();
    let account = f.market(market);
    assert_eq!(account.version, state::ACCOUNT_VERSION);
    assert_eq!(
        account.market_id,
        market_client::market_id(
            args.source_id,
            args.fixture_id,
            args.template_id,
            args.template_version,
            &args.question_key,
            &args.birth_ref
        )
    );
    assert_eq!(account.status, state::status::OPEN);
    assert_eq!(
        (account.epoch, account.lifecycle_seq, account.event_seq),
        (0, 0, 1)
    );
    assert_eq!(account.k, 2);
    assert_eq!(account.alpha_q64, state::ALPHA_Q64);
    assert!(account
        .outcomes
        .iter()
        .all(|o| o.r == 0 && o.s == 0 && o.p == state::P0_Q64));
    assert_eq!(
        (
            account.reserve_r,
            account.fee_locked,
            account.total_gross,
            account.buy_count
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(
        (
            account.cashback_accrued,
            account.referral_accrued,
            account.referral_swept,
            account.treasury_withdrawn,
            account.paid_winnings,
            account.paid_cashback,
            account.paid_refunds,
            account.r_final,
            account.s_winner,
            account.winning_outcome,
            account.void_reason,
            account.resolution_ref,
        ),
        (0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, [0; 32])
    );
    assert_eq!(
        (
            account.source_id,
            account.fixture_id,
            account.template_id,
            account.template_version
        ),
        (
            args.source_id,
            args.fixture_id,
            args.template_id,
            args.template_version
        )
    );
    assert_eq!(
        (account.question_key, account.birth_ref, account.terms_hash),
        (args.question_key, args.birth_ref, args.terms_hash)
    );
    let slot_account = f.svm.get_account(&slot).unwrap();
    let slot_state = state::ActiveSlot::try_deserialize(&mut &slot_account.data[..]).unwrap();
    assert_eq!(slot_state.market, market);
    assert_eq!(slot_state.rent_refund_to, f.roles.payer.pubkey());
    assert_eq!(token_amount(&f.svm, &vault), 0);
    assert_eq!(token_amount(&f.svm, &f.source), original_balance);
}

#[test]
fn create_rejects_non_creator() {
    let mut f = Fixture::new();
    let args = f.args();
    let wrong = f.ix(&args, f.roles.random.pubkey(), f.config, f.mint);
    custom(f.send(wrong, f.roles.random.pubkey()), 6200); // CreateError::UnauthorizedCreator
    f.create(&args).unwrap();
}

#[test]
fn create_rejects_payer_only() {
    let mut f = Fixture::new();
    let args = f.args();
    let wrong = f.ix(&args, f.roles.payer.pubkey(), f.config, f.mint);
    custom(f.send(wrong, f.roles.payer.pubkey()), 6200); // CreateError::UnauthorizedCreator
    f.create(&args).unwrap();
}

#[test]
fn create_rejects_substituted_config() {
    let mut f = Fixture::new();
    let args = f.args();
    let fake = Pubkey::new_unique();
    let config_account = f.svm.get_account(&f.config).unwrap();
    f.svm.set_account(fake, config_account).unwrap();
    let wrong = f.ix(&args, f.roles.creator.pubkey(), fake, f.mint);
    custom(f.send(wrong, f.roles.creator.pubkey()), 2006); // ConstraintSeeds
    f.create(&args).unwrap();
}

#[test]
fn create_rejects_wrong_mint() {
    let mut f = Fixture::new();
    let args = f.args();
    let other = create_classic_token_accounts(
        &mut f.svm,
        &f.roles.payer,
        &f.roles.payer,
        &f.roles.payer,
        Some(&f.roles.payer.pubkey()),
        &f.roles.payer.pubkey(),
        0,
    );
    let wrong = f.ix(&args, f.roles.creator.pubkey(), f.config, other.mint);
    custom(f.send(wrong, f.roles.creator.pubkey()), 6201); // CreateError::WrongMint
    f.create(&args).unwrap();
}

#[test]
fn create_rejects_k_out_of_range() {
    let mut f = Fixture::new();
    for k in [0, 1, 9, u8::MAX] {
        let mut args = f.args();
        args.k = k;
        custom(f.create(&args), 6202); // CreateError::KOutOfRange
    }
    f.create(&f.args()).unwrap();
}

#[test]
fn create_past_deadline_rejected() {
    let mut f = Fixture::new();
    f.svm.warp_to_slot(50);
    let mut args = f.args();
    args.admission_deadline_slot = 50;
    custom(f.create(&args), 6203); // CreateError::DeadlineExpired
    args.admission_deadline_slot = 51;
    f.create(&args).unwrap();
}

#[test]
fn create_atomic_vault() {
    let mut f = Fixture::new();
    let mut args = f.args();
    args.k = 9;
    let (market, slot, vault) = Fixture::addresses(&args);
    custom(f.create(&args), 6202); // CreateError::KOutOfRange
    assert!(f.svm.get_account(&market).is_none());
    assert!(f.svm.get_account(&slot).is_none());
    assert!(f.svm.get_account(&vault).is_none());
    args.k = 2;
    f.create(&args).unwrap();
    assert!(f.svm.get_account(&market).is_some());
    assert!(f.svm.get_account(&slot).is_some());
    assert!(f.svm.get_account(&vault).is_some());
}

#[test]
fn create_duplicate_question_key_rejected() {
    let mut f = Fixture::new();
    let args = f.args();
    f.create(&args).unwrap();
    let mut other_birth = args.clone();
    other_birth.birth_ref = [0x77; 32];
    let (new_market, existing_slot, new_vault) = Fixture::addresses(&other_birth);
    assert_ne!(new_market, Fixture::addresses(&args).0);
    assert_eq!(existing_slot, Fixture::addresses(&args).1);
    custom(f.create(&other_birth), 0); // Custom(0): SystemError::AccountAlreadyInUse
    assert!(f.svm.get_account(&new_market).is_none());
    assert!(f.svm.get_account(&new_vault).is_none());
    assert_eq!(
        f.market(Fixture::addresses(&args).0).birth_ref,
        args.birth_ref
    );
}

#[test]
fn create_while_active_paused_rejected() {
    let mut f = Fixture::new();
    let args = f.args();
    let (market, slot, vault) = Fixture::addresses(&args);
    f.create(&args).unwrap();
    f.pause(market).unwrap();
    assert_eq!(f.market(market).status, state::status::PAUSED);

    let original_market = f.svm.get_account(&market).unwrap();
    let original_slot = f.svm.get_account(&slot).unwrap();
    let original_vault = f.svm.get_account(&vault).unwrap();
    let source_balance = token_amount(&f.svm, &f.source);
    let vault_balance = token_amount(&f.svm, &vault);

    let mut retry = args.clone();
    retry.birth_ref = [0x77; 32];
    retry.terms_hash = [0x88; 32];
    let (retry_market, retry_slot, retry_vault) = Fixture::addresses(&retry);
    assert_ne!(retry_market, market);
    assert_eq!(retry_slot, slot);
    custom(f.create(&retry), 0); // Custom(0): SystemError::AccountAlreadyInUse
    assert!(f.svm.get_account(&retry_market).is_none());
    assert!(f.svm.get_account(&retry_vault).is_none());
    assert_eq!(f.svm.get_account(&market).unwrap(), original_market);
    assert_eq!(f.svm.get_account(&slot).unwrap(), original_slot);
    assert_eq!(f.svm.get_account(&vault).unwrap(), original_vault);
    assert_eq!(token_amount(&f.svm, &f.source), source_balance);
    assert_eq!(token_amount(&f.svm, &vault), vault_balance);

    // The occupied slot is question-scoped, not fixture-wide.
    let mut other_question = retry;
    other_question.question_key = [0x99; 32];
    let (other_market, other_slot, _) = Fixture::addresses(&other_question);
    assert_ne!(other_slot, slot);
    f.create(&other_question).unwrap();
    assert_eq!(f.market(other_market).status, state::status::OPEN);
    assert_eq!(f.svm.get_account(&market).unwrap(), original_market);
    assert_eq!(f.svm.get_account(&slot).unwrap(), original_slot);
}

// inventory: positive
#[test]
fn create_other_key_same_fixture_ok() {
    let mut f = Fixture::new();
    let args = f.args();
    f.create(&args).unwrap();
    let mut other_key = args.clone();
    other_key.question_key = [0x22; 32];
    other_key.birth_ref = [0x77; 32];
    assert_ne!(
        Fixture::addresses(&args).1,
        Fixture::addresses(&other_key).1
    );
    f.create(&other_key).unwrap();
    assert!(f.svm.get_account(&Fixture::addresses(&args).0).is_some());
    assert!(f
        .svm
        .get_account(&Fixture::addresses(&other_key).0)
        .is_some());
}

// inventory: positive
#[test]
fn create_same_conditions_other_template_ok() {
    let mut f = Fixture::new();
    let args = f.args();
    f.create(&args).unwrap();
    let mut other_template = args.clone();
    other_template.template_id += 1;
    other_template.birth_ref = [0x77; 32];
    assert_ne!(
        Fixture::addresses(&args).1,
        Fixture::addresses(&other_template).1
    );
    f.create(&other_template).unwrap();
}

#[test]
fn create_same_template_other_version_rejected_while_active() {
    let mut f = Fixture::new();
    let args = f.args();
    f.create(&args).unwrap();
    let mut other_version = args.clone();
    other_version.template_version += 1;
    other_version.birth_ref = [0x77; 32];
    assert_ne!(
        Fixture::addresses(&args).0,
        Fixture::addresses(&other_version).0
    );
    assert_eq!(
        Fixture::addresses(&args).1,
        Fixture::addresses(&other_version).1
    );
    custom(f.create(&other_version), 0); // Custom(0): SystemError::AccountAlreadyInUse
    assert!(f
        .svm
        .get_account(&Fixture::addresses(&other_version).0)
        .is_none());
}

#[test]
fn create_reinit_rejected() {
    let mut f = Fixture::new();
    let args = f.args();
    f.create(&args).unwrap();
    let mut changed_terms = args.clone();
    changed_terms.terms_hash = [0x88; 32];
    custom(f.create(&changed_terms), 0); // Custom(0): SystemError::AccountAlreadyInUse
    assert_eq!(
        f.market(Fixture::addresses(&args).0).terms_hash,
        args.terms_hash
    );
}

#[test]
fn create_replay_same_market_id_no_second_market() {
    let mut f = Fixture::new();
    let args = f.args();
    let (market, slot, vault) = Fixture::addresses(&args);
    f.create(&args).unwrap();
    let original_market = f.svm.get_account(&market).unwrap();
    let original_slot = f.svm.get_account(&slot).unwrap();
    let original_vault = f.svm.get_account(&vault).unwrap();

    // A different wire transaction with the same identity must reach the
    // program's PDA initialization rather than LiteSVM's signature replay cache.
    let mut changed_wire = args.clone();
    changed_wire.terms_hash = [0x88; 32];
    changed_wire.k = 3;
    assert_eq!(Fixture::addresses(&changed_wire), (market, slot, vault));
    custom(f.create(&changed_wire), 0); // Custom(0): SystemError::AccountAlreadyInUse
    assert_eq!(f.svm.get_account(&market).unwrap(), original_market);
    assert_eq!(f.svm.get_account(&slot).unwrap(), original_slot);
    assert_eq!(f.svm.get_account(&vault).unwrap(), original_vault);

    // A genuinely distinct question still creates its own market in the same
    // fixture, showing that the duplicate refusal is local to this identity.
    let mut other_question = args.clone();
    other_question.question_key = [0x99; 32];
    f.create(&other_question).unwrap();
    assert_ne!(Fixture::addresses(&other_question).0, market);
    assert!(f
        .svm
        .get_account(&Fixture::addresses(&other_question).0)
        .is_some());
}

#[test]
fn market_terms_immutable() {
    let mut f = Fixture::new();
    let args = f.args();
    let (market, slot, _) = Fixture::addresses(&args);
    f.create(&args).unwrap();
    let before = f.market(market);

    // terms_hash is an opaque commitment supplied by the authorized creator,
    // but a later create cannot replace the commitment on an active market.
    let mut changed_terms = args.clone();
    changed_terms.terms_hash = [0x99; 32];
    custom(f.create(&changed_terms), 0); // Custom(0): SystemError::AccountAlreadyInUse

    // A new version has a different Market PDA but must still be blocked by
    // the same ActiveSlot while this question remains active.
    let mut changed_version = args.clone();
    changed_version.template_version = 2;
    changed_version.birth_ref = [0x77; 32];
    let (other_market, same_slot, _) = Fixture::addresses(&changed_version);
    assert_eq!(same_slot, slot);
    custom(f.create(&changed_version), 0); // Custom(0): SystemError::AccountAlreadyInUse
    assert!(f.svm.get_account(&other_market).is_none());

    let after = f.market(market);
    assert_eq!(after.market_id, before.market_id);
    assert_eq!(after.source_id, before.source_id);
    assert_eq!(after.fixture_id, before.fixture_id);
    assert_eq!(after.template_id, before.template_id);
    assert_eq!(after.template_version, before.template_version);
    assert_eq!(after.question_key, before.question_key);
    assert_eq!(after.birth_ref, before.birth_ref);
    assert_eq!(after.terms_hash, before.terms_hash);
    assert_eq!(
        after.admission_deadline_slot,
        before.admission_deadline_slot
    );
}

// inventory: positive
#[test]
fn create_prefunded_pda_ok() {
    let mut f = Fixture::new();
    let args = f.args();
    for address in [
        Fixture::addresses(&args).0,
        Fixture::addresses(&args).1,
        Fixture::addresses(&args).2,
    ] {
        f.svm
            .set_account(
                address,
                Account {
                    lamports: 1,
                    data: vec![],
                    owner: SYSTEM,
                    executable: false,
                    rent_epoch: 0,
                },
            )
            .unwrap();
    }
    f.create(&args).unwrap();
    let (market, slot, vault) = Fixture::addresses(&args);
    assert_eq!(f.svm.get_account(&market).unwrap().owner, ID);
    assert_eq!(f.svm.get_account(&slot).unwrap().owner, ID);
    assert_eq!(f.svm.get_account(&vault).unwrap().owner, TOKEN);
}

// inventory: positive
#[test]
fn vault_signer_seeds_match_create() {
    let mut f = Fixture::new();
    let args = f.args();
    let (market, _, vault) = Fixture::addresses(&args);
    f.create(&args).unwrap();
    let market_state = f.market(market);
    let (derived_market, bump) =
        Pubkey::find_program_address(&[state::seeds::MARKET, &market_state.market_id], &ID);
    let (derived_vault, vault_bump) =
        Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID);
    assert_eq!((market, market_state.bump), (derived_market, bump));
    assert_eq!(
        (vault, market_state.vault_bump),
        (derived_vault, vault_bump)
    );
    let vault_account = f.svm.get_account(&vault).unwrap();
    assert_eq!(vault_account.owner, TOKEN);
    assert_eq!(&vault_account.data[0..32], f.mint.as_ref());
    assert_eq!(&vault_account.data[32..64], market.as_ref());
    assert_eq!(&vault_account.data[72..76], &[0; 4]); // no delegate
    assert_eq!(&vault_account.data[129..133], &[0; 4]); // no close authority
}

// inventory: positive
#[test]
fn create_k2_k3_k8_initialization() {
    let mut f = Fixture::new();
    for (k, key) in [(2, 1), (3, 2), (8, 3)] {
        let mut args = f.args();
        args.k = k;
        args.question_key = [key; 32];
        f.create(&args).unwrap();
        let market = f.market(Fixture::addresses(&args).0);
        assert_eq!(market.k, k);
        assert!(market.outcomes.iter().all(|o| o.p == state::P0_Q64));
    }
}
