//! Public localhost protocol; ephemeral signers stay in RAM, wire bytes stay in pipes.
use anchor_lang::{AccountDeserialize, AccountSerialize, InstructionData, ToAccountMetas};
use base64::{engine::general_purpose::STANDARD, Engine};
use bincode::Options;
use flashpoint_keeper::rpc::{Commitment, LoopbackRpc, RpcAccount, RpcLimits};
use local_harness::{
    localhost::{LedgerHistoryProfile, ValidatorProcess},
    token_fixture::*,
};
use market_client::{accounts, instruction, state, CreateMarketArgs, InitAuthorities, ID};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use solana_instruction::{AccountMeta, Instruction};
use solana_keypair::Keypair;
use solana_pubkey::Pubkey;
use solana_signer::Signer;
use solana_transaction::versioned::VersionedTransaction;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, BufRead, Read, Write},
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

const GROSS: u64 = 400_001;
fn pda(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &ID).0
}
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn emit(value: Value) {
    println!("{value}");
    io::stdout().flush().unwrap();
}
fn ix<A: ToAccountMetas, D: InstructionData>(accounts: A, data: D) -> Instruction {
    Instruction {
        program_id: ID,
        accounts: accounts.to_account_metas(None),
        data: data.data(),
    }
}
fn wait(rpc: &LoopbackRpc, sig: [u8; 64]) -> u64 {
    let start = Instant::now();
    let mut logged = 0;
    loop {
        if let Ok(rows) = rpc.signature_statuses(&[sig]) {
            if start.elapsed().as_secs() / 5 > logged {
                logged = start.elapsed().as_secs() / 5;
                eprintln!(
                    "fixture wait context={} status={:?}",
                    rows.context_slot,
                    rows.statuses.first().map(|row| row.as_ref().map(|s| (
                        s.slot,
                        s.commitment,
                        s.error.is_some()
                    )))
                );
            }
            if let Some(Some(row)) = rows.statuses.first() {
                if row.commitment == Some(Commitment::Finalized) {
                    assert!(row.error.is_none(), "finalized fixture transaction failed");
                    return row.slot;
                }
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(180),
            "fixture finality timeout"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}
fn send(
    rpc: &LoopbackRpc,
    payer: &Keypair,
    others: &[&dyn Signer],
    instructions: &[Instruction],
) -> [u8; 64] {
    eprintln!(
        "fixture setup instructions={} program={}",
        instructions.len(),
        instructions.last().unwrap().program_id
    );
    let latest = rpc.latest_blockhash(0).unwrap();
    let checked = market_client::transaction::build_legacy_transaction(
        latest.blockhash.into(),
        payer,
        others,
        instructions,
        1_400_000,
        0,
    )
    .unwrap();
    let sig = checked.signature().as_ref().try_into().unwrap();
    assert_eq!(
        rpc.send_transaction(checked.packet_bytes(), latest.context_slot)
            .unwrap(),
        sig
    );
    wait(rpc, sig);
    sig
}
fn transfer(from: Pubkey, to: Pubkey, amount: u64) -> Instruction {
    let mut data = 2u32.to_le_bytes().to_vec();
    data.extend_from_slice(&amount.to_le_bytes());
    Instruction {
        program_id: Pubkey::default(),
        accounts: vec![AccountMeta::new(from, true), AccountMeta::new(to, false)],
        data,
    }
}
#[derive(Clone)]
struct Case {
    market: Pubkey,
    vault: Pubkey,
    position: Pubkey,
    accrual: Pubkey,
    referral: bool,
    repeat: bool,
    k: u8,
    intent: [u8; 16],
}
struct Fixture {
    node: ValidatorProcess,
    rpc: LoopbackRpc,
    admin: Keypair,
    rent: Keypair,
    buyer: Keypair,
    referrer: Pubkey,
    mint: Pubkey,
    buyer_token: Pubkey,
    treasury: Pubkey,
    config: Pubkey,
    genesis: String,
    markets: BTreeMap<(u8, bool), Pubkey>,
    current: Option<Case>,
    counter: u8,
}
impl Fixture {
    fn new() -> Self {
        let admin = Keypair::new();
        let node = ValidatorProcess::start(
            &admin.pubkey().to_string(),
            &admin.pubkey().to_string(),
            |url| {
                LoopbackRpc::new(url, Default::default()).is_ok_and(|rpc| {
                    let genesis = rpc.genesis_hash();
                    let slot = rpc.slot(1);
                    eprintln!(
                        "fixture readiness genesis_ok={} finalized={:?}",
                        genesis.is_ok(),
                        slot
                    );
                    genesis.is_ok() && slot.is_ok()
                })
            },
        );
        let rpc = LoopbackRpc::new(&node.url, Default::default()).unwrap();
        let genesis = bs58::encode(rpc.genesis_hash().unwrap()).into_string();
        let rent = Keypair::new();
        let buyer = Keypair::new();
        let referrer = Pubkey::new_unique();
        let mint = Keypair::new();
        let token = Keypair::new();
        let treasury = Keypair::new();
        let mint_rent = rpc.minimum_balance_for_rent_exemption(82).unwrap();
        let token_rent = rpc.minimum_balance_for_rent_exemption(165).unwrap();
        // One checked atomic packet avoids a partial funded/bootstrap setup.
        send(
            &rpc,
            &admin,
            &[&mint, &token, &treasury],
            &[
                transfer(admin.pubkey(), rent.pubkey(), 100_000_000),
                transfer(admin.pubkey(), buyer.pubkey(), 10_000_000),
                transfer(admin.pubkey(), referrer, 10_000_000),
                create_account_with_rent_ix(&admin.pubkey(), &mint.pubkey(), 82, mint_rent),
                init_mint2_ix(&mint.pubkey(), &admin.pubkey(), None),
                create_account_with_rent_ix(&admin.pubkey(), &token.pubkey(), 165, token_rent),
                init_account3_ix(&token.pubkey(), &mint.pubkey(), &buyer.pubkey()),
                create_account_with_rent_ix(&admin.pubkey(), &treasury.pubkey(), 165, token_rent),
                init_account3_ix(&treasury.pubkey(), &mint.pubkey(), &admin.pubkey()),
                mint_to_ix(
                    &mint.pubkey(),
                    &token.pubkey(),
                    &admin.pubkey(),
                    100_000_000,
                ),
            ],
        );
        let config = pda(&[state::seeds::CONFIG]);
        let a = admin.pubkey();
        let loader: Pubkey = "BPFLoaderUpgradeab1e11111111111111111111111"
            .parse()
            .unwrap();
        send(
            &rpc,
            &admin,
            &[],
            &[ix(
                accounts::InitConfig {
                    config,
                    referral_vault: pda(&[state::seeds::REFERRAL_VAULT]),
                    payer: a,
                    upgrade_authority: a,
                    program_data: Pubkey::find_program_address(&[ID.as_ref()], &loader).0,
                    usdc_mint: mint.pubkey(),
                    treasury_destination: treasury.pubkey(),
                    token_program: TOKEN,
                    system_program: Pubkey::default(),
                    event_authority: pda(&[b"__event_authority"]),
                    program: ID,
                },
                instruction::InitConfig {
                    authorities: InitAuthorities {
                        admin: a,
                        creator_authority: a,
                        resolver_authority: a,
                        pauser_authority: a,
                    },
                },
            )],
        );
        Self {
            node,
            rpc,
            admin,
            rent,
            buyer,
            referrer,
            mint: mint.pubkey(),
            buyer_token: token.pubkey(),
            treasury: treasury.pubkey(),
            config,
            genesis,
            markets: BTreeMap::new(),
            current: None,
            counter: 0,
        }
    }
    fn ready(&self) -> Value {
        let elf = PathBuf::from(std::env::var("SBF_OUT_DIR").unwrap()).join("flashpoint_market.so");
        let compiler=Command::new(match std::env::consts::OS {
            "macos" => "~/.local/share/solana/install/active_release/bin/platform-tools-sdk/sbf/dependencies/platform-tools/rust/bin/rustc",
            "linux" => "/opt/flashpoint/platform-tools/v1.52/rust/bin/rustc",
            _ => panic!("unsupported fixture compiler platform"),
        }).arg("--version").output().unwrap();
        assert!(compiler.status.success());
        json!({"kind":"ready","schema":"flashpoint.fp003.fixture/v1","rpc":self.node.url,"genesis":self.genesis,"elf_sha256":sha(&std::fs::read(elf).unwrap()),"program":ID.to_string(),"sbf_compiler":String::from_utf8(compiler.stdout).unwrap().trim()})
    }
    fn account(&self, key: Pubkey) -> RpcAccount {
        self.rpc
            .multiple_accounts(&[key.to_bytes()], 0)
            .unwrap()
            .accounts
            .remove(0)
            .unwrap()
    }
    fn market(&self, key: Pubkey) -> state::Market {
        state::Market::try_deserialize(&mut self.account(key).data.as_slice()).unwrap()
    }
    fn case(&mut self, k: u8, repeat: bool, referral: bool) -> Value {
        assert!([2, 3, 8].contains(&k));
        self.counter = self.counter.checked_add(1).unwrap();
        let market = if repeat {
            *self
                .markets
                .get(&(k, referral))
                .expect("first case precedes repeat")
        } else {
            assert!(!self.markets.contains_key(&(k, referral)));
            let args = CreateMarketArgs {
                source_id: 7,
                fixture_id: u64::from(self.counter),
                template_id: 3,
                template_version: 1,
                question_key: [self.counter; 32],
                birth_ref: [self.counter + 32; 32],
                terms_hash: [self.counter + 64; 32],
                k,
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
            let market = pda(&[state::seeds::MARKET, &id]);
            let vault = pda(&[state::seeds::VAULT, market.as_ref()]);
            let slot = pda(&[
                state::seeds::ACTIVE_SLOT,
                &[args.source_id],
                &args.fixture_id.to_le_bytes(),
                &args.template_id.to_le_bytes(),
                &args.question_key,
            ]);
            let a = self.admin.pubkey();
            send(
                &self.rpc,
                &self.admin,
                &[],
                &[ix(
                    accounts::CreateMarket {
                        config: self.config,
                        creator: a,
                        payer: a,
                        usdc_mint: self.mint,
                        market,
                        active_slot: slot,
                        vault,
                        token_program: TOKEN,
                        system_program: Pubkey::default(),
                        event_authority: pda(&[b"__event_authority"]),
                        program: ID,
                    },
                    instruction::CreateMarket { args },
                )],
            );
            self.markets.insert((k, referral), market);
            market
        };
        self.current = Some(Case {
            market,
            vault: pda(&[state::seeds::VAULT, market.as_ref()]),
            position: pda(&[
                state::seeds::POSITION,
                market.as_ref(),
                self.buyer.pubkey().as_ref(),
            ]),
            accrual: pda(&[
                state::seeds::REFERRAL_ACCRUAL,
                market.as_ref(),
                self.referrer.as_ref(),
            ]),
            referral,
            repeat,
            k,
            intent: [self.counter; 16],
        });
        self.snapshot()
    }
    fn snapshot(&self) -> Value {
        let c = self.current.as_ref().unwrap();
        let keys = [
            c.market,
            c.position,
            self.buyer_token,
            c.vault,
            self.config,
            self.mint,
            c.accrual,
        ];
        let snap = self
            .rpc
            .multiple_accounts(&keys.map(|k| k.to_bytes()), 0)
            .unwrap();
        let latest = self.rpc.latest_blockhash(snap.context_slot).unwrap();
        let wire = |i: usize| {
            snap.accounts[i].as_ref().map(|a|json!({"address":keys[i].to_string(),"owner":bs58::encode(a.owner).into_string(),"data":STANDARD.encode(&a.data),"executable":a.executable}))
        };
        let market =
            state::Market::try_deserialize(&mut snap.accounts[0].as_ref().unwrap().data.as_slice())
                .unwrap();
        json!({"id":format!("{}-{}-{}",c.k,u8::from(c.repeat),u8::from(c.referral)),"k":c.k,"repeat":c.repeat,"referral":c.referral,"rpc":self.node.url,"genesis":self.genesis,"program":ID.to_string(),"blockhash":bs58::encode(latest.blockhash).into_string(),"lastValidBlockHeight":latest.last_valid_block_height.to_string(),"minContextSlot":snap.context_slot,"feePayer":self.admin.pubkey().to_string(),"rentPayer":self.rent.pubkey().to_string(),"buyer":self.buyer.pubkey().to_string(),"market":c.market.to_string(),"position":c.position.to_string(),"vault":c.vault.to_string(),"config":self.config.to_string(),"mint":self.mint.to_string(),"buyerToken":self.buyer_token.to_string(),"referrer":c.referral.then(||self.referrer.to_string()),"referralAccrual":c.referral.then(||c.accrual.to_string()),"expectedEpoch":market.epoch,"clientIntentId":c.intent.iter().map(|v|format!("{v:02x}")).collect::<String>(),"gross":GROSS.to_string(),"preState":{"market":wire(0),"position":wire(1),"buyerToken":wire(2),"vault":wire(3),"config":wire(4),"mint":wire(5),"referralAccrual":if c.referral{wire(6)}else{None}}})
    }
    fn buy(&self, c: &Case, minimum: u128, intent: [u8; 16]) -> Instruction {
        ix(
            accounts::Buy {
                config: self.config,
                market: c.market,
                position: c.position,
                buyer: self.buyer.pubkey(),
                buyer_token: self.buyer_token,
                vault: c.vault,
                usdc_mint: self.mint,
                token_program: TOKEN,
                referral_accrual: c.referral.then_some(c.accrual),
                event_authority: pda(&[b"__event_authority"]),
                program: ID,
            },
            instruction::Buy {
                outcome: 0,
                gross: GROSS,
                min_shares: minimum,
                expected_epoch: self.market(c.market).epoch,
                client_intent_id: intent,
                referrer: c.referral.then_some(self.referrer),
            },
        )
    }
    fn execute(&self, request: &Value) -> Value {
        let c = self.current.as_ref().unwrap();
        let quote = &request["quote"];
        let n = |key: &str| quote[key].as_str().unwrap().parse::<u128>().unwrap();
        let minimum = n("minShares");
        assert_eq!(minimum, (n("shares") * 9800 + 9999) / 10000);
        let raw = STANDARD
            .decode(request["wireBase64"].as_str().unwrap())
            .unwrap();
        assert!(raw.len() <= 1232);
        let mut tx: VersionedTransaction = bincode::deserialize(&raw).unwrap();
        assert_eq!(bincode::serialize(&tx).unwrap(), raw);
        let keys = tx.message.static_account_keys();
        assert_eq!(keys[0], self.admin.pubkey());
        if let solana_message::VersionedMessage::V0(message) = &tx.message {
            assert!(message.address_table_lookups.is_empty());
        }
        assert_eq!(
            tx.signatures.len(),
            usize::from(tx.message.header().num_required_signatures)
        );
        assert!(tx.signatures.iter().all(|s| s.as_ref() == [0; 64]));
        let mut expected = Vec::new();
        if !c.repeat {
            expected.push(ix(
                accounts::OpenPosition {
                    payer: self.rent.pubkey(),
                    market: c.market,
                    authority: self.buyer.pubkey(),
                    position: c.position,
                    system_program: Pubkey::default(),
                },
                instruction::OpenPosition {},
            ));
        }
        if c.referral
            && self
                .rpc
                .multiple_accounts(&[c.accrual.to_bytes()], 0)
                .unwrap()
                .accounts[0]
                .is_none()
        {
            expected.push(ix(
                accounts::OpenReferralAccrual {
                    payer: self.rent.pubkey(),
                    market: c.market,
                    referrer: self.referrer,
                    referral_accrual: c.accrual,
                    system_program: Pubkey::default(),
                },
                instruction::OpenReferralAccrual {},
            ));
        }
        expected.push(self.buy(c, minimum, c.intent));
        assert_eq!(tx.message.instructions().len(), expected.len());
        for (got, want) in tx.message.instructions().iter().zip(expected) {
            assert_eq!(keys[usize::from(got.program_id_index)], want.program_id);
            assert_eq!(got.data, want.data);
            assert_eq!(
                got.accounts
                    .iter()
                    .map(|i| keys[usize::from(*i)])
                    .collect::<Vec<_>>(),
                want.accounts.iter().map(|a| a.pubkey).collect::<Vec<_>>()
            );
        }
        let before = self.market(c.market);
        let before_buyer = token_amount(&self.account(self.buyer_token));
        let before_vault = token_amount(&self.account(c.vault));
        let message = tx.message.serialize();
        for (i, key) in keys.iter().take(tx.signatures.len()).enumerate() {
            let signer = [&self.admin, &self.rent, &self.buyer]
                .into_iter()
                .find(|s| s.pubkey() == *key)
                .expect("only RAM fixture signers");
            tx.signatures[i] = signer.sign_message(&message);
        }
        tx.verify_and_hash_message().unwrap();
        let packet = bincode::serialize(&tx).unwrap();
        let signature: [u8; 64] = tx.signatures[0].as_ref().try_into().unwrap();
        assert_eq!(self.rpc.send_transaction(&packet, 0).unwrap(), signature);
        let slot = wait(&self.rpc, signature);
        let after = self.market(c.market);
        assert_eq!(n("gross"), u128::from(GROSS));
        assert_eq!(n("fee") + n("net"), n("gross"));
        assert_eq!(
            after.reserve_r,
            before.reserve_r + u64::try_from(n("net")).unwrap()
        );
        assert_eq!(
            after.fee_locked,
            before.fee_locked + u64::try_from(n("fee")).unwrap()
        );
        assert_eq!(after.outcomes[0].r, u64::try_from(n("postR")).unwrap());
        assert_eq!(after.outcomes[0].s, n("postS"));
        assert_eq!(after.outcomes[0].p, n("postP"));
        assert_eq!(after.outcomes[0].s, before.outcomes[0].s + n("shares"));
        assert_eq!(after.total_gross, before.total_gross + GROSS);
        assert_eq!(after.buy_count, before.buy_count + 1);
        assert_eq!(after.event_seq, before.event_seq + 1);
        assert_eq!(
            after.cashback_accrued,
            before.cashback_accrued + u64::try_from(n("cashback")).unwrap()
        );
        assert_eq!(
            after.referral_accrued,
            before.referral_accrued + u64::try_from(n("referralAmount")).unwrap()
        );
        assert_eq!(
            token_amount(&self.account(self.buyer_token)),
            before_buyer - GROSS
        );
        assert_eq!(token_amount(&self.account(c.vault)), before_vault + GROSS);
        let position =
            state::Position::try_deserialize(&mut self.account(c.position).data.as_slice())
                .unwrap();
        assert_eq!(position.market, c.market);
        assert_eq!(position.authority, self.buyer.pubkey());
        assert_eq!(position.rent_refund_to, self.buyer.pubkey());
        assert_eq!(position.shares[0], after.outcomes[0].s);
        assert_eq!(position.gross_paid, after.total_gross);
        assert_eq!(position.cashback_accrued, after.cashback_accrued);
        if c.referral {
            let accrual = state::ReferralAccrual::try_deserialize(
                &mut self.account(c.accrual).data.as_slice(),
            )
            .unwrap();
            assert_eq!(accrual.market, c.market);
            assert_eq!(accrual.referrer, self.referrer);
            assert_eq!(accrual.rent_refund_to, self.rent.pubkey());
            assert_eq!(accrual.amount, after.referral_accrued);
        }
        json!({"id":format!("{}-{}-{}",c.k,u8::from(c.repeat),u8::from(c.referral)),"actual_poststate":true,"signature_sha256":sha(&signature),"signature_length":64,"message_sha256":sha(&message),"finalized_slot":slot,"shares":n("shares").to_string(),"min_shares":minimum.to_string(),"gross":GROSS.to_string(),"fee":n("fee").to_string(),"net":n("net").to_string(),"cashback":n("cashback").to_string(),"referral_amount":n("referralAmount").to_string()})
    }
    fn negative(&mut self, name: &str) -> Value {
        let (k, referral, expected) = match name {
            "stale" => (2, false, 6402u64),
            "paused" => (2, true, 6400),
            "deadline" => (3, false, 6401),
            "missingfunds" => (3, true, 1),
            _ => panic!("unknown negative case"),
        };
        self.case(k, true, referral);
        let c = self.current.as_ref().unwrap().clone();
        if name == "paused" {
            send(
                &self.rpc,
                &self.admin,
                &[],
                &[ix(
                    accounts::Pause {
                        config: self.config,
                        market: c.market,
                        pauser: self.admin.pubkey(),
                        event_authority: pda(&[b"__event_authority"]),
                        program: ID,
                    },
                    instruction::Pause {},
                )],
            );
        }
        if name == "deadline" {
            let deadline = self.rpc.slot(0).unwrap() + 64;
            send(
                &self.rpc,
                &self.admin,
                &[],
                &[ix(
                    accounts::ExtendAdmission {
                        config: self.config,
                        market: c.market,
                        pauser: self.admin.pubkey(),
                        event_authority: pda(&[b"__event_authority"]),
                        program: ID,
                    },
                    instruction::ExtendAdmission {
                        new_deadline_slot: deadline,
                    },
                )],
            );
            let start = Instant::now();
            while self.rpc.slot(deadline + 1).is_err() {
                assert!(
                    start.elapsed() < Duration::from_secs(180),
                    "negative deadline finality timeout"
                );
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        if name == "missingfunds" {
            let balance = token_amount(&self.account(self.buyer_token));
            assert!(balance > 0);
            send(
                &self.rpc,
                &self.admin,
                &[&self.buyer],
                &[transfer_checked_ix(
                    &self.buyer_token,
                    &self.mint,
                    &self.treasury,
                    &self.buyer.pubkey(),
                    balance,
                    DECIMALS,
                )],
            );
        }
        let mut buy = self.buy(&c, 0, c.intent);
        let mut snapshot = self.snapshot();
        if name == "stale" {
            let epoch = self.market(c.market).epoch + 1;
            buy.data = instruction::Buy {
                outcome: 0,
                gross: GROSS,
                min_shares: 0,
                expected_epoch: epoch,
                client_intent_id: c.intent,
                referrer: c.referral.then_some(self.referrer),
            }
            .data();
            snapshot["expectedEpoch"] = json!(epoch);
        }
        let latest = self
            .rpc
            .latest_blockhash(snapshot["minContextSlot"].as_u64().unwrap())
            .unwrap();
        let packet = market_client::transaction::build_legacy_transaction(
            latest.blockhash.into(),
            &self.admin,
            &[&self.buyer],
            &[buy],
            1_400_000,
            0,
        )
        .unwrap();
        let result = self
            .rpc
            .simulate_transaction(packet.packet_bytes(), latest.context_slot)
            .unwrap();
        let error = result.error.expect("actual SBF negative must fail");
        let code = error.value()["InstructionError"][1]["Custom"]
            .as_u64()
            .expect("exact actual program error");
        assert_eq!(code, expected);
        json!({"snapshot":snapshot,"rejected":true,"error_code":code})
    }
    fn intervene(&self) -> Value {
        let c = self.current.as_ref().unwrap();
        assert!(c.repeat);
        send(
            &self.rpc,
            &self.admin,
            &[&self.buyer],
            &[self.buy(c, 0, [254; 16])],
        );
        json!({"intervened":true})
    }
}
fn token_amount(account: &RpcAccount) -> u64 {
    assert_eq!(account.owner, TOKEN.to_bytes());
    assert_eq!(account.data.len(), 165);
    u64::from_le_bytes(account.data[64..72].try_into().unwrap())
}
fn terms_vector() -> Value {
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let manifest = json!({"schema":"flashpoint.synthetic-terms/v1","source_id":7,"fixture_id":"1000","template_id":3,"template_version":1,"question_key":hex(&[9;32]),"birth_ref":hex(&[10;32]),"k":8,"outcomes":(0..8).map(|i|json!({"index":i,"label":format!("Outcome {}",i+1)})).collect::<Vec<_>>(),"rules":"Local synthetic fixture: outcome selected only by the test harness; no sporting interpretation.","period":"Local test episode","question":"Which local test outcome will be selected?"});
    let canonical = serde_json::to_string(&manifest).unwrap();
    let terms = market_client::terms_hash(canonical.as_bytes());
    let id = market_client::market_id(7, 1000, 3, 1, &[9; 32], &[10; 32]);
    let (address, bump) = Pubkey::find_program_address(&[b"market", &id], &ID);
    let market = state::Market {
        version: 1,
        bump,
        market_id: id,
        k: 8,
        alpha_q64: 1u128 << 64,
        source_id: 7,
        fixture_id: 1000,
        template_id: 3,
        template_version: 1,
        question_key: [9; 32],
        birth_ref: [10; 32],
        terms_hash: terms,
        ..state::Market::default()
    };
    let mut encoded = Vec::new();
    market.try_serialize(&mut encoded).unwrap();
    json!({"canonical_json":canonical,"terms_hash":hex(&terms),"market_id":hex(&id),"program":ID.to_string(),"address":address.to_string(),"account_hex":hex(&encoded)})
}
fn main() {
    if std::env::args().skip(1).collect::<Vec<_>>() == ["--money-server"] {
        money_server();
        return;
    }
    if std::env::args().skip(1).collect::<Vec<_>>() == ["--terms-vectors"] {
        emit(terms_vector());
        return;
    }
    assert_eq!(std::env::args().skip(1).collect::<Vec<_>>(), ["--server"]);
    let mut fixture = Fixture::new();
    emit(fixture.ready());
    let stdin = io::stdin();
    let mut input = stdin.lock();
    loop {
        let mut line = String::new();
        (&mut input).take(1_048_577).read_line(&mut line).unwrap();
        if line.is_empty() {
            break;
        }
        assert!(
            line.len() <= 1_048_576 && line.ends_with('\n'),
            "bounded public command"
        );
        let request: Value = serde_json::from_str(&line).unwrap();
        let out = match request["op"].as_str().unwrap() {
            "case" => fixture.case(
                u8::try_from(request["k"].as_u64().unwrap()).unwrap(),
                request["repeat"].as_bool().unwrap(),
                request["referral"].as_bool().unwrap(),
            ),
            "execute" => fixture.execute(&request),
            "negative" => fixture.negative(request["id"].as_str().unwrap()),
            "intervene" => fixture.intervene(),
            "close" => {
                let dir = fixture.node.dir.clone();
                drop(fixture);
                emit(json!({"cleanup":!dir.exists()}));
                return;
            }
            _ => panic!("unknown public fixture command"),
        };
        emit(out);
    }
}

// This closed mode shares the legacy process/bootstrap/wire owners. It exposes
// public snapshots and restricted signing, never a quote or transaction sender.
const MONEY_SCHEMA: &str = "flashpoint.fp003.money/v1";
const MONEY_GROSS: u64 = 100_000_000;
const MONEY_CLAIM: u64 = 10_000_000;
type MoneyResult<T> = Result<T, &'static str>;
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
fn decimal(value: &Value) -> MoneyResult<u64> {
    let text = value.as_str().ok_or("decimal_string_required")?;
    if text.is_empty()
        || text.len() > 20
        || !text.bytes().all(|b| b.is_ascii_digit())
        || (text.len() > 1 && text.starts_with('0'))
    {
        return Err("noncanonical_decimal");
    }
    text.parse().map_err(|_| "decimal_overflow")
}
fn field<'a>(value: &'a Value, name: &str) -> MoneyResult<&'a str> {
    value
        .get(name)
        .and_then(Value::as_str)
        .ok_or("string_field_required")
}
fn closed(value: &Value, names: &[&str]) -> MoneyResult<()> {
    let object = value.as_object().ok_or("object_required")?;
    if object.len() != names.len() || names.iter().any(|name| !object.contains_key(*name)) {
        return Err("closed_fields");
    }
    if field(value, "schema")? != MONEY_SCHEMA {
        return Err("schema");
    }
    Ok(())
}
// Requests have no arrays/nested objects. Decode every key before detecting
// duplicates, including Unicode aliases; serde_json never gets a lossy map.
fn money_request(text: &str) -> MoneyResult<Value> {
    if text.len() > 4096 {
        return Err("request_limit");
    }
    struct Parser<'a> {
        bytes: &'a [u8],
        at: usize,
    }
    impl Parser<'_> {
        fn ws(&mut self) {
            while self.bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
                self.at += 1;
            }
        }
        fn string(&mut self) -> MoneyResult<String> {
            self.ws();
            let start = self.at;
            if self.bytes.get(self.at) != Some(&b'"') {
                return Err("string_required");
            }
            self.at += 1;
            loop {
                let byte = *self.bytes.get(self.at).ok_or("truncated_string")?;
                self.at += 1;
                if byte == b'\\' {
                    self.at += 1;
                } else if byte == b'"' {
                    break;
                }
                if self.at > self.bytes.len() {
                    return Err("truncated_string");
                }
            }
            serde_json::from_slice(&self.bytes[start..self.at]).map_err(|_| "invalid_string")
        }
    }
    let mut p = Parser {
        bytes: text.as_bytes(),
        at: 0,
    };
    p.ws();
    if p.bytes.get(p.at) != Some(&b'{') {
        return Err("object_required");
    }
    p.at += 1;
    let mut map = serde_json::Map::new();
    p.ws();
    if p.bytes.get(p.at) == Some(&b'}') {
        p.at += 1;
    } else {
        loop {
            let name = p.string()?;
            if map.contains_key(&name) {
                return Err("duplicate_field");
            }
            if map.len() >= 8 {
                return Err("field_limit");
            }
            p.ws();
            if p.bytes.get(p.at) != Some(&b':') {
                return Err("colon_required");
            }
            p.at += 1;
            p.ws();
            let value = Value::String(p.string()?);
            map.insert(name, value);
            p.ws();
            match p.bytes.get(p.at) {
                Some(b',') => {
                    p.at += 1;
                }
                Some(b'}') => {
                    p.at += 1;
                    break;
                }
                _ => return Err("object_end_required"),
            }
        }
    }
    p.ws();
    if p.at != p.bytes.len() {
        return Err("trailing_input");
    }
    Ok(Value::Object(map))
}
fn money_wire(text: &str) -> MoneyResult<(Vec<u8>, VersionedTransaction)> {
    if text.len() > 1644 || text.is_empty() {
        return Err("wire_limit");
    }
    let bytes = STANDARD.decode(text).map_err(|_| "base64")?;
    if bytes.len() > 1232 || STANDARD.encode(&bytes) != text {
        return Err("canonical_base64");
    }
    struct Cursor<'a> {
        bytes: &'a [u8],
        at: usize,
    }
    impl Cursor<'_> {
        fn take(&mut self, n: usize) -> MoneyResult<&[u8]> {
            let end = self
                .at
                .checked_add(n)
                .filter(|end| *end <= self.bytes.len())
                .ok_or("wire_bounds")?;
            let bytes = &self.bytes[self.at..end];
            self.at = end;
            Ok(bytes)
        }
        fn vector(&mut self, minimum: usize) -> MoneyResult<usize> {
            let mut len = 0;
            for index in 0..3 {
                let byte = self.take(1)?[0];
                if (index == 2 && byte > 3) || (index > 0 && byte == 0) {
                    return Err("shortvec");
                }
                len |= usize::from(byte & 127) << (index * 7);
                if byte & 128 == 0 {
                    if len > (self.bytes.len() - self.at) / minimum {
                        return Err("shortvec_bounds");
                    }
                    return Ok(len);
                }
            }
            Err("shortvec")
        }
    }
    let mut c = Cursor {
        bytes: &bytes,
        at: 0,
    };
    if c.vector(64)? != 1 {
        return Err("sole_signature");
    }
    c.take(64)?;
    let first = c.take(1)?[0];
    let v0 = first & 128 != 0;
    if v0 {
        if first != 128 {
            return Err("message_version");
        }
        c.take(3)?;
    } else {
        c.take(2)?;
    }
    let keys = c.vector(32)?;
    c.take(keys * 32)?;
    c.take(32)?;
    let instructions = c.vector(3)?;
    for _ in 0..instructions {
        c.take(1)?;
        let keys = c.vector(1)?;
        c.take(keys)?;
        let data = c.vector(1)?;
        c.take(data)?;
    }
    if v0 && c.vector(34)? != 0 {
        return Err("address_lookup_forbidden");
    }
    if c.at != bytes.len() {
        return Err("wire_trailing");
    }
    let tx: VersionedTransaction = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(1232)
        .reject_trailing_bytes()
        .deserialize(&bytes)
        .map_err(|_| "native_decode")?;
    tx.sanitize().map_err(|_| "native_sanitize")?;
    if bincode::serialize(&tx).map_err(|_| "native_serialize")? != bytes {
        return Err("canonical_wire");
    }
    if tx.signatures.len() != 1 || tx.signatures[0].as_ref() != [0; 64] {
        return Err("unsigned_input_required");
    }
    Ok((bytes, tx))
}
fn semantic_message(
    tx: &VersionedTransaction,
    payer: Pubkey,
    instructions: &[Instruction],
    blockhash: [u8; 32],
) -> MoneyResult<()> {
    let message = &tx.message;
    let header = message.header();
    let keys = message.static_account_keys();
    if header.num_required_signatures != 1
        || header.num_readonly_signed_accounts != 0
        || keys.first() != Some(&payer)
        || message.recent_blockhash().as_ref() != blockhash
    {
        return Err("payer_or_lifetime");
    }
    let mut roles = BTreeMap::new();
    roles.insert(payer, (true, true));
    for instruction in instructions {
        roles
            .entry(instruction.program_id)
            .or_insert((false, false));
        for account in &instruction.accounts {
            let role = roles.entry(account.pubkey).or_insert((false, false));
            role.0 |= account.is_signer;
            role.1 |= account.is_writable;
        }
    }
    if keys.len() != roles.len()
        || keys.iter().copied().collect::<BTreeSet<_>>().len() != keys.len()
    {
        return Err("exact_unique_keyset");
    }
    for (index, key) in keys.iter().enumerate() {
        let signer = index < usize::from(header.num_required_signatures);
        let writable = if signer {
            index
                < usize::from(header.num_required_signatures - header.num_readonly_signed_accounts)
        } else {
            index < keys.len() - usize::from(header.num_readonly_unsigned_accounts)
        };
        if roles.get(key) != Some(&(signer, writable)) {
            return Err("requested_account_role");
        }
    }
    if message.instructions().len() != instructions.len() {
        return Err("exact_instruction_count");
    }
    for (got, want) in message.instructions().iter().zip(instructions) {
        if keys.get(usize::from(got.program_id_index)) != Some(&want.program_id)
            || got.data != want.data
            || got
                .accounts
                .iter()
                .map(|index| keys.get(usize::from(*index)).copied())
                .collect::<Vec<_>>()
                != want
                    .accounts
                    .iter()
                    .map(|account| Some(account.pubkey))
                    .collect::<Vec<_>>()
        {
            return Err("exact_native_instruction");
        }
    }
    Ok(())
}
fn minimum_2pct(shares: u128) -> u128 {
    (shares / 10_000) * 9_800 + ((shares % 10_000) * 9_800).div_ceil(10_000)
}
#[derive(Clone)]
struct MoneyScenario {
    name: &'static str,
    terms: market_client::templates::FullTermsV1,
    market: Pubkey,
    outcomes: [u8; 3],
    winner: Option<u8>,
}
impl MoneyScenario {
    fn vault(&self) -> Pubkey {
        pda(&[state::seeds::VAULT, self.market.as_ref()])
    }
    fn position(&self, wallet: Pubkey) -> Pubkey {
        pda(&[
            state::seeds::POSITION,
            self.market.as_ref(),
            wallet.as_ref(),
        ])
    }
    fn accrual(&self, wallet: Pubkey) -> Pubkey {
        pda(&[
            state::seeds::REFERRAL_ACCRUAL,
            self.market.as_ref(),
            wallet.as_ref(),
        ])
    }
    fn json(&self) -> Value {
        let t = &self.terms;
        json!({"scenario_id":self.name,"market":self.market.to_string(),"vault":self.vault().to_string(),
            "activeSlot":t.active_slot_pda().unwrap().0.to_string(),"k":t.k,"outcomes":self.outcomes,
            "terminal":self.winner.map(|outcome|json!({"kind":"resolved","outcome":outcome})).unwrap_or_else(||json!({"kind":"void","reason":2})),
            "nativeTerms":{"market_id":hex(&t.market_id().unwrap()),"question_key":hex(&t.question_key().unwrap()),"terms_hash":hex(&t.terms_hash().unwrap()),
                "original_terms":{"schema_version":t.schema_version,"rule_version":t.rule_version,"local_finality_policy_version":t.local_finality_policy_version,
                    "source_id":t.source_id,"fixture_id":t.fixture_id.to_string(),"template_id":t.template_id,"template_version":t.template_version,
                    "question":{"version":t.question.version,"side":t.question.side,"period":t.question.period,"predicate":t.question.predicate,"cutoff":t.question.cutoff},
                    "k":t.k,"outcome_order":t.outcome_order,"birth_ref":hex(&t.birth_ref),"opening_seq":t.opening_seq.to_string(),"opening_clock_ms":t.opening_clock.to_string(),
                    "original_action_id":t.original_action_id.to_string(),"observed_birth_score":t.observed_birth_score,"canonical_hex":hex(&t.canonical_bytes().unwrap())}}})
    }
}
struct MoneyWallet {
    signer: Keypair,
    token: Keypair,
}
struct MoneyIntent {
    snapshot: Value,
    keys: Vec<Pubkey>,
    accounts: Vec<Option<RpcAccount>>,
    instructions: Vec<Instruction>,
    repeat_buy_limit: Option<u32>,
    blockhash: [u8; 32],
    last_height: u64,
    expires: Instant,
    accepted: Option<(Vec<u8>, Value, [u8; 64])>,
}
// Only the captured ordinary second Buy may use the existing measured budget.
// Caller wire fields never select eligibility, a profile, a limit or a price.
fn captured_repeat_buy_limit(
    operation: &str,
    phase: u64,
    keys: &[Pubkey],
    accounts: &[Option<RpcAccount>],
    instructions: &[Instruction],
) -> Option<u32> {
    let [buy] = instructions else {
        return None;
    };
    let discriminator = <instruction::Buy as anchor_lang::Discriminator>::DISCRIMINATOR;
    if operation != "buy"
        || phase != 1
        || buy.program_id != ID
        || buy.accounts.len() != 11
        || !buy.data.starts_with(discriminator)
    {
        return None;
    }
    let args = <instruction::Buy as anchor_lang::AnchorDeserialize>::try_from_slice(
        &buy.data[discriminator.len()..],
    )
    .ok()?;
    let market = decode::<state::Market>(accounts.first()?, ID).ok()?;
    let position = decode::<state::Position>(accounts.get(1)?, ID).ok()?;
    if market.version != state::ACCOUNT_VERSION
        || market.status != state::status::OPEN
        || position.version != state::ACCOUNT_VERSION
        || position.buy_count != 1
        || position.settled
        || position.market != *keys.first()?
        || position.authority != buy.accounts[3].pubkey
        || buy.accounts[1].pubkey != *keys.first()?
        || buy.accounts[2].pubkey != *keys.get(1)?
        || args.expected_epoch != market.epoch
    {
        return None;
    }
    let shape = if let Some(referrer) = args.referrer {
        let accrual = decode::<state::ReferralAccrual>(accounts.get(6)?, ID).ok()?;
        if accrual.version != state::ACCOUNT_VERSION
            || accrual.market != position.market
            || accrual.referrer != referrer
            || accrual.swept
            || *keys.get(6)?
                != pda(&[
                    state::seeds::REFERRAL_ACCRUAL,
                    position.market.as_ref(),
                    referrer.as_ref(),
                ])
            || buy.accounts[8].pubkey != *keys.get(6)?
        {
            return None;
        }
        "repeat_buy_referrer"
    } else {
        if buy.accounts[8].pubkey != ID {
            return None;
        }
        "repeat_buy_no_referrer"
    };
    market_client::cu::requested_limit(shape)
}
impl MoneyIntent {
    fn semantic_message(&self, tx: &VersionedTransaction, payer: Pubkey) -> MoneyResult<()> {
        let raw = semantic_message(tx, payer, &self.instructions, self.blockhash);
        if raw.is_ok() {
            return raw;
        }
        let Some(limit) = self.repeat_buy_limit else {
            return raw;
        };
        // The native transaction owner supplies the two exact prefix programs,
        // data and empty account lists. Semantic comparison still allows legacy
        // and v0 static-key permutations within the same requested role.
        let reference = market_client::transaction::expected_message(
            self.blockhash.into(),
            &payer,
            &self.instructions,
            limit,
            0,
        );
        let mut expanded = Vec::with_capacity(self.instructions.len() + 2);
        for prefix in reference.instructions.iter().take(2) {
            if !prefix.accounts.is_empty() {
                return Err("budget_reference_accounts");
            }
            expanded.push(Instruction {
                program_id: reference.account_keys[usize::from(prefix.program_id_index)],
                accounts: vec![],
                data: prefix.data.clone(),
            });
        }
        expanded.extend_from_slice(&self.instructions);
        semantic_message(tx, payer, &expanded, self.blockhash)
    }
}
// This host-only failure packet has its own immutable original and tombstone.
// It never enters the ordinary intent cache or its signing counters.
struct RollbackProbe {
    keys: Vec<Pubkey>,
    accounts: Vec<Option<RpcAccount>>,
    pins: Value,
    min_slot: u64,
    last_height: u64,
    expires: Instant,
    response: Option<Value>,
    signs: u8,
    consumed: bool,
}
impl RollbackProbe {
    fn cached(
        &mut self,
        now: Instant,
        height: u64,
        accounts: &[Option<RpcAccount>],
        pins: &Value,
    ) -> MoneyResult<Value> {
        let reason = if self.consumed || self.signs != 1 || self.response.is_none() {
            Some("probe_consumed")
        } else if now >= self.expires || height > self.last_height {
            Some("probe_expired")
        } else if accounts != self.accounts || pins != &self.pins {
            Some("probe_drift")
        } else {
            None
        };
        if let Some(reason) = reason {
            self.consumed = true;
            return Err(reason);
        }
        let mut response = self.response.as_ref().unwrap().clone();
        response["cached"] = json!(true);
        Ok(response)
    }
}
struct MoneyFixture {
    fixture: Fixture,
    mint: Keypair,
    treasury: Keypair,
    wallets: Vec<MoneyWallet>,
    recipient: Keypair,
    wrong_mint: Keypair,
    wrong_token: Keypair,
    scenarios: Vec<MoneyScenario>,
    initialized: bool,
    intents: BTreeMap<(usize, usize, &'static str, u64), MoneyIntent>,
    rollback_probe: Option<RollbackProbe>,
    ram_signs: u64,
    fault_signs: u64,
    admin_submissions: u64,
    signature_lookups: u64,
    faults: BTreeSet<String>,
}
impl MoneyFixture {
    fn history_profile() -> LedgerHistoryProfile {
        LedgerHistoryProfile::OwnedRun
    }
    fn new() -> Self {
        // The public upgradeable ProgramData contains the complete bounded ELF.
        // Keep legacy quote limits unchanged; only this mode reads that account.
        let money_limits = RpcLimits {
            max_account_data_bytes: 1_048_576,
            max_body_bytes: 2_097_152,
            ..Default::default()
        };
        let admin = Keypair::new();
        let node = ValidatorProcess::start_with_history(
            &admin.pubkey().to_string(),
            &admin.pubkey().to_string(),
            Self::history_profile(),
            |url| {
                LoopbackRpc::new(url, Default::default())
                    .is_ok_and(|rpc| rpc.genesis_hash().is_ok() && rpc.slot(1).is_ok())
            },
        );
        let rpc = LoopbackRpc::new(&node.url, money_limits).unwrap();
        let genesis = bs58::encode(rpc.genesis_hash().unwrap()).into_string();
        let mint = Keypair::new();
        let treasury = Keypair::new();
        let wallets = (0..3)
            .map(|_| MoneyWallet {
                signer: Keypair::new(),
                token: Keypair::new(),
            })
            .collect::<Vec<_>>();
        let fixture = Fixture {
            node,
            rpc,
            admin,
            rent: Keypair::new(),
            buyer: Keypair::new(),
            referrer: wallets[2].signer.pubkey(),
            mint: mint.pubkey(),
            buyer_token: wallets[0].token.pubkey(),
            treasury: treasury.pubkey(),
            config: pda(&[state::seeds::CONFIG]),
            genesis,
            markets: BTreeMap::new(),
            current: None,
            counter: 0,
        };
        let spec = [
            ("equalizer_yes", false, [0, 1, 1], Some(0)),
            ("equalizer_no", false, [1, 0, 0], Some(1)),
            ("next_goal_a", true, [0, 1, 2], Some(0)),
            ("next_goal_b", true, [1, 2, 0], Some(1)),
            ("next_goal_none", true, [2, 0, 1], Some(2)),
            ("void_false_premise", false, [0, 1, 0], None),
        ];
        let scenarios = spec
            .into_iter()
            .enumerate()
            .map(|(index, (name, next, outcomes, winner))| {
                let question = if next {
                    market_client::templates::QuestionSpecV1::next_goal(2)
                } else {
                    market_client::templates::QuestionSpecV1::equalizer(1, 2)
                }
                .unwrap();
                let terms = market_client::templates::FullTermsV1::new(
                    7,
                    6000 + index as u64,
                    question,
                    7000 + index as u64,
                    1,
                    45_000,
                    [0, 1],
                )
                .unwrap();
                let market = pda(&[state::seeds::MARKET, &terms.market_id().unwrap()]);
                MoneyScenario {
                    name,
                    terms,
                    market,
                    outcomes,
                    winner,
                }
            })
            .collect();
        Self {
            fixture,
            mint,
            treasury,
            wallets,
            recipient: Keypair::new(),
            wrong_mint: Keypair::new(),
            wrong_token: Keypair::new(),
            scenarios,
            initialized: false,
            intents: BTreeMap::new(),
            rollback_probe: None,
            ram_signs: 0,
            fault_signs: 0,
            admin_submissions: 0,
            signature_lookups: 0,
            faults: BTreeSet::new(),
        }
    }
    fn ledger(&self) -> Pubkey {
        pda(&[
            state::seeds::REFERRER_LEDGER,
            self.wallets[2].signer.pubkey().as_ref(),
        ])
    }
    fn referral_vault(&self) -> Pubkey {
        pda(&[state::seeds::REFERRAL_VAULT])
    }
    fn pins(&self) -> Value {
        let mut pins = self.fixture.ready();
        pins["fixture_sha256"] = json!(sha(
            &std::fs::read(std::env::current_exe().unwrap()).unwrap()
        ));
        pins
    }
    fn ready(&self) -> Value {
        let loader: Pubkey = "BPFLoaderUpgradeab1e11111111111111111111111"
            .parse()
            .unwrap();
        let program_data = Pubkey::find_program_address(&[ID.as_ref()], &loader).0;
        let keys = [ID, program_data, self.fixture.admin.pubkey()];
        let snap = self
            .fixture
            .rpc
            .multiple_accounts(&keys.map(|key| key.to_bytes()), 1)
            .unwrap();
        let census = self
            .fixture
            .rpc
            .program_accounts(&ID.to_bytes(), snap.context_slot)
            .unwrap();
        assert!(
            census.accounts.is_empty(),
            "money startup native census must be empty"
        );
        let argv = Command::new("/bin/ps")
            .args([
                "-p",
                &self.fixture.node.child.id().to_string(),
                "-o",
                "command=",
            ])
            .output()
            .unwrap();
        assert!(argv.status.success());
        json!({"schema":MONEY_SCHEMA,"kind":"ready","rpc":self.fixture.node.url,"genesis":self.fixture.genesis,"program":ID.to_string(),
            "context_slot":snap.context_slot.to_string(),"admin":self.fixture.admin.pubkey().to_string(),"mint":self.mint.pubkey().to_string(),
            "wallets":self.wallets.iter().enumerate().map(|(i,w)|json!({"wallet_id":i.to_string(),"address":w.signer.pubkey().to_string(),"token":w.token.pubkey().to_string()})).collect::<Vec<_>>(),
            "programAccount":account_view(ID,&snap.accounts[0],snap.context_slot),"programData":account_view(program_data,&snap.accounts[1],snap.context_slot),
            "adminAccount":account_view(keys[2],&snap.accounts[2],snap.context_slot),"census":{"context_slot":census.context_slot.to_string(),"accounts":[]},
            "validator_argv":String::from_utf8(argv.stdout).unwrap().trim(),"pins":self.pins()})
    }
    fn admin_send(&mut self, instructions: &[Instruction], others: &[&dyn Signer]) -> [u8; 64] {
        let signature = send(&self.fixture.rpc, &self.fixture.admin, others, instructions);
        self.admin_submissions += 1;
        signature
    }
    fn init(&mut self) -> MoneyResult<Value> {
        if self.initialized {
            return Err("already_initialized");
        }
        let a = self.fixture.admin.pubkey();
        let rent_mint = self
            .fixture
            .rpc
            .minimum_balance_for_rent_exemption(82)
            .unwrap();
        let rent_token = self
            .fixture
            .rpc
            .minimum_balance_for_rent_exemption(165)
            .unwrap();
        // Each packet remains bounded and uses the existing native token owner.
        send(
            &self.fixture.rpc,
            &self.fixture.admin,
            &[&self.mint, &self.treasury],
            &[
                create_account_with_rent_ix(&a, &self.mint.pubkey(), 82, rent_mint),
                init_mint2_ix(&self.mint.pubkey(), &a, None),
                create_account_with_rent_ix(&a, &self.treasury.pubkey(), 165, rent_token),
                init_account3_ix(&self.treasury.pubkey(), &self.mint.pubkey(), &a),
            ],
        );
        self.admin_submissions += 1;
        for wallet in &self.wallets {
            send(
                &self.fixture.rpc,
                &self.fixture.admin,
                &[&wallet.token],
                &[
                    transfer(a, wallet.signer.pubkey(), 100_000_000),
                    create_account_with_rent_ix(&a, &wallet.token.pubkey(), 165, rent_token),
                    init_account3_ix(
                        &wallet.token.pubkey(),
                        &self.mint.pubkey(),
                        &wallet.signer.pubkey(),
                    ),
                    mint_to_ix(
                        &self.mint.pubkey(),
                        &wallet.token.pubkey(),
                        &a,
                        2_000_000_000,
                    ),
                ],
            );
            self.admin_submissions += 1;
        }
        send(
            &self.fixture.rpc,
            &self.fixture.admin,
            &[&self.recipient],
            &[
                create_account_with_rent_ix(&a, &self.recipient.pubkey(), 165, rent_token),
                init_account3_ix(
                    &self.recipient.pubkey(),
                    &self.mint.pubkey(),
                    &self.wallets[0].signer.pubkey(),
                ),
            ],
        );
        self.admin_submissions += 1;
        send(
            &self.fixture.rpc,
            &self.fixture.admin,
            &[&self.wrong_mint, &self.wrong_token],
            &[
                create_account_with_rent_ix(&a, &self.wrong_mint.pubkey(), 82, rent_mint),
                init_mint2_ix(&self.wrong_mint.pubkey(), &a, None),
                create_account_with_rent_ix(&a, &self.wrong_token.pubkey(), 165, rent_token),
                init_account3_ix(
                    &self.wrong_token.pubkey(),
                    &self.wrong_mint.pubkey(),
                    &self.wallets[0].signer.pubkey(),
                ),
            ],
        );
        self.admin_submissions += 1;
        let loader: Pubkey = "BPFLoaderUpgradeab1e11111111111111111111111"
            .parse()
            .unwrap();
        self.admin_send(
            &[ix(
                accounts::InitConfig {
                    config: self.fixture.config,
                    referral_vault: self.referral_vault(),
                    payer: a,
                    upgrade_authority: a,
                    program_data: Pubkey::find_program_address(&[ID.as_ref()], &loader).0,
                    usdc_mint: self.mint.pubkey(),
                    treasury_destination: self.treasury.pubkey(),
                    token_program: TOKEN,
                    system_program: Pubkey::default(),
                    event_authority: pda(&[b"__event_authority"]),
                    program: ID,
                },
                instruction::InitConfig {
                    authorities: InitAuthorities {
                        admin: a,
                        creator_authority: a,
                        resolver_authority: a,
                        pauser_authority: a,
                    },
                },
            )],
            &[],
        );
        self.admin_send(
            &[market_client::open_referrer_ledger(
                accounts::OpenReferrerLedger {
                    payer: a,
                    referrer: self.wallets[2].signer.pubkey(),
                    referrer_ledger: self.ledger(),
                    system_program: Pubkey::default(),
                },
            )],
            &[],
        );
        for s in self.scenarios.clone() {
            let t = &s.terms;
            let args = CreateMarketArgs {
                source_id: t.source_id,
                fixture_id: t.fixture_id,
                template_id: t.template_id,
                template_version: t.template_version,
                question_key: t.question_key().unwrap(),
                birth_ref: t.birth_ref,
                terms_hash: t.terms_hash().unwrap(),
                k: t.k,
                admission_deadline_slot: 0,
            };
            self.admin_send(
                &[ix(
                    accounts::CreateMarket {
                        config: self.fixture.config,
                        creator: a,
                        payer: a,
                        usdc_mint: self.mint.pubkey(),
                        market: s.market,
                        active_slot: t.active_slot_pda().unwrap().0,
                        vault: s.vault(),
                        token_program: TOKEN,
                        system_program: Pubkey::default(),
                        event_authority: pda(&[b"__event_authority"]),
                        program: ID,
                    },
                    instruction::CreateMarket { args },
                )],
                &[],
            );
        }
        self.initialized = true;
        Ok(
            json!({"schema":MONEY_SCHEMA,"kind":"initialized","rpc":self.fixture.node.url,"genesis":self.fixture.genesis,"program":ID.to_string(),
            "mint":self.mint.pubkey().to_string(),"config":self.fixture.config.to_string(),"referralVault":self.referral_vault().to_string(),"referrerLedger":self.ledger().to_string(),"referralRecipient":self.recipient.pubkey().to_string(),
            "wallets":self.wallets.iter().enumerate().map(|(i,w)|json!({"wallet_id":i.to_string(),"address":w.signer.pubkey().to_string(),"token":w.token.pubkey().to_string()})).collect::<Vec<_>>(),
            "scenarios":self.scenarios.iter().map(MoneyScenario::json).collect::<Vec<_>>(),"pins":self.pins()}),
        )
    }
    fn selection(&self, request: &Value) -> MoneyResult<(usize, usize)> {
        if !self.initialized {
            return Err("not_initialized");
        }
        let name = field(request, "scenario_id")?;
        let s = self
            .scenarios
            .iter()
            .position(|s| s.name == name)
            .ok_or("scenario")?;
        let w = usize::try_from(decimal(request.get("wallet_id").ok_or("wallet")?)?)
            .map_err(|_| "wallet")?;
        if w >= 3 {
            return Err("wallet");
        }
        Ok((s, w))
    }
    fn keys(&self, s: usize, w: usize) -> Vec<Pubkey> {
        let scenario = &self.scenarios[s];
        let wallet = self.wallets[w].signer.pubkey();
        vec![
            scenario.market,
            scenario.position(wallet),
            self.wallets[w].token.pubkey(),
            scenario.vault(),
            self.fixture.config,
            self.mint.pubkey(),
            scenario.accrual(self.wallets[2].signer.pubkey()),
            self.ledger(),
            self.referral_vault(),
            wallet,
            self.recipient.pubkey(),
            scenario.terms.active_slot_pda().unwrap().0,
        ]
    }
    fn buy(&self, s: usize, w: usize, minimum: u128, epoch: u32, intent: [u8; 16]) -> Instruction {
        let scenario = &self.scenarios[s];
        let wallet = self.wallets[w].signer.pubkey();
        ix(
            accounts::Buy {
                config: self.fixture.config,
                market: scenario.market,
                position: scenario.position(wallet),
                buyer: wallet,
                buyer_token: self.wallets[w].token.pubkey(),
                vault: scenario.vault(),
                usdc_mint: self.mint.pubkey(),
                token_program: TOKEN,
                referral_accrual: (w < 2)
                    .then(|| scenario.accrual(self.wallets[2].signer.pubkey())),
                event_authority: pda(&[b"__event_authority"]),
                program: ID,
            },
            instruction::Buy {
                outcome: scenario.outcomes[w],
                gross: MONEY_GROSS,
                min_shares: minimum,
                expected_epoch: epoch,
                client_intent_id: intent,
                referrer: (w < 2).then(|| self.wallets[2].signer.pubkey()),
            },
        )
    }
    fn settle(&self, s: usize, w: usize, authority: Pubkey, destination: Pubkey) -> Instruction {
        let scenario = &self.scenarios[s];
        ix(
            accounts::SettlePosition {
                config: self.fixture.config,
                market: scenario.market,
                position: scenario.position(self.wallets[w].signer.pubkey()),
                authority,
                vault: scenario.vault(),
                destination,
                usdc_mint: self.mint.pubkey(),
                token_program: TOKEN,
                event_authority: pda(&[b"__event_authority"]),
                program: ID,
            },
            instruction::SettlePosition {},
        )
    }
    fn claim(&self, authority: Pubkey, recipient: Pubkey, amount: u64) -> Instruction {
        market_client::claim_referral(
            accounts::ClaimReferral {
                config: self.fixture.config,
                referrer_ledger: self.ledger(),
                referrer: authority,
                referral_vault: self.referral_vault(),
                recipient,
                usdc_mint: self.mint.pubkey(),
                token_program: TOKEN,
                event_authority: pda(&[b"__event_authority"]),
                program: ID,
            },
            amount,
        )
    }
    fn sweep(&self, s: usize) -> Instruction {
        let scenario = &self.scenarios[s];
        let referrer = self.wallets[2].signer.pubkey();
        market_client::sweep_referral(accounts::SweepReferral {
            config: self.fixture.config,
            market: scenario.market,
            referrer,
            referral_accrual: scenario.accrual(referrer),
            referrer_ledger: self.ledger(),
            vault: scenario.vault(),
            referral_vault: self.referral_vault(),
            usdc_mint: self.mint.pubkey(),
            token_program: TOKEN,
            event_authority: pda(&[b"__event_authority"]),
            program: ID,
        })
    }
    fn snapshot(&mut self, s: usize, w: usize, alternate: bool) -> MoneyResult<Value> {
        if alternate && w != 0 {
            return Err("destination_wallet");
        }
        let keys = self.keys(s, w);
        let snap = self
            .fixture
            .rpc
            .multiple_accounts(
                &keys.iter().map(|key| key.to_bytes()).collect::<Vec<_>>(),
                1,
            )
            .unwrap();
        let market = decode::<state::Market>(&snap.accounts[0], ID)?;
        let position = snap.accounts[1]
            .as_ref()
            .map(|_| decode::<state::Position>(&snap.accounts[1], ID))
            .transpose()?;
        let ledger = decode::<state::ReferrerLedger>(&snap.accounts[7], ID)?;
        if matches!(market.status, state::status::RESOLVED | state::status::VOID) {
            if let Some(intent) = self.intents.get(&(s, w, "settle_position", 0)) {
                if intent.accepted.is_some() {
                    if intent.snapshot.get("settlementDestination").is_some() != alternate {
                        return Err("original_wire_bound");
                    }
                    if alternate {
                        return Ok(intent.snapshot.clone());
                    }
                }
            }
        }
        let (operation, phase) = if market.status == state::status::OPEN
            && position.as_ref().map_or(0, |p| p.buy_count) < 2
        {
            (
                "buy",
                u64::from(position.as_ref().map_or(0, |p| p.buy_count)),
            )
        } else if matches!(market.status, state::status::RESOLVED | state::status::VOID)
            && position.as_ref().is_some_and(|p| !p.settled)
        {
            ("settle_position", 0)
        } else if w == 2 && ledger.balance == MONEY_CLAIM && ledger.claimed_total == 0 {
            ("claim_referral", 0)
        } else {
            return Err("no_corpus_operation");
        };
        if alternate && operation != "settle_position" {
            return Err("destination_state");
        }
        if alternate {
            checked_token(
                &snap.accounts[10],
                self.mint.pubkey(),
                self.wallets[0].signer.pubkey(),
            )?;
        }
        let key = (
            if operation == "claim_referral" { 0 } else { s },
            w,
            operation,
            phase,
        );
        if let Some(intent) = self.intents.get(&key) {
            if intent.snapshot.get("settlementDestination").is_some() == alternate
                && (intent.accepted.is_some()
                    || (intent.expires > Instant::now() && intent.accounts == snap.accounts))
            {
                return Ok(intent.snapshot.clone());
            }
        }
        let scenario = &self.scenarios[s];
        let wallet = self.wallets[w].signer.pubkey();
        let mut client_intent = [0u8; 16];
        client_intent[0] = s as u8;
        client_intent[1] = w as u8;
        client_intent[2] = phase as u8;
        client_intent[15] = 6;
        let instructions = match operation {
            "buy" => {
                let mut instructions = Vec::new();
                if position.is_none() {
                    instructions.push(ix(
                        accounts::OpenPosition {
                            payer: wallet,
                            market: scenario.market,
                            authority: wallet,
                            position: scenario.position(wallet),
                            system_program: Pubkey::default(),
                        },
                        instruction::OpenPosition {},
                    ));
                }
                if w < 2 && snap.accounts[6].is_none() {
                    instructions.push(ix(
                        accounts::OpenReferralAccrual {
                            payer: wallet,
                            market: scenario.market,
                            referrer: self.wallets[2].signer.pubkey(),
                            referral_accrual: scenario.accrual(self.wallets[2].signer.pubkey()),
                            system_program: Pubkey::default(),
                        },
                        instruction::OpenReferralAccrual {},
                    ));
                }
                let outcome = market.outcomes[usize::from(scenario.outcomes[w])];
                let (_, net) = curve_math::fee_ceil(MONEY_GROSS);
                let quote = curve_math::quote(curve_math::QuoteInput {
                    total_micro: market.reserve_r,
                    own_micro: outcome.r,
                    supply_q64: outcome.s,
                    price_q64: outcome.p,
                    net_micro: net,
                    alpha_q64: market.alpha_q64,
                })
                .map_err(|_| "native_quote")?;
                instructions.push(self.buy(
                    s,
                    w,
                    minimum_2pct(quote.quantity_q64),
                    market.epoch,
                    client_intent,
                ));
                instructions
            }
            "settle_position" => vec![self.settle(
                s,
                w,
                wallet,
                if alternate {
                    self.recipient.pubkey()
                } else {
                    self.wallets[w].token.pubkey()
                },
            )],
            "claim_referral" => vec![self.claim(wallet, self.recipient.pubkey(), MONEY_CLAIM)],
            _ => unreachable!(),
        };
        let latest = self
            .fixture
            .rpc
            .latest_blockhash(snap.context_slot)
            .unwrap();
        let names = [
            "market",
            "position",
            "buyerToken",
            "vault",
            "config",
            "mint",
            "referralAccrual",
            "referrerLedger",
            "referralVault",
            "payer",
            "referralRecipient",
            "activeSlot",
        ];
        let mut prestate = serde_json::Map::new();
        for ((name, address), account) in names.into_iter().zip(&keys).zip(&snap.accounts) {
            prestate.insert(
                name.into(),
                account_view(*address, account, snap.context_slot),
            );
        }
        let mut snapshot = json!({"schema":MONEY_SCHEMA,"kind":"snapshot","scenario_id":scenario.name,"wallet_id":w.to_string(),"operationKinds":[operation],"operation_kind":operation,"phase":phase.to_string(),
            "rpc":self.fixture.node.url,"genesis":self.fixture.genesis,"program":ID.to_string(),"mint":self.mint.pubkey().to_string(),"config":self.fixture.config.to_string(),"market":scenario.market.to_string(),"vault":scenario.vault().to_string(),
            "position":scenario.position(wallet).to_string(),"buyer":wallet.to_string(),"buyerToken":self.wallets[w].token.pubkey().to_string(),"feePayer":wallet.to_string(),"rentPayer":wallet.to_string(),
            "referrer":(w<2).then(||self.wallets[2].signer.pubkey().to_string()),"referralAccrual":(w<2).then(||scenario.accrual(self.wallets[2].signer.pubkey()).to_string()),
            "referrerLedger":self.ledger().to_string(),"referralVault":self.referral_vault().to_string(),"referralRecipient":self.recipient.pubkey().to_string(),"referralAmount":MONEY_CLAIM.to_string(),
            "k":scenario.terms.k,"outcome":scenario.outcomes[w],"gross":MONEY_GROSS.to_string(),"expectedEpoch":market.epoch.to_string(),"lifecycleSeq":market.lifecycle_seq.to_string(),"eventSeq":market.event_seq.to_string(),
            // clientIntentId is exactly 32 lowercase hex chars encoding 16 bytes.
            "status":market.status,"clientIntentId":hex(&client_intent),"blockhash":bs58::encode(latest.blockhash).into_string(),"lastValidBlockHeight":latest.last_valid_block_height.to_string(),"minContextSlot":snap.context_slot.to_string(),
            "preState":prestate,"nativeTerms":scenario.json()["nativeTerms"],"pins":self.pins()});
        if alternate {
            snapshot["settlementDestination"] = json!(self.recipient.pubkey().to_string());
        }
        let repeat_buy_limit =
            captured_repeat_buy_limit(operation, phase, &keys, &snap.accounts, &instructions);
        self.intents.insert(
            key,
            MoneyIntent {
                snapshot: snapshot.clone(),
                keys,
                accounts: snap.accounts,
                instructions,
                repeat_buy_limit,
                blockhash: latest.blockhash,
                last_height: latest.last_valid_block_height,
                expires: Instant::now() + Duration::from_secs(60),
                accepted: None,
            },
        );
        Ok(snapshot)
    }
    fn sign(&mut self, s: usize, w: usize, request: &Value) -> MoneyResult<Value> {
        let operation = field(request, "operation_kind")?;
        if !["buy", "settle_position", "claim_referral"].contains(&operation) {
            return Err("operation_kind");
        }
        let (bytes, mut tx) = money_wire(field(request, "wireBase64")?)?;
        let message = tx.message.serialize();
        let digest = field(request, "message_sha256")?;
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
            || sha(&message) != digest
        {
            return Err("message_digest");
        }
        // Match a previous original first; cached signing does not mutate the
        // intent and does not assert that any caller broadcast or persisted it.
        for ((scenario, wallet, kind, _), intent) in &self.intents {
            if *wallet == w
                && *kind == operation
                && (*scenario == s || operation == "claim_referral")
            {
                if let Some((original, response, _)) = &intent.accepted {
                    if *original == bytes {
                        let mut response = response.clone();
                        response["cached"] = json!(true);
                        return Ok(response);
                    }
                }
            }
        }
        let candidate = self
            .intents
            .iter_mut()
            .rev()
            .find(|((scenario, wallet, kind, _), _)| {
                *wallet == w
                    && *kind == operation
                    && (*scenario == s || operation == "claim_referral")
            })
            .map(|(_, intent)| intent)
            .ok_or("snapshot_required")?;
        if candidate.accepted.is_some() {
            return Err("original_wire_bound");
        }
        if candidate.expires <= Instant::now()
            || self
                .fixture
                .rpc
                .block_height(
                    candidate.snapshot["minContextSlot"]
                        .as_str()
                        .unwrap()
                        .parse()
                        .unwrap(),
                )
                .unwrap()
                > candidate.last_height
        {
            return Err("snapshot_expired");
        }
        let current = self
            .fixture
            .rpc
            .multiple_accounts(
                &candidate
                    .keys
                    .iter()
                    .map(|key| key.to_bytes())
                    .collect::<Vec<_>>(),
                decimal(&candidate.snapshot["minContextSlot"])?,
            )
            .unwrap();
        if current.accounts != candidate.accounts {
            return Err("snapshot_drift");
        }
        candidate.semantic_message(&tx, self.wallets[w].signer.pubkey())?;
        tx.signatures[0] = self.wallets[w].signer.sign_message(&message);
        tx.verify_and_hash_message()
            .map_err(|_| "native_signature_verify")?;
        let signature: [u8; 64] = tx.signatures[0].as_ref().try_into().unwrap();
        let wire = bincode::serialize(&tx).unwrap();
        let response = json!({"schema":MONEY_SCHEMA,"kind":"signed","wireBase64":STANDARD.encode(wire),"signature":bs58::encode(signature).into_string(),
            "message_sha256":digest,"signature_sha256":sha(&signature),"signature_length":"64","cached":false});
        candidate.accepted = Some((bytes, response.clone(), signature));
        self.ram_signs += 1;
        Ok(response)
    }
    fn rollback_cpi_probe(&mut self) -> MoneyResult<Value> {
        let result = self.rollback_cpi_probe_inner();
        // Pre-sign prerequisites can be retried after the legitimate first Buy.
        // Once allocated, any refusal permanently retains the original/tombstone.
        if result.is_err() {
            if let Some(probe) = &mut self.rollback_probe {
                probe.consumed = true;
            }
        }
        result
    }
    fn rollback_cpi_probe_inner(&mut self) -> MoneyResult<Value> {
        if !self.initialized {
            return Err("not_initialized");
        }
        if self.rollback_probe.as_ref().is_some_and(|p| p.consumed) {
            return Err("probe_consumed");
        }
        let minimum = self.rollback_probe.as_ref().map_or(1, |p| p.min_slot);
        let loader: Pubkey = "BPFLoaderUpgradeab1e11111111111111111111111"
            .parse()
            .unwrap();
        let program_data = Pubkey::find_program_address(&[ID.as_ref()], &loader).0;
        let mut keys = self.keys(0, 0);
        keys.extend([ID, program_data]);
        let snap = self
            .fixture
            .rpc
            .multiple_accounts(
                &keys.iter().map(|key| key.to_bytes()).collect::<Vec<_>>(),
                minimum,
            )
            .map_err(|_| "probe_accounts_unavailable")?;
        let pins = self.pins();
        if bs58::encode(
            self.fixture
                .rpc
                .genesis_hash()
                .map_err(|_| "probe_genesis_unavailable")?,
        )
        .into_string()
            != self.fixture.genesis
        {
            return Err("probe_genesis_drift");
        }
        let program = snap.accounts[12].as_ref().ok_or("probe_program_missing")?;
        let deployed = snap.accounts[13]
            .as_ref()
            .ok_or("probe_program_data_missing")?;
        if program.owner != loader.to_bytes()
            || !program.executable
            || program.data.len() != 36
            || program.data[..4] != 2u32.to_le_bytes()
            || program.data[4..] != program_data.to_bytes()
            || deployed.owner != loader.to_bytes()
            || deployed.executable
            || deployed.data.len() < 45
            || deployed.data[..4] != 3u32.to_le_bytes()
            || sha(&deployed.data[45..]) != pins["elf_sha256"].as_str().ok_or("probe_elf_pin")?
        {
            return Err("probe_program_binding");
        }
        let height = self
            .fixture
            .rpc
            .block_height(snap.context_slot)
            .map_err(|_| "probe_height_unavailable")?;
        if let Some(probe) = &mut self.rollback_probe {
            return probe.cached(Instant::now(), height, &snap.accounts, &pins);
        }
        let scenario = &self.scenarios[0];
        let wallet = self.wallets[0].signer.pubkey();
        let referrer = self.wallets[2].signer.pubkey();
        let market = decode::<state::Market>(&snap.accounts[0], ID)?;
        let position = decode::<state::Position>(&snap.accounts[1], ID)?;
        let config = decode::<state::Config>(&snap.accounts[4], ID)?;
        let accrual = decode::<state::ReferralAccrual>(&snap.accounts[6], ID)?;
        let active = decode::<state::ActiveSlot>(&snap.accounts[11], ID)?;
        let position_bump = Pubkey::find_program_address(
            &[
                state::seeds::POSITION,
                scenario.market.as_ref(),
                wallet.as_ref(),
            ],
            &ID,
        )
        .1;
        let accrual_bump = Pubkey::find_program_address(
            &[
                state::seeds::REFERRAL_ACCRUAL,
                scenario.market.as_ref(),
                referrer.as_ref(),
            ],
            &ID,
        )
        .1;
        if market.version != state::ACCOUNT_VERSION
            || market.market_id != scenario.terms.market_id().unwrap()
            || market.status != state::status::OPEN
            || market.k != 2
            || market.epoch != 0
            || market.lifecycle_seq != 0
            || market.event_seq != 2
            || market.buy_count != 1
            || market.reserve_r != 98_000_000
            || market.fee_locked != 2_000_000
            || market.total_gross != MONEY_GROSS
            || market.alpha_q64 != state::ALPHA_Q64
            || market.referral_swept != 0
            || market.treasury_withdrawn != 0
            || market.admission_deadline_slot != 0
            || position.version != state::ACCOUNT_VERSION
            || position.bump != position_bump
            || position.market != scenario.market
            || position.authority != wallet
            || position.rent_refund_to != wallet
            || position.buy_count != 1
            || position.gross_paid != MONEY_GROSS
            || position.settled
            || accrual.version != state::ACCOUNT_VERSION
            || accrual.bump != accrual_bump
            || accrual.market != scenario.market
            || accrual.referrer != referrer
            || accrual.amount != 500_000
            || accrual.swept
            || accrual.rent_refund_to != wallet
            || config.version != state::ACCOUNT_VERSION
            || config.usdc_mint != self.mint.pubkey()
            || config.referral_vault != self.referral_vault()
            || config.treasury_destination != self.treasury.pubkey()
            || active.version != state::ACCOUNT_VERSION
            || active.market != scenario.market
        {
            return Err("probe_first_buy_required");
        }
        checked_token(&snap.accounts[2], self.mint.pubkey(), wallet)?;
        checked_token(&snap.accounts[3], self.mint.pubkey(), scenario.market)?;
        checked_token(&snap.accounts[8], self.mint.pubkey(), self.fixture.config)?;
        checked_token(&snap.accounts[10], self.mint.pubkey(), wallet)?;
        let mint = snap.accounts[5].as_ref().ok_or("probe_mint_missing")?;
        let payer = snap.accounts[9].as_ref().ok_or("probe_payer_missing")?;
        if mint.owner != TOKEN.to_bytes()
            || mint.executable
            || mint.data.len() != 82
            || mint.data[44] != state::USDC_DECIMALS
            || mint.data[45] != 1
            || payer.owner != Pubkey::default().to_bytes()
            || payer.executable
            || payer.lamports < 10_000
            || token_amount(snap.accounts[2].as_ref().unwrap()) < 2 * MONEY_GROSS
            || token_amount(snap.accounts[3].as_ref().unwrap()) != MONEY_GROSS
        {
            return Err("probe_funds_or_mint");
        }
        let own = market.outcomes[0];
        if own.r != 98_000_000
            || position.shares[0] != own.s
            || position.shares[1..].iter().any(|shares| *shares != 0)
        {
            return Err("probe_curve_or_position");
        }
        let (_, net) = curve_math::fee_ceil(MONEY_GROSS);
        let quote = curve_math::quote(curve_math::QuoteInput {
            total_micro: market.reserve_r,
            own_micro: own.r,
            supply_q64: own.s,
            price_q64: own.p,
            net_micro: net,
            alpha_q64: market.alpha_q64,
        })
        .map_err(|_| "native_quote")?;
        let instructions = [
            self.buy(0, 0, minimum_2pct(quote.quantity_q64), 0, [250; 16]),
            self.buy(0, 0, u128::MAX, 0, [251; 16]),
        ];
        let latest = self
            .fixture
            .rpc
            .latest_blockhash(snap.context_slot)
            .map_err(|_| "probe_blockhash_unavailable")?;
        let current_height = self
            .fixture
            .rpc
            .block_height(latest.context_slot)
            .map_err(|_| "probe_height_unavailable")?;
        if current_height > latest.last_valid_block_height {
            return Err("probe_expired");
        }
        let names = [
            "market",
            "position",
            "buyerToken",
            "vault",
            "config",
            "mint",
            "referralAccrual",
            "referrerLedger",
            "referralVault",
            "payer",
            "referralRecipient",
            "activeSlot",
        ];
        let mut prestate = serde_json::Map::new();
        for ((name, address), account) in names.into_iter().zip(&keys).zip(&snap.accounts) {
            prestate.insert(
                name.into(),
                account_view(*address, account, snap.context_slot),
            );
        }
        self.rollback_probe = Some(RollbackProbe {
            keys,
            accounts: snap.accounts,
            pins: pins.clone(),
            min_slot: snap.context_slot,
            last_height: latest.last_valid_block_height,
            expires: Instant::now() + Duration::from_secs(60),
            response: None,
            signs: 1,
            consumed: false,
        });
        let packet = market_client::transaction::build_legacy_transaction(
            latest.blockhash.into(),
            &self.wallets[0].signer,
            &[],
            &instructions,
            1_400_000,
            0,
        )
        .map_err(|_| "probe_native_builder")?;
        let wire = packet.packet_bytes();
        let response = json!({"schema":MONEY_SCHEMA,"kind":"rollback_cpi_probe","scenario_id":"equalizer_yes","wallet_id":"0",
            "rpc":self.fixture.node.url,"genesis":self.fixture.genesis,"program":ID.to_string(),"pins":pins,"preState":prestate,
            "prestate_sha256":account_digest(&self.rollback_probe.as_ref().unwrap().accounts[..12]),"minContextSlot":snap.context_slot.to_string(),
            "blockhash":bs58::encode(latest.blockhash).into_string(),"lastValidBlockHeight":latest.last_valid_block_height.to_string(),
            "wireBase64":STANDARD.encode(wire),"signature":bs58::encode(packet.signature().as_ref()).into_string(),
            "message_sha256":sha(&packet.transaction().message.serialize()),"packet_sha256":sha(wire),"signature_sha256":sha(packet.signature().as_ref()),
            "signature_length":"64","cached":false,"expected_instruction_index":"3","expected_error_code":"6404"});
        self.rollback_probe.as_mut().unwrap().response = Some(response.clone());
        let simulated = self
            .fixture
            .rpc
            .simulate_transaction(wire, snap.context_slot)
            .map_err(|_| "probe_simulation_unavailable")?;
        if simulated.error.as_ref().map(|error| error.value())
            != Some(&json!({"InstructionError":[3,{"Custom":6404}]}))
        {
            return Err("probe_unexpected_simulation");
        }
        let probe = self.rollback_probe.as_ref().unwrap();
        let after = self
            .fixture
            .rpc
            .multiple_accounts(
                &probe
                    .keys
                    .iter()
                    .map(|key| key.to_bytes())
                    .collect::<Vec<_>>(),
                simulated.context_slot,
            )
            .map_err(|_| "probe_readback_unavailable")?;
        if after.accounts != probe.accounts
            || self.pins() != probe.pins
            || Instant::now() >= probe.expires
            || self
                .fixture
                .rpc
                .block_height(after.context_slot)
                .map_err(|_| "probe_height_unavailable")?
                > probe.last_height
        {
            return Err("probe_simulation_drift_or_expiry");
        }
        eprintln!("rollback probe evidence_class=simulated n=1 exact InstructionError[3,Custom6404]; finalized readback unchanged; no broadcast");
        Ok(response)
    }
    fn readback(&mut self, s: usize, w: usize, minimum: u64) -> Value {
        let keys = self.keys(s, w);
        let snap = self
            .fixture
            .rpc
            .multiple_accounts(
                &keys.iter().map(|key| key.to_bytes()).collect::<Vec<_>>(),
                minimum.max(1),
            )
            .unwrap();
        let names = [
            "market",
            "position",
            "buyerToken",
            "vault",
            "config",
            "mint",
            "referralAccrual",
            "referrerLedger",
            "referralVault",
            "payer",
            "referralRecipient",
            "activeSlot",
        ];
        let mut accounts = serde_json::Map::new();
        for ((name, key), account) in names.into_iter().zip(&keys).zip(&snap.accounts) {
            accounts.insert(name.into(), account_view(*key, account, snap.context_slot));
        }
        let signatures = self
            .intents
            .iter()
            .filter(|((scenario, wallet, kind, _), _)| {
                (*scenario == s || *kind == "claim_referral") && *wallet == w
            })
            .filter_map(|(_, i)| i.accepted.as_ref().map(|a| a.2))
            .collect::<Vec<_>>();
        let mut observed = Vec::new();
        if !signatures.is_empty() {
            let statuses = self.fixture.rpc.signature_statuses(&signatures).unwrap();
            self.signature_lookups += signatures.len() as u64;
            for (signature, status) in signatures.iter().zip(statuses.statuses) {
                observed.push(json!({"signature_sha256":sha(signature),"context_slot":statuses.context_slot.to_string(),
                "status":status.map(|s|json!({"slot":s.slot.to_string(),"finalized":s.commitment==Some(Commitment::Finalized),"error":s.error.map(|e|e.value().clone())}))}));
            }
        }
        json!({"schema":MONEY_SCHEMA,"kind":"readback","scenario_id":self.scenarios[s].name,"wallet_id":w.to_string(),"context_slot":snap.context_slot.to_string(),"accounts":accounts,"signature_observations":observed})
    }
    fn counters(&self) -> Value {
        let mut buys = 0u64;
        let mut settlements = 0u64;
        let mut positions = 0u64;
        let mut claims = 0u64;
        if self.initialized {
            for scenario in &self.scenarios {
                let market = self.fixture.market(scenario.market);
                buys += market.buy_count;
                for wallet in &self.wallets {
                    let snap = self
                        .fixture
                        .rpc
                        .multiple_accounts(
                            &[scenario.position(wallet.signer.pubkey()).to_bytes()],
                            1,
                        )
                        .unwrap();
                    if snap.accounts[0].is_some() {
                        let position = decode::<state::Position>(&snap.accounts[0], ID).unwrap();
                        positions += 1;
                        settlements += u64::from(position.settled);
                    }
                }
            }
            let ledger =
                decode::<state::ReferrerLedger>(&Some(self.fixture.account(self.ledger())), ID)
                    .unwrap();
            claims = ledger.seq;
        }
        json!({"schema":MONEY_SCHEMA,"kind":"counters","ram_signs":self.ram_signs.to_string(),"fault_signs":self.fault_signs.to_string(),"admin_submissions":self.admin_submissions.to_string(),
            "signature_lookups":self.signature_lookups.to_string(),"actual_buys":buys.to_string(),"actual_positions":positions.to_string(),"actual_settlements":settlements.to_string(),"actual_referral_claims":claims.to_string(),
            "fault_ids":self.faults.iter().collect::<Vec<_>>()})
    }
    fn admin(&mut self, s: usize, action: &str) -> MoneyResult<Value> {
        let scenario = self.scenarios[s].clone();
        let market = self.fixture.market(scenario.market);
        let a = self.fixture.admin.pubkey();
        let instruction = match action {
            "pause" if market.status == state::status::OPEN => ix(
                accounts::Pause {
                    config: self.fixture.config,
                    market: scenario.market,
                    pauser: a,
                    event_authority: pda(&[b"__event_authority"]),
                    program: ID,
                },
                instruction::Pause {},
            ),
            "resume" if market.status == state::status::PAUSED => ix(
                accounts::Resume {
                    config: self.fixture.config,
                    market: scenario.market,
                    pauser: a,
                    event_authority: pda(&[b"__event_authority"]),
                    program: ID,
                },
                instruction::Resume {
                    expected_lifecycle_seq: market.lifecycle_seq,
                },
            ),
            "admission_extend" if market.status == state::status::PAUSED => {
                let new_deadline_slot = self
                    .fixture
                    .rpc
                    .slot(1)
                    .unwrap()
                    .checked_add(100_000)
                    .ok_or("deadline_overflow")?;
                if new_deadline_slot < market.admission_deadline_slot {
                    return Err("admin_state_or_action");
                }
                ix(
                    accounts::ExtendAdmission {
                        config: self.fixture.config,
                        market: scenario.market,
                        pauser: a,
                        event_authority: pda(&[b"__event_authority"]),
                        program: ID,
                    },
                    instruction::ExtendAdmission { new_deadline_slot },
                )
            }
            "treasury_withdraw" if market.status == state::status::RESOLVED => {
                let available = market
                    .fee_locked
                    .checked_sub(market.cashback_accrued)
                    .and_then(|v| v.checked_sub(market.referral_accrued))
                    .and_then(|v| v.checked_sub(market.treasury_withdrawn))
                    .ok_or("treasury_reserve_overflow")?;
                if available < 1 {
                    return Err("treasury_unavailable");
                }
                let config =
                    decode::<state::Config>(&Some(self.fixture.account(self.fixture.config)), ID)?;
                if config.admin != a
                    || config.usdc_mint != self.mint.pubkey()
                    || config.treasury_destination != self.treasury.pubkey()
                {
                    return Err("treasury_config");
                }
                checked_token(
                    &Some(self.fixture.account(config.treasury_destination)),
                    config.usdc_mint,
                    a,
                )?;
                ix(
                    accounts::WithdrawTreasury {
                        config: self.fixture.config,
                        market: scenario.market,
                        admin: a,
                        vault: scenario.vault(),
                        destination: config.treasury_destination,
                        usdc_mint: config.usdc_mint,
                        token_program: TOKEN,
                        event_authority: pda(&[b"__event_authority"]),
                        program: ID,
                    },
                    instruction::WithdrawTreasury { amount: 1 },
                )
            }
            "resolve" if scenario.winner.is_some() && market.status == state::status::PAUSED => ix(
                accounts::Resolve {
                    config: self.fixture.config,
                    market: scenario.market,
                    active_slot: scenario.terms.active_slot_pda().unwrap().0,
                    rent_refund_to: a,
                    resolver: a,
                    event_authority: pda(&[b"__event_authority"]),
                    program: ID,
                },
                instruction::Resolve {
                    expected_lifecycle_seq: market.lifecycle_seq,
                    outcome: scenario.winner.unwrap(),
                    resolution_ref: [7; 32],
                },
            ),
            "void" if scenario.winner.is_none() && market.status == state::status::PAUSED => ix(
                accounts::Void {
                    config: self.fixture.config,
                    market: scenario.market,
                    active_slot: scenario.terms.active_slot_pda().unwrap().0,
                    rent_refund_to: a,
                    resolver: a,
                    event_authority: pda(&[b"__event_authority"]),
                    program: ID,
                },
                instruction::Void {
                    expected_lifecycle_seq: market.lifecycle_seq,
                    reason: 2,
                    resolution_ref: [8; 32],
                },
            ),
            "sweep_referral" if market.status == state::status::RESOLVED => {
                let accrual = decode::<state::ReferralAccrual>(
                    &Some(
                        self.fixture
                            .account(scenario.accrual(self.wallets[2].signer.pubkey())),
                    ),
                    ID,
                )?;
                if accrual.swept {
                    return Err("already_swept");
                }
                self.sweep(s)
            }
            _ => return Err("admin_state_or_action"),
        };
        let signature = self.admin_send(&[instruction], &[]);
        let after = self.fixture.market(scenario.market);
        if matches!(action, "resolve" | "void") {
            assert!(
                self.fixture
                    .rpc
                    .multiple_accounts(&[scenario.terms.active_slot_pda().unwrap().0.to_bytes()], 1)
                    .unwrap()
                    .accounts[0]
                    .is_none(),
                "terminal closes native ActiveSlot"
            );
            assert_eq!(after.terms_hash, scenario.terms.terms_hash().unwrap());
            assert_eq!(
                after.status,
                if action == "void" {
                    state::status::VOID
                } else {
                    state::status::RESOLVED
                }
            );
        }
        let mut response = json!({"schema":MONEY_SCHEMA,"kind":"admin","action":action,"scenario_id":scenario.name,"status":after.status,"lifecycleSeq":after.lifecycle_seq.to_string(),"eventSeq":after.event_seq.to_string()});
        if matches!(action, "resume" | "admission_extend" | "treasury_withdraw") {
            response["signature"] = json!(bs58::encode(signature).into_string());
            response["signature_sha256"] = json!(sha(&signature));
        }
        Ok(response)
    }
    fn negative(&mut self, s: usize, w: usize, name: &str) -> MoneyResult<Value> {
        if self.faults.contains(name) {
            return Err("fault_already_measured");
        }
        let scenario = self.scenarios[s].clone();
        let market = self.fixture.market(scenario.market);
        let position = self
            .fixture
            .rpc
            .multiple_accounts(
                &[scenario
                    .position(self.wallets[w].signer.pubkey())
                    .to_bytes()],
                1,
            )
            .unwrap();
        let position = position.accounts[0]
            .as_ref()
            .map(|_| decode::<state::Position>(&position.accounts[0], ID))
            .transpose()?;
        let ledger =
            decode::<state::ReferrerLedger>(&Some(self.fixture.account(self.ledger())), ID)?;
        let terminal = matches!(market.status, state::status::RESOLVED | state::status::VOID);
        let mut signer = w;
        let mut extra = self.wallets[w].token.pubkey();
        let (instruction, code) = match name {
            "money.position_wrong_recipient"
                if terminal && position.as_ref().is_some_and(|p| !p.settled) =>
            {
                extra = self.wallets[(w + 1) % 3].token.pubkey();
                (
                    self.settle(s, w, self.wallets[w].signer.pubkey(), extra),
                    6603,
                )
            }
            "money.position_wrong_mint"
                if terminal && position.as_ref().is_some_and(|p| !p.settled) =>
            {
                extra = self.wrong_token.pubkey();
                (
                    self.settle(s, w, self.wallets[w].signer.pubkey(), extra),
                    6604,
                )
            }
            "money.position_wrong_authority"
                if terminal && position.as_ref().is_some_and(|p| !p.settled) =>
            {
                signer = (w + 1) % 3;
                (
                    self.settle(
                        s,
                        w,
                        self.wallets[signer].signer.pubkey(),
                        self.wallets[w].token.pubkey(),
                    ),
                    2006,
                )
            }
            "money.position_repeat_settle"
                if terminal && position.as_ref().is_some_and(|p| p.settled) =>
            {
                (
                    self.settle(s, w, self.wallets[w].signer.pubkey(), extra),
                    6601,
                )
            }
            "money.referral_ledger_below_threshold" if w == 2 && ledger.balance == 8_000_000 => (
                self.claim(
                    self.wallets[2].signer.pubkey(),
                    self.recipient.pubkey(),
                    MONEY_CLAIM,
                ),
                6901,
            ),
            "money.referral_amount_below_threshold" if w == 2 && ledger.balance == MONEY_CLAIM => (
                self.claim(
                    self.wallets[2].signer.pubkey(),
                    self.recipient.pubkey(),
                    9_999_999,
                ),
                6900,
            ),
            "money.referral_overbalance" if w == 2 && ledger.balance == MONEY_CLAIM => (
                self.claim(
                    self.wallets[2].signer.pubkey(),
                    self.recipient.pubkey(),
                    10_000_001,
                ),
                6901,
            ),
            "money.referral_wrong_mint" if w == 2 && ledger.balance == MONEY_CLAIM => {
                extra = self.wrong_token.pubkey();
                (
                    self.claim(self.wallets[2].signer.pubkey(), extra, MONEY_CLAIM),
                    6903,
                )
            }
            "money.referral_wrong_authority" if w == 2 && ledger.balance == MONEY_CLAIM => {
                signer = 0;
                (
                    self.claim(
                        self.wallets[0].signer.pubkey(),
                        self.recipient.pubkey(),
                        MONEY_CLAIM,
                    ),
                    2006,
                )
            }
            "money.referral_repeat"
                if w == 2 && ledger.balance == 0 && ledger.claimed_total == MONEY_CLAIM =>
            {
                (
                    self.claim(
                        self.wallets[2].signer.pubkey(),
                        self.recipient.pubkey(),
                        MONEY_CLAIM,
                    ),
                    6901,
                )
            }
            "money.referral_repeat_sweep"
                if w == 2
                    && market.status == state::status::RESOLVED
                    && decode::<state::ReferralAccrual>(
                        &Some(
                            self.fixture
                                .account(scenario.accrual(self.wallets[2].signer.pubkey())),
                        ),
                        ID,
                    )?
                    .swept =>
            {
                (self.sweep(s), 6801)
            }
            "money.void_sweep"
                if w == 2 && scenario.winner.is_none() && market.status == state::status::VOID =>
            {
                (self.sweep(s), 6800)
            }
            "money.paused_signed_buy"
                if market.status == state::status::OPEN && position.is_some() =>
            {
                (self.buy(s, w, 0, market.epoch, [253; 16]), 6400)
            }
            _ => return Err("fault_state_or_name"),
        };
        let latest = self.fixture.rpc.latest_blockhash(1).unwrap();
        let packet = market_client::transaction::build_legacy_transaction(
            latest.blockhash.into(),
            &self.wallets[signer].signer,
            &[],
            &[instruction],
            1_400_000,
            0,
        )
        .unwrap();
        self.fault_signs += 1;
        if name == "money.paused_signed_buy" {
            self.admin(s, "pause")?;
        }
        // Include every substituted payer/recipient and all market/SPL/PDA views.
        let mut keys = self.keys(s, w);
        keys.push(extra);
        keys.push(self.wallets[signer].signer.pubkey());
        keys.push(self.wrong_token.pubkey());
        keys.push(self.recipient.pubkey());
        let before = self
            .fixture
            .rpc
            .multiple_accounts(
                &keys.iter().map(|key| key.to_bytes()).collect::<Vec<_>>(),
                latest.context_slot,
            )
            .unwrap();
        let simulated = self
            .fixture
            .rpc
            .simulate_transaction(packet.packet_bytes(), before.context_slot)
            .unwrap();
        let error = simulated.error.ok_or("expected_sbf_refusal")?;
        if error.value() != &json!({"InstructionError":[2,{"Custom":code}]}) {
            return Err("unexpected_sbf_error");
        }
        let after = self
            .fixture
            .rpc
            .multiple_accounts(
                &keys.iter().map(|key| key.to_bytes()).collect::<Vec<_>>(),
                before.context_slot,
            )
            .unwrap();
        if before.accounts != after.accounts {
            return Err("fault_readback_effect");
        }
        self.faults.insert(name.into());
        Ok(
            json!({"schema":MONEY_SCHEMA,"kind":"negative","name":name,"scenario_id":scenario.name,"wallet_id":w.to_string(),
            "evidence_class":"simulated","classification":"signed-SBF-simulation-refusal + finalized-account-readback-no-effect","instruction_index":"2","error_code":code.to_string(),
            "before_context_slot":before.context_slot.to_string(),"after_context_slot":after.context_slot.to_string(),"before_digest":account_digest(&before.accounts),"after_digest":account_digest(&after.accounts),
            "message_sha256":sha(&packet.transaction().message.serialize()),"signature_sha256":sha(packet.signature().as_ref()),"executed_failure":false}),
        )
    }
    fn handle(&mut self, request: &Value) -> MoneyResult<Value> {
        match field(request, "op")? {
            "public_genesis" => {
                closed(request, &["schema", "op"])?;
                if self.initialized {
                    return Err("already_initialized");
                }
                let artifact = self
                    .fixture
                    .node
                    .public_genesis()
                    .map_err(|_| "public_genesis_unavailable")?;
                let (path, byte_length, sha256) = (
                    artifact.path.clone(),
                    artifact.byte_length,
                    artifact.sha256.clone(),
                );
                Ok(
                    json!({"schema":MONEY_SCHEMA,"kind":"public_genesis","artifact_schema":"flashpoint.public-genesis/v1",
                    "path":path,"byte_length":byte_length.to_string(),"sha256":sha256,"genesis":self.fixture.genesis,"pins":self.pins()}),
                )
            }
            "money_init" => {
                closed(request, &["schema", "op"])?;
                self.init()
            }
            "money_counters" => {
                closed(request, &["schema", "op"])?;
                Ok(self.counters())
            }
            "rollback_cpi_probe" => {
                closed(request, &["schema", "op"])?;
                self.rollback_cpi_probe()
            }
            "money_snapshot" => {
                let alternate = if request.get("destination").is_some() {
                    closed(
                        request,
                        &["schema", "op", "scenario_id", "wallet_id", "destination"],
                    )?;
                    if field(request, "destination")? != "same_owner_alternate" {
                        return Err("destination_mode");
                    }
                    true
                } else {
                    closed(request, &["schema", "op", "scenario_id", "wallet_id"])?;
                    false
                };
                let (s, w) = self.selection(request)?;
                self.snapshot(s, w, alternate)
            }
            "money_readback" => {
                closed(
                    request,
                    &[
                        "schema",
                        "op",
                        "scenario_id",
                        "wallet_id",
                        "min_context_slot",
                    ],
                )?;
                let (s, w) = self.selection(request)?;
                let minimum = decimal(&request["min_context_slot"])?;
                Ok(self.readback(s, w, minimum))
            }
            "sign_only" => {
                closed(
                    request,
                    &[
                        "schema",
                        "op",
                        "scenario_id",
                        "wallet_id",
                        "operation_kind",
                        "wireBase64",
                        "message_sha256",
                    ],
                )?;
                let (s, w) = self.selection(request)?;
                self.sign(s, w, request)
            }
            "negative" => {
                closed(
                    request,
                    &["schema", "op", "name", "scenario_id", "wallet_id"],
                )?;
                let (s, w) = self.selection(request)?;
                self.negative(s, w, field(request, "name")?)
            }
            "admin" => {
                closed(request, &["schema", "op", "scenario_id", "action"])?;
                if !self.initialized {
                    return Err("not_initialized");
                }
                let name = field(request, "scenario_id")?;
                let s = self
                    .scenarios
                    .iter()
                    .position(|s| s.name == name)
                    .ok_or("scenario")?;
                self.admin(s, field(request, "action")?)
            }
            _ => Err("unknown_operation"),
        }
    }
}
fn checked_token(account: &Option<RpcAccount>, mint: Pubkey, owner: Pubkey) -> MoneyResult<()> {
    let account = account.as_ref().ok_or("native_token_missing")?;
    if account.owner != TOKEN.to_bytes()
        || account.executable
        || account.data.len() != 165
        || account.data[..32] != mint.to_bytes()
        || account.data[32..64] != owner.to_bytes()
        || account.data[108] != 1
    {
        return Err("native_token_destination");
    }
    Ok(())
}
fn decode<T: AccountDeserialize>(account: &Option<RpcAccount>, owner: Pubkey) -> MoneyResult<T> {
    let account = account.as_ref().ok_or("native_account_missing")?;
    if account.owner != owner.to_bytes() || account.executable {
        return Err("native_account_owner");
    }
    T::try_deserialize(&mut account.data.as_slice()).map_err(|_| "native_account_decode")
}
fn account_view(address: Pubkey, account: &Option<RpcAccount>, slot: u64) -> Value {
    account.as_ref().map(|a|json!({"address":address.to_string(),"owner":bs58::encode(a.owner).into_string(),"data":STANDARD.encode(&a.data),"executable":a.executable,
        "lamports":a.lamports.to_string(),"rentEpoch":a.rent_epoch.to_string(),"context_slot":slot.to_string()})).unwrap_or(Value::Null)
}
fn account_digest(accounts: &[Option<RpcAccount>]) -> String {
    let mut bytes = Vec::new();
    for account in accounts {
        match account {
            None => bytes.push(0),
            Some(a) => {
                bytes.push(1);
                bytes.extend(a.owner);
                bytes.extend(a.lamports.to_le_bytes());
                bytes.extend(a.rent_epoch.to_le_bytes());
                bytes.push(u8::from(a.executable));
                bytes.extend((a.data.len() as u64).to_le_bytes());
                bytes.extend(&a.data);
            }
        }
    }
    sha(&bytes)
}
fn money_server() {
    let mut fixture = MoneyFixture::new();
    emit(fixture.ready());
    let stdin = io::stdin();
    let mut input = stdin.lock();
    loop {
        let mut line = String::new();
        (&mut input).take(4097).read_line(&mut line).unwrap();
        if line.is_empty() {
            return;
        }
        if line.len() > 4096 || !line.ends_with('\n') {
            emit(json!({"schema":MONEY_SCHEMA,"kind":"refused","reason":"request_limit"}));
            return;
        }
        let request = money_request(&line);
        if let Ok(request) = &request {
            if request["op"] == "close" && closed(request, &["schema", "op"]).is_ok() {
                let dir = fixture.fixture.node.dir.clone();
                drop(fixture);
                emit(json!({"schema":MONEY_SCHEMA,"kind":"closed","cleanup":!dir.exists()}));
                return;
            }
        }
        let response = request
            .and_then(|request| fixture.handle(&request))
            .unwrap_or_else(
                |reason| json!({"schema":MONEY_SCHEMA,"kind":"refused","reason":reason}),
            );
        emit(response);
    }
}

#[cfg(test)]
mod money_guard_tests {
    use super::*;
    use solana_message::{v0, Message, VersionedMessage};

