use anchor_lang::{
    prelude::Pubkey,
    solana_program::{bpf_loader_upgradeable, program_option::COption, program_pack::Pack},
    AccountSerialize,
};
use anchor_spl::token::spl_token::state::{Account, AccountState, Mint};
use flashpoint_keeper::{
    indexer::run::abi_digest,
    reconcile::{prove_devnet_admission, DevnetProfile, DevnetProfileBindings, ExpectedRoles},
    rpc::{AccountSnapshot, RpcAccount},
};
use market_client::state;
use sha2::{Digest, Sha256};
fn fixture() -> (DevnetProfile, AccountSnapshot) {
    let program = market_client::ID.to_bytes();
    let (config, bump) = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID);
    let (referral, referral_bump) =
        Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &market_client::ID);
    let pd = Pubkey::find_program_address(&[&program], &bpf_loader_upgradeable::ID).0;
    let mut elf = vec![0; 64];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    let b = DevnetProfileBindings {
        genesis: [9; 32],
        program,
        config: config.to_bytes(),
        program_data: pd.to_bytes(),
        mint: [5; 32],
        referral_vault: referral.to_bytes(),
        upgrade_authority: [6; 32],
        elf_digest: Sha256::digest(&elf).into(),
        elf_byte_length: 64,
        abi_digest: abi_digest(),
        roles: ExpectedRoles {
            admin: [1; 32],
            creator: [2; 32],
            resolver: [3; 32],
            pauser: [4; 32],
            usdc_mint: [5; 32],
            rent_refund_to: [7; 32],
        },
    };
    let c = state::Config {
        version: 1,
        bump,
        seq: 1,
        admin: b.roles.admin.into(),
        creator_authority: b.roles.creator.into(),
        resolver_authority: b.roles.resolver.into(),
        pauser_authority: b.roles.pauser.into(),
        usdc_mint: b.mint.into(),
        referral_vault: referral,
        referral_vault_bump: referral_bump,
        treasury_destination: b.roles.rent_refund_to.into(),
        ..state::Config::default()
    };
    let mut config_bytes = Vec::new();
    c.try_serialize(&mut config_bytes).unwrap();
    let mint = Mint {
        mint_authority: COption::None,
        supply: 1_000_000_000,
        decimals: 6,
        is_initialized: true,
        freeze_authority: COption::None,
    };
    let mut mint_bytes = vec![0; Mint::LEN];
    Mint::pack(mint, &mut mint_bytes).unwrap();
    let token = Account {
        mint: b.mint.into(),
        owner: config,
        state: AccountState::Initialized,
        ..Account::default()
    };
    let mut token_bytes = vec![0; Account::LEN];
    Account::pack(token, &mut token_bytes).unwrap();
    let mut program_bytes = 2u32.to_le_bytes().to_vec();
    program_bytes.extend(pd.as_ref());
    let mut pd_bytes = 3u32.to_le_bytes().to_vec();
    pd_bytes.extend(10u64.to_le_bytes());
    pd_bytes.push(1);
    pd_bytes.extend(b.upgrade_authority);
    pd_bytes.extend(elf);
    let row = |owner, data: Vec<u8>, executable| {
        Some(RpcAccount {
            owner,
            data,
            executable,
            lamports: 1,
            rent_epoch: 0,
            space: None,
        })
    };
    let snapshot = AccountSnapshot {
        context_slot: 12,
        accounts: vec![
            row(bpf_loader_upgradeable::ID.to_bytes(), program_bytes, true),
            row(bpf_loader_upgradeable::ID.to_bytes(), pd_bytes, false),
            row(program, config_bytes, false),
            row(anchor_spl::token::ID.to_bytes(), mint_bytes, false),
            row(anchor_spl::token::ID.to_bytes(), token_bytes, false),
        ],
    };
    (DevnetProfile::new(b).unwrap(), snapshot)
}
// The official SPL packer revokes each option by changing only its tag.
fn retain_none_option(mut snapshot: AccountSnapshot, option: usize) -> AccountSnapshot {
    let row = snapshot.accounts[if option < 2 { 3 } else { 4 }]
        .as_mut()
        .unwrap();
    if option < 2 {
        let mut mint = Mint::unpack(&row.data).unwrap();
        if option == 0 {
            mint.mint_authority = COption::Some([8; 32].into());
        } else {
            mint.freeze_authority = COption::Some([8; 32].into());
        }
        Mint::pack(mint, &mut row.data).unwrap();
        mint.mint_authority = COption::None;
        mint.freeze_authority = COption::None;
        Mint::pack(mint, &mut row.data).unwrap();
    } else {
        let mut token = Account::unpack(&row.data).unwrap();
        match option {
            2 => token.delegate = COption::Some([8; 32].into()),
            3 => token.is_native = COption::Some(123),
            4 => token.close_authority = COption::Some([8; 32].into()),
            _ => unreachable!(),
        }
        Account::pack(token, &mut row.data).unwrap();
        token.delegate = COption::None;
        token.is_native = COption::None;
        token.close_authority = COption::None;
        Account::pack(token, &mut row.data).unwrap();
    }
    let (tag, end) = [(0, 36), (46, 82), (72, 108), (109, 121), (129, 165)][option];
    assert_eq!(&row.data[tag..tag + 4], &[0; 4]);
    assert!(row.data[tag + 4..end].iter().any(|byte| *byte != 0));
    snapshot
}

fn retained_none_snapshot(mut snapshot: AccountSnapshot) -> AccountSnapshot {
    for option in 0..5 {
        snapshot = retain_none_option(snapshot, option);
    }
    snapshot
}

fn invalid_spl_snapshots(snapshot: &AccountSnapshot) -> Vec<AccountSnapshot> {
    let mut cases = Vec::new();
    for (row, tag) in [(3, 0), (3, 46), (4, 72), (4, 109), (4, 129)] {
        // Some remains forbidden; every byte of the u32 discriminant matters.
        for value in [1u32, 2, 256, 1 << 24] {
            let mut bad = snapshot.clone();
            bad.accounts[row].as_mut().unwrap().data[tag..tag + 4]
                .copy_from_slice(&value.to_le_bytes());
            cases.push(bad);
        }
    }
    for (row, byte, value) in [(3, 45, 2), (4, 108, 3), (3, 44, 9), (4, 121, 1), (4, 4, 1)] {
        let mut bad = snapshot.clone();
        bad.accounts[row].as_mut().unwrap().data[byte] = value;
        cases.push(bad);
    }
    for supply in [999_999_999u64, 1_000_000_001] {
        let mut bad = snapshot.clone();
        bad.accounts[3].as_mut().unwrap().data[36..44].copy_from_slice(&supply.to_le_bytes());
        cases.push(bad);
    }
    for row in [3, 4] {
        for field in 0..4 {
            let mut bad = snapshot.clone();
            let account = bad.accounts[row].as_mut().unwrap();
            match field {
                0 => account.owner = [0; 32],
                1 => account.executable = true,
                2 => account.data.push(0),
                _ => {
                    account.data.pop();
                }
            }
            cases.push(bad);
        }
    }
    cases
}

macro_rules! devnet_retained_none_test {
    ($name:ident, $option:expr) => {
        #[test]
        fn $name() {
            let (profile, snapshot) = fixture();
            let snapshot = retain_none_option(snapshot, $option);
            let original = snapshot.accounts.clone();
            let proof =
                prove_devnet_admission(&profile, [9; 32], abi_digest(), 10, 11, &snapshot).unwrap();
            assert_eq!(proof.context_slot(), 12);
            assert_eq!(snapshot.accounts, original);
        }
    };
}
devnet_retained_none_test!(devnet_retained_none_mint_authority, 0);
devnet_retained_none_test!(devnet_retained_none_freeze_authority, 1);
devnet_retained_none_test!(devnet_retained_none_delegate, 2);
devnet_retained_none_test!(devnet_retained_none_native_reserve, 3);
devnet_retained_none_test!(devnet_retained_none_close_authority, 4);

#[test]
fn devnet_retained_none_still_refuses_active_options_tags_and_semantic_drift() {
    let (profile, snapshot) = fixture();
    let snapshot = retained_none_snapshot(snapshot);
    for (index, bad) in invalid_spl_snapshots(&snapshot).iter().enumerate() {
        assert!(
            prove_devnet_admission(&profile, [9; 32], abi_digest(), 10, 11, bad).is_err(),
            "case {index}"
        );
    }
}

