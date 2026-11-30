//! CP6 account-substitution matrix for both money-out instructions.
//! Every failed attempt is sent through the loaded SBF program in LiteSVM.

use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, Market},
    ID,
};
use litesvm::{types::FailedTransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction,
    program_fixture::{load_market, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, TOKEN},
    RoleKeys,
};
use solana_account::Account;
use solana_instruction::Instruction;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;
use solana_transaction_error::TransactionError;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const TOKEN_2022: Pubkey = pubkey!("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");
const GROSS: u64 = 400_001;

struct Fixture {
    svm: LiteSVM,
    roles: RoleKeys,
    buyer: Keypair,
    config: Pubkey,
    referral_vault: Pubkey,
    program_data: Pubkey,
    mint: Pubkey,
    buyer_token: Pubkey,
    treasury: Pubkey,
    market: Pubkey,
    active_slot: Pubkey,
    vault: Pubkey,
    position: Pubkey,
    nonce: u64,
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn create_args(fixture_id: u64) -> CreateMarketArgs {
    CreateMarketArgs {
        source_id: 1,
        fixture_id,
        template_id: 2,
        template_version: 1,
        question_key: [3; 32],
        birth_ref: [4; 32],
        terms_hash: [5; 32],
        k: 2,
        admission_deadline_slot: 0,
    }
}

fn market_addresses(args: &CreateMarketArgs) -> (Pubkey, Pubkey, Pubkey) {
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
    (market, active_slot, vault)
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
            svm.airdrop(&key, 10_000_000_000)
                .expect("fund local signer");
        }
        let tokens = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &buyer,
            Some(&roles.payer.pubkey()),
            &roles.admin.pubkey(),
            1_500_000,
        );
        let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
        let config = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID).0;
        let referral_vault = Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID).0;
        let (market, active_slot, vault) = market_addresses(&create_args(77));
        let position = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                buyer.pubkey().as_ref(),
            ],
            &ID,
        )
        .0;
        let mut fixture = Self {
            svm,
            roles,
            buyer,
            config,
            referral_vault,
            program_data,
            mint: tokens.mint,
            buyer_token: tokens.source,
            treasury: tokens.destination,
            market,
            active_slot,
            vault,
            position,
            nonce: 0,
        };
        fixture.start();
        fixture
    }

    #[allow(clippy::result_large_err)]
    fn send(
        &mut self,
        signer: &Keypair,
        instructions: &[Instruction],
    ) -> Result<litesvm::types::TransactionMetadata, FailedTransactionMetadata> {
        self.nonce += 1;
        let checked = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[signer],
            instructions,
            1_400_000,
            self.nonce,
        )
        .expect("signed local transaction fits packet limit");
        send_legacy_transaction(&mut self.svm, checked)
    }

    fn start(&mut self) {
        let init = Instruction {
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
        self.send(&admin, &[init]).expect("init config");
        self.create_market(create_args(77));
        let open = Instruction {
            program_id: ID,
            accounts: accounts::OpenPosition {
                payer: self.roles.payer.pubkey(),
                market: self.market,
                authority: self.buyer.pubkey(),
                position: self.position,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenPosition {}.data(),
        };
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, &[open]).expect("open position");
        let buy = Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: self.market,
                position: self.position,
                buyer: self.buyer.pubkey(),
                buyer_token: self.buyer_token,
                vault: self.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: None,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome: 0,
                gross: GROSS,
                min_shares: 1,
                expected_epoch: 0,
                client_intent_id: [8; 16],
                referrer: None,
            }
            .data(),
        };
        let buyer = self.buyer.insecure_clone();
        self.send(&buyer, &[buy]).expect("buy winning shares");
        let pause = Instruction {
            program_id: ID,
            accounts: accounts::Pause {
                config: self.config,
                market: self.market,
                pauser: self.roles.pauser.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Pause {}.data(),
        };
        let pauser = self.roles.pauser.insecure_clone();
        self.send(&pauser, &[pause]).expect("pause market");
        let resolve = Instruction {
            program_id: ID,
            accounts: accounts::Resolve {
                config: self.config,
                market: self.market,
                active_slot: self.active_slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resolve {
                expected_lifecycle_seq: 1,
                outcome: 0,
                resolution_ref: [9; 32],
            }
            .data(),
        };
        let resolver = self.roles.resolver.insecure_clone();
        self.send(&resolver, &[resolve]).expect("resolve market");
        assert_eq!(self.read_market().status, state::status::RESOLVED);
    }

    fn create_market(&mut self, args: CreateMarketArgs) {
        let (market, active_slot, vault) = market_addresses(&args);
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
        self.send(&creator, &[ix]).expect("create market");
    }

    fn settle_ix(&self) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::SettlePosition {
                config: self.config,
                market: self.market,
                position: self.position,
                authority: self.buyer.pubkey(),
                vault: self.vault,
                destination: self.buyer_token,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SettlePosition {}.data(),
        }
    }

    fn treasury_ix(&self) -> Instruction {
        Instruction {
            program_id: ID,
            accounts: accounts::WithdrawTreasury {
                config: self.config,
                market: self.market,
                admin: self.roles.admin.pubkey(),
                vault: self.vault,
                destination: self.treasury,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::WithdrawTreasury { amount: 1 }.data(),
        }
    }

    fn read_market(&self) -> Market {
        let account = self.svm.get_account(&self.market).expect("market account");
        Market::try_deserialize(&mut account.data.as_slice()).expect("deserialize Market")
    }

    fn edit_market(&mut self, change: impl FnOnce(&mut Market)) {
        let mut account = self.svm.get_account(&self.market).expect("market account");
        let mut market = Market::try_deserialize(&mut account.data.as_slice()).unwrap();
        change(&mut market);
        account.data.clear();
        market.try_serialize(&mut account.data).unwrap();
        self.svm.set_account(self.market, account).unwrap();
    }
}