    fn fixture(version: usize) -> (VersionedTransaction, Pubkey, Vec<Instruction>, [u8; 32]) {
        let payer = Pubkey::new_from_array([1; 32]);
        let program = Pubkey::new_from_array([2; 32]);
        let a = Pubkey::new_from_array([3; 32]);
        let b = Pubkey::new_from_array([4; 32]);
        let instructions = vec![Instruction {
            program_id: program,
            accounts: vec![
                AccountMeta::new(payer, true),
                AccountMeta::new(a, false),
                AccountMeta::new(b, false),
                AccountMeta::new_readonly(program, false),
                AccountMeta::new(a, false),
            ],
            data: vec![5, 6, 7],
        }];
        let hash = [8; 32];
        let message = if version == 0 {
            VersionedMessage::Legacy(Message::new_with_blockhash(
                &instructions,
                Some(&payer),
                &hash.into(),
            ))
        } else {
            VersionedMessage::V0(
                v0::Message::try_compile(&payer, &instructions, &[], hash.into()).unwrap(),
            )
        };
        (
            VersionedTransaction {
                signatures: vec![Default::default()],
                message,
            },
            payer,
            instructions,
            hash,
        )
    }
    fn accepted(
        tx: &VersionedTransaction,
        payer: Pubkey,
        instructions: &[Instruction],
        hash: [u8; 32],
    ) -> MoneyResult<()> {
        let (_, decoded) = money_wire(&STANDARD.encode(bincode::serialize(tx).unwrap()))?;
        semantic_message(&decoded, payer, instructions, hash)
    }
    fn permute(tx: &mut VersionedTransaction) {
        let (keys, instructions) = match &mut tx.message {
            VersionedMessage::Legacy(m) => (&mut m.account_keys, &mut m.instructions),
            VersionedMessage::V0(m) => (&mut m.account_keys, &mut m.instructions),
        };
        keys.swap(1, 2);
        for instruction in instructions {
            for index in
                std::iter::once(&mut instruction.program_id_index).chain(&mut instruction.accounts)
            {
                if *index == 1 {
                    *index = 2;
                } else if *index == 2 {
                    *index = 1;
                }
            }
        }
    }