#[test]
fn coherent_current_bank_admission_is_private_and_not_origin_proof() {
    let (profile, snapshot) = fixture();
    let proof = prove_devnet_admission(&profile, [9; 32], abi_digest(), 10, 11, &snapshot).unwrap();
    assert_eq!(proof.context_slot(), 12);
    assert_eq!(proof.profile_digest(), profile.digest());
    assert_eq!(profile.endpoint(), "https://api.devnet.solana.com");
}
#[test]
fn changed_cluster_abi_context_or_account_set_is_refused() {
    let (profile, snapshot) = fixture();
    assert!(prove_devnet_admission(&profile, [8; 32], abi_digest(), 10, 11, &snapshot).is_err());
    assert!(prove_devnet_admission(&profile, [9; 32], [0; 32], 10, 11, &snapshot).is_err());
    assert!(prove_devnet_admission(&profile, [9; 32], abi_digest(), 10, 13, &snapshot).is_err());
    let mut missing = snapshot.clone();
    missing.accounts[3] = None;
    assert!(prove_devnet_admission(&profile, [9; 32], abi_digest(), 10, 11, &missing).is_err());
    let mut extra = snapshot.clone();
    extra.accounts.push(None);
    assert!(prove_devnet_admission(&profile, [9; 32], abi_digest(), 10, 11, &extra).is_err());
}
#[test]
fn loader_authority_whole_elf_and_strict_allocation_are_bound() {
    let (profile, snapshot) = fixture();
    for mutate in [0, 1, 2, 3, 4] {
        let mut bad = snapshot.clone();
        let data = bad.accounts[1].as_mut().unwrap();
        match mutate {
            0 => data.data[13] ^= 1,
            1 => data.data.push(0),
            2 => data.data[45] ^= 1,
            3 => data.data[4] ^= 1,
            _ => data.executable = true,
        }
        assert!(prove_devnet_admission(&profile, [9; 32], abi_digest(), 10, 11, &bad).is_err());
    }
    let mut bad = snapshot.clone();
    bad.accounts[0].as_mut().unwrap().data[4] ^= 1;
    assert!(prove_devnet_admission(&profile, [9; 32], abi_digest(), 10, 11, &bad).is_err());
}
#[test]
fn config_roles_treasury_and_classic_mint_policy_are_bound() {
    let (profile, snapshot) = fixture();
    for mutate in [0, 1, 2, 3] {
        let mut bad = snapshot.clone();
        match mutate {
            0 => bad.accounts[2].as_mut().unwrap().data[18] ^= 1,
            1 => bad.accounts[3].as_mut().unwrap().data[36] ^= 1,
            2 => bad.accounts[3].as_mut().unwrap().data[44] = 9,
            _ => bad.accounts[4].as_mut().unwrap().owner = [0; 32],
        }
        assert!(prove_devnet_admission(&profile, [9; 32], abi_digest(), 10, 11, &bad).is_err());
    }
}
#[test]
fn configured_profile_rejects_wrong_program_pdas_abi_and_elf_limits() {
    let (profile, _) = fixture();
    for field in [0, 1, 2, 3, 4, 5] {
        let mut b = profile.bindings().clone();
        match field {
            0 => b.program = [0; 32],
            1 => b.config = [0; 32],
            2 => b.program_data = [0; 32],
            3 => b.abi_digest = [0; 32],
            4 => b.elf_byte_length = 1_048_532,
            _ => b.roles.usdc_mint = [0; 32],
        }
        assert!(DevnetProfile::new(b).is_err());
    }
}

#[test]
fn demo_clock_is_native_same_bank_and_never_client_wall_time() {
    use anchor_lang::solana_program::clock::Clock;
    use flashpoint_keeper::reconcile::prove_demo_context;
    let (profile, mut snapshot) = fixture();
    let clock = Clock {
        slot: 12,
        unix_timestamp: 1000,
        ..Clock::default()
    };
    let bytes = bincode::serialize(&clock).unwrap();
    assert_eq!(bytes.len(), 40);
    snapshot.accounts.push(Some(RpcAccount {
        owner: "Sysvar1111111111111111111111111111111111111"
            .parse::<Pubkey>()
            .unwrap()
            .to_bytes(),
        data: bytes,
        executable: false,
        lamports: 1,
        rent_epoch: 0,
        space: Some(40),
    }));
    let proof = prove_demo_context(&profile, [9; 32], abi_digest(), 10, 11, &snapshot).unwrap();
    assert_eq!(proof.unix_ms(), 1_000_000);
    assert_eq!(proof.context_slot(), 12);
    assert_eq!(proof.config_seq(), 1);
    assert_eq!(proof.profile_digest(), profile.digest());
    for bad in [0, 1, 2, 3, 4] {
        let mut wrong = snapshot.clone();
        let row = wrong.accounts[5].as_mut().unwrap();
        match bad {
            0 => row.owner = [0; 32],
            1 => row.data.push(0),
            2 => row.data[..8].copy_from_slice(&11u64.to_le_bytes()),
            3 => row.data[32..40].copy_from_slice(&(-1i64).to_le_bytes()),
            _ => row.executable = true,
        }
        assert!(prove_demo_context(&profile, [9; 32], abi_digest(), 10, 11, &wrong).is_err());
    }
    let (_, five) = fixture();
    assert!(prove_demo_context(&profile, [9; 32], abi_digest(), 10, 11, &five).is_err());
}

fn assert_e9_demo_rent_split<P: flashpoint_keeper::reconcile::DemoProfile>(
    profile: &P,
    request: &flashpoint_keeper::reconcile::ReconcileRequest,
    snapshot: &AccountSnapshot,
    deploy_slot: u64,
) {
    use anchor_lang::AccountDeserialize;
    use flashpoint_keeper::reconcile::{prove_demo_snapshot, ReconcileError};
    let pins = profile.bindings().clone();
    let digest = profile.digest();
    assert_ne!(pins.roles.admin, pins.roles.rent_refund_to);
    let mut request = request.clone();
    request.roles.rent_refund_to = pins.roles.admin;
    let mut snapshot = snapshot.clone();
    let mut active = state::ActiveSlot::try_deserialize(
        &mut snapshot.accounts[7].as_ref().unwrap().data.as_slice(),
    )
    .unwrap();
    active.rent_refund_to = pins.roles.admin.into();
    let row = snapshot.accounts[7].as_mut().unwrap();
    row.data.clear();
    active.try_serialize(&mut row.data).unwrap();
    let prove = |request: &flashpoint_keeper::reconcile::ReconcileRequest,
                 rows: &AccountSnapshot| {
        prove_demo_snapshot(
            profile,
            pins.genesis,
            abi_digest(),
            deploy_slot,
            11,
            request,
            rows,
        )
    };
    assert!(prove(&request, &snapshot).is_ok());
    let mut foreign = snapshot.clone();
    active.rent_refund_to = pins.roles.rent_refund_to.into();
    let row = foreign.accounts[7].as_mut().unwrap();
    row.data.clear();
    active.try_serialize(&mut row.data).unwrap();
    assert_eq!(
        prove(&request, &foreign).unwrap_err(),
        ReconcileError::Identity
    );
    let mut old_alias = request.clone();
    old_alias.roles.rent_refund_to = pins.roles.rent_refund_to;
    assert_eq!(
        prove(&old_alias, &snapshot).unwrap_err(),
        ReconcileError::Roles
    );
    let mut config_drift = snapshot.clone();
    let mut config = state::Config::try_deserialize(
        &mut config_drift.accounts[2].as_ref().unwrap().data.as_slice(),
    )
    .unwrap();
    config.treasury_destination = pins.roles.admin.into();
    let row = config_drift.accounts[2].as_mut().unwrap();
    row.data.clear();
    config.try_serialize(&mut row.data).unwrap();
    assert_eq!(
        prove(&request, &config_drift).unwrap_err(),
        ReconcileError::Roles
    );
    assert_eq!(profile.bindings(), &pins);
    assert_eq!(profile.digest(), digest);
}

mod demo_snapshot {
    use super::*;
    use anchor_lang::{solana_program::clock::Clock, AccountDeserialize};
    use flashpoint_keeper::{
        planner::MarketStatusV1,
        reconcile::{
            account_keys, demo_snapshot_keys, prove_demo_snapshot, read_demo_snapshot,
            AdmittedDemoSnapshot, ReconcileError, ReconcileRequest,
        },
        rpc::RpcClient,
    };
    use market_client::{
        state::{ActiveSlot, Market, Outcome},
        templates::{FullTermsV1, QuestionSpecV1},
    };
    use std::collections::BTreeSet;

    fn request(profile: &DevnetProfile, count: u64) -> ReconcileRequest {
        ReconcileRequest {
            genesis: profile.bindings().genesis,
            source: 7,
            fixture: 91,
            original_terms: (1..=count)
                .map(|id| {
                    FullTermsV1::new(
                        7,
                        91,
                        QuestionSpecV1::equalizer(1, 1).unwrap(),
                        id,
                        id,
                        15,
                        [0, 1],
                    )
                    .unwrap()
                    .canonical_bytes()
                    .unwrap()
                    .to_vec()
                })
                .collect(),
            persisted_floor: 11,
            observed_floor: 12,
            roles: flashpoint_keeper::reconcile::demo_market_roles(profile),
        }
    }

