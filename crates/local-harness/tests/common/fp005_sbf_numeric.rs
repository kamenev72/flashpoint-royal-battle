//! Shared arithmetic SBF owner extracted unchanged from sbf_buy_parity.
//! Seeded states are arithmetic_mechanism only; never selected run admission.
use anchor_lang::{AccountDeserialize,AccountSerialize,InstructionData,ToAccountMetas};
use curve_math::QuoteInput;
use flashpoint_market::{accounts,instruction,state,ID};
use litesvm::{types::{TransactionMetadata,FailedTransactionMetadata},LiteSVM};
use local_harness::{build_legacy_transaction,send_legacy_transaction,program_fixture::load_market,
    token_fixture::{create_classic_token_accounts,TOKEN}};
use solana_account::Account;
use solana_instruction::Instruction;
use solana_keypair::Keypair;
use solana_pubkey::Pubkey;
use solana_signer::Signer;
pub(crate) fn put<T: AccountSerialize>(svm: &mut LiteSVM, key: Pubkey, value: &T) {
    let mut data = Vec::new();
    value.try_serialize(&mut data).unwrap();
    svm.set_account(
        key,
        Account {
            lamports: 10_000_000,
            data,
            owner: ID,
            executable: false,
            rent_epoch: 0,
        },
    )
    .unwrap();
}

pub(crate) fn read<T: AccountDeserialize>(svm: &LiteSVM, key: Pubkey) -> T {
    let account = svm.get_account(&key).unwrap();
    T::try_deserialize(&mut account.data.as_slice()).unwrap()
}

pub(crate) fn set_token_amount(svm: &mut LiteSVM, key: Pubkey, amount: u64) {
    let mut account = svm.get_account(&key).unwrap();
    assert_eq!(account.owner, TOKEN);
    assert_eq!(account.data.len(), 165);
    account.data[64..72].copy_from_slice(&amount.to_le_bytes());
    svm.set_account(key, account).unwrap();
}

pub(crate) struct ParityVm {
    pub(crate) svm: LiteSVM,
    pub(crate) payer: Keypair,
    pub(crate) buyer: Keypair,
    pub(crate) config: Pubkey,
    pub(crate) market: Pubkey,
    pub(crate) market_bump: u8,
    pub(crate) position: Pubkey,
    pub(crate) position_bump: u8,
    pub(crate) vault: Pubkey,
    pub(crate) vault_bump: u8,
    pub(crate) mint: Pubkey,
    pub(crate) source: Pubkey,
    pub(crate) market_id: [u8; 32],
    pub(crate) last_original_packet: Option<Vec<u8>>,
    pub(crate) market_elf_digest: [u8;32],
}

impl ParityVm {
    pub(crate) fn new() -> Self {
        let (mut svm, elf) = load_market();
        use sha2::Digest;
        let market_elf_digest=sha2::Sha256::digest(&elf).into();
        let payer = Keypair::new();
        let buyer = Keypair::new();
        svm.airdrop(&payer.pubkey(), 10_000_000_000).unwrap();
        let market_id = [7; 32];
        let (market, market_bump) =
            Pubkey::find_program_address(&[state::seeds::MARKET, &market_id], &ID);
        let (config, config_bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &ID);
        let (vault, vault_bump) =
            Pubkey::find_program_address(&[state::seeds::VAULT, market.as_ref()], &ID);
        let (position, position_bump) = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                market.as_ref(),
                buyer.pubkey().as_ref(),
            ],
            &ID,
        );
        let tokens = create_classic_token_accounts(
            &mut svm,
            &payer,
            &payer,
            &buyer,
            Some(&payer.pubkey()),
            &market,
            1_500_000,
        );
        let vault_data = svm.get_account(&tokens.destination).unwrap();
        svm.set_account(vault, vault_data).unwrap();
        let c = state::Config {
            version: state::ACCOUNT_VERSION,
            bump: config_bump,
            usdc_mint: tokens.mint,
            ..Default::default()
        };
        put(&mut svm, config, &c);
        Self {
            svm,
            payer,
            buyer,
            config,
            market,
            market_bump,
            position,
            position_bump,
            vault,
            vault_bump,
            mint: tokens.mint,
            source: tokens.source,
            market_id,
            last_original_packet:None,market_elf_digest,
        }
    }

    pub(crate) fn seed_input(&mut self, input: QuoteInput, gross: u64, with_position: bool) {
        let mut market = state::Market {
            version: state::ACCOUNT_VERSION,
            bump: self.market_bump,
            vault_bump: self.vault_bump,
            market_id: self.market_id,
            status: state::status::OPEN,
            epoch: 1,
            event_seq: 1,
            k: 2,
            alpha_q64: state::ALPHA_Q64,
            reserve_r: input.total_micro,
            total_gross: input.total_micro,
            ..Default::default()
        };
        market.outcomes[0].r = input.own_micro;
        market.outcomes[0].s = input.supply_q64;
        market.outcomes[0].p = input.price_q64;
        market.outcomes[1].p = state::P0_Q64;
        put(&mut self.svm, self.market, &market);

        if with_position {
            let position = state::Position {
                version: state::ACCOUNT_VERSION,
                bump: self.position_bump,
                market: self.market,
                authority: self.buyer.pubkey(),
                rent_refund_to: self.buyer.pubkey(),
                ..Default::default()
            };
            put(&mut self.svm, self.position, &position);
        }

        // Fixture state is synthetic: set_account supplies the historical pool
        // balance and just enough buyer balance for this one exact-gross Buy.
        set_token_amount(&mut self.svm, self.source, gross);
        set_token_amount(&mut self.svm, self.vault, input.total_micro);
    }

    pub(crate) fn buy(&mut self, gross: u64, intent: [u8; 16], corpus: &str, id: &str) -> TransactionMetadata {
        self.buy_result(gross,intent,corpus,id)
            .unwrap_or_else(|failure| panic!("{corpus}/{id}: market SBF Buy failed: {failure:?}"))
    }

    #[allow(clippy::result_large_err)]
    pub(crate) fn buy_result(&mut self, gross:u64, intent:[u8;16], corpus:&str,id:&str)
        ->Result<TransactionMetadata,FailedTransactionMetadata> {
        let ix = Instruction {
            program_id: ID,
            accounts: accounts::Buy {
                config: self.config,
                market: self.market,
                position: self.position,
                buyer: self.buyer.pubkey(),
                buyer_token: self.source,
                vault: self.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: None,
                event_authority: Pubkey::find_program_address(&[b"__event_authority"], &ID).0,
                program: ID,
            }
            .to_account_metas(None),
            data: instruction::Buy {
                outcome: 0,
                gross,
                min_shares: 0,
                expected_epoch: 1,
                client_intent_id: intent,
                referrer: None,
            }
            .data(),
        };
        let tx =
            build_legacy_transaction(&self.svm, &self.payer, &[&self.buyer], &[ix], 1_400_000, 0)
                .unwrap_or_else(|err| panic!("{corpus}/{id}: Buy packet construction: {err:?}"));
        self.last_original_packet=Some(tx.packet_bytes().to_vec());
        send_legacy_transaction(&mut self.svm, tx)
    }
}