    fn native_account<T: AccountSerialize>(value: &T) -> Option<RpcAccount> {
        let mut data = Vec::new();
        value.try_serialize(&mut data).unwrap();
        Some(RpcAccount {
            owner: ID.to_bytes(),
            space: Some(data.len() as u64),
            data,
            executable: false,
            lamports: 100,
            rent_epoch: 0,
        })
    }

    fn repeat_buy_intent(referral: bool) -> (MoneyIntent, Pubkey) {
        let payer = Pubkey::new_from_array([21; 32]);
        let market_key = Pubkey::new_from_array([22; 32]);
        let referrer = Pubkey::new_from_array([23; 32]);
        let position_key = pda(&[state::seeds::POSITION, market_key.as_ref(), payer.as_ref()]);
        let accrual_key = pda(&[
            state::seeds::REFERRAL_ACCRUAL,
            market_key.as_ref(),
            referrer.as_ref(),
        ]);
        let market = state::Market {
            version: 1,
            status: 0,
            epoch: 7,
            ..Default::default()
        };
        let position = state::Position {
            version: 1,
            market: market_key,
            authority: payer,
            rent_refund_to: payer,
            buy_count: 1,
            settled: false,
            ..Default::default()
        };
        let accrual = state::ReferralAccrual {
            version: 1,
            market: market_key,
            referrer,
            amount: 500_000,
            ..Default::default()
        };
        let buy = ix(
            accounts::Buy {
                config: Pubkey::new_from_array([24; 32]),
                market: market_key,
                position: position_key,
                buyer: payer,
                buyer_token: Pubkey::new_from_array([25; 32]),
                vault: Pubkey::new_from_array([26; 32]),
                usdc_mint: Pubkey::new_from_array([27; 32]),
                token_program: TOKEN,
                referral_accrual: referral.then_some(accrual_key),
                event_authority: pda(&[b"__event_authority"]),
                program: ID,
            },
            instruction::Buy {
                outcome: 1,
                gross: 100_000_000,
                min_shares: 123_456_789,
                expected_epoch: 7,
                client_intent_id: [28; 16],
                referrer: referral.then_some(referrer),
            },
        );
        let keys = vec![
            market_key,
            position_key,
            payer,
            payer,
            payer,
            payer,
            accrual_key,
        ];
        let accounts = vec![
            native_account(&market),
            native_account(&position),
            None,
            None,
            None,
            None,
            referral.then(|| native_account(&accrual).unwrap()),
        ];
        let instructions = vec![buy];
        let repeat_buy_limit = captured_repeat_buy_limit("buy", 1, &keys, &accounts, &instructions);
        (
            MoneyIntent {
                snapshot: json!({"operation_kind":"buy","phase":"1"}),
                keys,
                accounts,
                instructions,
                repeat_buy_limit,
                blockhash: [29; 32],
                last_height: 100,
                expires: Instant::now() + Duration::from_secs(60),
                accepted: None,
            },
            payer,
        )
    }

