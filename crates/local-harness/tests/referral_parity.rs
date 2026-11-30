//! Real SPL balance replay of two pinned v13 history prefixes with referrals.
//! Purchase order, outcomes and gross amounts come from the frozen 103 tapes.
//! A separate pinned simulator variant establishes the per-buy referral rule.

use anchor_lang::{AccountDeserialize, InstructionData, ToAccountMetas};
use flashpoint_market::{
    accounts, instruction,
    instructions::{config::InitAuthorities, create::CreateMarketArgs},
    state::{self, Market, ReferralAccrual, ReferrerLedger},
    ID,
};
use litesvm::LiteSVM;
use local_harness::{
    build_legacy_transaction,
    program_fixture::{load_market, set_upgrade_authority},
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, TOKEN},
    RoleKeys,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use solana_instruction::Instruction;
use solana_keypair::Keypair;
use solana_pubkey::{pubkey, Pubkey};
use solana_signer::Signer;

const SYSTEM: Pubkey = pubkey!("11111111111111111111111111111111");
const INITIAL: u64 = 30_000_000_000;
const MIN_CLAIM: u64 = 10_000_000;
const HISTORIES: &str = include_str!("../../../research/v13/fixtures/ledger_alpha2_103.jsonl");
const HISTORIES_SHA: &str = "4a9ed25f9bb5e69efcfe77e88e195c30f34d8fa677d5bea5d487b2756c770b9b";
const VARIANTS: &str = include_str!("../../../research/v13/fixtures/ledger_variants.jsonl");
const VARIANTS_SHA: &str = "d703f8d1601f385688428adaf6212a924b3ba8d2cabf04551cf7636184d0f907";

#[derive(Clone, Copy)]
struct Keys {
    market: Pubkey,
    slot: Pubkey,
    vault: Pubkey,
    position: Pubkey,
    accrual: Pubkey,
}

struct Scenario {
    id: &'static str,
    fixture_id: u64,
    k: u8,
    winner: u8,
    ref_index: usize,
    purchases: Vec<(u8, u64)>,
    gross: u64,
    referral: u64,
}

impl Scenario {
    #[allow(clippy::too_many_arguments)] // Frozen fixture identity and money totals are separate inputs.
    fn pinned(
        id: &'static str,
        fixture_id: u64,
        k: u8,
        winner: u8,
        ref_index: usize,
        prefix: usize,
        gross: u64,
        referral: u64,
    ) -> Self {
        let row: Value = HISTORIES
            .lines()
            .map(|line| serde_json::from_str(line).expect("pinned v13 JSON"))
            .find(|row: &Value| row["case_id"].as_str() == Some(id))
            .expect("named v13 history");
        assert_eq!(row["alpha"].as_str(), Some("2"));
        assert_eq!(row["outcomes"].as_u64(), Some(u64::from(k)));
        let tape = row["purchases"].as_array().expect("v13 purchase tape");
        assert!(tape.len() >= prefix);
        let purchases: Vec<(u8, u64)> = tape[..prefix]
            .iter()
            .map(|buy| {
                (
                    u8::try_from(buy["outcome"].as_u64().expect("v13 outcome")).unwrap(),
                    buy["gross_micro"].as_u64().expect("v13 gross"),
                )
            })
            .collect();
        assert_eq!(purchases.iter().map(|(_, g)| g).sum::<u64>(), gross);
        assert_eq!(
            purchases.iter().map(|(_, g)| g / 200).sum::<u64>(),
            referral
        );
        assert!(referral >= MIN_CLAIM);
        assert!(purchases.iter().any(|(outcome, _)| *outcome == winner));
        Self {
            id,
            fixture_id,
            k,
            winner,
            ref_index,
            purchases,
            gross,
            referral,
        }
    }
}

fn event_authority() -> Pubkey {
    Pubkey::find_program_address(&[b"__event_authority"], &ID).0
}

fn ledger_address(referrer: Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[state::seeds::REFERRER_LEDGER, referrer.as_ref()], &ID).0
}

fn account<T: AccountDeserialize>(svm: &LiteSVM, key: Pubkey) -> T {
    let raw = svm.get_account(&key).expect("program account exists");
    T::try_deserialize(&mut raw.data.as_slice()).expect("program account deserializes")
}