    fn clock_row(slot: u64) -> RpcAccount {
        RpcAccount {
            owner: "Sysvar1111111111111111111111111111111111111"
                .parse::<Pubkey>()
                .unwrap()
                .to_bytes(),
            data: bincode::serialize(&Clock {
                slot,
                unix_timestamp: 1000,
                ..Clock::default()
            })
            .unwrap(),
            executable: false,
            lamports: 1,
            rent_epoch: 0,
            space: Some(40),
        }
    }

    fn program_row<T: AccountSerialize>(value: &T) -> RpcAccount {
        let mut data = Vec::new();
        value.try_serialize(&mut data).unwrap();
        RpcAccount {
            owner: market_client::ID.to_bytes(),
            data,
            executable: false,
            lamports: 1,
            rent_epoch: 0,
            space: None,
        }
    }

    pub(super) fn joint_fixture() -> (DevnetProfile, ReconcileRequest, AccountSnapshot) {
        let (profile, mut snapshot) = fixture();
        let request = request(&profile, 1);
        let terms = FullTermsV1::decode(&request.original_terms[0]).unwrap();
        let (market, bump) = Pubkey::find_program_address(
            &[state::seeds::MARKET, &terms.market_id().unwrap()],
            &market_client::ID,
        );
        let (_, vault_bump) = Pubkey::find_program_address(
            &[state::seeds::VAULT, market.as_ref()],
            &market_client::ID,
        );
        snapshot
            .accounts
            .push(Some(clock_row(snapshot.context_slot)));
        snapshot.accounts.push(Some(program_row(&Market {
            version: 1,
            bump,
            vault_bump,
            market_id: terms.market_id().unwrap(),
            status: state::status::PAUSED,
            lifecycle_seq: 1,
            event_seq: 2,
            k: terms.k,
            alpha_q64: state::ALPHA_Q64,
            outcomes: [Outcome {
                r: 0,
                s: 0,
                p: state::P0_Q64,
            }; 8],
            source_id: 7,
            fixture_id: 91,
            template_id: terms.template_id,
            template_version: terms.template_version,
            question_key: terms.question_key().unwrap(),
            birth_ref: terms.birth_ref,
            terms_hash: terms.terms_hash().unwrap(),
            admission_deadline_slot: 150,
            ..Market::default()
        })));
        snapshot.accounts.push(Some(program_row(&ActiveSlot {
            version: 1,
            bump: terms.active_slot_pda().unwrap().1,
            market,
            rent_refund_to: request.roles.rent_refund_to.into(),
            ..ActiveSlot::default()
        })));
        (profile, request, snapshot)
    }

    fn prove(
        profile: &DevnetProfile,
        request: &ReconcileRequest,
        snapshot: &AccountSnapshot,
    ) -> flashpoint_keeper::reconcile::Result<AdmittedDemoSnapshot> {
        prove_demo_snapshot(profile, [9; 32], abi_digest(), 10, 11, request, snapshot)
    }

    #[test]
    fn e9_devnet_treasury_pin_is_separate_from_bound_admin_rent_refund() {
        let (profile, request, snapshot) = joint_fixture();
        assert_e9_demo_rent_split(&profile, &request, &snapshot, 10);
    }

    #[test]
    fn native_context_and_market_proof_share_one_bank_and_config() {
        let (profile, request, snapshot) = joint_fixture();
        let proof = prove(&profile, &request, &snapshot).unwrap();
        assert_eq!(proof.context().context_slot(), proof.chain().context_slot);
        assert_eq!(proof.context().context_slot(), 12);
        assert_eq!(proof.context().unix_ms(), 1_000_000);
        assert_eq!(proof.context().config_seq(), 1);
        assert_eq!(proof.context().profile_digest(), profile.digest());
        assert_eq!(proof.chain().genesis, profile.bindings().genesis);
        assert_eq!(proof.chain().source, 7);
        assert_eq!(proof.chain().fixture, request.fixture);
        assert_eq!(proof.chain().facts.len(), 1);
        assert_eq!(
            proof.chain().facts[0].market.as_ref().unwrap().status,
            MarketStatusV1::Paused
        );
        let mut changed_sequence = snapshot.clone();
        let mut config = state::Config::try_deserialize(
            &mut changed_sequence.accounts[2]
                .as_ref()
                .unwrap()
                .data
                .as_slice(),
        )
        .unwrap();
        config.seq = 2;
        changed_sequence.accounts[2] = Some(program_row(&config));
        assert_eq!(
            prove(&profile, &request, &changed_sequence)
                .unwrap()
                .context()
                .config_seq(),
            2
        );
        // The explicit RPC port has no unsigned snapshot or client-time input.
        let _: fn(
            &RpcClient,
            &DevnetProfile,
            u64,
            u64,
            &ReconcileRequest,
        ) -> flashpoint_keeper::reconcile::Result<AdmittedDemoSnapshot> = read_demo_snapshot;
    }