    // Independent caller packet: literal CU values and the public native SDK,
    // rather than the fixture's optional-envelope production builder.
    fn repeat_buy_wire(
        version: usize,
        payer: Pubkey,
        intent: &MoneyIntent,
        limit: u32,
    ) -> VersionedTransaction {
        use solana_compute_budget_interface::ComputeBudgetInstruction as Budget;
        let mut instructions = vec![
            Budget::set_compute_unit_limit(limit),
            Budget::set_compute_unit_price(0),
        ];
        instructions.extend_from_slice(&intent.instructions);
        caller_wire(version, payer, &instructions, intent.blockhash)
    }

    fn caller_wire(
        version: usize,
        payer: Pubkey,
        instructions: &[Instruction],
        hash: [u8; 32],
    ) -> VersionedTransaction {
        VersionedTransaction {
            signatures: vec![Default::default()],
            message: if version == 0 {
                VersionedMessage::Legacy(Message::new_with_blockhash(
                    instructions,
                    Some(&payer),
                    &hash.into(),
                ))
            } else {
                VersionedMessage::V0(
                    v0::Message::try_compile(&payer, instructions, &[], hash.into()).unwrap(),
                )
            },
        }
    }

    fn accepted_repeat(
        tx: &VersionedTransaction,
        payer: Pubkey,
        intent: &MoneyIntent,
    ) -> MoneyResult<()> {
        let (_, decoded) = money_wire(&STANDARD.encode(bincode::serialize(tx).unwrap()))?;
        intent.semantic_message(&decoded, payer)
    }

