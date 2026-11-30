//! CP4 market-ELF parity for every committed alpha=2 and quote-budget scenario ID.
//! Each row seeds its own pre-buy state; repeated raw inputs still execute separately.

use std::{collections::HashSet, fmt::Debug, str::FromStr};

use anchor_lang::{
    AccountDeserialize, AccountSerialize, AnchorDeserialize, Discriminator, InstructionData,
    ToAccountMetas,
};
use curve_math::{Quote, QuoteInput};
use flashpoint_market::{accounts, events::Bought, instruction, state, ID};
use litesvm::{types::TransactionMetadata, LiteSVM};
use local_harness::{
    build_legacy_transaction,
    program_fixture::load_market,
    send_legacy_transaction,
    token_fixture::{create_classic_token_accounts, token_amount, TOKEN},
};
use sha2::{Digest, Sha256};
use solana_account::Account;
use solana_instruction::Instruction;
use solana_keypair::Keypair;
use solana_pubkey::Pubkey;
use solana_signer::Signer;

#[path = "common/fp005_sbf_numeric.rs"]
mod numeric_fixture;
use numeric_fixture::{ParityVm,read};

const HEADER: &str = "case_id\ttotal_micro\town_micro\tsupply_q64\tprice_q64\tnet_micro\talpha_q64\texpected_quantity\texpected_price\texpected_branch";
const ALPHA2: &str = include_str!("../../../research/v13/fixtures/alpha2_582.tsv");
const QUOTE_BUDGET: &str = include_str!("../../../research/v13/fixtures/quote_budget_1307.tsv");
const ALPHA2_SHA256: &str = "36d659b4b1e513d1b265653c5f94cb69ed714a3ccb7251ab4fde444403537fd2";
const QUOTE_BUDGET_SHA256: &str =
    "77fd4f213e718a684049d869b759ac70c611e31293f5090bffab99e27c285bef";

struct Row<'a> {
    id: &'a str,
    input: QuoteInput,
    expected: Quote,
}

fn numeric<T: FromStr>(value: &str, corpus: &str, id: &str, field: &str) -> T
where
    T::Err: Debug,
{
    value
        .parse()
        .unwrap_or_else(|err| panic!("{corpus}/{id}: invalid {field}: {err:?}"))
}