    #[test]
    fn union_has_native_prefix_canonical_order_and_deduplicated_shared_slots() {
        let (profile, _) = fixture();
        let mut request = request(&profile, 2);
        let keys = demo_snapshot_keys(&profile, &request).unwrap();
        assert_eq!(&keys[..5], &profile.account_keys());
        assert_eq!(
            keys[5],
            "SysvarC1ock11111111111111111111111111111111"
                .parse::<Pubkey>()
                .unwrap()
                .to_bytes()
        );
        let market_keys = account_keys(&request).unwrap();
        assert_eq!(keys[6], market_keys[1]);
        assert_eq!(keys[7], market_keys[2]);
        assert_eq!(keys[8], market_keys[3]);
        assert_eq!(market_keys[2], market_keys[4]);
        assert_eq!(keys.len(), 9);
        assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), keys.len());
        request.original_terms.reverse();
        assert_eq!(demo_snapshot_keys(&profile, &request).unwrap(), keys);
        request
            .original_terms
            .push(request.original_terms[0].clone());
        assert_eq!(
            demo_snapshot_keys(&profile, &request),
            Err(ReconcileError::Identity)
        );
    }

    #[test]
    fn union_preserves_original_request_limit_and_never_chunks() {
        let (profile, _) = fixture();
        let within = request(&profile, 49);
        // All births use one active question, so the true deduplicated union fits.
        assert_eq!(account_keys(&within).unwrap().len(), 99);
        assert_eq!(demo_snapshot_keys(&profile, &within).unwrap().len(), 56);
        let outside = request(&profile, 50);
        assert_eq!(
            demo_snapshot_keys(&profile, &outside),
            Err(ReconcileError::Request)
        );
    }

    #[test]
    fn same_bank_absence_is_a_market_fact_and_slot_null_is_preserved() {
        let (profile, request, mut snapshot) = joint_fixture();
        snapshot.accounts[6] = None;
        snapshot.accounts[7] = None;
        let proof = prove(&profile, &request, &snapshot).unwrap();
        assert!(proof.chain().facts[0].market.is_none());
        assert!(proof.chain().facts[0].active_slot.is_none());
        let (profile, request, mut snapshot) = joint_fixture();
        snapshot.accounts[7] = None;
        assert_eq!(
            prove(&profile, &request, &snapshot).unwrap_err(),
            ReconcileError::Coverage
        );
        let (profile, request, mut snapshot) = joint_fixture();
        snapshot.accounts[6] = None;
        assert_eq!(
            prove(&profile, &request, &snapshot).unwrap_err(),
            ReconcileError::Coverage
        );
    }

    #[test]
    fn deduplicated_slot_row_is_reused_for_every_original_market_view() {
        let (profile, mut snapshot) = fixture();
        let request = request(&profile, 2);
        snapshot
            .accounts
            .push(Some(clock_row(snapshot.context_slot)));
        // Two original births, one shared ActiveSlot key, both currently absent.
        snapshot.accounts.extend([None, None, None]);
        let proof = prove(&profile, &request, &snapshot).unwrap();
        assert_eq!(proof.chain().facts.len(), 2);
        assert!(proof
            .chain()
            .facts
            .iter()
            .all(|fact| { fact.market.is_none() && fact.active_slot.is_none() }));
        let mut redundant = snapshot;
        redundant.accounts.push(None);
        assert_eq!(
            prove(&profile, &request, &redundant).unwrap_err(),
            ReconcileError::Coverage
        );
    }

    #[test]
    fn request_chain_source_fixture_and_every_role_are_bound_to_profile() {
        let (profile, request, snapshot) = joint_fixture();
        for field in 0..9 {
            let mut bad = request.clone();
            match field {
                0 => bad.genesis = [8; 32],
                1 => bad.source = 1,
                2 => bad.fixture += 1,
                3 => bad.roles.admin = [0; 32],
                4 => bad.roles.creator = [0; 32],
                5 => bad.roles.resolver = [0; 32],
                6 => bad.roles.pauser = [0; 32],
                7 => bad.roles.usdc_mint = [0; 32],
                _ => bad.roles.rent_refund_to = [0; 32],
            }
            assert!(demo_snapshot_keys(&profile, &bad).is_err(), "field {field}");
            assert!(prove(&profile, &bad, &snapshot).is_err(), "field {field}");
        }
        let mut changed = profile.bindings().clone();
        changed.roles.admin = [8; 32];
        let changed = DevnetProfile::new(changed).unwrap();
        assert!(prove(&changed, &request, &snapshot).is_err());
    }

    #[test]
    fn union_coverage_row_order_and_same_bank_clock_cannot_drift() {
        let (profile, request, snapshot) = joint_fixture();
        for mutation in 0..7 {
            let mut bad = snapshot.clone();
            match mutation {
                0 => bad.context_slot += 1,
                1 => {
                    bad.accounts.pop();
                }
                2 => bad.accounts.push(None),
                3 => bad.accounts.swap(2, 5),
                4 => bad.accounts.swap(6, 7),
                5 => bad.accounts[5].as_mut().unwrap().owner = market_client::ID.to_bytes(),
                _ => bad.accounts[5].as_mut().unwrap().data[..8]
                    .copy_from_slice(&11u64.to_le_bytes()),
            }
            assert!(
                prove(&profile, &request, &bad).is_err(),
                "mutation {mutation}"
            );
        }
    }

    #[test]
    fn all_context_floors_and_observed_genesis_abi_deployment_are_required() {
        let (profile, request, snapshot) = joint_fixture();
        assert!(
            prove_demo_snapshot(&profile, [8; 32], abi_digest(), 10, 11, &request, &snapshot)
                .is_err()
        );
        assert!(
            prove_demo_snapshot(&profile, [9; 32], [0; 32], 10, 11, &request, &snapshot).is_err()
        );
        assert!(
            prove_demo_snapshot(&profile, [9; 32], abi_digest(), 11, 11, &request, &snapshot)
                .is_err()
        );
        assert_eq!(
            prove_demo_snapshot(&profile, [9; 32], abi_digest(), 10, 13, &request, &snapshot)
                .unwrap_err(),
            ReconcileError::ContextPending
        );
        for field in 0..2 {
            let mut bad = request.clone();
            if field == 0 {
                bad.persisted_floor = 13;
            } else {
                bad.observed_floor = 13;
            }
            assert!(prove(&profile, &bad, &snapshot).is_err());
        }
    }

    #[test]
    fn native_and_market_metadata_fail_closed_inside_the_joint_proof() {
        let (profile, request, snapshot) = joint_fixture();
        for mutation in 0..9 {
            let mut bad = snapshot.clone();
            match mutation {
                0 => bad.accounts[1].as_mut().unwrap().data[45] ^= 1,
                1 => bad.accounts[1].as_mut().unwrap().data.push(0),
                2 => bad.accounts[2].as_mut().unwrap().data[18] ^= 1,
                3 => bad.accounts[3].as_mut().unwrap().data[36] ^= 1,
                4 => bad.accounts[5].as_mut().unwrap().space = Some(41),
                5 => bad.accounts[5].as_mut().unwrap().lamports = 0,
                6 => bad.accounts[6].as_mut().unwrap().owner = [0; 32],
                7 => bad.accounts[7].as_mut().unwrap().executable = true,
                _ => bad.accounts[6].as_mut().unwrap().space = Some(1),
            }
            assert!(
                prove(&profile, &request, &bad).is_err(),
                "mutation {mutation}"
            );
        }
    }

    fn native_market(terms: &FullTermsV1, status: u8) -> Market {
        let (market, bump) = Pubkey::find_program_address(
            &[state::seeds::MARKET, &terms.market_id().unwrap()],
            &market_client::ID,
        );
        let mut value = Market {
            version: 1,
            bump,
            vault_bump: Pubkey::find_program_address(
                &[state::seeds::VAULT, market.as_ref()],
                &market_client::ID,
            )
            .1,
            market_id: terms.market_id().unwrap(),
            status,
            lifecycle_seq: 2,
            event_seq: 3,
            k: terms.k,
            alpha_q64: state::ALPHA_Q64,
            outcomes: [Outcome {
                r: 0,
                s: 0,
                p: state::P0_Q64,
            }; 8],
            source_id: terms.source_id,
            fixture_id: terms.fixture_id,
            template_id: terms.template_id,
            template_version: terms.template_version,
            question_key: terms.question_key().unwrap(),
            birth_ref: terms.birth_ref,
            terms_hash: terms.terms_hash().unwrap(),
            admission_deadline_slot: 150,
            ..Market::default()
        };
        if status == state::status::VOID {
            value.void_reason = state::void_reason::FALSE_PREMISE;
            value.resolution_ref = [22; 32];
        } else if status == state::status::RESOLVED {
            value.outcomes[0].s = 1;
            value.s_winner = 1;
            value.resolution_ref = [22; 32];
        }
        value
    }

    fn shared_fixture(
        old_status: u8,
        new_status: u8,
        foreign_question: bool,
    ) -> (
        DevnetProfile,
        ReconcileRequest,
        AccountSnapshot,
        [u8; 32],
        [u8; 32],
    ) {
        use std::collections::BTreeMap;
        let (profile, mut snapshot) = fixture();
        let old = FullTermsV1::new(
            7,
            91,
            QuestionSpecV1::next_goal(1).unwrap(),
            1,
            1,
            15,
            [0, 1],
        )
        .unwrap();
        let new = FullTermsV1::new(
            7,
            91,
            QuestionSpecV1::next_goal(if foreign_question { 2 } else { 1 }).unwrap(),
            2,
            2,
            15,
            [0, 2],
        )
        .unwrap();
        let market_key = |terms: &FullTermsV1| {
            Pubkey::find_program_address(
                &[state::seeds::MARKET, &terms.market_id().unwrap()],
                &market_client::ID,
            )
            .0
            .to_bytes()
        };
        let old_key = market_key(&old);
        let new_key = market_key(&new);
        assert_ne!(old_key, new_key);
        if !foreign_question {
            assert_eq!(
                old.active_slot_pda().unwrap().0,
                new.active_slot_pda().unwrap().0
            );
        }
        let mut request = request(&profile, 0);
        request.original_terms = vec![
            old.canonical_bytes().unwrap().to_vec(),
            new.canonical_bytes().unwrap().to_vec(),
        ];
        let mut rows = BTreeMap::new();
        rows.insert(old_key, program_row(&native_market(&old, old_status)));
        rows.insert(new_key, program_row(&native_market(&new, new_status)));
        for terms in [&old, &new] {
            rows.insert(
                terms.active_slot_pda().unwrap().0.to_bytes(),
                program_row(&ActiveSlot {
                    version: 1,
                    bump: terms.active_slot_pda().unwrap().1,
                    market: new_key.into(),
                    rent_refund_to: request.roles.rent_refund_to.into(),
                    ..ActiveSlot::default()
                }),
            );
        }
        snapshot
            .accounts
            .push(Some(clock_row(snapshot.context_slot)));
        snapshot.accounts.extend(
            demo_snapshot_keys(&profile, &request).unwrap()[6..]
                .iter()
                .map(|key| rows.get(key).cloned()),
        );
        (profile, request, snapshot, old_key, new_key)
    }

    fn local_snapshot(
        profile: &DevnetProfile,
        request: &ReconcileRequest,
        snapshot: &AccountSnapshot,
    ) -> AccountSnapshot {
        let keys = demo_snapshot_keys(profile, request).unwrap();
        AccountSnapshot {
            context_slot: snapshot.context_slot,
            accounts: account_keys(request)
                .unwrap()
                .iter()
                .map(|key| {
                    snapshot.accounts[keys.iter().position(|candidate| candidate == key).unwrap()]
                        .clone()
                })
                .collect(),
        }
    }

    #[test]
    fn terminal_birth_and_new_live_birth_share_the_actual_native_slot() {
        use flashpoint_keeper::planner::{decode_snapshot, encode_snapshot};
        for old_status in [state::status::VOID, state::status::RESOLVED] {
            for new_status in [state::status::OPEN, state::status::PAUSED] {
                let (profile, request, snapshot, old_key, new_key) =
                    shared_fixture(old_status, new_status, false);
                let proof = prove(&profile, &request, &snapshot).unwrap();
                assert_eq!(proof.chain().facts.len(), 2);
                assert!(proof
                    .chain()
                    .facts
                    .iter()
                    .all(|fact| fact.active_slot == Some(new_key)));
                let old_id = Market::try_deserialize(
                    &mut snapshot.accounts[demo_snapshot_keys(&profile, &request)
                        .unwrap()
                        .iter()
                        .position(|key| *key == old_key)
                        .unwrap()]
                    .as_ref()
                    .unwrap()
                    .data
                    .as_slice(),
                )
                .unwrap()
                .market_id;
                let old = proof
                    .chain()
                    .facts
                    .iter()
                    .find(|fact| fact.identity.market_id == old_id)
                    .unwrap();
                assert_eq!(old.market.as_ref().unwrap().paid_refunds, 0);
                assert_eq!(old.market.as_ref().unwrap().paid_winnings, 0);
                assert_eq!(
                    decode_snapshot(&encode_snapshot(proof.chain()).unwrap()).unwrap(),
                    *proof.chain()
                );
            }
        }
    }

    #[test]
    fn local_finalized_proof_preserves_shared_slot_and_native_terminal_counters() {
        use flashpoint_keeper::{reconcile::prove_snapshot, rpc::Commitment};
        let (profile, request, snapshot, _, new_key) =
            shared_fixture(state::status::VOID, state::status::PAUSED, false);
        let proof = prove_snapshot(
            &request,
            Commitment::Finalized,
            local_snapshot(&profile, &request, &snapshot),
        )
        .unwrap();
        assert!(proof
            .facts
            .iter()
            .all(|fact| fact.active_slot == Some(new_key)));
        assert_eq!(
            proof
                .facts
                .iter()
                .filter(|fact| fact.market.as_ref().unwrap().status == MarketStatusV1::Void)
                .count(),
            1
        );
    }

    #[test]
    fn absent_birth_preserves_a_known_live_question_slot_instead_of_false_absence() {
        let (profile, request, mut snapshot, old_key, new_key) =
            shared_fixture(state::status::VOID, state::status::OPEN, false);
        let keys = demo_snapshot_keys(&profile, &request).unwrap();
        snapshot.accounts[keys.iter().position(|key| *key == old_key).unwrap()] = None;
        let proof = prove(&profile, &request, &snapshot).unwrap();
        let absent = proof
            .chain()
            .facts
            .iter()
            .find(|fact| fact.market.is_none())
            .unwrap();
        assert_eq!(absent.active_slot, Some(new_key));
    }

    #[test]
    fn shared_slot_refuses_unknown_foreign_terminal_and_two_live_targets() {
        let (profile, request, snapshot, old_key, _) =
            shared_fixture(state::status::VOID, state::status::PAUSED, false);
        let keys = demo_snapshot_keys(&profile, &request).unwrap();
        let slot_index = keys
            .iter()
            .position(|key| {
                *key == FullTermsV1::decode(&request.original_terms[0])
                    .unwrap()
                    .active_slot_pda()
                    .unwrap()
                    .0
                    .to_bytes()
            })
            .unwrap();
        for pointer in [[8; 32], old_key] {
            let mut bad = snapshot.clone();
            let mut slot = ActiveSlot::try_deserialize(
                &mut bad.accounts[slot_index].as_ref().unwrap().data.as_slice(),
            )
            .unwrap();
            slot.market = pointer.into();
            bad.accounts[slot_index] = Some(program_row(&slot));
            assert!(prove(&profile, &request, &bad).is_err());
        }
        for (old_status, new_status, foreign) in [
            (state::status::OPEN, state::status::PAUSED, false),
            (state::status::VOID, state::status::RESOLVED, false),
            (state::status::VOID, state::status::PAUSED, true),
        ] {
            let (profile, request, bad, _, _) = shared_fixture(old_status, new_status, foreign);
            assert!(prove(&profile, &request, &bad).is_err());
        }
    }

    #[test]
    fn shared_slot_native_metadata_and_duplicate_local_rows_fail_closed() {
        use flashpoint_keeper::{reconcile::prove_snapshot, rpc::Commitment};
        let (profile, request, snapshot, _, _) =
            shared_fixture(state::status::VOID, state::status::OPEN, false);
        let keys = demo_snapshot_keys(&profile, &request).unwrap();
        let slot_key = FullTermsV1::decode(&request.original_terms[0])
            .unwrap()
            .active_slot_pda()
            .unwrap()
            .0
            .to_bytes();
        let slot_index = keys.iter().position(|key| *key == slot_key).unwrap();
        for mutation in 0..6 {
            let mut bad = snapshot.clone();
            let row = bad.accounts[slot_index].as_mut().unwrap();
            if mutation == 0 {
                row.owner = [0; 32];
            } else {
                let mut slot = ActiveSlot::try_deserialize(&mut row.data.as_slice()).unwrap();
                match mutation {
                    1 => slot.bump ^= 1,
                    2 => slot.rent_refund_to = [0; 32].into(),
                    3 => slot._reserved[0] = 1,
                    4 => slot.version = 2,
                    _ => slot.market = [0; 32].into(),
                }
                *row = program_row(&slot);
            }
            assert!(
                prove(&profile, &request, &bad).is_err(),
                "mutation {mutation}"
            );
        }
        let mut local = local_snapshot(&profile, &request, &snapshot);
        local.accounts[2] = None;
        assert!(prove_snapshot(&request, Commitment::Finalized, local).is_err());
        let mut local = local_snapshot(&profile, &request, &snapshot);
        let mut slot =
            ActiveSlot::try_deserialize(&mut local.accounts[4].as_ref().unwrap().data.as_slice())
                .unwrap();
        slot.market = [8; 32].into();
        local.accounts[4] = Some(program_row(&slot));
        assert!(prove_snapshot(&request, Commitment::Finalized, local).is_err());
    }
}