    #[test]
    fn repeat_buy_cu_referrer_legacy_and_v0_accept_exact_envelope_and_raw() {
        let (intent, payer) = repeat_buy_intent(true);
        for version in 0..2 {
            let mut tx = repeat_buy_wire(version, payer, &intent, 1_280_000);
            assert_eq!(accepted_repeat(&tx, payer, &intent), Ok(()));
            permute(&mut tx);
            assert_eq!(accepted_repeat(&tx, payer, &intent), Ok(()));
            let raw = caller_wire(version, payer, &intent.instructions, intent.blockhash);
            assert_eq!(accepted_repeat(&raw, payer, &intent), Ok(()));
        }
    }

    #[test]
    fn repeat_buy_cu_no_referrer_legacy_and_v0_accept_exact_envelope_and_raw() {
        let (intent, payer) = repeat_buy_intent(false);
        for version in 0..2 {
            let mut tx = repeat_buy_wire(version, payer, &intent, 1_270_000);
            assert_eq!(accepted_repeat(&tx, payer, &intent), Ok(()));
            permute(&mut tx);
            assert_eq!(accepted_repeat(&tx, payer, &intent), Ok(()));
            let raw = caller_wire(version, payer, &intent.instructions, intent.blockhash);
            assert_eq!(accepted_repeat(&raw, payer, &intent), Ok(()));
        }
    }

