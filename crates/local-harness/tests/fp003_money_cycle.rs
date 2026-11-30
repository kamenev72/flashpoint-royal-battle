//! Independent native localhost protocol and decoded-account money corpus.
use anchor_lang::{
    AccountDeserialize, AnchorDeserialize, Discriminator, InstructionData, ToAccountMetas,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use flashpoint_keeper::rpc::{Commitment, LoopbackRpc, RpcAccount, RpcError};
use market_client::{accounts, instruction, state, ID};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use solana_instruction::Instruction;
use solana_message::{v0, Message, VersionedMessage};
use solana_pubkey::Pubkey;
use solana_transaction::versioned::VersionedTransaction;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    time::{Duration, Instant},
};
const SCHEMA: &str = "flashpoint.fp003.money/v1";
struct Server {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Server {
    fn start() -> (Self, Value) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_web_fixture"))
            .arg("--money-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let mut server = Self {
            child,
            input,
            output,
        };
        let ready = server.read();
        (server, ready)
    }
    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        assert!(
            !line.is_empty(),
            "money protocol must return one JSON response while service is active"
        );
        serde_json::from_str(&line).unwrap()
    }
    fn request(&mut self, mut value: Value) -> Value {
        value["schema"] = json!(SCHEMA);
        writeln!(self.input, "{value}").unwrap();
        self.input.flush().unwrap();
        self.read()
    }
    fn snapshot(&mut self, scenario: &str, wallet: usize) -> Value {
        let value = self.request(
            json!({"op":"money_snapshot","scenario_id":scenario,"wallet_id":wallet.to_string()}),
        );
        assert_eq!(value["kind"], "snapshot", "{value}");
        assert_eq!(value["operationKinds"], json!([value["operation_kind"]]));
        let intent = value["clientIntentId"].as_str().unwrap();
        assert_eq!(intent.len(), 32);
        assert!(intent
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')));
        value
    }
    fn admin(&mut self, scenario: &str, action: &str) -> Value {
        let value = self.request(json!({"op":"admin","scenario_id":scenario,"action":action}));
        assert_eq!(value["kind"], "admin", "{value}");
        value
    }
    fn sign(&mut self, snapshot: &Value, tx: &VersionedTransaction) -> Value {
        self.request(json!({"op":"sign_only","scenario_id":snapshot["scenario_id"],"wallet_id":snapshot["wallet_id"],
            "operation_kind":snapshot["operation_kind"],"wireBase64":STANDARD.encode(bincode::serialize(tx).unwrap()),
            "message_sha256":format!("{:x}", Sha256::digest(tx.message.serialize()))}))
    }
    fn close(&mut self) {
        assert_eq!(self.request(json!({"op":"close"}))["cleanup"], true);
        assert!(self.child.wait().unwrap().success());
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        // Give the existing fixture/validator owner its normal close path even
        // when an assertion unwinds. Never kill a foreign process.
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = writeln!(self.input, "{{\"schema\":\"{SCHEMA}\",\"op\":\"close\"}}");
            let _ = self.input.flush();
            let mut response = String::new();
            let _ = self.output.read_line(&mut response);
        }
        let _ = self.child.wait();
    }
}
#[test]
fn protocol_is_closed_and_startup_precedes_bootstrap() {
    let (mut server, ready) = Server::start();
    assert_eq!(ready["schema"], SCHEMA);
    assert_eq!(ready["kind"], "ready");
    assert!(
        ready["context_slot"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            >= 1
    );
    let program_data = STANDARD
        .decode(ready["programData"]["data"].as_str().unwrap())
        .unwrap();
    let elf = std::fs::read(
        std::path::Path::new(&std::env::var("SBF_OUT_DIR").unwrap()).join("flashpoint_market.so"),
    )
    .unwrap();
    assert!(
        elf.len() > 65_536,
        "startup must admit the actual public ProgramData beyond the default RPC limit"
    );
    assert_eq!(&program_data[45..], elf);
    assert_eq!(
        ready["programData"]["owner"],
        "BPFLoaderUpgradeab1e11111111111111111111111"
    );
    assert_eq!(ready["programData"]["executable"], false);
    assert_eq!(ready["census"]["accounts"].as_array().unwrap().len(), 0);
    assert_eq!(
        server.request(json!({"op":"money_init","extra":true}))["kind"],
        "refused"
    );
    assert_eq!(
        server.request(json!({"op":"money_counters"}))["admin_submissions"],
        "0"
    );
    writeln!(
        server.input,
        "{{\"schema\":\"{SCHEMA}\",\"op\":\"money_init\",\"\\u006fp\":\"money_init\"}}"
    )
    .unwrap();
    server.input.flush().unwrap();
    assert_eq!(server.read()["kind"], "refused");
    assert_eq!(
        server.request(json!({"op":"money_counters"}))["admin_submissions"],
        "0"
    );
    server.close();
}

fn address(value: &Value, field: &str) -> Pubkey {
    value[field].as_str().unwrap().parse().unwrap()
}
fn ix<A: ToAccountMetas, D: InstructionData>(accounts: A, data: D) -> Instruction {
    Instruction {
        program_id: ID,
        accounts: accounts.to_account_metas(None),
        data: data.data(),
    }
}
fn pda(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &ID).0
}
fn native_account(rpc: &LoopbackRpc, address: Pubkey, minimum: u64) -> RpcAccount {
    rpc.multiple_accounts(&[address.to_bytes()], minimum)
        .unwrap()
        .accounts
        .remove(0)
        .unwrap()
}
fn native<T: AccountDeserialize>(rpc: &LoopbackRpc, address: Pubkey, minimum: u64) -> T {
    let account = native_account(rpc, address, minimum);
    assert_eq!(account.owner, ID.to_bytes());
    assert!(!account.executable);
    T::try_deserialize(&mut account.data.as_slice()).unwrap()
}
fn token(rpc: &LoopbackRpc, address: Pubkey, mint: Pubkey, minimum: u64) -> u64 {
    let account = native_account(rpc, address, minimum);
    assert_eq!(
        account.owner,
        "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
            .parse::<Pubkey>()
            .unwrap()
            .to_bytes()
    );
    assert_eq!(account.data.len(), 165);
    assert_eq!(&account.data[..32], mint.as_ref());
    u64::from_le_bytes(account.data[64..72].try_into().unwrap())
}
fn unsigned(
    snapshot: &Value,
    instructions: &[Instruction],
    version: usize,
) -> VersionedTransaction {
    let hash = bs58::decode(snapshot["blockhash"].as_str().unwrap())
        .into_vec()
        .unwrap();
    let hash: [u8; 32] = hash.try_into().unwrap();
    let payer = address(snapshot, "buyer");
    let message = if version % 2 == 0 {
        VersionedMessage::Legacy(Message::new_with_blockhash(
            instructions,
            Some(&payer),
            &hash.into(),
        ))
    } else {
        VersionedMessage::V0(
            v0::Message::try_compile(&payer, instructions, &[], hash.into()).unwrap(),
        )
    };
    VersionedTransaction {
        signatures: vec![Default::default()],
        message,
    }
}
fn permute_writable_keys(tx: &mut VersionedTransaction) {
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
fn buy_instructions(snapshot: &Value) -> (Vec<Instruction>, u128) {
    let market_bytes = STANDARD
        .decode(snapshot["preState"]["market"]["data"].as_str().unwrap())
        .unwrap();
    let market = state::Market::try_deserialize(&mut market_bytes.as_slice()).unwrap();
    let outcome = snapshot["outcome"].as_u64().unwrap() as u8;
    let own = market.outcomes[usize::from(outcome)];
    // Test-local fixed-corpus arithmetic; no callable Rust quote API exists.
    let shares = curve_math::quote(curve_math::QuoteInput {
        total_micro: market.reserve_r,
        own_micro: own.r,
        supply_q64: own.s,
        price_q64: own.p,
        net_micro: 98_000_000,
        alpha_q64: market.alpha_q64,
    })
    .unwrap()
    .quantity_q64;
    let minimum = shares / 10_000 * 9_800 + (shares % 10_000 * 9_800).div_ceil(10_000);
    let buyer = address(snapshot, "buyer");
    let market_address = address(snapshot, "market");
    let mut instructions = Vec::new();
    if snapshot["preState"]["position"].is_null() {
        instructions.push(ix(
            accounts::OpenPosition {
                payer: buyer,
                market: market_address,
                authority: buyer,
                position: address(snapshot, "position"),
                system_program: Pubkey::default(),
            },
            instruction::OpenPosition {},
        ));
    }
    if snapshot["referrer"].is_string() && snapshot["preState"]["referralAccrual"].is_null() {
        instructions.push(ix(
            accounts::OpenReferralAccrual {
                payer: buyer,
                market: market_address,
                referrer: address(snapshot, "referrer"),
                referral_accrual: address(snapshot, "referralAccrual"),
                system_program: Pubkey::default(),
            },
            instruction::OpenReferralAccrual {},
        ));
    }
    let text = snapshot["clientIntentId"].as_str().unwrap();
    let intent: [u8; 16] = (0..16)
        .map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    instructions.push(ix(
        accounts::Buy {
            config: address(snapshot, "config"),
            market: market_address,
            position: address(snapshot, "position"),
            buyer,
            buyer_token: address(snapshot, "buyerToken"),
            vault: address(snapshot, "vault"),
            usdc_mint: address(snapshot, "mint"),
            token_program: "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
                .parse()
                .unwrap(),
            referral_accrual: snapshot["referralAccrual"]
                .as_str()
                .map(|s| s.parse().unwrap()),
            event_authority: pda(&[b"__event_authority"]),
            program: ID,
        },
        instruction::Buy {
            outcome,
            gross: 100_000_000,
            min_shares: minimum,
            expected_epoch: market.epoch,
            client_intent_id: intent,
            referrer: snapshot["referrer"].as_str().map(|s| s.parse().unwrap()),
        },
    ));
    (instructions, shares)
}
fn operation(snapshot: &Value) -> Vec<Instruction> {
    let token_program = "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        .parse()
        .unwrap();
    match snapshot["operation_kind"].as_str().unwrap() {
        "buy" => buy_instructions(snapshot).0,
        "settle_position" => vec![ix(
            accounts::SettlePosition {
                config: address(snapshot, "config"),
                market: address(snapshot, "market"),
                position: address(snapshot, "position"),
                authority: address(snapshot, "buyer"),
                vault: address(snapshot, "vault"),
                destination: address(
                    snapshot,
                    if snapshot.get("settlementDestination").is_some() {
                        "settlementDestination"
                    } else {
                        "buyerToken"
                    },
                ),
                usdc_mint: address(snapshot, "mint"),
                token_program,
                event_authority: pda(&[b"__event_authority"]),
                program: ID,
            },
            instruction::SettlePosition {},
        )],
        "claim_referral" => vec![market_client::claim_referral(
            accounts::ClaimReferral {
                config: address(snapshot, "config"),
                referrer_ledger: address(snapshot, "referrerLedger"),
                referrer: address(snapshot, "buyer"),
                referral_vault: address(snapshot, "referralVault"),
                recipient: address(snapshot, "referralRecipient"),
                usdc_mint: address(snapshot, "mint"),
                token_program,
                event_authority: pda(&[b"__event_authority"]),
                program: ID,
            },
            10_000_000,
        )],
        other => panic!("unexpected operation {other}"),
    }
}
fn wait(rpc: &LoopbackRpc, signature: [u8; 64]) -> u64 {
    let start = Instant::now();
    loop {
        if let Some(Some(row)) = rpc
            .signature_statuses(&[signature])
            .unwrap()
            .statuses
            .first()
        {
            if row.commitment == Some(Commitment::Finalized) {
                assert!(row.error.is_none());
                let receipt = rpc
                    .finalized_transaction_details(&signature)
                    .unwrap()
                    .unwrap();
                assert!(receipt.error.is_none());
                assert_eq!(receipt.slot, row.slot);
                return row.slot;
            }
        }
        assert!(
            start.elapsed() < Duration::from_secs(180),
            "native finality timeout"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}
fn execute(server: &mut Server, rpc: &LoopbackRpc, snapshot: &Value, version: usize) -> u64 {
    let mut tx = unsigned(snapshot, &operation(snapshot), version);
    permute_writable_keys(&mut tx);
    let signed = server.sign(snapshot, &tx);
    assert_eq!(signed["kind"], "signed", "{signed}");
    let cached = server.sign(snapshot, &tx);
    assert_eq!(cached["cached"], true);
    assert_eq!(cached["wireBase64"], signed["wireBase64"]);
    // A distinct canonical wire with identical role/account semantics remains
    // refused once this operation generation has accepted its original bytes.
    let equivalent = unsigned(snapshot, &operation(snapshot), version);
    assert_eq!(
        server.sign(snapshot, &equivalent)["reason"],
        "original_wire_bound"
    );
    let wire = STANDARD
        .decode(signed["wireBase64"].as_str().unwrap())
        .unwrap();
    let tx: VersionedTransaction = bincode::deserialize(&wire).unwrap();
    tx.verify_and_hash_message().unwrap();
    let signature: [u8; 64] = tx.signatures[0].as_ref().try_into().unwrap();
    assert_eq!(
        rpc.send_transaction(
            &wire,
            snapshot["minContextSlot"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap()
        )
        .unwrap(),
        signature
    );
    let slot = wait(rpc, signature);
    let readback = server.request(json!({"op":"money_readback","scenario_id":snapshot["scenario_id"],"wallet_id":snapshot["wallet_id"],"min_context_slot":slot.to_string()}));
    assert_eq!(readback["kind"], "readback");
    assert!(
        readback["context_slot"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            >= slot
    );
    let signature_digest = format!("{:x}", Sha256::digest(signature));
    assert!(
        readback["signature_observations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["signature_sha256"] == signature_digest
                && row["status"]["finalized"] == true
                && row["status"]["error"].is_null()),
        "readback must include this operation's exact signature digest"
    );
    for view in readback["accounts"]
        .as_object()
        .unwrap()
        .values()
        .filter(|view| !view.is_null())
    {
        let account = native_account(rpc, address(view, "address"), slot);
        assert_eq!(
            STANDARD.decode(view["data"].as_str().unwrap()).unwrap(),
            account.data
        );
        assert_eq!(address(view, "owner").to_bytes(), account.owner);
        assert_eq!(view["executable"].as_bool().unwrap(), account.executable);
        assert_eq!(
            view["lamports"].as_str().unwrap().parse::<u64>().unwrap(),
            account.lamports
        );
    }
    if snapshot["scenario_id"] == "equalizer_yes" || snapshot["operation_kind"] == "claim_referral"
    {
        let keys = readback["accounts"]
            .as_object()
            .unwrap()
            .values()
            .filter(|view| !view.is_null())
            .map(|view| address(view, "address").to_bytes())
            .collect::<Vec<_>>();
        let before = rpc.multiple_accounts(&keys, slot).unwrap();
        // The existing transport keeps preflight enabled. An already applied
        // immutable packet may therefore refuse against the new program state;
        // the original native receipt and unchanged accounts own reconciliation.
        match rpc.send_transaction(&wire, slot) {
            Ok(receipt) => assert_eq!(receipt, signature),
            Err(RpcError::Remote(-32002)) => eprintln!("native original-byte resend preflight refusal; existing finalized receipt retained"),
            other => panic!("unexpected native original-byte resend: {other:?}"),
        }
        assert_eq!(wait(rpc, signature), slot);
        let after = rpc.multiple_accounts(&keys, before.context_slot).unwrap();
        assert_eq!(
            before.accounts, after.accounts,
            "original-byte resend must have no second native effect"
        );
    }
    slot
}
fn fault(server: &mut Server, scenario: &str, wallet: usize, name: &str, code: u64) {
    let result = server.request(
        json!({"op":"negative","scenario_id":scenario,"wallet_id":wallet.to_string(),"name":name}),
    );
    assert_eq!(result["kind"], "negative", "{result}");
    assert_eq!(result["name"], name);
    assert_eq!(result["error_code"], code.to_string());
    assert_eq!(result["instruction_index"], "2");
    assert_eq!(
        result["classification"],
        "signed-SBF-simulation-refusal + finalized-account-readback-no-effect"
    );
    assert_eq!(result["before_digest"], result["after_digest"]);
    assert!(
        result["after_context_slot"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            >= result["before_context_slot"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
    );
    assert_eq!(result["executed_failure"], false);
}

#[test]
fn open_resolve_refuses_before_submission_and_preserves_service_and_accounts() {
    let (mut server, ready) = Server::start();
    let rpc = LoopbackRpc::new(ready["rpc"].as_str().unwrap(), Default::default()).unwrap();
    let init = server.request(json!({"op":"money_init"}));
    assert_eq!(init["kind"], "initialized");
    let snapshot = server.snapshot("equalizer_yes", 0);
    let keys = [
        "market",
        "config",
        "mint",
        "vault",
        "buyer",
        "buyerToken",
        "referrerLedger",
        "referralVault",
        "referralRecipient",
    ]
    .map(|name| address(&snapshot, name).to_bytes());
    let before = rpc.multiple_accounts(&keys, 1).unwrap();
    let counters_before = server.request(json!({"op":"money_counters"}));
    assert_eq!(counters_before["admin_submissions"], "14");
    let refused =
        server.request(json!({"op":"admin","scenario_id":"equalizer_yes","action":"resolve"}));
    assert_eq!(refused["kind"], "refused");
    assert_eq!(refused["reason"], "admin_state_or_action");
    assert_eq!(
        server.request(json!({"op":"money_counters"})),
        counters_before
    );
    let after = rpc.multiple_accounts(&keys, before.context_slot).unwrap();
    assert_eq!(before.accounts, after.accounts);
    let still_open = server.snapshot("equalizer_yes", 0);
    assert_eq!(
        still_open, snapshot,
        "refused action must not replace the pending intent"
    );
    server.close();
}

#[test]
fn native_six_market_money_corpus_and_thirteen_signed_refusals() {
    let (mut server, ready) = Server::start();
    let rpc = LoopbackRpc::new(ready["rpc"].as_str().unwrap(), Default::default()).unwrap();
    assert_eq!(
        bs58::encode(rpc.genesis_hash().unwrap()).into_string(),
        ready["genesis"]
    );
    assert_eq!(ready["program"], ID.to_string());
    let elf = std::fs::read(
        std::path::Path::new(&std::env::var("SBF_OUT_DIR").unwrap()).join("flashpoint_market.so"),
    )
    .unwrap();
    assert_eq!(
        ready["pins"]["elf_sha256"],
        format!("{:x}", Sha256::digest(elf))
    );
    assert_eq!(
        ready["pins"]["fixture_sha256"],
        format!(
            "{:x}",
            Sha256::digest(std::fs::read(env!("CARGO_BIN_EXE_web_fixture")).unwrap())
        )
    );
    let init = server.request(json!({"op":"money_init"}));
    assert_eq!(init["kind"], "initialized", "{init}");
    assert_eq!(
        server.request(json!({"op":"money_init"}))["reason"],
        "already_initialized"
    );
    let mint = address(&init, "mint");
    assert_eq!(init["wallets"].as_array().unwrap().len(), 3);
    for wallet in init["wallets"].as_array().unwrap() {
        assert_eq!(
            token(&rpc, address(wallet, "token"), mint, 1),
            2_000_000_000
        );
        assert_eq!(
            &native_account(&rpc, address(wallet, "token"), 1).data[32..64],
            address(wallet, "address").as_ref()
        );
        assert_eq!(
            native_account(&rpc, address(wallet, "address"), 1).lamports,
            100_000_000
        );
    }
    let specs: [(&str, u8, [usize; 3], Option<u8>); 6] = [
        ("equalizer_yes", 2, [0, 1, 1], Some(0)),
        ("equalizer_no", 2, [1, 0, 0], Some(1)),
        ("next_goal_a", 3, [0, 1, 2], Some(0)),
        ("next_goal_b", 3, [1, 2, 0], Some(1)),
        ("next_goal_none", 3, [2, 0, 1], Some(2)),
        ("void_false_premise", 2, [0, 1, 0], None),
    ];
    assert_eq!(init["scenarios"].as_array().unwrap().len(), 6);
    let expired_snapshot = server.snapshot("next_goal_none", 2);
    let mut market_keys = std::collections::BTreeSet::new();
    let mut zero_settlements = 0;
    for (index, (scenario, k, outcomes, winner)) in specs.into_iter().enumerate() {
        let row = &init["scenarios"][index];
        assert_eq!(row["scenario_id"], scenario);
        assert_eq!(row["k"], k);
        assert_eq!(row["outcomes"], json!(outcomes));
        assert!(market_keys.insert(address(row, "market")));
        assert_eq!(
            row["nativeTerms"]["original_terms"]["canonical_hex"]
                .as_str()
                .unwrap()
                .len(),
            186
        );
        for wallet in 0..3 {
            let mut previous_shares = 0;
            for repeat in 0..2 {
                let snapshot = server.snapshot(scenario, wallet);
                assert_eq!(snapshot["operation_kind"], "buy");
                assert_eq!(snapshot["gross"], "100000000");
                assert_eq!(snapshot["phase"], repeat.to_string());
                let stale = (index == 0 && wallet == 0 && repeat == 0)
                    .then(|| server.snapshot(scenario, 2));
                let before = token(&rpc, address(&snapshot, "buyerToken"), mint, 1);
                let (_, shares) = buy_instructions(&snapshot);
                // Altering a valid generated monetary argument must refuse
                // without consuming the pending intent or RAM signing count.
                let mut mutant = operation(&snapshot);
                let last = mutant.last_mut().unwrap();
                last.data[9] ^= 1;
                assert_eq!(
                    server.sign(
                        &snapshot,
                        &unsigned(&snapshot, &mutant, index + wallet + repeat)
                    )["kind"],
                    "refused"
                );
                let slot = execute(&mut server, &rpc, &snapshot, index + wallet + repeat);
                if let Some(stale) = stale {
                    assert_eq!(
                        server.sign(&stale, &unsigned(&stale, &operation(&stale), 0))["reason"],
                        "snapshot_drift"
                    );
                }
                let position: state::Position = native(&rpc, address(&snapshot, "position"), slot);
                assert_eq!(position.market, address(&snapshot, "market"));
                assert_eq!(position.authority, address(&snapshot, "buyer"));
                assert_eq!(position.rent_refund_to, address(&snapshot, "buyer"));
                assert_eq!(position.buy_count, repeat as u32 + 1);
                assert_eq!(position.gross_paid, 100_000_000 * (repeat as u64 + 1));
                assert_eq!(
                    position.cashback_accrued,
                    if wallet < 2 {
                        500_000 * (repeat as u64 + 1)
                    } else {
                        0
                    }
                );
                assert!(!position.settled);
                assert_eq!(position.shares[outcomes[wallet]], previous_shares + shares);
                assert_eq!(
                    position
                        .shares
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i != outcomes[wallet])
                        .map(|(_, q)| *q)
                        .sum::<u128>(),
                    0
                );
                previous_shares += shares;
                assert_eq!(
                    before - token(&rpc, address(&snapshot, "buyerToken"), mint, slot),
                    100_000_000
                );
            }
        }
        let market: state::Market = native(&rpc, address(row, "market"), 1);
        assert_eq!(market.status, state::status::OPEN);
        assert_eq!(
            (
                market.buy_count,
                market.total_gross,
                market.reserve_r,
                market.fee_locked
            ),
            (6, 600_000_000, 588_000_000, 12_000_000)
        );
        assert_eq!(
            (market.cashback_accrued, market.referral_accrued),
            (2_000_000, 2_000_000)
        );
        assert_eq!(token(&rpc, address(row, "vault"), mint, 1), 600_000_000);
        if index == 0 {
            fault(&mut server, scenario, 0, "money.paused_signed_buy", 6400);
        } else {
            server.admin(scenario, "pause");
        }
        server.admin(scenario, if winner.is_some() { "resolve" } else { "void" });
        assert!(rpc
            .multiple_accounts(&[address(row, "activeSlot").to_bytes()], 1)
            .unwrap()
            .accounts[0]
            .is_none());
        if index == 0 {
            for (name, code) in [
                ("money.position_wrong_recipient", 6603),
                ("money.position_wrong_mint", 6604),
                ("money.position_wrong_authority", 2006),
            ] {
                fault(&mut server, scenario, 0, name, code);
            }
        }
        let terminal: state::Market = native(&rpc, address(row, "market"), 1);
        assert_eq!(
            terminal.status,
            if winner.is_some() {
                state::status::RESOLVED
            } else {
                state::status::VOID
            }
        );
        if let Some(winner) = winner {
            assert_eq!(terminal.winning_outcome, winner);
            assert!(terminal.s_winner > 0);
        } else {
            assert_eq!(terminal.void_reason, 2);
        }
        for wallet in 0..3 {
            let snapshot = server.snapshot(scenario, wallet);
            assert_eq!(snapshot["operation_kind"], "settle_position");
            let position: state::Position = native(&rpc, address(&snapshot, "position"), 1);
            let expected = if let Some(winner) = winner {
                u64::try_from(
                    u128::from(terminal.r_final) * position.shares[usize::from(winner)]
                        / terminal.s_winner,
                )
                .unwrap()
                    + position.cashback_accrued
            } else {
                position.gross_paid
            };
            let before = token(&rpc, address(&snapshot, "buyerToken"), mint, 1);
            let vault_before = token(&rpc, address(&snapshot, "vault"), mint, 1);
            let event_before: state::Market = native(&rpc, address(&snapshot, "market"), 1);
            let slot = execute(&mut server, &rpc, &snapshot, index + wallet);
            let settled: state::Position = native(&rpc, address(&snapshot, "position"), slot);
            assert!(settled.settled);
            assert_eq!(settled.shares, position.shares);
            assert_eq!(
                token(&rpc, address(&snapshot, "buyerToken"), mint, slot) - before,
                expected
            );
            assert_eq!(
                vault_before - token(&rpc, address(&snapshot, "vault"), mint, slot),
                expected
            );
            let after: state::Market = native(&rpc, address(&snapshot, "market"), slot);
            assert_eq!(after.event_seq, event_before.event_seq + 1);
            assert_eq!(
                after.paid_refunds - event_before.paid_refunds,
                if winner.is_none() { 200_000_000 } else { 0 }
            );
            assert_eq!(
                after.paid_cashback - event_before.paid_cashback,
                if winner.is_some() {
                    position.cashback_accrued
                } else {
                    0
                }
            );
            assert_eq!(
                after.paid_winnings - event_before.paid_winnings,
                if winner.is_some() {
                    expected - position.cashback_accrued
                } else {
                    0
                }
            );
            if expected == 0 {
                zero_settlements += 1;
            }
            if index == 0 && wallet == 0 {
                fault(
                    &mut server,
                    scenario,
                    wallet,
                    "money.position_repeat_settle",
                    6601,
                );
            }
        }
        if winner.is_some() {
            let vault_before = token(&rpc, address(row, "vault"), mint, 1);
            let referral_before = token(&rpc, address(&init, "referralVault"), mint, 1);
            server.admin(scenario, "sweep_referral");
            assert_eq!(
                vault_before - token(&rpc, address(row, "vault"), mint, 1),
                2_000_000
            );
            assert_eq!(
                token(&rpc, address(&init, "referralVault"), mint, 1) - referral_before,
                2_000_000
            );
            let ledger: state::ReferrerLedger = native(&rpc, address(&init, "referrerLedger"), 1);
            assert_eq!(ledger.balance, (index as u64 + 1) * 2_000_000);
            assert_eq!(ledger.claimed_total, 0);
            let accrual_address = pda(&[
                state::seeds::REFERRAL_ACCRUAL,
                address(row, "market").as_ref(),
                address(&init["wallets"][2], "address").as_ref(),
            ]);
            let accrual: state::ReferralAccrual = native(&rpc, accrual_address, 1);
            assert_eq!(accrual.amount, 2_000_000);
            assert!(accrual.swept);
            if index == 0 {
                fault(
                    &mut server,
                    scenario,
                    2,
                    "money.referral_repeat_sweep",
                    6801,
                );
            }
            if index == 0 {
                let bound = expired_snapshot["lastValidBlockHeight"]
                    .as_str()
                    .unwrap()
                    .parse::<u64>()
                    .unwrap();
                let start = Instant::now();
                while rpc.block_height(1).unwrap() <= bound {
                    assert!(
                        start.elapsed() < Duration::from_secs(180),
                        "native blockhash expiry bound"
                    );
                    std::thread::sleep(Duration::from_millis(100));
                }
                assert_eq!(
                    server.sign(
                        &expired_snapshot,
                        &unsigned(&expired_snapshot, &operation(&expired_snapshot), 1)
                    )["reason"],
                    "snapshot_expired"
                );
            }
            if index == 3 {
                fault(
                    &mut server,
                    scenario,
                    2,
                    "money.referral_ledger_below_threshold",
                    6901,
                );
            }
        } else {
            fault(&mut server, scenario, 2, "money.void_sweep", 6800);
            let after: state::Market = native(&rpc, address(row, "market"), 1);
            assert_eq!(
                (
                    after.paid_refunds,
                    after.paid_cashback,
                    after.referral_swept
                ),
                (600_000_000, 0, 0)
            );
            assert_eq!(token(&rpc, address(row, "vault"), mint, 1), 0);
        }
    }
    assert_eq!(zero_settlements, 5);
    for (name, code) in [
        ("money.referral_amount_below_threshold", 6900),
        ("money.referral_overbalance", 6901),
        ("money.referral_wrong_mint", 6903),
        ("money.referral_wrong_authority", 2006),
    ] {
        fault(&mut server, "next_goal_none", 2, name, code);
    }
    let claim = server.snapshot("next_goal_none", 2);
    assert_eq!(claim["operation_kind"], "claim_referral");
    assert_eq!(claim["referralAmount"], "10000000");
    let recipient = address(&claim, "referralRecipient");
    let recipient_account = native_account(&rpc, recipient, 1);
    assert_ne!(
        &recipient_account.data[32..64],
        address(&claim, "buyer").as_ref()
    );
    let before = token(&rpc, recipient, mint, 1);
    execute(&mut server, &rpc, &claim, 1);
    assert_eq!(token(&rpc, recipient, mint, 1) - before, 10_000_000);
    assert_eq!(token(&rpc, address(&init, "referralVault"), mint, 1), 0);
    let ledger: state::ReferrerLedger = native(&rpc, address(&init, "referrerLedger"), 1);
    assert_eq!(
        (ledger.balance, ledger.claimed_total, ledger.seq),
        (0, 10_000_000, 1)
    );
    fault(
        &mut server,
        "next_goal_none",
        2,
        "money.referral_repeat",
        6901,
    );
    let counters = server.request(json!({"op":"money_counters"}));
    for (key, want) in [
        ("actual_buys", "36"),
        ("actual_positions", "18"),
        ("actual_settlements", "18"),
        ("actual_referral_claims", "1"),
        ("ram_signs", "55"),
        ("fault_signs", "13"),
    ] {
        assert_eq!(counters[key], want, "{counters}");
    }
    assert_eq!(counters["fault_ids"].as_array().unwrap().len(), 13);
    eprintln!("FP003 simulated native corpus n=6 wallets=3 buys=36 positions=18 settlements=18 signed_refusals=13 counters={counters}");
    server.close();
}

#[test]
fn provider_delta_public_genesis_is_stable_bounded_and_owned_until_drop() {
    let (mut server, ready) = Server::start();
    let before = server.request(json!({"op":"money_counters"}));
    assert_eq!(
        server.request(json!({"op":"public_genesis","path":"/unused"}))["kind"],
        "refused"
    );
    let artifact = server.request(json!({"op":"public_genesis"}));
    assert_eq!(artifact["kind"], "public_genesis", "{artifact}");
    assert_eq!(artifact["schema"], SCHEMA);
    assert_eq!(artifact["artifact_schema"], "flashpoint.public-genesis/v1");
    assert_eq!(artifact["genesis"], ready["genesis"]);
    assert_eq!(artifact["pins"], ready["pins"]);
    let path = std::path::PathBuf::from(artifact["path"].as_str().unwrap());
    assert!(path.is_absolute());
    let metadata = std::fs::symlink_metadata(&path).unwrap();
    assert!(metadata.is_file() && !metadata.file_type().is_symlink());
    assert!(metadata.permissions().readonly());
    assert!(metadata.len() > 0 && metadata.len() <= 4 * 1024 * 1024);
    assert_eq!(artifact["byte_length"], metadata.len().to_string());
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(artifact["sha256"], format!("{:x}", Sha256::digest(&bytes)));
    assert_eq!(server.request(json!({"op":"public_genesis"})), artifact);
    assert_eq!(server.request(json!({"op":"money_counters"})), before);
    assert_eq!(
        server.request(json!({"op":"money_init"}))["kind"],
        "initialized"
    );
    assert_eq!(
        server.request(json!({"op":"public_genesis"}))["reason"],
        "already_initialized"
    );
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    server.close();
    assert!(
        !path.exists(),
        "public artifact is removed by its validator owner"
    );
}

fn admin_event<T: AnchorDeserialize + Discriminator>(rpc: &LoopbackRpc, response: &Value) -> T {
    let signature: [u8; 64] = bs58::decode(response["signature"].as_str().unwrap())
        .into_vec()
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(
        response["signature_sha256"],
        format!("{:x}", Sha256::digest(signature))
    );
    let slot = wait(rpc, signature);
    let receipt = rpc
        .transaction_receipt(&signature, &Commitment::Finalized)
        .unwrap()
        .unwrap();
    assert_eq!(receipt["slot"], slot);
    assert!(receipt["meta"]["err"].is_null());
    let keys = receipt["transaction"]["message"]["accountKeys"]
        .as_array()
        .unwrap();
    let events = receipt["meta"]["innerInstructions"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["instructions"].as_array().unwrap())
        .filter_map(|inner| {
            if keys[inner["programIdIndex"].as_u64().unwrap() as usize] != ID.to_string() {
                return None;
            }
            let bytes = bs58::decode(inner["data"].as_str().unwrap())
                .into_vec()
                .unwrap();
            if !bytes.starts_with(anchor_lang::event::EVENT_IX_TAG_LE) {
                return None;
            }
            assert_eq!(inner["stackHeight"], 2);
            assert_eq!(&bytes[8..16], T::DISCRIMINATOR);
            Some(T::try_from_slice(&bytes[16..]).unwrap())
        })
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 1, "one authenticated native event CPI");
    events.into_iter().next().unwrap()
}

#[test]
fn provider_delta_admin_actions_have_native_events_and_independent_effects() {
    let (mut server, ready) = Server::start();
    let rpc = LoopbackRpc::new(ready["rpc"].as_str().unwrap(), Default::default()).unwrap();
    let init = server.request(json!({"op":"money_init"}));
    assert_eq!(init["kind"], "initialized");
    let snapshot = server.snapshot("equalizer_yes", 0);
    let market_key = address(&snapshot, "market");
    let config: state::Config = native(&rpc, address(&snapshot, "config"), 1);
    let mint = address(&snapshot, "mint");
    let assert_refused = |server: &mut Server, action: &str, extra: bool| {
        let before = rpc
            .multiple_accounts(
                &[
                    market_key.to_bytes(),
                    config.treasury_destination.to_bytes(),
                    address(&snapshot, "vault").to_bytes(),
                ],
                1,
            )
            .unwrap();
        let counters = server.request(json!({"op":"money_counters"}));
        let mut request = json!({"op":"admin","scenario_id":"equalizer_yes","action":action});
        if extra {
            request[match action {
                "resume" => "expected_lifecycle_seq",
                "admission_extend" => "new_deadline_slot",
                _ => "amount",
            }] = json!("1");
        }
        assert_eq!(server.request(request)["kind"], "refused");
        assert_eq!(server.request(json!({"op":"money_counters"})), counters);
        assert_eq!(
            rpc.multiple_accounts(
                &[
                    market_key.to_bytes(),
                    config.treasury_destination.to_bytes(),
                    address(&snapshot, "vault").to_bytes()
                ],
                before.context_slot
            )
            .unwrap()
            .accounts,
            before.accounts
        );
    };
    for action in ["resume", "admission_extend", "treasury_withdraw"] {
        assert_refused(&mut server, action, false);
    }
    server.admin("equalizer_yes", "pause");
    let paused: state::Market = native(&rpc, market_key, 1);
    assert_refused(&mut server, "treasury_withdraw", false);
    assert_refused(&mut server, "resume", true);
    let response = server.admin("equalizer_yes", "resume");
    let event: flashpoint_market::events::Resumed = admin_event(&rpc, &response);
    let resumed: state::Market = native(&rpc, market_key, event.envelope.slot);
    assert_eq!(resumed.status, state::status::OPEN);
    assert_eq!(
        (resumed.epoch, resumed.lifecycle_seq, resumed.event_seq),
        (
            paused.epoch + 1,
            paused.lifecycle_seq + 1,
            paused.event_seq + 1
        )
    );
    assert_eq!(
        (
            event.envelope.market,
            event.envelope.event_seq,
            event.new_epoch
        ),
        (market_key, resumed.event_seq, resumed.epoch)
    );
    let buy = server.snapshot("equalizer_yes", 0);
    execute(&mut server, &rpc, &buy, 0);
    server.admin("equalizer_yes", "pause");
    let before: state::Market = native(&rpc, market_key, 1);
    let before_slot = rpc.slot(1).unwrap();
    assert_refused(&mut server, "admission_extend", true);
    let response = server.admin("equalizer_yes", "admission_extend");
    let event: flashpoint_market::events::AdmissionExtended = admin_event(&rpc, &response);
    let extended: state::Market = native(&rpc, market_key, event.envelope.slot);
    assert_eq!(extended.status, state::status::PAUSED);
    assert_eq!(
        (extended.epoch, extended.lifecycle_seq, extended.event_seq),
        (before.epoch, before.lifecycle_seq, before.event_seq + 1)
    );
    assert_eq!(event.slot, extended.admission_deadline_slot);
    assert!(event.slot >= before_slot + 100_000 && event.slot <= event.envelope.slot + 100_000);
    assert_eq!(
        (event.envelope.market, event.envelope.event_seq),
        (market_key, extended.event_seq)
    );
    server.admin("equalizer_yes", "resolve");
    for action in ["resume", "admission_extend"] {
        assert_refused(&mut server, action, false);
    }
    assert_refused(&mut server, "treasury_withdraw", true);
    let before: state::Market = native(&rpc, market_key, 1);
    let treasury_before = token(&rpc, config.treasury_destination, mint, 1);
    assert_eq!(
        &native_account(&rpc, config.treasury_destination, 1).data[32..64],
        config.admin.as_ref()
    );
    let vault_before = token(&rpc, address(&snapshot, "vault"), mint, 1);
    let response = server.admin("equalizer_yes", "treasury_withdraw");
    let event: flashpoint_market::events::TreasuryWithdrawn = admin_event(&rpc, &response);
    let after: state::Market = native(&rpc, market_key, event.envelope.slot);
    assert_eq!(
        (
            event.destination,
            event.amount,
            event.envelope.market,
            event.envelope.event_seq
        ),
        (
            config.treasury_destination,
            1,
            market_key,
            before.event_seq + 1
        )
    );
    assert_eq!(
        (
            after.status,
            after.epoch,
            after.lifecycle_seq,
            after.treasury_withdrawn
        ),
        (
            before.status,
            before.epoch,
            before.lifecycle_seq,
            before.treasury_withdrawn + 1
        )
    );
    assert_eq!(
        token(&rpc, config.treasury_destination, mint, event.envelope.slot),
        treasury_before + 1
    );
    assert_eq!(
        token(&rpc, address(&snapshot, "vault"), mint, event.envelope.slot),
        vault_before - 1
    );
    let counters = server.request(json!({"op":"money_counters"}));
    assert_eq!(counters["admin_submissions"], "20");
    assert_eq!(counters["ram_signs"], "1");
    server.close();
}

#[test]
fn provider_delta_alternate_settlement_replaces_unsigned_but_never_accepted_wire() {
    let (mut server, ready) = Server::start();
    let rpc = LoopbackRpc::new(ready["rpc"].as_str().unwrap(), Default::default()).unwrap();
    assert_eq!(
        server.request(json!({"op":"money_init"}))["kind"],
        "initialized"
    );
    let alternate_request = |wallet: &str| json!({"op":"money_snapshot","scenario_id":"equalizer_yes","wallet_id":wallet,"destination":"same_owner_alternate"});
    for wallet in ["0", "1", "2"] {
        assert_eq!(server.request(alternate_request(wallet))["kind"], "refused");
    }
    let buy = server.snapshot("equalizer_yes", 0);
    assert!(buy.get("settlementDestination").is_none());
    execute(&mut server, &rpc, &buy, 0);
    server.admin("equalizer_yes", "pause");
    server.admin("equalizer_yes", "resolve");
    let original = server.snapshot("equalizer_yes", 0);
    let old_wire = unsigned(&original, &operation(&original), 0);
    for request in [
        json!({"op":"money_snapshot","scenario_id":"equalizer_yes","wallet_id":"0","destination":"unknown"}),
        json!({"op":"money_snapshot","scenario_id":"equalizer_yes","wallet_id":"0","destination":"same_owner_alternate","address":original["buyerToken"]}),
        alternate_request("1"),
    ] {
        assert_eq!(server.request(request)["kind"], "refused");
    }
    let alternate = server.request(alternate_request("0"));
    assert_eq!(alternate["kind"], "snapshot", "{alternate}");
    assert_eq!(alternate["buyerToken"], original["buyerToken"]);
    for name in ["buyerToken", "referralRecipient"] {
        for field in ["address", "owner", "data"] {
            assert_eq!(
                alternate["preState"][name][field],
                original["preState"][name][field]
            );
        }
    }
    assert_eq!(
        alternate["settlementDestination"],
        alternate["referralRecipient"]
    );
    assert_ne!(alternate["settlementDestination"], alternate["buyerToken"]);
    let mint = address(&alternate, "mint");
    let destination = address(&alternate, "settlementDestination");
    assert_eq!(
        &native_account(&rpc, destination, 1).data[32..64],
        address(&alternate, "buyer").as_ref()
    );
    let destination_before = token(&rpc, destination, mint, 1);
    let original_before = token(&rpc, address(&alternate, "buyerToken"), mint, 1);
    assert_eq!(server.sign(&original, &old_wire)["kind"], "refused");
    let wire = unsigned(&alternate, &operation(&alternate), 1);
    let signed = server.sign(&alternate, &wire);
    assert_eq!(signed["kind"], "signed", "{signed}");
    assert_eq!(
        server.request(json!({"op":"money_counters"}))["ram_signs"],
        "2"
    );
    assert_eq!(
        server
            .request(json!({"op":"money_snapshot","scenario_id":"equalizer_yes","wallet_id":"0"}))
            ["reason"],
        "original_wire_bound"
    );
    assert_eq!(server.request(alternate_request("0")), alternate);
    let cached = server.sign(&alternate, &wire);
    assert_eq!(cached["cached"], true);
    assert_eq!(cached["wireBase64"], signed["wireBase64"]);
    assert_eq!(
        server.request(json!({"op":"money_counters"}))["ram_signs"],
        "2"
    );
    let signature: [u8; 64] = bs58::decode(signed["signature"].as_str().unwrap())
        .into_vec()
        .unwrap()
        .try_into()
        .unwrap();
    let signed_bytes = STANDARD
        .decode(signed["wireBase64"].as_str().unwrap())
        .unwrap();
    assert_eq!(rpc.send_transaction(&signed_bytes, 1).unwrap(), signature);
    let slot = wait(&rpc, signature);
    let position: state::Position = native(&rpc, address(&alternate, "position"), slot);
    assert!(position.settled);
    let settlement: flashpoint_market::events::Settled = admin_event(&rpc, &signed);
    assert!(settlement.winnings + settlement.cashback > 0);
    assert_eq!(
        token(&rpc, destination, mint, slot) - destination_before,
        settlement.winnings + settlement.cashback
    );
    assert_eq!(
        token(&rpc, address(&alternate, "buyerToken"), mint, slot),
        original_before
    );
    let readback = server.request(json!({"op":"money_readback","scenario_id":"equalizer_yes","wallet_id":"0","min_context_slot":slot.to_string()}));
    for name in ["buyerToken", "referralRecipient"] {
        assert_eq!(
            STANDARD
                .decode(readback["accounts"][name]["data"].as_str().unwrap())
                .unwrap(),
            native_account(&rpc, address(&alternate, name), slot).data
        );
    }
    let after = rpc
        .multiple_accounts(
            &[
                destination.to_bytes(),
                address(&alternate, "buyerToken").to_bytes(),
                address(&alternate, "position").to_bytes(),
            ],
            slot,
        )
        .unwrap();
    let _ = rpc.send_transaction(&signed_bytes, slot);
    assert_eq!(wait(&rpc, signature), slot);
    assert_eq!(
        rpc.multiple_accounts(
            &[
                destination.to_bytes(),
                address(&alternate, "buyerToken").to_bytes(),
                address(&alternate, "position").to_bytes()
            ],
            slot
        )
        .unwrap()
        .accounts,
        after.accounts
    );
    assert_eq!(
        server.sign(&alternate, &wire)["wireBase64"],
        signed["wireBase64"]
    );
    assert_eq!(server.request(alternate_request("0")), alternate);
    assert_eq!(
        server
            .request(json!({"op":"money_snapshot","scenario_id":"equalizer_yes","wallet_id":"0"}))
            ["reason"],
        "original_wire_bound"
    );
    server.close();
}

#[test]
fn provider_delta_rollback_probe_is_fixed_signed_cached_and_simulated_only() {
    // Removing the fixed producer, weakening its phase check or returning a
    // fresh packet after drift must fail this independent native control.
    let (mut server, ready) = Server::start();
    let request = json!({"op":"rollback_cpi_probe"});
    assert_eq!(server.request(request.clone())["kind"], "refused");
    let initialized = server.request(json!({"op":"money_init"}));
    assert_eq!(initialized["kind"], "initialized");
    assert_eq!(server.request(request.clone())["kind"], "refused");
    let rpc = LoopbackRpc::new(ready["rpc"].as_str().unwrap(), Default::default()).unwrap();
    let first = server.snapshot("equalizer_yes", 0);
    let first_slot = execute(&mut server, &rpc, &first, 0);
    let before_counters = server.request(json!({"op":"money_counters"}));
    for extra in [
        "scenario_id",
        "wallet_id",
        "wireBase64",
        "amount",
        "instructions",
    ] {
        let mut mutant = request.clone();
        mutant[extra] = json!("0");
        assert_eq!(server.request(mutant)["kind"], "refused");
    }
    writeln!(server.input, "{{\"schema\":\"{SCHEMA}\",\"op\":\"rollback_cpi_probe\",\"\\u006fp\":\"rollback_cpi_probe\"}}").unwrap();
    server.input.flush().unwrap();
    assert_eq!(server.read()["reason"], "duplicate_field");
    let probe = server.request(request.clone());
    assert_eq!(probe["kind"], "rollback_cpi_probe", "{probe}");
    let expected_keys = [
        "schema",
        "kind",
        "scenario_id",
        "wallet_id",
        "rpc",
        "genesis",
        "program",
        "pins",
        "preState",
        "prestate_sha256",
        "minContextSlot",
        "blockhash",
        "lastValidBlockHeight",
        "wireBase64",
        "signature",
        "message_sha256",
        "packet_sha256",
        "signature_sha256",
        "signature_length",
        "cached",
        "expected_instruction_index",
        "expected_error_code",
    ];
    assert_eq!(
        probe
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>(),
        expected_keys.into_iter().collect()
    );
    assert_eq!(probe["schema"], SCHEMA);
    assert_eq!(probe["scenario_id"], "equalizer_yes");
    assert_eq!(probe["wallet_id"], "0");
    assert_eq!(probe["rpc"], ready["rpc"]);
    assert_eq!(probe["genesis"], ready["genesis"]);
    assert_eq!(probe["program"], ID.to_string());
    assert_eq!(probe["pins"], ready["pins"]);
    assert_eq!(probe["cached"], false);
    assert_eq!(probe["expected_instruction_index"], "3");
    assert_eq!(probe["expected_error_code"], "6404");
    assert_eq!(probe["signature_length"], "64");
    let minimum = probe["minContextSlot"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert!(minimum >= first_slot);
    let height = probe["lastValidBlockHeight"]
        .as_str()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert!(height >= rpc.block_height(minimum).unwrap());
    let wire = STANDARD
        .decode(probe["wireBase64"].as_str().unwrap())
        .unwrap();
    assert!(wire.len() <= 1232);
    let tx: VersionedTransaction = bincode::deserialize(&wire).unwrap();
    tx.verify_and_hash_message().unwrap();
    assert_eq!(tx.signatures.len(), 1);
    assert_eq!(
        bs58::encode(tx.signatures[0].as_ref()).into_string(),
        probe["signature"]
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(tx.signatures[0].as_ref())),
        probe["signature_sha256"]
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(&wire)),
        probe["packet_sha256"]
    );
    assert_eq!(
        format!("{:x}", Sha256::digest(tx.message.serialize())),
        probe["message_sha256"]
    );
    let VersionedMessage::Legacy(message) = &tx.message else {
        panic!("fixed native legacy builder required")
    };
    assert_eq!(message.header.num_required_signatures, 1);
    assert_eq!(message.account_keys[0], address(&first, "buyer"));
    assert_eq!(message.recent_blockhash.to_string(), probe["blockhash"]);
    assert_eq!(message.instructions.len(), 4);
    let compute: Pubkey = "ComputeBudget111111111111111111111111111111"
        .parse()
        .unwrap();
    assert_eq!(
        message.account_keys[message.instructions[0].program_id_index as usize],
        compute
    );
    assert_eq!(
        message.account_keys[message.instructions[1].program_id_index as usize],
        compute
    );
    assert_eq!(
        message.instructions[0].data,
        [vec![2], 1_400_000u32.to_le_bytes().to_vec()].concat()
    );
    assert_eq!(
        message.instructions[1].data,
        [vec![3], 0u64.to_le_bytes().to_vec()].concat()
    );
    let buys = message.instructions[2..]
        .iter()
        .map(|i| {
            assert_eq!(message.account_keys[i.program_id_index as usize], ID);
            assert_eq!(&i.data[..8], instruction::Buy::DISCRIMINATOR);
            instruction::Buy::deserialize(&mut &i.data[8..]).unwrap()
        })
        .collect::<Vec<_>>();
    for buy in &buys {
        assert_eq!(buy.outcome, 0);
        assert_eq!(buy.gross, 100_000_000);
        assert_eq!(buy.expected_epoch, 0);
        assert_eq!(buy.referrer, Some(address(&first, "referrer")));
    }
    assert_eq!(buys[0].min_shares, 3_543_250_601_678_130_674_402);
    assert_eq!(buys[1].min_shares, u128::MAX);
    assert_eq!(buys[0].client_intent_id, [250; 16]);
    assert_eq!(buys[1].client_intent_id, [251; 16]);
    let market: state::Market = native(&rpc, address(&first, "market"), minimum);
    assert_eq!(
        (
            market.status,
            market.k,
            market.epoch,
            market.lifecycle_seq,
            market.event_seq,
            market.buy_count
        ),
        (0, 2, 0, 0, 2, 1)
    );
    assert_eq!(
        (market.reserve_r, market.fee_locked),
        (98_000_000, 2_000_000)
    );
    let own = market.outcomes[0];
    let native_quote = curve_math::quote(curve_math::QuoteInput {
        total_micro: market.reserve_r,
        own_micro: own.r,
        supply_q64: own.s,
        price_q64: own.p,
        net_micro: 98_000_000,
        alpha_q64: market.alpha_q64,
    })
    .unwrap();
    assert_eq!(native_quote.quantity_q64, 196u128 << 64);
    eprintln!(
        "F4 native current quote_q64={} signed canonical minimum_2pct={} intents=fa*16,fb*16",
        native_quote.quantity_q64, buys[0].min_shares
    );
    let position: state::Position = native(&rpc, address(&first, "position"), minimum);
    assert_eq!(
        (position.buy_count, position.gross_paid, position.settled),
        (1, 100_000_000, false)
    );
    let keys = probe["preState"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| address(v, "address").to_bytes())
        .collect::<Vec<_>>();
    let before = rpc.multiple_accounts(&keys, minimum).unwrap();
    for view in probe["preState"].as_object().unwrap().values() {
        let account = native_account(&rpc, address(view, "address"), minimum);
        assert_eq!(
            STANDARD.decode(view["data"].as_str().unwrap()).unwrap(),
            account.data
        );
        assert_eq!(address(view, "owner").to_bytes(), account.owner);
        assert_eq!(
            view["lamports"].as_str().unwrap().parse::<u64>().unwrap(),
            account.lamports
        );
    }
    let simulated = rpc.simulate_transaction(&wire, minimum).unwrap();
    assert_eq!(
        simulated.error.unwrap().value(),
        &json!({"InstructionError":[3,{"Custom":6404}]})
    );
    let after = rpc
        .multiple_accounts(&keys, simulated.context_slot)
        .unwrap();
    assert_eq!(
        before.accounts, after.accounts,
        "signed simulation must have no account or payer fee effect"
    );
    eprintln!("F4 evidence_class=simulated n=1 exact InstructionError[3,Custom6404]; finalized readback unchanged; no authenticated CPI/finalized failure claim");
    let mut cached = server.request(request.clone());
    assert_eq!(cached["cached"], true);
    cached["cached"] = json!(false);
    assert_eq!(cached, probe);
    assert_eq!(
        server.request(json!({"op":"money_counters"})),
        before_counters
    );
    let repeat = server.snapshot("equalizer_yes", 0);
    execute(&mut server, &rpc, &repeat, 0);
    assert_eq!(server.request(request.clone())["reason"], "probe_drift");
    assert_eq!(server.request(request.clone())["reason"], "probe_consumed");
    server.admin("equalizer_yes", "pause");
    assert_eq!(server.request(request)["kind"], "refused");
    server.close();
}