mod local_rehearsal {
    use super::*;
    use flashpoint_keeper::{
        indexer::origin_artifact::{verify_public_genesis, VerifiedPublicGenesis},
        reconcile::{
            prove_demo_context, prove_demo_snapshot, read_demo_context, read_demo_snapshot,
            DemoProfile, DemoProfileBindings, DemoTransportMode, LocalRehearsalProfile,
            LocalRehearsalProfileBindings, ReconcileError,
        },
        rpc::{DevnetRpc, LoopbackRpc, RpcLimits, RpcTransport},
    };
    use solana_genesis_config::GenesisConfig;

    const ENDPOINT: &str = "http://127.0.0.1:18999/";

    fn local_fixture(
        authority: Option<[u8; 32]>,
    ) -> (
        LocalRehearsalProfile,
        VerifiedPublicGenesis,
        flashpoint_keeper::reconcile::ReconcileRequest,
        AccountSnapshot,
    ) {
        let (devnet, mut request, mut snapshot) = demo_snapshot::joint_fixture();
        let pd = snapshot.accounts[1].as_mut().unwrap();
        pd.data[4..12].copy_from_slice(&0u64.to_le_bytes());
        pd.data[12] = u8::from(authority.is_some());
        pd.data[13..45].copy_from_slice(&authority.unwrap_or([0; 32]));
        let mut cfg = GenesisConfig::default();
        cfg.creation_time = 1_700_000_000;
        for index in 0..2 {
            let key = devnet.account_keys()[index];
            let row = snapshot.accounts[index].as_ref().unwrap();
            let native = cfg
                .accounts
                .entry(bs58::encode(key).into_string().parse().unwrap())
                .or_default();
            native.owner = bs58::encode(row.owner).into_string().parse().unwrap();
            native.lamports = row.lamports;
            native.executable = row.executable;
            native.data = row.data.clone();
        }
        let bytes = bincode::serialize(&cfg).unwrap();
        let artifact_digest: [u8; 32] = Sha256::digest(&bytes).into();
        let proof = verify_public_genesis(
            &bytes,
            artifact_digest,
            cfg.hash().to_bytes(),
            devnet.bindings().program,
            devnet.bindings().elf_digest,
        )
        .unwrap();
        let mut bindings = DemoProfileBindings::from(devnet.bindings());
        bindings.genesis = cfg.hash().to_bytes();
        bindings.upgrade_authority = authority;
        request.genesis = bindings.genesis;
        let profile = LocalRehearsalProfile::new(
            ENDPOINT,
            LocalRehearsalProfileBindings {
                accounts: bindings,
                genesis_artifact_digest: artifact_digest,
            },
            &proof,
        )
        .unwrap();
        (profile, proof, request, snapshot)
    }

    macro_rules! local_retained_none_test {
        ($name:ident, $option:expr) => {
            #[test]
            fn $name() {
                let (profile, _, request, snapshot) = local_fixture(None);
                let snapshot = retain_none_option(snapshot, $option);
                let original = snapshot.accounts.clone();
                let proof = prove_demo_snapshot(
                    &profile,
                    profile.bindings().genesis,
                    abi_digest(),
                    0,
                    11,
                    &request,
                    &snapshot,
                )
                .unwrap();
                assert_eq!(proof.context().mode(), DemoTransportMode::LocalRehearsal);
                assert_eq!(proof.context().context_slot(), 12);
                assert_eq!(snapshot.accounts, original);
            }
        };
    }
    local_retained_none_test!(local_retained_none_mint_authority, 0);
    local_retained_none_test!(local_retained_none_freeze_authority, 1);
    local_retained_none_test!(local_retained_none_delegate, 2);
    local_retained_none_test!(local_retained_none_native_reserve, 3);
    local_retained_none_test!(local_retained_none_close_authority, 4);