    #[test]
    fn repeat_buy_cu_capture_eligibility_is_native_and_setup_stays_raw_only() {
        for referral in [false, true] {
            for mutation in 0..14 {
                let (mut intent, payer) = repeat_buy_intent(referral);
                match mutation {
                    0 => intent.snapshot["phase"] = json!("0"),
                    1 => intent.snapshot["operation_kind"] = json!("settle_position"),
                    2 => {
                        let mut position =
                            decode::<state::Position>(&intent.accounts[1], ID).unwrap();
                        position.buy_count = 0;
                        intent.accounts[1] = native_account(&position);
                    }
                    3 => {
                        let mut position =
                            decode::<state::Position>(&intent.accounts[1], ID).unwrap();
                        position.buy_count = 2;
                        intent.accounts[1] = native_account(&position);
                    }
                    4 => {
                        let mut position =
                            decode::<state::Position>(&intent.accounts[1], ID).unwrap();
                        position.settled = true;
                        intent.accounts[1] = native_account(&position);
                    }
                    5 => {
                        let mut market = decode::<state::Market>(&intent.accounts[0], ID).unwrap();
                        market.status = 1;
                        intent.accounts[0] = native_account(&market);
                    }
                    6 => intent.accounts[1] = None,
                    7 => intent.instructions.insert(
                        0,
                        ix(
                            accounts::OpenPosition {
                                payer,
                                market: intent.keys[0],
                                authority: payer,
                                position: intent.keys[1],
                                system_program: Pubkey::default(),
                            },
                            instruction::OpenPosition {},
                        ),
                    ),
                    8 => intent.instructions[0].data[0] ^= 1,
                    9 => intent.accounts[0].as_mut().unwrap().owner = [30; 32],
                    10 => intent.accounts[1].as_mut().unwrap().executable = true,
                    11..=13 if referral => {
                        if mutation == 11 {
                            intent.accounts[6] = None;
                        } else {
                            let mut accrual =
                                decode::<state::ReferralAccrual>(&intent.accounts[6], ID).unwrap();
                            if mutation == 12 {
                                accrual.referrer = Pubkey::new_from_array([31; 32]);
                            } else {
                                accrual.market = Pubkey::new_from_array([31; 32]);
                            }
                            intent.accounts[6] = native_account(&accrual);
                        }
                    }
                    _ => continue,
                }
                intent.repeat_buy_limit = captured_repeat_buy_limit(
                    intent.snapshot["operation_kind"].as_str().unwrap(),
                    intent.snapshot["phase"].as_str().unwrap().parse().unwrap(),
                    &intent.keys,
                    &intent.accounts,
                    &intent.instructions,
                );
                for version in 0..2 {
                    let expanded = repeat_buy_wire(
                        version,
                        payer,
                        &intent,
                        if referral { 1_280_000 } else { 1_270_000 },
                    );
                    assert!(
                        accepted_repeat(&expanded, payer, &intent).is_err(),
                        "capture mutation {mutation} referral {referral} version {version}"
                    );
                    let raw = caller_wire(version, payer, &intent.instructions, intent.blockhash);
                    assert_eq!(accepted_repeat(&raw, payer, &intent), Ok(()));
                }
                assert!(intent.accepted.is_none());
            }
        }
    }