fn rows<'a>(contents: &'a str, corpus: &str, count: usize, sha256: &str) -> Vec<Row<'a>> {
    assert_eq!(
        format!("{:x}", Sha256::digest(contents.as_bytes())),
        sha256,
        "{corpus}: fixture bytes differ from pinned SHA256SUMS"
    );
    let mut lines = contents.lines();
    assert_eq!(lines.next(), Some(HEADER), "{corpus}: TSV schema changed");
    let mut ids = HashSet::new();
    let parsed = lines
        .enumerate()
        .map(|(index, line)| {
            let fields: Vec<&str> = line.split('\t').collect();
            assert_eq!(
                fields.len(),
                10,
                "{corpus}: row {} has wrong column count",
                index + 2
            );
            let id = fields[0];
            assert!(!id.is_empty(), "{corpus}: row {} has no ID", index + 2);
            assert!(ids.insert(id), "{corpus}: duplicate scenario ID {id}");
            Row {
                id,
                input: QuoteInput {
                    total_micro: numeric(fields[1], corpus, id, "total_micro"),
                    own_micro: numeric(fields[2], corpus, id, "own_micro"),
                    supply_q64: numeric(fields[3], corpus, id, "supply_q64"),
                    price_q64: numeric(fields[4], corpus, id, "price_q64"),
                    net_micro: numeric(fields[5], corpus, id, "net_micro"),
                    alpha_q64: numeric(fields[6], corpus, id, "alpha_q64"),
                },
                expected: Quote {
                    quantity_q64: numeric(fields[7], corpus, id, "expected_quantity"),
                    price_q64: numeric(fields[8], corpus, id, "expected_price"),
                    branch: numeric(fields[9], corpus, id, "expected_branch"),
                },
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(parsed.len(), count, "{corpus}: scenario count changed");
    parsed
}

// net = gross - ceil(gross / 50) = floor(49*gross / 50). The least gross
// with this net is ceil(50*net / 49); u128 arithmetic avoids a u64 multiply.
fn gross_for_net(net: u64) -> u64 {
    let gross = (u128::from(net) * 50).div_ceil(49);
    let gross = u64::try_from(gross).expect("fixture net has a representable gross");
    assert_eq!(curve_math::fee_ceil(gross).1, net);
    gross
}

// inventory: positive
#[test]
fn cu_observed_peak_frozen_alpha2() {
    let mut selected: Option<(Row<'_>, u8, &str)> = None;
    for (corpus, contents, count, hash) in [
        ("alpha2_582", ALPHA2, 582, ALPHA2_SHA256),
        ("quote_budget_1307", QUOTE_BUDGET, 1307, QUOTE_BUDGET_SHA256),
    ] {
        for row in rows(contents, corpus, count, hash) {
            let (_, iterations) = curve_math::quote_with_iterations(row.input)
                .unwrap_or_else(|err| panic!("{corpus}/{}: {err:?}", row.id));
            if selected
                .as_ref()
                .is_none_or(|(_, previous, _)| iterations > *previous)
            {
                selected = Some((row, iterations, corpus));
            }
        }
    }
    let (row, iterations, corpus) = selected.expect("nonempty frozen corpora");
    assert_eq!(row.input.alpha_q64, state::ALPHA_Q64);
    assert_eq!(row.expected.branch, 3, "worst solver case must cross cap");
    let gross = gross_for_net(row.input.net_micro);
    let mut vm = ParityVm::new();
    vm.seed_input(row.input, gross, false);
    let referrer = Pubkey::new_unique();
    let referral_accrual = Pubkey::find_program_address(
        &[
            state::seeds::REFERRAL_ACCRUAL,
            vm.market.as_ref(),
            referrer.as_ref(),
        ],
        &ID,
    )
    .0;
    let event_authority = Pubkey::find_program_address(&[b"__event_authority"], &ID).0;
    let open_position = Instruction {
        program_id: ID,
        accounts: accounts::OpenPosition {
            payer: vm.payer.pubkey(),
            market: vm.market,
            authority: vm.buyer.pubkey(),
            position: vm.position,
            system_program: Pubkey::default(),
        }
        .to_account_metas(None),
        data: instruction::OpenPosition {}.data(),
    };
    let open_referral = Instruction {
        program_id: ID,
        accounts: accounts::OpenReferralAccrual {
            payer: vm.payer.pubkey(),
            market: vm.market,
            referrer,
            referral_accrual,
            system_program: Pubkey::default(),
        }
        .to_account_metas(None),
        data: instruction::OpenReferralAccrual {}.data(),
    };
    let buy = Instruction {
        program_id: ID,
        accounts: accounts::Buy {
            config: vm.config,
            market: vm.market,
            position: vm.position,
            buyer: vm.buyer.pubkey(),
            buyer_token: vm.source,
            vault: vm.vault,
            usdc_mint: vm.mint,
            token_program: TOKEN,
            referral_accrual: Some(referral_accrual),
            event_authority,
            program: ID,
        }
        .to_account_metas(None),
        data: instruction::Buy {
            outcome: 0,
            gross,
            min_shares: 0,
            expected_epoch: 1,
            client_intent_id: [0xC6; 16],
            referrer: Some(referrer),
        }
        .data(),
    };
    let packet = build_legacy_transaction(
        &vm.svm,
        &vm.payer,
        &[&vm.buyer],
        &[open_position, open_referral, buy],
        1_400_000,
        0,
    )
    .unwrap_or_else(|err| panic!("{corpus}/{}: composite packet: {err:?}", row.id));
    let bytes = packet.packet_bytes().len();
    let meta = send_legacy_transaction(&mut vm.svm, packet)
        .unwrap_or_else(|failure| panic!("{corpus}/{}: composite failed: {failure:?}", row.id));
    eprintln!(
        "forced composite {corpus}/{}: iterations={iterations}, CU={}, bytes={bytes}, margin_CU={}",
        row.id,
        meta.compute_units_consumed,
        1_400_000_i64 - i64::try_from(meta.compute_units_consumed).unwrap()
    );
    assert!(meta.compute_units_consumed < 1_400_000);
    assert!(bytes <= 1232);
    let market: state::Market = read(&vm.svm, vm.market);
    assert_eq!(
        market.reserve_r,
        row.input.total_micro + row.input.net_micro
    );
    assert_eq!(market.referral_accrued, gross / 200);
}

fn bought_event(meta: &TransactionMetadata, corpus: &str, id: &str) -> Bought {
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
    assert_eq!(
        events.len(),
        1,
        "{corpus}/{id}: expected one Bought CPI event"
    );
    events.into_iter().next().unwrap()
}

// inventory: positive
#[test]
fn sbf_buy_parity_alpha2() {
    let mut vm = ParityVm::new();
    let mut peak_cu = (0_u64, String::new());
    let mut peak_by_iterations = [0_u64; 25];
    let corpora = [
        (1_u8, "alpha2_582", ALPHA2, 582, ALPHA2_SHA256),
        (
            2_u8,
            "quote_budget_1307",
            QUOTE_BUDGET,
            1307,
            QUOTE_BUDGET_SHA256,
        ),
    ];
    let mut all_ids = HashSet::new();
    let mut executed = [0_usize; 2];
    for (corpus_index, (tag, corpus, contents, expected_count, sha256)) in
        corpora.into_iter().enumerate()
    {
        for (index, row) in rows(contents, corpus, expected_count, sha256)
            .into_iter()
            .enumerate()
        {
            assert!(
                all_ids.insert(row.id),
                "duplicate scenario ID across corpora: {}",
                row.id
            );
            assert_eq!(
                row.input.alpha_q64,
                state::ALPHA_Q64,
                "{corpus}/{}: alpha",
                row.id
            );
            let native = curve_math::quote(row.input)
                .unwrap_or_else(|err| panic!("{corpus}/{}: native quote: {err:?}", row.id));
            assert_eq!(native, row.expected, "{corpus}/{}: fixture/native", row.id);

            let gross = gross_for_net(row.input.net_micro);
            vm.seed_input(row.input, gross, true);
            let mut intent = [0_u8; 16];
            intent[0] = tag;
            intent[1..9].copy_from_slice(&u64::try_from(index).unwrap().to_le_bytes());
            let meta = vm.buy(gross, intent, corpus, row.id);
            let (_, iterations) = curve_math::quote_with_iterations(row.input).unwrap();
            let bucket = &mut peak_by_iterations[usize::from(iterations)];
            *bucket = (*bucket).max(meta.compute_units_consumed);
            if meta.compute_units_consumed > peak_cu.0 {
                peak_cu = (meta.compute_units_consumed, format!("{corpus}/{}", row.id));
            }
            let event = bought_event(&meta, corpus, row.id);
            assert_eq!(
                event.envelope.market, vm.market,
                "{corpus}/{}: market",
                row.id
            );
            assert_eq!(event.envelope.event_seq, 2, "{corpus}/{}: sequence", row.id);
            assert_eq!(
                event.authority,
                vm.buyer.pubkey(),
                "{corpus}/{}: authority",
                row.id
            );
            assert_eq!(event.gross, gross, "{corpus}/{}: gross", row.id);
            assert_eq!(event.net, row.input.net_micro, "{corpus}/{}: net", row.id);
            assert_eq!(
                event.shares, native.quantity_q64,
                "{corpus}/{}: Bought shares",
                row.id
            );
            assert_eq!(
                event.post_p, native.price_q64,
                "{corpus}/{}: Bought post_p",
                row.id
            );

            let market: state::Market = read(&vm.svm, vm.market);
            let position: state::Position = read(&vm.svm, vm.position);
            assert_eq!(
                market.reserve_r,
                row.input.total_micro + row.input.net_micro,
                "{corpus}/{}: reserve",
                row.id
            );
            assert_eq!(
                market.outcomes[0].r,
                row.input.own_micro + row.input.net_micro,
                "{corpus}/{}: own reserve",
                row.id
            );
            assert_eq!(
                market.outcomes[0].s,
                row.input.supply_q64 + native.quantity_q64,
                "{corpus}/{}: supply",
                row.id
            );
            assert_eq!(
                market.outcomes[0].p, native.price_q64,
                "{corpus}/{}: market price",
                row.id
            );
            assert_eq!(
                position.shares[0], native.quantity_q64,
                "{corpus}/{}: position shares",
                row.id
            );
            assert_eq!(
                token_amount(&vm.svm, &vm.source),
                0,
                "{corpus}/{}: buyer balance",
                row.id
            );
            assert_eq!(
                token_amount(&vm.svm, &vm.vault),
                row.input.total_micro + gross,
                "{corpus}/{}: vault balance",
                row.id
            );
            executed[corpus_index] += 1;
        }
        assert_eq!(
            executed[corpus_index], expected_count,
            "{corpus}: executed count"
        );
    }
    assert_eq!(executed, [582, 1307]);
    assert_eq!(all_ids.len(), 1889);
    assert_eq!(
        peak_cu.1, "quote_budget_1307/grid/20260932/balanced/closing/1000000000/1",
        "the forced composite scenario must track the measured peak Buy ID"
    );
    assert!(peak_cu.0 <= 400_000, "no-referrer CU limit undermeasured");
    eprintln!(
        "alpha2 market Buy peak CU: {peak_cu:?}; by solver iterations: {peak_by_iterations:?}"
    );
}