fn fee(gross: u64) -> u64 {
    gross / 50 + u64::from(gross % 50 != 0)
}

struct Fixture {
    svm: LiteSVM,
    roles: RoleKeys,
    buyer: Keypair,
    referrers: [Keypair; 2],
    mint: Pubkey,
    source: Pubkey,
    recipient: Pubkey,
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
        let referrers = [Keypair::new(), Keypair::new()];
        for key in [
            roles.admin.pubkey(),
            roles.creator.pubkey(),
            roles.resolver.pubkey(),
            roles.pauser.pubkey(),
            roles.payer.pubkey(),
            buyer.pubkey(),
            referrers[0].pubkey(),
            referrers[1].pubkey(),
        ] {
            svm.airdrop(&key, 10_000_000_000)
                .expect("fund synthetic local signer");
        }
        let config = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID).0;
        let referral_vault = Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &ID).0;
        let tokens = create_classic_token_accounts(
            &mut svm,
            &roles.payer,
            &roles.payer,
            &buyer,
            Some(&roles.payer.pubkey()),
            &roles.payer.pubkey(),
            INITIAL,
        );
        let program_data = set_upgrade_authority(&mut svm, &ID, &roles.admin.pubkey());
        let mut fixture = Self {
            svm,
            roles,
            buyer,
            referrers,
            mint: tokens.mint,
            source: tokens.source,
            recipient: tokens.destination,
            config,
            referral_vault,
            program_data,
            nonce: 0,
        };
        fixture.init_config();
        fixture.open_ledger(0);
        fixture.open_ledger(1);
        fixture
    }

    fn send(&mut self, signer: &Keypair, ix: Instruction) {
        self.nonce += 1;
        let checked = build_legacy_transaction(
            &self.svm,
            &self.roles.payer,
            &[signer],
            &[ix],
            1_400_000,
            self.nonce,
        )
        .expect("signed local packet fits");
        send_legacy_transaction(&mut self.svm, checked).expect("v13 parity transaction succeeds");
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
                treasury_destination: self.recipient,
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
        self.send(&admin, ix);
    }

    fn open_ledger(&mut self, index: usize) {
        let referrer = self.referrers[index].pubkey();
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferrerLedger {
                payer: self.roles.payer.pubkey(),
                referrer,
                referrer_ledger: ledger_address(referrer),
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferrerLedger {}.data(),
        };
        let payer = self.roles.payer.insecure_clone();
        self.send(&payer, ix);
        let ledger = self.ledger(index);
        assert_eq!(ledger.referrer, referrer);
        assert_eq!(ledger.balance, 0);
        assert_eq!(ledger.claimed_total, 0);
    }

    fn keys(&self, scenario: &Scenario) -> (CreateMarketArgs, Keys) {
        let marker = u8::try_from(scenario.fixture_id).unwrap();
        let args = CreateMarketArgs {
            source_id: 1,
            fixture_id: scenario.fixture_id,
            template_id: 2,
            template_version: 1,
            question_key: [marker; 32],
            birth_ref: [marker.wrapping_add(20); 32],
            terms_hash: [marker.wrapping_add(40); 32],
            k: scenario.k,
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
        let referrer = self.referrers[scenario.ref_index].pubkey();
        let accrual = Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                market.as_ref(),
                referrer.as_ref(),
            ],
            &ID,
        )
        .0;
        (
            args,
            Keys {
                market,
                slot,
                vault,
                position,
                accrual,
            },
        )
    }

    fn market(&self, keys: Keys) -> Market {
        account(&self.svm, keys.market)
    }

    fn ledger(&self, index: usize) -> ReferrerLedger {
        account(&self.svm, ledger_address(self.referrers[index].pubkey()))
    }

    fn accrual(&self, keys: Keys) -> ReferralAccrual {
        account(&self.svm, keys.accrual)
    }

    fn replay_to_sweep(&mut self, scenario: &Scenario) -> Keys {
        let (args, keys) = self.keys(scenario);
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
        self.send(&creator, create);
        let open_position = Instruction {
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
        self.send(&payer, open_position);
        let referrer = self.referrers[scenario.ref_index].pubkey();
        let open_accrual = Instruction {
            program_id: ID,
            accounts: accounts::OpenReferralAccrual {
                payer: self.roles.payer.pubkey(),
                market: keys.market,
                referrer,
                referral_accrual: keys.accrual,
                system_program: SYSTEM,
            }
            .to_account_metas(None),
            data: instruction::OpenReferralAccrual {}.data(),
        };
        self.send(&payer, open_accrual);

        let source_before = token_amount(&self.svm, &self.source);
        let mut gross_sum = 0_u64;
        let mut fee_sum = 0_u64;
        let mut referral_sum = 0_u64;
        for (step, &(outcome, gross)) in scenario.purchases.iter().enumerate() {
            assert!(outcome < scenario.k, "{} / {step}", scenario.id);
            let buy = Instruction {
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
                    referral_accrual: Some(keys.accrual),
                    event_authority: event_authority(),
                    program: ID,
                }
                .to_account_metas(None),
                data: instruction::Buy {
                    outcome,
                    gross,
                    min_shares: 1,
                    expected_epoch: 0,
                    client_intent_id: [u8::try_from(step + 1).unwrap(); 16],
                    referrer: Some(referrer),
                }
                .data(),
            };
            let buyer = self.buyer.insecure_clone();
            self.send(&buyer, buy);
            gross_sum += gross;
            fee_sum += fee(gross);
            referral_sum += gross / 200;
            let market = self.market(keys);
            assert_eq!(market.total_gross, gross_sum, "{} / {step}", scenario.id);
            assert_eq!(market.fee_locked, fee_sum);
            assert_eq!(market.reserve_r, gross_sum - fee_sum);
            assert_eq!(market.cashback_accrued, referral_sum);
            assert_eq!(market.referral_accrued, referral_sum);
            assert_eq!(self.accrual(keys).amount, referral_sum);
            assert_eq!(token_amount(&self.svm, &keys.vault), gross_sum);
            assert_eq!(
                token_amount(&self.svm, &self.source),
                source_before - gross_sum
            );
        }
        assert_eq!(gross_sum, scenario.gross);
        assert_eq!(referral_sum, scenario.referral);

        let pause = Instruction {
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
        self.send(&pauser, pause);
        let resolve = Instruction {
            program_id: ID,
            accounts: accounts::Resolve {
                config: self.config,
                market: keys.market,
                active_slot: keys.slot,
                rent_refund_to: self.roles.payer.pubkey(),
                resolver: self.roles.resolver.pubkey(),
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Resolve {
                expected_lifecycle_seq: 1,
                outcome: scenario.winner,
                resolution_ref: [u8::try_from(scenario.fixture_id).unwrap(); 32],
            }
            .data(),
        };
        let resolver = self.roles.resolver.insecure_clone();
        self.send(&resolver, resolve);
        assert_eq!(self.market(keys).status, state::status::RESOLVED);
        assert_eq!(self.market(keys).r_final, gross_sum - fee_sum);
        assert_eq!(token_amount(&self.svm, &keys.vault), gross_sum);

        let vault_before = token_amount(&self.svm, &self.referral_vault);
        let sweep = Instruction {
            program_id: ID,
            accounts: accounts::SweepReferral {
                config: self.config,
                market: keys.market,
                referral_accrual: keys.accrual,
                referrer,
                referrer_ledger: ledger_address(referrer),
                vault: keys.vault,
                referral_vault: self.referral_vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::SweepReferral {}.data(),
        };
        self.send(&payer, sweep);
        assert!(self.accrual(keys).swept);
        assert_eq!(self.market(keys).referral_swept, scenario.referral);
        assert_eq!(self.ledger(scenario.ref_index).balance, scenario.referral);
        assert_eq!(
            token_amount(&self.svm, &keys.vault),
            gross_sum - scenario.referral
        );
        assert_eq!(
            token_amount(&self.svm, &self.referral_vault),
            vault_before + scenario.referral
        );
        keys
    }

    fn claim_all(&mut self, index: usize, amount: u64) {
        assert!(amount >= MIN_CLAIM);
        let referrer = self.referrers[index].pubkey();
        let vault_before = token_amount(&self.svm, &self.referral_vault);
        let recipient_before = token_amount(&self.svm, &self.recipient);
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::ClaimReferral {
                config: self.config,
                referrer_ledger: ledger_address(referrer),
                referrer,
                referral_vault: self.referral_vault,
                recipient: self.recipient,
                usdc_mint: self.mint,
                token_program: TOKEN,
                event_authority: event_authority(),
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::ClaimReferral { amount }.data(),
        };
        let signer = self.referrers[index].insecure_clone();
        self.send(&signer, ix);
        let ledger = self.ledger(index);
        assert_eq!(ledger.balance, 0);
        assert_eq!(ledger.claimed_total, amount);
        assert_eq!(
            token_amount(&self.svm, &self.referral_vault),
            vault_before - amount
        );
        assert_eq!(
            token_amount(&self.svm, &self.recipient),
            recipient_before + amount
        );
    }

    fn assert_conservation(&self, swept: u64) {
        let ledgers = [self.ledger(0), self.ledger(1)];
        let unpaid = ledgers.iter().map(|ledger| ledger.balance).sum::<u64>();
        let claimed = ledgers
            .iter()
            .map(|ledger| ledger.claimed_total)
            .sum::<u64>();
        assert_eq!(unpaid + claimed, swept);
        assert!(token_amount(&self.svm, &self.referral_vault) >= unpaid);
    }
}

// inventory: positive
#[test]
fn ledger_parity_v13_simulator_referral() {
    assert_eq!(
        format!("{:x}", Sha256::digest(HISTORIES.as_bytes())),
        HISTORIES_SHA
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(VARIANTS.as_bytes())),
        VARIANTS_SHA
    );
    let variant: Value = VARIANTS
        .lines()
        .map(|line| serde_json::from_str(line).expect("pinned v13 variant JSON"))
        .find(|row: &Value| row["case_id"].as_str() == Some("referral_losing_buyer"))
        .expect("v13 referral simulator case");
    assert_eq!(variant["state"].as_str(), Some("RESOLVED"));
    assert_eq!(
        variant["purchases"][0]["gross_micro"].as_u64(),
        Some(10_000_000)
    );
    assert_eq!(
        variant["distribution"]["referral"]["author"].as_u64(),
        Some(50_000)
    );
    assert_eq!(
        variant["distribution"]["cashback"]["alice"].as_u64(),
        Some(50_000)
    );

    // Referrer labels extend these exact prefixes because the 103 tapes have
    // no referral field. Gross/outcome order is unchanged and bytes are pinned.
    let first = Scenario::pinned("ordinary-0-0", 81, 2, 0, 0, 6, 2_498_146_589, 12_490_730);
    let second = Scenario::pinned("ordinary-0-1", 82, 3, 2, 1, 8, 9_107_504_601, 45_537_519);
    let mut fixture = Fixture::new();
    assert_eq!(token_amount(&fixture.svm, &fixture.source), INITIAL);
    assert_eq!(token_amount(&fixture.svm, &fixture.referral_vault), 0);
    assert_eq!(token_amount(&fixture.svm, &fixture.recipient), 0);

    let first_keys = fixture.replay_to_sweep(&first);
    fixture.assert_conservation(first.referral);
    assert_eq!(fixture.ledger(1).balance, 0, "other referrer is isolated");
    let second_keys = fixture.replay_to_sweep(&second);
    let total_referral = first.referral + second.referral;
    fixture.assert_conservation(total_referral);
    assert_eq!(fixture.ledger(0).balance, first.referral);
    assert_eq!(fixture.ledger(1).balance, second.referral);
    assert_eq!(
        token_amount(&fixture.svm, &fixture.source),
        INITIAL - first.gross - second.gross
    );
    assert_eq!(
        token_amount(&fixture.svm, &fixture.referral_vault),
        total_referral
    );

    fixture.claim_all(0, first.referral);
    fixture.assert_conservation(total_referral);
    assert_eq!(fixture.ledger(1).balance, second.referral);
    fixture.claim_all(1, second.referral);
    fixture.assert_conservation(total_referral);
    assert_eq!(token_amount(&fixture.svm, &fixture.referral_vault), 0);
    assert_eq!(
        token_amount(&fixture.svm, &fixture.recipient),
        total_referral
    );
    assert_eq!(
        token_amount(&fixture.svm, &first_keys.vault),
        first.gross - first.referral
    );
    assert_eq!(
        token_amount(&fixture.svm, &second_keys.vault),
        second.gross - second.referral
    );
}