    #[test]
    fn repeat_buy_cu_refuses_other_limits_price_order_accounts_and_extra_instructions() {
        use solana_compute_budget_interface::ComputeBudgetInstruction as Budget;
        for referral in [false, true] {
            let (intent, payer) = repeat_buy_intent(referral);
            let limit = if referral { 1_280_000 } else { 1_270_000 };
            let canonical = vec![
                Budget::set_compute_unit_limit(limit),
                Budget::set_compute_unit_price(0),
                intent.instructions[0].clone(),
            ];
            for mutation in 0..12 {
                let mut instructions = canonical.clone();
                match mutation {
                    0 => instructions[0] = Budget::set_compute_unit_limit(1_400_000),
                    1 => {
                        instructions[0] = Budget::set_compute_unit_limit(if referral {
                            1_270_000
                        } else {
                            1_280_000
                        })
                    }
                    2 => instructions[0] = Budget::set_compute_unit_limit(limit - 1),
                    3 => instructions[1] = Budget::set_compute_unit_price(1),
                    4 => instructions.swap(0, 1),
                    5 => {
                        instructions.remove(1);
                    }
                    6 => {
                        instructions.remove(0);
                    }
                    7 => instructions.insert(1, instructions[0].clone()),
                    8 => instructions.rotate_left(2),
                    9 => instructions[0]
                        .accounts
                        .push(AccountMeta::new_readonly(payer, false)),
                    10 => instructions.push(intent.instructions[0].clone()),
                    11 => instructions.push(transfer(payer, Pubkey::new_from_array([32; 32]), 1)),
                    _ => unreachable!(),
                }
                for version in 0..2 {
                    let tx = caller_wire(version, payer, &instructions, intent.blockhash);
                    assert!(
                        accepted_repeat(&tx, payer, &intent).is_err(),
                        "envelope mutation {mutation} referral {referral} version {version}"
                    );
                }
                assert!(intent.accepted.is_none());
            }
        }
    }