// Account bytes are compared instead of balances alone: a failed instruction
// must not advance paid counters, mark a Position settled, or emit an event.
fn snapshot(s: &Fixture, other_market: Pubkey) -> Vec<(Pubkey, Account)> {
    [
        s.config,
        s.market,
        s.position,
        s.vault,
        s.buyer_token,
        s.treasury,
        s.mint,
        other_market,
    ]
    .iter()
    .map(|address| {
        (
            *address,
            s.svm.get_account(address).expect("snapshot account"),
        )
    })
    .collect()
}

fn assert_unchanged(s: &Fixture, before: &[(Pubkey, Account)]) {
    for (address, old) in before {
        let now = s.svm.get_account(address).expect("account remains");
        assert_eq!(now.owner, old.owner, "{address} owner");
        assert_eq!(now.lamports, old.lamports, "{address} lamports");
        assert_eq!(now.data, old.data, "{address} data");
    }
}

fn substitute(ix: &mut Instruction, original: Pubkey, replacement: Pubkey) {
    let matches = ix
        .accounts
        .iter_mut()
        .filter(|meta| meta.pubkey == original)
        .collect::<Vec<_>>();
    assert_eq!(matches.len(), 1, "unique account to substitute");
    matches.into_iter().next().unwrap().pubkey = replacement;
}

#[test]
fn money_out_account_substitution_matrix() {
    let assert_custom = |failure: FailedTransactionMetadata, expected: u32, case: &str| {
        assert_eq!(
            failure.err,
            TransactionError::InstructionError(2, InstructionError::Custom(expected)),
            "{case}: exact error after two ComputeBudget instructions: {failure:?}"
        );
    };
    for treasury in [false, true] {
        let mut s = Fixture::new();
        // This is a real second Market PDA, not a random uninitialized address.
        let foreign = market_addresses(&create_args(78)).0;
        s.create_market(create_args(78));
        let other = create_classic_token_accounts(
            &mut s.svm,
            &s.roles.payer,
            &s.roles.payer,
            &s.buyer,
            Some(&s.roles.payer.pubkey()),
            &s.roles.admin.pubkey(),
            0,
        );
        let base_ix = if treasury {
            s.treasury_ix()
        } else {
            s.settle_ix()
        };
        let signer = if treasury {
            s.roles.admin.insecure_clone()
        } else {
            s.buyer.insecure_clone()
        };
        let kind = if treasury { "treasury" } else { "settle" };

        for (label, original, replacement, code) in [
            ("fake token program", TOKEN, Pubkey::new_unique(), 3008),
            ("Token-2022 program", TOKEN, TOKEN_2022, 3008),
            ("wrong mint", s.mint, other.mint, 2012),
            ("wrong vault", s.vault, other.destination, 2006),
            ("foreign Market", s.market, foreign, 2006),
        ] {
            let mut ix = base_ix.clone();
            substitute(&mut ix, original, replacement);
            let before = snapshot(&s, foreign);
            let failure = s.send(&signer, &[ix]).expect_err("substitution rejected");
            assert_custom(failure, code, &format!("{kind}: {label}"));
            assert_unchanged(&s, &before);
        }

        // A Token-2022-owned mint is rejected even when passed at the configured
        // address; changing the program ID alone would not exercise owner checks.
        let classic_mint = s.svm.get_account(&s.mint).unwrap();
        let mut token_2022_mint = classic_mint.clone();
        token_2022_mint.owner = TOKEN_2022;
        s.svm.set_account(s.mint, token_2022_mint).unwrap();
        let before = snapshot(&s, foreign);
        let failure = s
            .send(&signer, std::slice::from_ref(&base_ix))
            .expect_err("Token-2022 mint owner rejected");
        assert_custom(failure, 3007, &format!("{kind}: Token-2022 mint owner"));
        assert_unchanged(&s, &before);
        s.svm.set_account(s.mint, classic_mint).unwrap();

        for (label, edit) in [
            ("noncanonical Market bump", 0_u8),
            ("noncanonical vault bump", 1_u8),
        ] {
            let original = s.svm.get_account(&s.market).unwrap();
            s.edit_market(|market| {
                if edit == 0 {
                    market.bump ^= 1;
                } else {
                    market.vault_bump ^= 1;
                }
            });
            let before = snapshot(&s, foreign);
            let failure = s
                .send(&signer, std::slice::from_ref(&base_ix))
                .expect_err("noncanonical bump rejected");
            assert_custom(failure, 2006, &format!("{kind}: {label}"));
            assert_unchanged(&s, &before);
            s.svm.set_account(s.market, original).unwrap();
        }

        // Same signer, market, vault and mint now pass. This proves each attack
        // was rejected by the changed account rather than an invalid fixture.
        let before_vault = token_amount(&s.svm, &s.vault);
        if treasury {
            let before = token_amount(&s.svm, &s.treasury);
            s.send(&signer, &[base_ix])
                .expect("valid treasury withdrawal");
            assert_eq!(token_amount(&s.svm, &s.treasury), before + 1);
            assert_eq!(token_amount(&s.svm, &s.vault), before_vault - 1);
            assert_eq!(s.read_market().treasury_withdrawn, 1);
        } else {
            let before = token_amount(&s.svm, &s.buyer_token);
            let payout = s.read_market().r_final;
            assert!(payout > 0);
            s.send(&signer, &[base_ix])
                .expect("valid resolved settlement");
            assert_eq!(token_amount(&s.svm, &s.buyer_token), before + payout);
            assert_eq!(token_amount(&s.svm, &s.vault), before_vault - payout);
            assert_eq!(s.read_market().paid_winnings, payout);
        }
    }
}