    #[test]
    fn local_retained_none_still_refuses_active_options_tags_and_semantic_drift() {
        let (profile, _, request, snapshot) = local_fixture(None);
        let snapshot = retained_none_snapshot(snapshot);
        for (index, bad) in invalid_spl_snapshots(&snapshot).iter().enumerate() {
            assert!(
                prove_demo_snapshot(
                    &profile,
                    profile.bindings().genesis,
                    abi_digest(),
                    0,
                    11,
                    &request,
                    bad
                )
                .is_err(),
                "case {index}"
            );
        }
    }

    #[test]
    fn e9_local_treasury_pin_is_separate_from_bound_admin_rent_refund() {
        for authority in [None, Some([6; 32])] {
            let (profile, _, request, snapshot) = local_fixture(authority);
            assert_e9_demo_rent_split(&profile, &request, &snapshot, 0);
        }
    }

    #[test]
    fn native_slot_zero_none_and_some_are_actual_local_admission() {
        for authority in [None, Some([6; 32])] {
            let (profile, _, request, snapshot) = local_fixture(authority);
            let local = LoopbackRpc::new(profile.endpoint(), RpcLimits::default()).unwrap();
            assert_eq!(local.endpoint(), profile.endpoint());
            assert_eq!(local.transport(), RpcTransport::Loopback);
            let proof = prove_demo_snapshot(
                &profile,
                profile.bindings().genesis,
                abi_digest(),
                0,
                11,
                &request,
                &snapshot,
            )
            .unwrap();
            assert_eq!(proof.context().mode(), DemoTransportMode::LocalRehearsal);
            assert_eq!(proof.context().endpoint(), ENDPOINT);
            assert_eq!(proof.context().bindings(), profile.bindings());
            assert_eq!(proof.context().bindings().upgrade_authority, authority);
            assert_eq!(proof.context().context_slot(), proof.chain().context_slot);
            assert_eq!(proof.context().config_seq(), 1);
            assert_eq!(proof.context().unix_ms(), 1_000_000);
            assert_eq!(proof.context().profile_digest(), profile.digest());
            assert!(prove_demo_snapshot(
                &profile,
                profile.bindings().genesis,
                abi_digest(),
                1,
                11,
                &request,
                &snapshot
            )
            .is_err());
            assert!(prove_demo_snapshot(
                &profile,
                [8; 32],
                abi_digest(),
                0,
                11,
                &request,
                &snapshot
            )
            .is_err());
            assert!(prove_demo_snapshot(
                &profile,
                profile.bindings().genesis,
                [8; 32],
                0,
                11,
                &request,
                &snapshot
            )
            .is_err());
            let mut bad_clock = snapshot.clone();
            bad_clock.accounts[5].as_mut().unwrap().data[..8].copy_from_slice(&11u64.to_le_bytes());
            assert!(prove_demo_snapshot(
                &profile,
                profile.bindings().genesis,
                abi_digest(),
                0,
                11,
                &request,
                &bad_clock
            )
            .is_err());
        }
    }

    #[test]
    fn a_supported_plain_genesis_is_not_an_upgradeable_local_profile() {
        let (profile, _, _, snapshot) = local_fixture(None);
        let mut cfg = GenesisConfig::default();
        cfg.creation_time = 1_700_000_000;
        let account = cfg
            .accounts
            .entry(
                bs58::encode(profile.bindings().program)
                    .into_string()
                    .parse()
                    .unwrap(),
            )
            .or_default();
        account.lamports = 1;
        account.owner = "BPFLoader2111111111111111111111111111111111"
            .parse()
            .unwrap();
        account.executable = true;
        account.data = snapshot.accounts[1].as_ref().unwrap().data[45..].to_vec();
        let bytes = bincode::serialize(&cfg).unwrap();
        let artifact_digest: [u8; 32] = Sha256::digest(&bytes).into();
        let origin = verify_public_genesis(
            &bytes,
            artifact_digest,
            cfg.hash().to_bytes(),
            profile.bindings().program,
            profile.bindings().elf_digest,
        )
        .unwrap();
        let mut accounts = profile.bindings().clone();
        accounts.genesis = cfg.hash().to_bytes();
        assert!(LocalRehearsalProfile::new(
            ENDPOINT,
            LocalRehearsalProfileBindings {
                accounts,
                genesis_artifact_digest: artifact_digest
            },
            &origin
        )
        .is_err());
    }

    #[test]
    fn local_expected_pins_and_native_proof_cannot_be_substituted() {
        let (profile, origin, _, snapshot) = local_fixture(None);
        for field in 0..8 {
            let mut bindings = LocalRehearsalProfileBindings {
                accounts: profile.bindings().clone(),
                genesis_artifact_digest: origin.artifact_digest(),
            };
            match field {
                0 => bindings.genesis_artifact_digest = [8; 32],
                1 => bindings.accounts.genesis = [8; 32],
                2 => bindings.accounts.abi_digest = [8; 32],
                3 => bindings.accounts.elf_digest = [8; 32],
                4 => bindings.accounts.elf_byte_length += 1,
                5 => bindings.accounts.program_data = [8; 32],
                6 => bindings.accounts.upgrade_authority = Some([8; 32]),
                _ => bindings.accounts.roles.usdc_mint = [8; 32],
            }
            assert!(
                LocalRehearsalProfile::new(ENDPOINT, bindings, &origin).is_err(),
                "field {field}"
            );
        }
        for field in 0..7 {
            let mut wrong = snapshot.clone();
            match field {
                0 => wrong.accounts[1].as_mut().unwrap().data[12] = 1,
                1 => wrong.accounts[1].as_mut().unwrap().data[4] = 1,
                2 => wrong.accounts[1].as_mut().unwrap().data[45] ^= 1,
                3 => wrong.accounts[1].as_mut().unwrap().data[13] = 1,
                4 => wrong.accounts[2].as_mut().unwrap().data[18] ^= 1,
                5 => wrong.accounts[3].as_mut().unwrap().data[36] ^= 1,
                _ => wrong.accounts[4].as_mut().unwrap().owner = [8; 32],
            }
            let context = AccountSnapshot {
                context_slot: wrong.context_slot,
                accounts: wrong.accounts[..6].to_vec(),
            };
            assert!(
                prove_demo_context(
                    &profile,
                    profile.bindings().genesis,
                    abi_digest(),
                    0,
                    11,
                    &context
                )
                .is_err(),
                "field {field}"
            );
        }
    }

    #[test]
    fn current_roles_are_bound_without_claiming_the_genesis_preload_fixes_roles() {
        let (profile, origin, _, snapshot) = local_fixture(None);
        for role in 0..5 {
            let mut bindings = LocalRehearsalProfileBindings {
                accounts: profile.bindings().clone(),
                genesis_artifact_digest: origin.artifact_digest(),
            };
            match role {
                0 => bindings.accounts.roles.admin = [8; 32],
                1 => bindings.accounts.roles.creator = [8; 32],
                2 => bindings.accounts.roles.resolver = [8; 32],
                3 => bindings.accounts.roles.pauser = [8; 32],
                _ => bindings.accounts.roles.rent_refund_to = [8; 32],
            }
            let changed = LocalRehearsalProfile::new(ENDPOINT, bindings, &origin).unwrap();
            assert_ne!(changed.digest(), profile.digest());
            let context = AccountSnapshot {
                context_slot: snapshot.context_slot,
                accounts: snapshot.accounts[..6].to_vec(),
            };
            assert!(prove_demo_context(
                &changed,
                profile.bindings().genesis,
                abi_digest(),
                0,
                11,
                &context
            )
            .is_err());
        }
    }

    #[test]
    fn local_endpoint_and_mode_refuse_before_any_rpc_exchange() {
        let (profile, origin, request, _) = local_fixture(None);
        for endpoint in [
            "https://api.devnet.solana.com",
            "http://localhost:18999/",
            "http://127.0.0.1:018999/",
            "http://127.0.0.1:18999",
            "http://127.0.0.1:18999/?x=1",
        ] {
            assert!(LocalRehearsalProfile::new(
                endpoint,
                LocalRehearsalProfileBindings {
                    accounts: profile.bindings().clone(),
                    genesis_artifact_digest: origin.artifact_digest()
                },
                &origin
            )
            .is_err());
        }
        let rpc = LoopbackRpc::new("http://127.0.0.1:19000/", RpcLimits::default())
            .unwrap()
            .into_client();
        assert_eq!(rpc.transport(), RpcTransport::Loopback);
        assert_eq!(rpc.endpoint(), "http://127.0.0.1:19000/");
        assert_eq!(
            read_demo_context(&rpc, &profile, 0, 11).unwrap_err(),
            ReconcileError::Identity
        );
        assert_eq!(
            read_demo_snapshot(&rpc, &profile, 0, 11, &request).unwrap_err(),
            ReconcileError::Identity
        );
        let rpc = DevnetRpc::new("https://api.devnet.solana.com", RpcLimits::default())
            .unwrap()
            .into_client();
        assert_eq!(rpc.transport(), RpcTransport::Devnet);
        assert_eq!(
            read_demo_context(&rpc, &profile, 0, 11).unwrap_err(),
            ReconcileError::Identity
        );
        let (devnet, _) = fixture();
        let local = LoopbackRpc::new(ENDPOINT, RpcLimits::default())
            .unwrap()
            .into_client();
        assert_eq!(
            read_demo_context(&local, &devnet, 10, 11).unwrap_err(),
            ReconcileError::Identity
        );
    }