    #[test]
    fn repeat_buy_cu_still_binds_buy_payer_hash_full_keyset_and_roles() {
        for referral in [false, true] {
            let (intent, payer) = repeat_buy_intent(referral);
            for version in 0..2 {
                let tx = repeat_buy_wire(
                    version,
                    payer,
                    &intent,
                    if referral { 1_280_000 } else { 1_270_000 },
                );
                assert!(accepted_repeat(&tx, Pubkey::new_from_array([33; 32]), &intent).is_err());
                for mutation in 0..8 {
                    let mut mutant = tx.clone();
                    let (header, keys, compiled, hash) = match &mut mutant.message {
                        VersionedMessage::Legacy(m) => (
                            &mut m.header,
                            &mut m.account_keys,
                            &mut m.instructions,
                            &mut m.recent_blockhash,
                        ),
                        VersionedMessage::V0(m) => (
                            &mut m.header,
                            &mut m.account_keys,
                            &mut m.instructions,
                            &mut m.recent_blockhash,
                        ),
                    };
                    match mutation {
                        0 => compiled[2].data[8] ^= 1,
                        1 => compiled[2].accounts.swap(1, 2),
                        2 => compiled[2].program_id_index = 0,
                        3 => *hash = [34; 32].into(),
                        4 => {
                            keys.push(Pubkey::new_from_array([35; 32]));
                            header.num_readonly_unsigned_accounts += 1;
                        }
                        5 => keys[2] = keys[1],
                        6 => header.num_readonly_unsigned_accounts -= 1,
                        7 => header.num_readonly_signed_accounts = 1,
                        _ => unreachable!(),
                    }
                    assert!(
                        accepted_repeat(&mutant, payer, &intent).is_err(),
                        "native mutation {mutation} referral {referral} version {version}"
                    );
                }
                assert!(intent.accepted.is_none());
            }
        }
    }
    #[test]
    fn legacy_and_v0_allow_semantic_same_role_order_and_preserve_duplicates() {
        for version in 0..2 {
            let (mut tx, payer, instructions, hash) = fixture(version);
            assert!(accepted(&tx, payer, &instructions, hash).is_ok());
            permute(&mut tx);
            assert!(accepted(&tx, payer, &instructions, hash).is_ok());
            let got = &tx.message.instructions()[0];
            assert_eq!(got.accounts.len(), 5);
            assert_eq!(got.accounts[1], got.accounts[4]);
        }
    }
    #[test]
    fn full_keyset_requested_header_program_sentinel_order_and_data_are_bound() {
        for version in 0..2 {
            let (tx, payer, instructions, hash) = fixture(version);
            for mutation in 0..9 {
                let mut mutant = tx.clone();
                let (header, keys, compiled) = match &mut mutant.message {
                    VersionedMessage::Legacy(m) => {
                        (&mut m.header, &mut m.account_keys, &mut m.instructions)
                    }
                    VersionedMessage::V0(m) => {
                        (&mut m.header, &mut m.account_keys, &mut m.instructions)
                    }
                };
                match mutation {
                    0 => {
                        keys.push(Pubkey::new_from_array([9; 32]));
                        header.num_readonly_unsigned_accounts += 1;
                    }
                    1 => keys[2] = keys[1],
                    2 => header.num_readonly_unsigned_accounts = 0, // includes requested writable program; no demotion hides it
                    3 => header.num_readonly_signed_accounts = 1,
                    4 => compiled[0].program_id_index = 1,
                    5 => compiled[0].accounts[3] = 1, // optional sentinel is the exact program identity
                    6 => compiled[0].accounts.swap(1, 2),
                    7 => compiled[0].data[0] ^= 1,
                    8 => compiled.push(compiled[0].clone()),
                    _ => unreachable!(),
                }
                assert!(
                    accepted(&mutant, payer, &instructions, hash).is_err(),
                    "mutation {mutation} version {version}"
                );
            }
        }
    }
    #[test]
    fn extra_transfer_compute_budget_signer_and_lifetime_refuse() {
        let (tx, payer, instructions, hash) = fixture(0);
        for extra in [
            transfer(payer, Pubkey::new_from_array([10; 32]), 1),
            solana_compute_budget_interface::ComputeBudgetInstruction::set_compute_unit_limit(
                1_400_000,
            ),
        ] {
            let mut changed = instructions.clone();
            changed.push(extra);
            let mutant = VersionedTransaction {
                signatures: vec![Default::default()],
                message: VersionedMessage::Legacy(Message::new_with_blockhash(
                    &changed,
                    Some(&payer),
                    &hash.into(),
                )),
            };
            assert!(accepted(&mutant, payer, &instructions, hash).is_err());
        }
        assert!(accepted(&tx, Pubkey::new_from_array([11; 32]), &instructions, hash).is_err());
        assert!(accepted(&tx, payer, &instructions, [12; 32]).is_err());
    }
    #[test]
    fn bounded_framing_rejects_hostile_vectors_signature_trailing_and_alt() {
        let (tx, _, _, _) = fixture(0);
        let bytes = bincode::serialize(&tx).unwrap();
        for bytes in [
            vec![255, 255, 3],
            vec![129, 0],
            vec![128, 128, 128],
            vec![1; 1233],
            {
                let mut b = bytes.clone();
                b.push(0);
                b
            },
            {
                let mut b = bytes.clone();
                b[1] = 1;
                b
            },
        ] {
            assert!(money_wire(&STANDARD.encode(bytes)).is_err());
        }
        let text = STANDARD.encode(&bytes);
        assert!(money_wire(text.trim_end_matches('=')).is_err());
        let (mut tx, _, _, _) = fixture(1);
        if let VersionedMessage::V0(m) = &mut tx.message {
            m.address_table_lookups.push(v0::MessageAddressTableLookup {
                account_key: Pubkey::new_from_array([13; 32]),
                writable_indexes: vec![0],
                readonly_indexes: vec![],
            });
        }
        assert!(money_wire(&STANDARD.encode(bincode::serialize(&tx).unwrap())).is_err());
    }
    #[test]
    fn closed_decoded_protocol_and_canonical_u64_are_enforced() {
        assert_eq!(
            money_request("{\"op\":\"money_init\",\"\\u006fp\":\"money_init\"}").unwrap_err(),
            "duplicate_field"
        );
        assert!(money_request("{\"op\":{\"nested\":\"x\"}}").is_err());
        assert!(money_request("{\"op\":\"x\"} trailing").is_err());
        assert!(closed(
            &json!({"schema":MONEY_SCHEMA,"op":"money_init","amount":"1"}),
            &["schema", "op"]
        )
        .is_err());
        assert_eq!(decimal(&json!("18446744073709551615")).unwrap(), u64::MAX);
        for value in [
            json!(0),
            json!(""),
            json!("00"),
            json!("+1"),
            json!("1e0"),
            json!("18446744073709551616"),
        ] {
            assert!(decimal(&value).is_err());
        }
    }
    #[test]
    fn fixed_tolerance_ceil_is_exact_at_rounding_and_u128_overflow_edges() {
        for (shares, want) in [
            (0, 0),
            (1, 1),
            (50, 49),
            (51, 50),
            (9999, 9800),
            (10000, 9800),
            (10001, 9801),
            (
                u128::MAX,
                333_476_719_582_519_694_194_107_115_283_132_847_226,
            ),
        ] {
            assert_eq!(minimum_2pct(shares), want);
        }
    }
    #[test]
    fn admin_void_requires_paused_native_state() {
        let mut fixture = MoneyFixture::new();
        let validator_dir = fixture.fixture.node.dir.clone();
        eprintln!(
            "admin VOID control owned_validator={}",
            validator_dir.display()
        );
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            fixture
                .handle(&json!({"schema":MONEY_SCHEMA,"op":"money_init"}))
                .unwrap();
            let scenario = fixture.scenarios[5].clone();
            assert_eq!(scenario.name, "void_false_premise");
            let keys = [
                scenario.market.to_bytes(),
                scenario.terms.active_slot_pda().unwrap().0.to_bytes(),
                fixture.fixture.admin.pubkey().to_bytes(),
            ];
            let before = fixture.fixture.rpc.multiple_accounts(&keys, 1).unwrap();
            assert_eq!(
                fixture.fixture.market(scenario.market).status,
                state::status::OPEN
            );
            assert!(before.accounts[1].is_some());
            let counters = fixture.counters();
            let mut request = json!({"schema":MONEY_SCHEMA,"op":"admin","scenario_id":"void_false_premise","action":"void"});
            assert_eq!(fixture.handle(&request), Err("admin_state_or_action"));
            assert_eq!(
                fixture
                    .fixture
                    .rpc
                    .multiple_accounts(&keys, 1)
                    .unwrap()
                    .accounts,
                before.accounts
            );
            assert_eq!(
                fixture.fixture.market(scenario.market).status,
                state::status::OPEN
            );
            assert_eq!(fixture.counters(), counters);

            let submissions = fixture.admin_submissions;
            request["action"] = json!("pause");
            let paused = fixture.handle(&request).unwrap();
            assert_eq!(paused["kind"], "admin");
            assert_eq!(paused["status"], state::status::PAUSED);
            assert_eq!(fixture.admin_submissions, submissions + 1);
            request["action"] = json!("void");
            let terminal = fixture.handle(&request).unwrap();
            assert_eq!(terminal["kind"], "admin");
            assert_eq!(terminal["status"], state::status::VOID);
            assert_eq!(
                fixture.fixture.market(scenario.market).status,
                state::status::VOID
            );
            assert_eq!(fixture.admin_submissions, submissions + 2);
            let after = fixture.fixture.rpc.multiple_accounts(&keys, 1).unwrap();
            assert!(after.accounts[1].is_none(), "VOID closes native ActiveSlot");
            let counters = fixture.counters();
            assert_eq!(fixture.handle(&request), Err("admin_state_or_action"));
            assert_eq!(
                fixture
                    .fixture
                    .rpc
                    .multiple_accounts(&keys, 1)
                    .unwrap()
                    .accounts,
                after.accounts
            );
            assert_eq!(fixture.counters(), counters);

            request["scenario_id"] = json!("equalizer_yes");
            request["action"] = json!("pause");
            fixture.handle(&request).unwrap();
            let winner = fixture.scenarios[0].market;
            assert_eq!(fixture.fixture.market(winner).status, state::status::PAUSED);
            let before = fixture.fixture.account(winner);
            let counters = fixture.counters();
            request["action"] = json!("void");
            assert_eq!(fixture.handle(&request), Err("admin_state_or_action"));
            assert_eq!(fixture.fixture.account(winner), before);
            assert_eq!(fixture.counters(), counters);
        }));
        drop(fixture);
        assert!(!validator_dir.exists(), "owned native validator cleanup");
        eprintln!("admin VOID control owned_validator_cleanup=true");
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    }

    #[test]
    fn readback_includes_global_referral_intent_from_the_selected_scenario() {
        let mut fixture = MoneyFixture::new();
        let signature = [14; 64];
        fixture.intents.insert(
            (0, 2, "claim_referral", 0),
            MoneyIntent {
                snapshot: Value::Null,
                keys: vec![],
                accounts: vec![],
                instructions: vec![],
                repeat_buy_limit: None,
                blockhash: [0; 32],
                last_height: 0,
                expires: Instant::now(),
                accepted: Some((vec![], Value::Null, signature)),
            },
        );
        // The referral operation has one global generation, independently of
        // the caller's corpus scenario. Unknown signature status stays null.
        let readback = fixture.readback(4, 2, 1);
        assert_eq!(
            readback["signature_observations"].as_array().unwrap().len(),
            1
        );
        assert_eq!(
            readback["signature_observations"][0]["signature_sha256"],
            sha(&signature)
        );
        assert!(readback["signature_observations"][0]["status"].is_null());
    }

    fn original_probe(now: Instant) -> RollbackProbe {
        RollbackProbe {
            keys: vec![],
            accounts: vec![Some(RpcAccount {
                owner: [7; 32],
                data: vec![1, 2, 3],
                executable: false,
                lamports: 100,
                rent_epoch: 9,
                space: Some(3),
            })],
            pins: json!({"elf_sha256":"original"}),
            min_slot: 1,
            last_height: 100,
            expires: now + Duration::from_secs(60),
            response: Some(
                json!({"wireBase64":"original", "signature":"original", "cached":false}),
            ),
            signs: 1,
            consumed: false,
        }
    }

    #[test]
    fn rollback_probe_original_is_cached_only_inside_both_finite_lifetimes() {
        let now = Instant::now();
        let mut probe = original_probe(now);
        let accounts = probe.accounts.clone();
        let pins = probe.pins.clone();
        let cached = probe
            .cached(now + Duration::from_secs(59), 100, &accounts, &pins)
            .unwrap();
        assert_eq!(cached["wireBase64"], "original");
        assert_eq!(cached["signature"], "original");
        assert_eq!(cached["cached"], true);
        assert_eq!(probe.signs, 1);
        for (time, height) in [(now + Duration::from_secs(60), 100), (now, 101)] {
            let mut probe = original_probe(now);
            assert_eq!(
                probe.cached(time, height, &accounts, &pins).unwrap_err(),
                "probe_expired"
            );
            assert!(probe.consumed);
            assert_eq!(
                probe.cached(now, 1, &accounts, &pins).unwrap_err(),
                "probe_consumed"
            );
            assert_eq!(probe.signs, 1);
        }
    }

    #[test]
    fn rollback_probe_account_pin_drift_and_tombstones_never_restore_original() {
        let now = Instant::now();
        for mutation in 0..4 {
            let mut probe = original_probe(now);
            let mut accounts = probe.accounts.clone();
            let mut pins = probe.pins.clone();
            match mutation {
                0 => accounts[0].as_mut().unwrap().lamports += 1,
                1 => accounts[0].as_mut().unwrap().data[0] += 1,
                2 => accounts[0] = None,
                _ => pins["elf_sha256"] = json!("replacement"),
            }
            assert_eq!(
                probe.cached(now, 1, &accounts, &pins).unwrap_err(),
                "probe_drift"
            );
            assert!(probe.consumed);
            let original_accounts = probe.accounts.clone();
            let original_pins = probe.pins.clone();
            assert_eq!(
                probe
                    .cached(now, 1, &original_accounts, &original_pins)
                    .unwrap_err(),
                "probe_consumed"
            );
        }
        for signs in [0, 2] {
            let mut probe = original_probe(now);
            probe.signs = signs;
            let accounts = probe.accounts.clone();
            let pins = probe.pins.clone();
            assert_eq!(
                probe.cached(now, 1, &accounts, &pins).unwrap_err(),
                "probe_consumed"
            );
            assert!(probe.consumed);
        }
    }

    #[test]
    fn rollback_probe_request_has_no_caller_selected_packet_inputs() {
        assert!(closed(
            &json!({"schema":MONEY_SCHEMA,"op":"rollback_cpi_probe"}),
            &["schema", "op"]
        )
        .is_ok());
        for name in [
            "scenario_id",
            "wallet_id",
            "wireBase64",
            "message_sha256",
            "amount",
            "instructions",
            "keys",
        ] {
            let mut request = json!({"schema":MONEY_SCHEMA,"op":"rollback_cpi_probe"});
            request[name] = json!("caller input");
            assert_eq!(
                closed(&request, &["schema", "op"]).unwrap_err(),
                "closed_fields"
            );
        }
        assert_eq!(money_request("{\"schema\":\"flashpoint.fp003.money/v1\",\"op\":\"rollback_cpi_probe\",\"\\u006fp\":\"rollback_cpi_probe\"}").unwrap_err(), "duplicate_field");
    }
}

#[cfg(test)]
mod controlled_history_profile_tests {
    use super::*;

    #[test]
    fn money_fixture_selects_owned_run_history_for_the_production_launcher() {
        assert_eq!(
            MoneyFixture::history_profile(),
            LedgerHistoryProfile::OwnedRun
        );
    }
}