    #[test]
    fn mode_and_exact_endpoint_are_part_of_local_identity() {
        let (profile, origin, _, snapshot) = local_fixture(Some([6; 32]));
        let other = LocalRehearsalProfile::new(
            "http://[::1]:18999/",
            LocalRehearsalProfileBindings {
                accounts: profile.bindings().clone(),
                genesis_artifact_digest: origin.artifact_digest(),
            },
            &origin,
        )
        .unwrap();
        assert_ne!(other.digest(), profile.digest());
        let (devnet, _) = fixture();
        let mut b = devnet.bindings().clone();
        b.genesis = profile.bindings().genesis;
        let genesis = b.genesis;
        let configured = DevnetProfile::new(b).unwrap();
        assert_ne!(configured.digest(), profile.digest());
        let current = AccountSnapshot {
            context_slot: snapshot.context_slot,
            accounts: snapshot.accounts[..5].to_vec(),
        };
        assert!(
            prove_devnet_admission(&configured, genesis, abi_digest(), 0, 11, &current).is_err()
        );
        assert_eq!(DemoProfile::mode(&configured), DemoTransportMode::Devnet);
    }

    // Synthetic loopback only. Transport capture does not authenticate a Bank.
    mod original_capture {
        use super::*;
        use base64::{engine::general_purpose::STANDARD, Engine};
        use flashpoint_keeper::{
            reconcile::{read_original_demo_context, read_original_demo_snapshot},
            rpc::RpcClient,
        };
        use serde_json::{json, Value};
        use std::{
            io::{Read, Write},
            net::TcpListener,
            sync::mpsc,
            thread,
            time::{Duration, Instant},
        };

        fn entity(snapshot: &AccountSnapshot) -> Vec<u8> {
            let rows: Vec<_> = snapshot.accounts.iter().map(|row| match row {
                None => Value::Null,
                Some(row) => {
                    let mut value = json!({
                        "owner": bs58::encode(row.owner).into_string(),
                        "data": [STANDARD.encode(&row.data), "base64"],
                        "executable": row.executable, "lamports": row.lamports,
                        "rentEpoch": row.rent_epoch,
                    });
                    if let Some(space) = row.space { value["space"] = json!(space); }
                    value
                },
            }).collect();
            // Keep original whitespace to detect accidental parse/re-encode.
            serde_json::to_vec_pretty(&json!({"jsonrpc":"2.0", "id":1,
                "result":{"context":{"slot":snapshot.context_slot}, "value":rows}})).unwrap()
        }

        fn script<T>(
            snapshot: &AccountSnapshot,
            genesis_drift: Option<(usize, [u8; 32])>,
            action: impl FnOnce(&RpcClient, &LocalRehearsalProfile) -> T,
        ) -> (T, Vec<Vec<u8>>, Vec<u8>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let endpoint = format!("http://{}/", listener.local_addr().unwrap());
            let (base, origin, _, _) = local_fixture(None);
            let profile = LocalRehearsalProfile::new(&endpoint, LocalRehearsalProfileBindings {
                accounts: base.bindings().clone(),
                genesis_artifact_digest: origin.artifact_digest(),
            }, &origin).unwrap();
            let genesis = profile.bindings().genesis;
            let original = entity(snapshot);
            let response = original.clone();
            let (done, completion) = mpsc::channel();
            let task = thread::spawn(move || {
                let start = Instant::now();
                let mut requests = Vec::new();
                let mut genesis_calls = 0;
                let mut completed = false;
                loop {
                    if !matches!(completion.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                        completed = true;
                    }
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            // BSD/macOS accepted sockets inherit the listener's O_NONBLOCK.
                            stream.set_nonblocking(false).unwrap();
                            stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                            let mut header = Vec::new();
                            while !header.ends_with(b"\r\n\r\n") {
                                let mut byte = [0]; stream.read_exact(&mut byte).unwrap();
                                header.push(byte[0]); assert!(header.len() < 8192);
                            }
                            let header = String::from_utf8(header).unwrap();
                            assert!(header.starts_with("POST / HTTP/1.1\r\n"));
                            let length: usize = header.lines().find_map(|line|
                                line.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();
                            assert!(length < 16384);
                            let mut body = vec![0; length]; stream.read_exact(&mut body).unwrap();
                            let request: Value = serde_json::from_slice(&body).unwrap();
                            requests.push(body); assert!(requests.len() <= 6, "unexpected extra request");
                            let body = match request["method"].as_str().unwrap() {
                                "getGenesisHash" => {
                                    genesis_calls += 1;
                                    let hash = match genesis_drift {
                                        Some((call, hash)) if call == genesis_calls => hash,
                                        _ => genesis,
                                    };
                                    serde_json::to_vec(&json!({"jsonrpc":"2.0", "id":1,
                                        "result":bs58::encode(hash).into_string()})).unwrap()
                                }
                                "getMultipleAccounts" => response.clone(),
                                method => panic!("unexpected method {method}"),
                            };
                            let header = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                            stream.write_all(header.as_bytes()).unwrap();
                            stream.write_all(&body).unwrap();
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            if completed { return requests; }
                            assert!(start.elapsed() < Duration::from_secs(5));
                            thread::sleep(Duration::from_millis(1));
                        }
                        Err(error) => panic!("script accept {error}"),
                    }
                }
            });
            let rpc = LoopbackRpc::new(&endpoint, RpcLimits::default()).unwrap().into_client();
            let result = action(&rpc, &profile);
            done.send(()).unwrap();
            (result, task.join().unwrap(), original)
        }

        fn assert_original(
            exchange: &flashpoint_keeper::rpc::NativeOriginalAccountExchange,
            requests: &[Vec<u8>], original: &[u8], keys: &[[u8; 32]], floor: u64,
        ) {
            assert_eq!(requests.len(), 3, "two genesis checks around one account request");
            let methods: Vec<_> = requests.iter().map(|body|
                serde_json::from_slice::<Value>(body).unwrap()["method"].as_str().unwrap().to_owned()).collect();
            assert_eq!(methods, ["getGenesisHash", "getMultipleAccounts", "getGenesisHash"]);
            assert_eq!(exchange.request_body(), requests[1].as_slice());
            assert_eq!(exchange.response_body(), original);
            assert_eq!(exchange.account_keys(), keys);
            assert_eq!(exchange.min_context_slot(), floor);
            assert_eq!(exchange.transport(), RpcTransport::Loopback);
            let request: Value = serde_json::from_slice(exchange.request_body()).unwrap();
            let encoded: Vec<_> = keys.iter().map(|key| bs58::encode(key).into_string()).collect();
            assert_eq!(request["params"][0], json!(encoded));
            assert_eq!(request["params"][1], json!({"commitment":"finalized",
                "minContextSlot":floor, "encoding":"base64"}));
            let clock = exchange.snapshot().accounts[5].as_ref().unwrap();
            assert_eq!(clock.data.len(), 40);
            assert_eq!(u64::from_le_bytes(clock.data[..8].try_into().unwrap()), 12);
        }

        #[test]
        fn context_retains_exact_original_exchange_and_existing_admission() {
            let (_, _, _, mut snapshot) = local_fixture(None);
            snapshot.accounts.truncate(6);
            let ((result, keys), requests, body) = script(&snapshot, None, |rpc, profile| {
                let keys = profile.account_keys().to_vec();
                let mut keys = keys;
                keys.push("SysvarC1ock11111111111111111111111111111111".parse::<Pubkey>().unwrap().to_bytes());
                (read_original_demo_context(rpc, profile, 0, 11), keys)
            });
            let original = result.unwrap();
            assert_original(original.exchange(), &requests, &body, &keys, 11);
            assert_eq!(original.context().context_slot(), 12);
            assert_eq!(original.context().unix_ms(), 1_000_000);
            assert_eq!(original.context().config_seq(), 1);
            assert_eq!(original.context().endpoint(), original.exchange().endpoint());
            assert_eq!(original.exchange().snapshot(), &snapshot);
        }

        #[test]
        fn snapshot_retains_union_order_current_floor_clock_and_market() {
            let (_, _, request, snapshot) = local_fixture(None);
            let ((result, keys), requests, body) = script(&snapshot, None, |rpc, profile| {
                let keys = flashpoint_keeper::reconcile::demo_snapshot_keys(profile, &request).unwrap();
                (read_original_demo_snapshot(rpc, profile, 0, 11, &request), keys)
            });
            let original = result.unwrap();
            assert_original(original.exchange(), &requests, &body, &keys, 12);
            assert_eq!(original.snapshot().context().context_slot(), 12);
            assert_eq!(original.snapshot().chain().context_slot, 12);
            assert_eq!(original.snapshot().chain().facts.len(), 1);
            assert_eq!(original.exchange().snapshot(), &snapshot);
        }

        #[test]
        fn context_and_snapshot_legacy_values_and_request_sequences_are_preserved() {
            let (_, _, request, snapshot) = local_fixture(None);
            let (result, requests, _) = script(&snapshot, None, |rpc, profile| {
                (read_original_demo_snapshot(rpc, profile, 0, 11, &request),
                    read_demo_snapshot(rpc, profile, 0, 11, &request))
            });
            let original = result.0.unwrap(); let legacy = result.1.unwrap();
            assert_eq!(original.snapshot().chain(), legacy.chain());
            assert_eq!(original.snapshot().context().profile_digest(), legacy.context().profile_digest());
            assert_eq!(original.snapshot().context().unix_ms(), legacy.context().unix_ms());
            assert_eq!(requests.len(), 6);
            let mut context = snapshot; context.accounts.truncate(6);
            let (result, requests, _) = script(&context, None, |rpc, profile|
                (read_original_demo_context(rpc, profile, 0, 11),
                    read_demo_context(rpc, profile, 0, 11)));
            let original = result.0.unwrap(); let legacy = result.1.unwrap();
            assert_eq!(original.context().profile_digest(), legacy.profile_digest());
            assert_eq!(original.context().unix_ms(), legacy.unix_ms());
            assert_eq!(original.context().config_seq(), legacy.config_seq());
            assert_eq!(requests.len(), 6);
        }

        #[test]
        fn original_snapshot_keeps_existing_config_clock_owner_status_and_floor_refusals() {
            let (_, _, request, snapshot) = local_fixture(None);
            for case in 0..7 {
                let mut bad = snapshot.clone();
                let mut request = request.clone();
                let mut minimum = 11;
                let expected = match case {
                    0 => { bad.accounts[2].as_mut().unwrap().data[18] ^= 1; ReconcileError::Roles }
                    1 => { bad.accounts[5].as_mut().unwrap().data[..8].copy_from_slice(&13u64.to_le_bytes()); ReconcileError::Account }
                    2 => { bad.accounts[6].as_mut().unwrap().owner = [0; 32]; ReconcileError::Account }
                    3 => {
                        use anchor_lang::AccountDeserialize;
                        let row = bad.accounts[6].as_mut().unwrap();
                        let mut market = state::Market::try_deserialize(&mut row.data.as_slice()).unwrap();
                        market.status = 255;
                        row.data.clear(); market.try_serialize(&mut row.data).unwrap();
                        ReconcileError::Account
                    }
                    4 => { request.persisted_floor = 13; ReconcileError::Rpc }
                    5 => { request.observed_floor = 13; ReconcileError::Rpc }
                    _ => { minimum = 13; ReconcileError::Rpc }
                };
                let (errors, requests, _) = script(&bad, None, |rpc, profile| (
                    read_original_demo_snapshot(rpc, profile, 0, minimum, &request).unwrap_err(),
                    read_demo_snapshot(rpc, profile, 0, minimum, &request).unwrap_err(),
                ));
                assert_eq!(errors, (expected, expected), "case {case}");
                assert_eq!(requests.len(), if case >= 4 { 4 } else { 6 });
            }
        }

        #[test]
        fn original_readers_keep_genesis_and_transport_domain_refusals() {
            let (_, _, request, snapshot) = local_fixture(None);
            for call in [1, 2] {
                let (error, requests, _) = script(&snapshot, Some((call, [8; 32])), |rpc, profile|
                    read_original_demo_snapshot(rpc, profile, 0, 11, &request).unwrap_err());
                assert_eq!(error, ReconcileError::Chain);
                assert_eq!(requests.len(), if call == 1 { 1 } else { 3 });
            }
            let mut context = snapshot.clone(); context.accounts.truncate(6);
            for call in [1, 2] {
                let (error, requests, _) = script(&context, Some((call, [8; 32])), |rpc, profile|
                    read_original_demo_context(rpc, profile, 0, 11).unwrap_err());
                assert_eq!(error, ReconcileError::Chain);
                assert_eq!(requests.len(), if call == 1 { 1 } else { 3 });
            }
            let (local, _, _, _) = local_fixture(None);
            let rpc = LoopbackRpc::new("http://127.0.0.1:19000/", RpcLimits::default()).unwrap().into_client();
            assert_eq!(read_original_demo_context(&rpc, &local, 0, 11).unwrap_err(), ReconcileError::Identity);
            assert_eq!(read_original_demo_snapshot(&rpc, &local, 0, 11, &request).unwrap_err(), ReconcileError::Identity);
            let (devnet, _) = fixture();
            assert_eq!(read_original_demo_context(&rpc, &devnet, 10, 11).unwrap_err(), ReconcileError::Identity);
            assert_eq!(read_original_demo_snapshot(&rpc, &devnet, 10, 11, &request).unwrap_err(), ReconcileError::Identity);
        }
    }
}

#[test]
fn public_clock_exact_equality_preserves_all_native_predicates() {
    use anchor_lang::solana_program::clock::Clock;
    use flashpoint_keeper::reconcile::{prove_demo_context, ReconcileError};
    let (profile, mut snapshot) = fixture();
    snapshot.accounts.push(Some(RpcAccount {
        owner: "Sysvar1111111111111111111111111111111111111".parse::<Pubkey>().unwrap().to_bytes(),
        data: bincode::serialize(&Clock { slot:12, unix_timestamp:1000,..Clock::default() }).unwrap(),
        executable:false,lamports:1,rent_epoch:0,space:Some(40),
    }));
    assert!(prove_demo_context(&profile,[9;32],abi_digest(),10,11,&snapshot).is_ok());
    for fault in 0..9 {
        let mut bad = snapshot.clone();
        let row = bad.accounts[5].as_mut().unwrap();
        match fault {
            0 => row.owner = [0;32],
            1 => row.executable = true,
            2 => row.lamports = 0,
            3 => row.space = Some(41),
            4 => row.data.push(0),
            5 => row.data[..8].copy_from_slice(&11u64.to_le_bytes()),
            6 => row.data[..8].copy_from_slice(&13u64.to_le_bytes()),
            7 => row.data[32..40].copy_from_slice(&(-1i64).to_le_bytes()),
            _ => row.data[32..40].copy_from_slice(&i64::MAX.to_le_bytes()),
        }
        assert_eq!(prove_demo_context(&profile,[9;32],abi_digest(),10,11,&bad).unwrap_err(),
            ReconcileError::Account,"fault {fault}");
    }
}


#[test]
fn confirmed_devnet_core_admission_retains_only_validated_deploy_slot() {
    let (profile,snapshot)=fixture();
    let proof=prove_devnet_admission(&profile,[9;32],abi_digest(),10,11,&snapshot).unwrap();
    assert_eq!(proof.deploy_slot(),10);assert_eq!(proof.context_slot(),12);
    for slot in [0,9,11,13] {
        assert!(prove_devnet_admission(&profile,[9;32],abi_digest(),slot,11,&snapshot).is_err());
    }
}
#[test]
fn confirmed_devnet_core_profile_clone_preserves_checked_admission_identity() {
    let (profile,snapshot)=fixture();
    let proof=prove_devnet_admission(&profile,[9;32],abi_digest(),10,11,&snapshot).unwrap();
    assert_eq!(profile.clone().digest(),proof.clone().profile_digest());
    assert_eq!(proof.clone().deploy_slot(),10);
}
#[test]
fn confirmed_devnet_core_entries_refuse_local_transport_before_network() {
    use flashpoint_keeper::rpc::{LoopbackRpc,RpcError,RpcLimits};
    let (profile,snapshot)=fixture();
    let proof=prove_devnet_admission(&profile,[9;32],abi_digest(),10,11,&snapshot).unwrap();
    let rpc=LoopbackRpc::new("http://127.0.0.1:9/",RpcLimits::default()).unwrap().into_client();
    assert_eq!(rpc.native_confirmed_devnet_user_accounts(&profile,&proof,&[[4;32]],12).unwrap_err(),RpcError::InvalidInput);
    assert_eq!(rpc.native_confirmed_devnet_user_latest(&profile,&proof,12).unwrap_err(),RpcError::InvalidInput);
    assert_eq!(rpc.native_confirmed_devnet_user_height(&profile,&proof,12).unwrap_err(),RpcError::InvalidInput);
    assert!(matches!(rpc.native_confirmed_devnet_user_simulation(&profile,&proof,&[],&[4;32],&[[4;32]],12),Err(RpcError::InvalidInput)));
    assert!(matches!(rpc.native_confirmed_devnet_user_costs(&profile,&proof,&[],&[4;32],&[],12),Err(RpcError::InvalidInput)));
}
