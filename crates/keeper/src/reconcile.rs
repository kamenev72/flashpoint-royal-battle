//! Finalized account proof over one atomic RPC response. Account layouts and
//! lifecycle postconditions remain owned by the program and planner.
use crate::{
    planner::{
        self, ChainSnapshotV1, CommandV1, MarketFactV1, MarketIdentityV1, MarketStatusV1,
        ObservedMarketV1, VoidReasonV1,
    },
    rpc::{AccountSnapshot, Commitment, LoopbackRpc, NativeOriginalAccountExchange, RpcAccount, RpcError},
};
use anchor_lang::{prelude::Pubkey, AccountDeserialize, Space};
use market_client::{
    state::{self, ActiveSlot, Config, Market},
    templates::FullTermsV1,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconcileError {
    Request,
    Coverage,
    Finality,
    Regression,
    Account,
    Identity,
    Roles,
    Counters,
    Chain,
    Rpc,
    /// Finalized bank has not yet reached the requested immutable context floor.
    ContextPending,
    Postcondition,
}
impl fmt::Display for ReconcileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "account reconciliation refused: {self:?}")
    }
}
impl std::error::Error for ReconcileError {}
pub type Result<T> = std::result::Result<T, ReconcileError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpectedRoles {
    pub admin: [u8; 32],
    pub creator: [u8; 32],
    pub resolver: [u8; 32],
    pub pauser: [u8; 32],
    /// Immutable caller-owned public context for every term in this request.
    pub usdc_mint: [u8; 32],
    pub rent_refund_to: [u8; 32],
}
#[derive(Debug, Clone)]
pub struct ReconcileRequest {
    pub genesis: [u8; 32],
    pub source: u8,
    pub fixture: u64,
    /// Exact original canonical terms, including original opening score/cursor.
    pub original_terms: Vec<Vec<u8>>,
    pub persisted_floor: u64,
    pub observed_floor: u64,
    pub roles: ExpectedRoles,
}
fn terms(request: &ReconcileRequest) -> Result<Vec<FullTermsV1>> {
    if !matches!(request.source, 1 | 2 | 7) || request.original_terms.len() > 49 {
        return Err(ReconcileError::Request);
    }
    let mut output = Vec::new();
    let mut ids = BTreeSet::new();
    for bytes in &request.original_terms {
        let t = FullTermsV1::decode(bytes).map_err(|_| ReconcileError::Identity)?;
        if t.source_id != request.source
            || t.fixture_id != request.fixture
            || !ids.insert(t.market_id().map_err(|_| ReconcileError::Identity)?)
        {
            return Err(ReconcileError::Identity);
        }
        output.push(t);
    }
    output.sort_by_key(|t| t.market_id().expect("validated terms"));
    Ok(output)
}
fn market_address(t: &FullTermsV1) -> Result<(Pubkey, u8)> {
    Ok(Pubkey::find_program_address(
        &[
            state::seeds::MARKET,
            &t.market_id().map_err(|_| ReconcileError::Identity)?,
        ],
        &market_client::ID,
    ))
}
/// Positional keys for exactly one getMultipleAccounts response, never chunks.
pub fn account_keys(request: &ReconcileRequest) -> Result<Vec<[u8; 32]>> {
    let mut keys = vec![
        Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID)
            .0
            .to_bytes(),
    ];
    for t in terms(request)? {
        keys.push(market_address(&t)?.0.to_bytes());
        keys.push(
            t.active_slot_pda()
                .map_err(|_| ReconcileError::Identity)?
                .0
                .to_bytes(),
        );
    }
    Ok(keys)
}
pub(crate) fn decode<T: AccountDeserialize + Space>(account: &RpcAccount) -> Result<T> {
    if account.owner != market_client::ID.to_bytes()
        || account.executable
        || account.data.len() != 8 + T::INIT_SPACE
        || account
            .space
            .is_some_and(|space| space != account.data.len() as u64)
    {
        let kind=if std::any::type_name::<T>().ends_with("::Config"){"config"}
            else if std::any::type_name::<T>().ends_with("::Market"){"market"}else{"other"};
        eprintln!("FP005_DEMO_ACCOUNT_REFUSAL CHECK=layout KIND={kind} OWNER_MATCH={} EXECUTABLE={} LENGTH={} EXPECTED_LENGTH={}",
            account.owner==market_client::ID.to_bytes(),account.executable,account.data.len(),8+T::INIT_SPACE);
        return Err(ReconcileError::Account);
    }
    let mut bytes = account.data.as_slice();
    let value = T::try_deserialize(&mut bytes).map_err(|_| ReconcileError::Account)?;
    Ok(value)
}
fn check_config(account: &RpcAccount, roles: ExpectedRoles) -> Result<()> {
    let c: Config = decode(account)?;
    let bump = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID).1;
    if c.version != state::ACCOUNT_VERSION
        || c.bump != bump
        || c.seq == 0
        || c._reserved != [0; 128]
        || c.kora_payment_destination != Pubkey::default()
        || c.max_network_fee_micro != 0
    {
        return Err(ReconcileError::Account);
    }
    if c.admin.to_bytes() != roles.admin
        || c.creator_authority.to_bytes() != roles.creator
        || c.resolver_authority.to_bytes() != roles.resolver
        || c.pauser_authority.to_bytes() != roles.pauser
        || c.usdc_mint.to_bytes() != roles.usdc_mint
    {
        return Err(ReconcileError::Roles);
    }
    Ok(())
}
fn observed(account: &RpcAccount, t: &FullTermsV1) -> Result<ObservedMarketV1> {
    let m: Market = decode(account)?;
    let (pda, bump) = market_address(t)?;
    let vault_bump =
        Pubkey::find_program_address(&[state::seeds::VAULT, pda.as_ref()], &market_client::ID).1;
    let identity = MarketIdentityV1::from_terms(t).map_err(|_| ReconcileError::Identity)?;
    if m.version != state::ACCOUNT_VERSION
        || m.bump != bump
        || m.vault_bump != vault_bump
        || !market_client::bonus::market_reserved_valid(&m._reserved, m.buy_count)
        || m.alpha_q64 != state::ALPHA_Q64
    {
        return Err(ReconcileError::Account);
    }
    if m.market_id != identity.market_id
        || m.source_id != identity.source
        || m.fixture_id != identity.fixture
        || m.template_id != identity.template_id
        || m.template_version != identity.template_version
        || m.question_key != identity.question_key
        || m.birth_ref != identity.birth_ref
        || m.terms_hash != identity.terms_hash
        || m.k != identity.k
    {
        return Err(ReconcileError::Identity);
    }
    if m.outcomes[usize::from(m.k)..]
        .iter()
        .any(|o| o.r != 0 || o.s != 0 || o.p != state::P0_Q64)
    {
        return Err(ReconcileError::Counters);
    }
    let reserve = m.outcomes[..usize::from(m.k)]
        .iter()
        .try_fold(0u64, |sum, o| sum.checked_add(o.r))
        .ok_or(ReconcileError::Counters)?;
    let liabilities = m
        .cashback_accrued
        .checked_add(m.referral_accrued)
        .and_then(|n| n.checked_add(m.treasury_withdrawn))
        .ok_or(ReconcileError::Counters)?;
    if reserve != m.reserve_r
        || m.reserve_r.checked_add(m.fee_locked) != Some(m.total_gross)
        || liabilities > m.fee_locked
        || m.referral_swept > m.referral_accrued
        || m.paid_winnings > m.r_final
        || m.paid_cashback > m.cashback_accrued
        || m.paid_refunds > m.total_gross
        || m.event_seq == 0
        || m.event_seq <= m.lifecycle_seq
        || u64::from(m.epoch) > m.lifecycle_seq
    {
        return Err(ReconcileError::Counters);
    }
    let status = match m.status {
        state::status::OPEN => MarketStatusV1::Open,
        state::status::PAUSED => MarketStatusV1::Paused,
        state::status::RESOLVED => MarketStatusV1::Resolved,
        state::status::VOID => MarketStatusV1::Void,
        _ => return Err(ReconcileError::Account),
    };
    let reason = match m.void_reason {
        state::void_reason::NONE => VoidReasonV1::None,
        state::void_reason::WINNER_NO_SHARES => VoidReasonV1::WinnerNoShares,
        state::void_reason::FALSE_PREMISE => VoidReasonV1::FalsePremise,
        state::void_reason::EPISODE_CANCELLED => VoidReasonV1::EpisodeCancelled,
        state::void_reason::UNRESOLVABLE => VoidReasonV1::Unresolvable,
        _ => return Err(ReconcileError::Account),
    };
    match status {
        MarketStatusV1::Open | MarketStatusV1::Paused => {
            if m.r_final != 0 || m.s_winner != 0 || m.winning_outcome != 0 {
                return Err(ReconcileError::Counters);
            }
        }
        MarketStatusV1::Resolved => {
            if m.r_final != m.reserve_r {
                return Err(ReconcileError::Counters);
            }
        }
        MarketStatusV1::Void => {
            if m.r_final != 0 || m.s_winner != 0 || m.winning_outcome != 0 {
                return Err(ReconcileError::Counters);
            }
        }
    }
    Ok(ObservedMarketV1 {
        account_version: m.version,
        status,
        epoch: m.epoch,
        lifecycle_seq: m.lifecycle_seq,
        event_seq: m.event_seq,
        admission_deadline_slot: m.admission_deadline_slot,
        winning_outcome: m.winning_outcome,
        void_reason: reason,
        resolution_ref: m.resolution_ref,
        winning_shares: m.s_winner,
        outcome_shares: m.outcomes[..usize::from(m.k)].iter().map(|o| o.s).collect(),
        paid_winnings: m.paid_winnings,
        paid_cashback: m.paid_cashback,
        paid_refunds: m.paid_refunds,
    })
}
/// Caller supplies the commitment used for the response. Only finalized proof
/// can flow to planner/store; confirmed evidence stays pending in sender.
pub fn prove_snapshot(
    request: &ReconcileRequest,
    commitment: Commitment,
    snapshot: AccountSnapshot,
) -> Result<ChainSnapshotV1> {
    if commitment != Commitment::Finalized {
        return Err(ReconcileError::Finality);
    }
    prove_snapshot_account_data(request,snapshot)
}
// Account/identity/counter validation is shared by finalized reconciliation and
// read-only confirmed quote DATA. This helper never assigns commitment.
fn prove_snapshot_account_data(request:&ReconcileRequest,snapshot:AccountSnapshot)->Result<ChainSnapshotV1> {
    if snapshot.context_slot < request.persisted_floor.max(request.observed_floor) {
        return Err(ReconcileError::Regression);
    }
    let ts = terms(request)?;
    if snapshot.accounts.len() != 1 + 2 * ts.len() {
        return Err(ReconcileError::Coverage);
    }
    check_config(
        snapshot.accounts[0]
            .as_ref()
            .ok_or(ReconcileError::Coverage)?,
        request.roles,
    )?;
    let mut facts = Vec::with_capacity(ts.len());
    let mut slot_rows = BTreeMap::new();
    for (t, pair) in ts.iter().zip(snapshot.accounts[1..].chunks_exact(2)) {
        let identity = MarketIdentityV1::from_terms(t).map_err(|_| ReconcileError::Identity)?;
        let market = pair[0].as_ref().map(|a| observed(a, t)).transpose()?;
        let (slot_key, slot_bump) = t.active_slot_pda().map_err(|_| ReconcileError::Identity)?;
        // The local positional RPC path repeats a shared key. Every occurrence
        // must attest the same native row, including actual account absence.
        if let Some(previous) = slot_rows.insert(slot_key, pair[1].as_ref()) {
            if previous != pair[1].as_ref() {
                return Err(ReconcileError::Coverage);
            }
        }
        let active_slot = pair[1]
            .as_ref()
            .map(|a| {
                let s: ActiveSlot = decode(a)?;
                if s.version != state::ACCOUNT_VERSION
                    || s.bump != slot_bump
                    || s.rent_refund_to.to_bytes() != request.roles.rent_refund_to
                    || s._reserved != [0; 32]
                {
                    return Err(ReconcileError::Identity);
                }
                Ok(s.market.to_bytes())
            })
            .transpose()?;
        match &market {
            None if active_slot == Some(market_address(t)?.0.to_bytes()) => {
                return Err(ReconcileError::Coverage)
            }
            Some(m)
                if matches!(m.status, MarketStatusV1::Open | MarketStatusV1::Paused)
                    && active_slot != Some(market_address(t)?.0.to_bytes()) =>
            {
                return Err(ReconcileError::Coverage)
            }
            Some(m)
                if matches!(m.status, MarketStatusV1::Resolved | MarketStatusV1::Void)
                    && active_slot == Some(market_address(t)?.0.to_bytes()) =>
            {
                return Err(ReconcileError::Coverage)
            }
            _ => {}
        }
        facts.push(MarketFactV1 {
            identity,
            market,
            active_slot,
        });
    }
    let proof = ChainSnapshotV1 {
        version: 1,
        genesis: request.genesis,
        program: market_client::ID.to_bytes(),
        source: request.source,
        fixture: request.fixture,
        context_slot: snapshot.context_slot,
        facts,
    };
    planner::encode_snapshot(&proof).map_err(|_| ReconcileError::Account)?;
    Ok(proof)
}
pub fn read_finalized(rpc: &LoopbackRpc, request: &ReconcileRequest) -> Result<ChainSnapshotV1> {
    if rpc.genesis_hash().map_err(|_| ReconcileError::Rpc)? != request.genesis {
        return Err(ReconcileError::Chain);
    }
    let keys = account_keys(request)?;
    let snapshot = rpc
        .multiple_accounts(&keys, request.persisted_floor.max(request.observed_floor))
        .map_err(|error| match error {
            RpcError::Remote(-32016) => ReconcileError::ContextPending,
            _ => ReconcileError::Rpc,
        })?;
    prove_snapshot(request, Commitment::Finalized, snapshot)
}
/// Account satisfaction does not assert a successful transaction signature.
pub fn command_postcondition(command: &CommandV1, snapshot: &ChainSnapshotV1) -> Result<bool> {
    planner::encode_snapshot(snapshot).map_err(|_| ReconcileError::Account)?;
    if snapshot.genesis != command.basis.genesis
        || snapshot.program != command.basis.program
        || snapshot.source != command.basis.source
        || snapshot.fixture != command.basis.fixture
    {
        return Err(ReconcileError::Chain);
    }
    if snapshot.context_slot < command.basis.context_slot {
        return Err(ReconcileError::Regression);
    }
    let t = FullTermsV1::decode(&command.original_terms).map_err(|_| ReconcileError::Identity)?;
    let id = MarketIdentityV1::from_terms(&t).map_err(|_| ReconcileError::Identity)?;
    let fact = snapshot
        .facts
        .iter()
        .find(|f| f.identity == id)
        .ok_or(ReconcileError::Coverage)?;
    planner::observed_postcondition(command, fact).map_err(|_| ReconcileError::Postcondition)
}

/// Supplied expected public configuration. It grants no deployment or proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevnetProfileBindings {
    pub genesis: [u8; 32],
    pub program: [u8; 32],
    pub config: [u8; 32],
    pub program_data: [u8; 32],
    pub mint: [u8; 32],
    pub referral_vault: [u8; 32],
    pub upgrade_authority: [u8; 32],
    pub elf_digest: [u8; 32],
    pub elf_byte_length: u64,
    pub abi_digest: [u8; 32],
    pub roles: ExpectedRoles,
}

/// Expected public pins shared by both account-admission modes. This value is
/// configuration, never a native origin or current-bank proof.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DemoProfileBindings {
    pub genesis: [u8; 32],
    pub program: [u8; 32],
    pub config: [u8; 32],
    pub program_data: [u8; 32],
    pub mint: [u8; 32],
    pub referral_vault: [u8; 32],
    pub upgrade_authority: Option<[u8; 32]>,
    pub elf_digest: [u8; 32],
    pub elf_byte_length: u64,
    pub abi_digest: [u8; 32],
    pub roles: ExpectedRoles,
}
impl From<&DevnetProfileBindings> for DemoProfileBindings {
    fn from(b: &DevnetProfileBindings) -> Self {
        Self {
            genesis: b.genesis,
            program: b.program,
            config: b.config,
            program_data: b.program_data,
            mint: b.mint,
            referral_vault: b.referral_vault,
            upgrade_authority: Some(b.upgrade_authority),
            elf_digest: b.elf_digest,
            elf_byte_length: b.elf_byte_length,
            abi_digest: b.abi_digest,
            roles: b.roles,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DemoTransportMode {
    LocalRehearsal,
    Devnet,
}
impl DemoTransportMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LocalRehearsal => "local-rehearsal",
            Self::Devnet => "devnet",
        }
    }
}
mod demo_profile_sealed {
    pub trait Sealed {}
}
/// Only checked native profiles implement this trait. External callers cannot
/// turn expected pins or a deserialized witness into a local origin admission.
pub trait DemoProfile: demo_profile_sealed::Sealed {
    fn bindings(&self) -> &DemoProfileBindings;
    fn digest(&self) -> [u8; 32];
    fn endpoint(&self) -> &str;
    fn mode(&self) -> DemoTransportMode;
}

fn check_profile_bindings(bindings: &DemoProfileBindings) -> Result<()> {
    use anchor_lang::solana_program::bpf_loader_upgradeable;
    let config = Pubkey::find_program_address(&[state::seeds::CONFIG], &market_client::ID)
        .0
        .to_bytes();
    let referral =
        Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &market_client::ID)
            .0
            .to_bytes();
    let pd = Pubkey::find_program_address(&[&bindings.program], &bpf_loader_upgradeable::ID)
        .0
        .to_bytes();
    if bindings.program != market_client::ID.to_bytes()
        || bindings.config != config
        || bindings.referral_vault != referral
        || bindings.program_data != pd
        || bindings.roles.usdc_mint != bindings.mint
        || bindings.abi_digest != crate::indexer::run::abi_digest()
        || !(64..=1_048_531).contains(&bindings.elf_byte_length)
        || bindings.elf_digest == [0; 32]
        || bindings.genesis == [0; 32]
    {
        return Err(ReconcileError::Identity);
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevnetProfile {
    bindings: DevnetProfileBindings,
    demo_bindings: DemoProfileBindings,
    digest: [u8; 32],
}
impl DevnetProfile {
    pub fn new(bindings: DevnetProfileBindings) -> Result<Self> {
        use sha2::{Digest, Sha256};
        let demo_bindings = DemoProfileBindings::from(&bindings);
        check_profile_bindings(&demo_bindings)?;
        let mut h = Sha256::new();
        h.update(b"flashpoint-configured-devnet-profile/v1\0");
        for key in [
            &bindings.genesis,
            &bindings.program,
            &bindings.config,
            &bindings.program_data,
            &bindings.mint,
            &bindings.referral_vault,
            &bindings.upgrade_authority,
            &bindings.elf_digest,
            &bindings.abi_digest,
            &bindings.roles.admin,
            &bindings.roles.creator,
            &bindings.roles.resolver,
            &bindings.roles.pauser,
            &bindings.roles.rent_refund_to,
        ] {
            h.update(key);
        }
        h.update(bindings.elf_byte_length.to_be_bytes());
        Ok(Self {
            bindings,
            demo_bindings,
            digest: h.finalize().into(),
        })
    }
    pub fn bindings(&self) -> &DevnetProfileBindings {
        &self.bindings
    }
    pub fn endpoint(&self) -> &'static str {
        crate::rpc::DEVNET_RPC_URL
    }
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn account_keys(&self) -> [[u8; 32]; 5] {
        let b = &self.bindings;
        [
            b.program,
            b.program_data,
            b.config,
            b.mint,
            b.referral_vault,
        ]
    }
}
impl demo_profile_sealed::Sealed for DevnetProfile {}
impl DemoProfile for DevnetProfile {
    fn bindings(&self) -> &DemoProfileBindings {
        &self.demo_bindings
    }
    fn digest(&self) -> [u8; 32] {
        self.digest
    }
    fn endpoint(&self) -> &str {
        crate::rpc::DEVNET_RPC_URL
    }
    fn mode(&self) -> DemoTransportMode {
        DemoTransportMode::Devnet
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalRehearsalProfileBindings {
    pub accounts: DemoProfileBindings,
    pub genesis_artifact_digest: [u8; 32],
}
/// Local reconstruction configuration admitted against private native genesis
/// preload bytes. It grants no devnet absence, deployment, or external history.
#[derive(Clone, Debug)]
pub struct LocalRehearsalProfile {
    bindings: DemoProfileBindings,
    endpoint: String,
    digest: [u8; 32],
    origin: crate::indexer::origin_artifact::VerifiedPublicGenesis,
}
impl LocalRehearsalProfile {
    pub fn new(
        endpoint: &str,
        expected: LocalRehearsalProfileBindings,
        origin: &crate::indexer::origin_artifact::VerifiedPublicGenesis,
    ) -> Result<Self> {
        use sha2::{Digest, Sha256};
        // Reuse the strict literal-loopback parser, without a network exchange.
        let local = LoopbackRpc::new(endpoint, crate::rpc::RpcLimits::default())
            .map_err(|_| ReconcileError::Identity)?;
        if local.endpoint() != endpoint {
            return Err(ReconcileError::Identity);
        }
        let b = &expected.accounts;
        check_profile_bindings(b)?;
        let preload = origin
            .upgradeable_preload()
            .ok_or(ReconcileError::Identity)?;
        if origin.genesis() != b.genesis
            || origin.program() != b.program
            || origin.artifact_digest() != expected.genesis_artifact_digest
            || origin.elf_digest() != b.elf_digest
            || origin.elf_byte_length() != b.elf_byte_length
            || preload.program_data() != b.program_data
            || preload.slot() != 0
            || preload.upgrade_authority() != b.upgrade_authority
        {
            return Err(ReconcileError::Identity);
        }
        let mut h = Sha256::new();
        h.update(b"flashpoint-local-rehearsal-profile/v1\0");
        h.update((endpoint.len() as u64).to_be_bytes());
        h.update(endpoint.as_bytes());
        for key in [
            &b.genesis,
            &b.program,
            &b.config,
            &b.program_data,
            &b.mint,
            &b.referral_vault,
            &b.elf_digest,
            &b.abi_digest,
            &b.roles.admin,
            &b.roles.creator,
            &b.roles.resolver,
            &b.roles.pauser,
            &b.roles.rent_refund_to,
            &expected.genesis_artifact_digest,
        ] {
            h.update(key);
        }
        h.update(b.elf_byte_length.to_be_bytes());
        h.update(preload.slot().to_be_bytes());
        h.update([u8::from(b.upgrade_authority.is_some())]);
        if let Some(authority) = b.upgrade_authority {
            h.update(authority);
        }
        Ok(Self {
            bindings: expected.accounts,
            endpoint: endpoint.to_owned(),
            digest: h.finalize().into(),
            origin: origin.clone(),
        })
    }
    pub fn bindings(&self) -> &DemoProfileBindings {
        &self.bindings
    }
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn genesis_artifact_digest(&self) -> [u8; 32] {
        self.origin.artifact_digest()
    }
    pub fn account_keys(&self) -> [[u8; 32]; 5] {
        demo_account_keys(self)
    }
}
impl demo_profile_sealed::Sealed for LocalRehearsalProfile {}
impl DemoProfile for LocalRehearsalProfile {
    fn bindings(&self) -> &DemoProfileBindings {
        &self.bindings
    }
    fn digest(&self) -> [u8; 32] {
        self.digest
    }
    fn endpoint(&self) -> &str {
        &self.endpoint
    }
    fn mode(&self) -> DemoTransportMode {
        DemoTransportMode::LocalRehearsal
    }
}

fn demo_account_keys<P: DemoProfile + ?Sized>(profile: &P) -> [[u8; 32]; 5] {
    let b = profile.bindings();
    [
        b.program,
        b.program_data,
        b.config,
        b.mint,
        b.referral_vault,
    ]
}
/// Current same-bank account admission only. Full origin/lifetime is independent.
#[derive(Clone, Debug)]
pub struct AdmittedDevnet {
    profile_digest: [u8; 32],
    context_slot: u64,
    deploy_slot: u64,
}
impl AdmittedDevnet {
    /// Exact deployment slot validated against ProgramData by this admission.
    pub fn deploy_slot(&self) -> u64 { self.deploy_slot }
    pub fn profile_digest(&self) -> [u8; 32] {
        self.profile_digest
    }
    pub fn context_slot(&self) -> u64 {
        self.context_slot
    }
}
pub fn prove_devnet_admission(
    profile: &DevnetProfile,
    observed_genesis: [u8; 32],
    observed_abi: [u8; 32],
    deploy_slot: u64,
    minimum: u64,
    snapshot: &AccountSnapshot,
) -> Result<AdmittedDevnet> {
    prove_demo_accounts(
        profile,
        observed_genesis,
        observed_abi,
        deploy_slot,
        minimum,
        snapshot,
    )?;
    Ok(AdmittedDevnet {
        profile_digest: profile.digest(),
        context_slot: snapshot.context_slot,
        deploy_slot,
    })
}

fn prove_demo_accounts<P: DemoProfile + ?Sized>(
    profile: &P,
    observed_genesis: [u8; 32],
    observed_abi: [u8; 32],
    deploy_slot: u64,
    minimum: u64,
    snapshot: &AccountSnapshot,
) -> Result<()> {
    use anchor_lang::solana_program::{
        bpf_loader_upgradeable, program_option::COption, program_pack::Pack,
    };
    use anchor_spl::token::spl_token::state::{Account, AccountState, Mint};
    use sha2::{Digest, Sha256};
    let b = profile.bindings();
    if observed_genesis != b.genesis || observed_abi != b.abi_digest {
        return Err(ReconcileError::Identity);
    }
    if snapshot.context_slot < minimum
        || snapshot.context_slot == 0
        || deploy_slot > snapshot.context_slot
        || match profile.mode() {
            DemoTransportMode::Devnet => deploy_slot == 0,
            DemoTransportMode::LocalRehearsal => deploy_slot != 0,
        }
    {
        return Err(ReconcileError::ContextPending);
    }
    if snapshot.accounts.len() != 5 {
        return Err(ReconcileError::Coverage);
    }
    let rows = snapshot
        .accounts
        .iter()
        .map(|a| a.as_ref().ok_or(ReconcileError::Coverage))
        .collect::<Result<Vec<_>>>()?;
    if rows
        .iter()
        .any(|a| a.lamports == 0 || a.space.is_some_and(|n| n != a.data.len() as u64))
    {
        return Err(ReconcileError::Account);
    }
    let p = rows[0];
    let pd = rows[1];
    if p.owner != bpf_loader_upgradeable::ID.to_bytes()
        || !p.executable
        || p.data.len() != 36
        || p.data[..4] != 2u32.to_le_bytes()
        || p.data[4..] != b.program_data
        || pd.owner != bpf_loader_upgradeable::ID.to_bytes()
        || pd.executable
        || pd.data.len() != 45 + b.elf_byte_length as usize
        || pd.data[..4] != 3u32.to_le_bytes()
        || pd.data[4..12] != deploy_slot.to_le_bytes()
        || pd.data[12] != u8::from(b.upgrade_authority.is_some())
        || pd.data[13..45] != b.upgrade_authority.unwrap_or([0; 32])
        || pd.data[45..52] != *b"\x7fELF\x02\x01\x01"
        || <[u8; 32]>::from(Sha256::digest(&pd.data[45..])) != b.elf_digest
    {
        return Err(ReconcileError::Account);
    }
    check_config(rows[2], b.roles)?;
    let config: Config = decode(rows[2])?;
    let (_, vault_bump) =
        Pubkey::find_program_address(&[state::seeds::REFERRAL_VAULT], &market_client::ID);
    if config.treasury_destination.to_bytes() != b.roles.rent_refund_to
        || config.referral_vault.to_bytes() != b.referral_vault
        || config.referral_vault_bump != vault_bump
    {
        return Err(ReconcileError::Roles);
    }
    let token_owner = anchor_spl::token::ID.to_bytes();
    if rows[3].owner != token_owner
        || rows[3].executable
        || rows[3].data.len() != Mint::LEN
        || rows[4].owner != token_owner
        || rows[4].executable
        || rows[4].data.len() != Account::LEN
    {
        return Err(ReconcileError::Account);
    }
    let mint = Mint::unpack(&rows[3].data).map_err(|_| ReconcileError::Account)?;
    // SPL None packing preserves the inactive authority bodies after revoke.
    let mut canonical = rows[3].data.clone();
    Mint::pack(mint, &mut canonical).map_err(|_| ReconcileError::Account)?;
    if canonical != rows[3].data
        || !mint.is_initialized
        || mint.decimals != 6
        || mint.supply != 1_000_000_000
        || mint.mint_authority != COption::None
        || mint.freeze_authority != COption::None
    {
        return Err(ReconcileError::Account);
    }
    let vault = Account::unpack(&rows[4].data).map_err(|_| ReconcileError::Account)?;
    if vault.mint.to_bytes() != b.mint
        || vault.owner.to_bytes() != b.config
        || vault.state != AccountState::Initialized
        || vault.is_native != COption::None
        || vault.delegate != COption::None
        || vault.delegated_amount != 0
        || vault.close_authority != COption::None
    {
        return Err(ReconcileError::Account);
    }
    let mut canonical = rows[4].data.clone();
    Account::pack(vault, &mut canonical).map_err(|_| ReconcileError::Account)?;
    if canonical != rows[4].data {
        return Err(ReconcileError::Account);
    }
    Ok(())
}

fn check_demo_transport<P: DemoProfile + ?Sized>(
    rpc: &crate::rpc::RpcClient,
    profile: &P,
) -> Result<()> {
    let expected = match profile.mode() {
        DemoTransportMode::Devnet => crate::rpc::RpcTransport::Devnet,
        DemoTransportMode::LocalRehearsal => crate::rpc::RpcTransport::Loopback,
    };
    if rpc.transport() != expected || rpc.endpoint() != profile.endpoint() {
        return Err(ReconcileError::Identity);
    }
    Ok(())
}
/// Explicit RPC port; no signer, source configuration or SQL transaction here.
pub fn read_devnet_admission(
    rpc: &crate::rpc::RpcClient,
    profile: &DevnetProfile,
    deploy_slot: u64,
    minimum: u64,
) -> Result<(AdmittedDevnet, AccountSnapshot)> {
    check_demo_transport(rpc, profile)?;
    let genesis = rpc.genesis_hash().map_err(|_| ReconcileError::Rpc)?;
    if genesis != profile.bindings().genesis {
        return Err(ReconcileError::Chain);
    }
    let snapshot = rpc
        .multiple_accounts(&profile.account_keys(), minimum)
        .map_err(|_| ReconcileError::Rpc)?;
    if rpc.genesis_hash().map_err(|_| ReconcileError::Rpc)? != genesis {
        return Err(ReconcileError::Chain);
    }
    let proof = prove_devnet_admission(
        profile,
        genesis,
        crate::indexer::run::abi_digest(),
        deploy_slot,
        minimum,
        &snapshot,
    )?;
    Ok((proof, snapshot))
}

/// Current role/account admission and native Clock from the same finalized bank.
/// This private context authorizes no signature, spend or external deployment.
#[derive(Clone, Debug)]
pub struct AdmittedDemoContext {
    profile_digest: [u8; 32],
    context_slot: u64,
    bindings: DemoProfileBindings,
    endpoint: String,
    mode: DemoTransportMode,
    unix_ms: u64,
    config_seq: u64,
}
impl AdmittedDemoContext {
    pub fn profile_digest(&self) -> [u8; 32] {
        self.profile_digest
    }
    pub fn context_slot(&self) -> u64 {
        self.context_slot
    }
    pub fn bindings(&self) -> &DemoProfileBindings {
        &self.bindings
    }
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
    pub fn mode(&self) -> DemoTransportMode {
        self.mode
    }
    pub fn unix_ms(&self) -> u64 {
        self.unix_ms
    }
    pub fn config_seq(&self) -> u64 {
        self.config_seq
    }
}
/// The exact admitted context and the concrete exchange that produced it.
/// This proves trusted-binary transport provenance only. It authenticates no
/// Bank, historical prior-state, original planner input or lifecycle observation.
/// The legacy admitted context remains Clone; this capture capability is not.
///
/// ```compile_fail
/// use flashpoint_keeper::reconcile::{AdmittedDemoContext, OriginalDemoContext};
/// fn promote(dto: AdmittedDemoContext) -> OriginalDemoContext { dto.into() }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::reconcile::OriginalDemoContext;
/// let original: OriginalDemoContext = serde_json::from_slice(b"{}").unwrap();
/// ```
/// ```compile_fail
/// use flashpoint_keeper::reconcile::OriginalDemoContext;
/// fn duplicate(original: OriginalDemoContext) { let _ = original.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::reconcile::OriginalDemoContext;
/// fn serialize(original: OriginalDemoContext) { let _ = serde_json::to_vec(&original); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::reconcile::{AdmittedDemoContext, OriginalDemoContext};
/// use flashpoint_keeper::rpc::NativeOriginalAccountExchange;
/// fn forge(context: AdmittedDemoContext, exchange: NativeOriginalAccountExchange) {
///     let _ = OriginalDemoContext { context, exchange };
/// }
/// ```
#[derive(Debug)]
pub struct OriginalDemoContext {
    context: AdmittedDemoContext,
    exchange: NativeOriginalAccountExchange,
}
impl OriginalDemoContext {
    pub fn context(&self) -> &AdmittedDemoContext { &self.context }
    pub fn exchange(&self) -> &NativeOriginalAccountExchange { &self.exchange }
}

fn demo_context_keys<P: DemoProfile + ?Sized>(profile: &P) -> Result<Vec<[u8; 32]>> {
    let mut keys = demo_account_keys(profile).to_vec();
    keys.push(
        "SysvarC1ock11111111111111111111111111111111"
            .parse::<Pubkey>()
            .map_err(|_| ReconcileError::Identity)?
            .to_bytes(),
    );
    Ok(keys)
}
pub fn prove_demo_context<P: DemoProfile + ?Sized>(
    profile: &P,
    observed_genesis: [u8; 32],
    observed_abi: [u8; 32],
    deploy_slot: u64,
    minimum: u64,
    snapshot: &AccountSnapshot,
) -> Result<AdmittedDemoContext> {
    prove_demo_context_checked(profile, observed_genesis, observed_abi, deploy_slot, minimum, snapshot)
        .map_err(DemoContextRejection::public_error)
}

// This reason is internal; the public strict API still returns Account.
pub(crate) enum DemoContextRejection {
    Refused(ReconcileError),
    ForwardClock { slot: u64, unix_ms: u64 },
}
impl From<ReconcileError> for DemoContextRejection {
    fn from(error: ReconcileError) -> Self { Self::Refused(error) }
}
impl DemoContextRejection {
    pub(crate) fn public_error(self) -> ReconcileError {
        match self { Self::Refused(error) => error, Self::ForwardClock { .. } => ReconcileError::Account }
    }
}

fn prove_demo_context_checked<P: DemoProfile + ?Sized>(
    profile: &P,
    observed_genesis: [u8; 32],
    observed_abi: [u8; 32],
    deploy_slot: u64,
    minimum: u64,
    snapshot: &AccountSnapshot,
) -> std::result::Result<AdmittedDemoContext, DemoContextRejection> {
    use anchor_lang::solana_program::clock::Clock;
    use bincode::Options;
    if snapshot.accounts.len() != 6 {
        return Err(ReconcileError::Coverage.into());
    }
    let accounts = AccountSnapshot {
        context_slot: snapshot.context_slot,
        accounts: snapshot.accounts[..5].to_vec(),
    };
    prove_demo_accounts(
        profile,
        observed_genesis,
        observed_abi,
        deploy_slot,
        minimum,
        &accounts,
    )?;
    let row = snapshot.accounts[5]
        .as_ref()
        .ok_or(ReconcileError::Coverage)?;
    let sysvar_owner: Pubkey = "Sysvar1111111111111111111111111111111111111"
        .parse()
        .map_err(|_| ReconcileError::Identity)?;
    if row.owner != sysvar_owner.to_bytes()
        || row.executable
        || row.lamports == 0
        || row.data.len() != 40
        || row.space.is_some_and(|n| n != 40)
    {
        return Err(ReconcileError::Account.into());
    }
    let clock: Clock = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_little_endian()
        .with_limit(40)
        .reject_trailing_bytes()
        .deserialize(&row.data)
        .map_err(|_| ReconcileError::Account)?;
    if bincode::serialize(&clock).map_err(|_| ReconcileError::Account)? != row.data
        || clock.unix_timestamp < 0
    {
        return Err(ReconcileError::Account.into());
    }
    let unix_ms = (clock.unix_timestamp as u64)
        .checked_mul(1000)
        .ok_or(ReconcileError::Account)?;
    let config: Config = decode(
        accounts.accounts[2]
            .as_ref()
            .ok_or(ReconcileError::Coverage)?,
    )?;
    // Classify only after every account, canonical Clock and numeric check.
    if clock.slot != snapshot.context_slot {
        eprintln!("FP005_DEMO_CLOCK_REFUSAL CHECK=slot-direction DIRECTION={} CLOCK_SLOT={} BANK_SLOT={}",
            if clock.slot>snapshot.context_slot{"forward"}else{"backward"},clock.slot,snapshot.context_slot);
        if clock.slot > snapshot.context_slot {
            return Err(DemoContextRejection::ForwardClock { slot: clock.slot, unix_ms });
        }
        return Err(ReconcileError::Account.into());
    }
    Ok(AdmittedDemoContext {
        profile_digest: profile.digest(),
        context_slot: snapshot.context_slot,
        bindings: profile.bindings().clone(),
        endpoint: profile.endpoint().to_owned(),
        mode: profile.mode(),
        unix_ms,
        config_seq: config.seq,
    })
}
/// The one forward-Clock admission rule. `earliest` is the (slot, unix ms) of a
/// refused forward Clock: its one recapture is admitted only once its own context
/// reaches that Clock and its time is not earlier. `None` is the strict decoder.
pub(crate) fn prove_demo_context_since<P: DemoProfile + ?Sized>(
    profile: &P,
    observed_genesis: [u8; 32],
    observed_abi: [u8; 32],
    deploy_slot: u64,
    minimum: u64,
    snapshot: &AccountSnapshot,
    earliest: Option<(u64, u64)>,
) -> std::result::Result<AdmittedDemoContext, DemoContextRejection> {
    let context = prove_demo_context_checked(profile, observed_genesis, observed_abi, deploy_slot, minimum, snapshot)?;
    if earliest.is_some_and(|(slot, unix_ms)| context.context_slot() < slot || context.unix_ms() < unix_ms) {
        return Err(ReconcileError::Account.into());
    }
    Ok(context)
}
pub fn read_demo_context<P: DemoProfile + ?Sized>(
    rpc: &crate::rpc::RpcClient,
    profile: &P,
    deploy_slot: u64,
    minimum: u64,
) -> Result<AdmittedDemoContext> {
    read_original_demo_context(rpc, profile, deploy_slot, minimum)
        .map(|original| original.context)
}

/// One native transport capture; the existing context validator owns admission.
pub fn read_original_demo_context<P: DemoProfile + ?Sized>(
    rpc: &crate::rpc::RpcClient,
    profile: &P,
    deploy_slot: u64,
    minimum: u64,
) -> Result<OriginalDemoContext> {
    check_demo_transport(rpc, profile)?;
    let genesis = rpc.genesis_hash().map_err(|_| ReconcileError::Rpc)?;
    if genesis != profile.bindings().genesis {
        return Err(ReconcileError::Chain);
    }
    let keys = demo_context_keys(profile)?;
    let exchange = rpc
        .native_multiple_accounts(&keys, minimum)
        .map_err(|_| ReconcileError::Rpc)?;
    if rpc.genesis_hash().map_err(|_| ReconcileError::Rpc)? != genesis {
        return Err(ReconcileError::Chain);
    }
    let context = prove_demo_context(
        profile,
        genesis,
        crate::indexer::run::abi_digest(),
        deploy_slot,
        minimum,
        exchange.snapshot(),
    )?;
    Ok(OriginalDemoContext { context, exchange })
}

// Local-only capture with the same decoder and complete genesis/account/genesis
// schedule. A failed capture retains its native exchange but cannot issue a token.
pub(crate) struct LocalDemoContextCapture {
    exchange: NativeOriginalAccountExchange,
    admission: std::result::Result<AdmittedDemoContext, DemoContextRejection>,
}
impl LocalDemoContextCapture {
    pub(crate) fn finish(self) -> std::result::Result<OriginalDemoContext,
        (DemoContextRejection, NativeOriginalAccountExchange)> {
        match self.admission {
            Ok(context) => Ok(OriginalDemoContext { context, exchange: self.exchange }),
            Err(reason) => Err((reason, self.exchange)),
        }
    }
}
/// `earliest` is the (slot, unix ms) of a refused forward Clock. A recapture keeps
/// the caller's `minimum` as its request floor, which every durable consumer binds
/// exactly, and is admitted only once its own context reaches that Clock.
pub(crate) fn capture_local_demo_context(
    rpc: &LoopbackRpc, profile: &LocalRehearsalProfile, deploy_slot: u64, minimum: u64,
    earliest: Option<(u64, u64)>, mut exchange_budget: impl FnMut(bool) -> Result<()>,
) -> Result<LocalDemoContextCapture> {
    check_demo_transport(rpc, profile)?;
    exchange_budget(true)?;
    let genesis = rpc.genesis_hash().map_err(|_| ReconcileError::Rpc)?;
    exchange_budget(false)?;
    if genesis != profile.bindings().genesis { return Err(ReconcileError::Chain); }
    let keys = demo_context_keys(profile)?;
    exchange_budget(true)?;
    let exchange = rpc.native_multiple_accounts(&keys, minimum).map_err(|_| ReconcileError::Rpc)?;
    let admission = (|| {
        exchange_budget(false)?;
        exchange_budget(true)?;
        let after = rpc.genesis_hash().map_err(|_| ReconcileError::Rpc)?;
        exchange_budget(false)?;
        if after != genesis { return Err(ReconcileError::Chain.into()); }
        prove_demo_context_since(profile, genesis, crate::indexer::run::abi_digest(),
            deploy_slot, minimum, exchange.snapshot(), earliest)
    })();
    Ok(LocalDemoContextCapture { exchange, admission })
}

/// Source7 demo markets are created by the immutable bound admin, whose rent
/// recipient is stored in ActiveSlot by the native program. Profile account
/// admission still pins Config's separate SPL treasury in its original roles.
pub fn demo_market_roles<P: DemoProfile + ?Sized>(profile: &P) -> ExpectedRoles {
    let mut roles = profile.bindings().roles;
    roles.rent_refund_to = roles.admin;
    roles
}

/// Stable union for one finalized getMultipleAccounts response. Config and
/// shared ActiveSlot keys occur once; original market views retain their order.
pub fn demo_snapshot_keys<P: DemoProfile + ?Sized>(
    profile: &P,
    request: &ReconcileRequest,
) -> Result<Vec<[u8; 32]>> {
    if request.genesis != profile.bindings().genesis {
        return Err(ReconcileError::Chain);
    }
    if request.source != 7 {
        return Err(ReconcileError::Request);
    }
    if request.roles != demo_market_roles(profile) {
        return Err(ReconcileError::Roles);
    }
    let mut seen = BTreeSet::new();
    let mut keys = Vec::new();
    for key in demo_context_keys(profile)?
        .into_iter()
        .chain(account_keys(request)?)
    {
        if seen.insert(key) {
            keys.push(key);
        }
    }
    if keys.len() > 100 {
        return Err(ReconcileError::Request);
    }
    Ok(keys)
}

/// Current native context and market facts proved from the same finalized bank.
/// This proves no historical origin, signature, spend or deployment authority.
#[derive(Clone, Debug)]
pub struct AdmittedDemoSnapshot {
    context: AdmittedDemoContext,
    chain: ChainSnapshotV1,
}
impl AdmittedDemoSnapshot {
    pub fn context(&self) -> &AdmittedDemoContext {
        &self.context
    }
    pub fn chain(&self) -> &ChainSnapshotV1 {
        &self.chain
    }
}

/// The exact admitted union and the original exchange that produced it.
/// Read-only getters and public prove_demo_snapshot DTO results cannot issue
/// this capture. No independent BankClock or source authenticity is established.
///
/// ```compile_fail
/// use flashpoint_keeper::reconcile::{AdmittedDemoSnapshot, OriginalDemoSnapshot};
/// fn promote(dto: AdmittedDemoSnapshot) -> OriginalDemoSnapshot { dto.into() }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::reconcile::OriginalDemoSnapshot;
/// let original: OriginalDemoSnapshot = serde_json::from_slice(b"{}").unwrap();
/// ```
/// ```compile_fail
/// use flashpoint_keeper::reconcile::OriginalDemoSnapshot;
/// fn duplicate(original: OriginalDemoSnapshot) { let _ = original.clone(); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::reconcile::OriginalDemoSnapshot;
/// fn serialize(original: OriginalDemoSnapshot) { let _ = serde_json::to_vec(&original); }
/// ```
/// ```compile_fail
/// use flashpoint_keeper::reconcile::{AdmittedDemoSnapshot, OriginalDemoSnapshot};
/// use flashpoint_keeper::rpc::NativeOriginalAccountExchange;
/// fn forge(snapshot: AdmittedDemoSnapshot, exchange: NativeOriginalAccountExchange) {
///     let _ = OriginalDemoSnapshot { snapshot, exchange };
/// }
/// ```
#[derive(Debug)]
pub struct OriginalDemoSnapshot {
    snapshot: AdmittedDemoSnapshot,
    exchange: NativeOriginalAccountExchange,
    original_read: ReconcileRequest,
}
impl OriginalDemoSnapshot {
    pub fn snapshot(&self) -> &AdmittedDemoSnapshot { &self.snapshot }
    pub fn exchange(&self) -> &NativeOriginalAccountExchange { &self.exchange }
    pub(crate) fn original_read(&self) -> &ReconcileRequest { &self.original_read }
}

fn demo_snapshot_view(
    union_keys: &[[u8; 32]],
    snapshot: &AccountSnapshot,
    view_keys: &[[u8; 32]],
) -> Result<AccountSnapshot> {
    let accounts = view_keys
        .iter()
        .map(|key| {
            let index = union_keys
                .iter()
                .position(|candidate| candidate == key)
                .ok_or(ReconcileError::Coverage)?;
            snapshot
                .accounts
                .get(index)
                .cloned()
                .ok_or(ReconcileError::Coverage)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(AccountSnapshot {
        context_slot: snapshot.context_slot,
        accounts,
    })
}

pub fn prove_demo_snapshot<P: DemoProfile + ?Sized>(
    profile: &P,
    observed_genesis: [u8; 32],
    observed_abi: [u8; 32],
    deploy_slot: u64,
    minimum: u64,
    request: &ReconcileRequest,
    snapshot: &AccountSnapshot,
) -> Result<AdmittedDemoSnapshot> {
    let keys = demo_snapshot_keys(profile, request)?;
    if snapshot.accounts.len() != keys.len() {
        return Err(ReconcileError::Coverage);
    }
    let context_keys = demo_context_keys(profile)?;
    let context_view = demo_snapshot_view(&keys, snapshot, &context_keys)?;
    let context = prove_demo_context(
        profile,
        observed_genesis,
        observed_abi,
        deploy_slot,
        minimum
            .max(request.persisted_floor)
            .max(request.observed_floor),
        &context_view,
    )?;
    let market_view = demo_snapshot_view(&keys, snapshot, &account_keys(request)?)?;
    let chain = prove_snapshot(request, Commitment::Finalized, market_view)?;
    if chain.context_slot != context.context_slot() {
        return Err(ReconcileError::Chain);
    }
    Ok(AdmittedDemoSnapshot { context, chain })
}

/// Explicit read-only RPC port: genesis is checked around one union response.
/// No RPC call runs inside a Store transaction and no caller clock is accepted.
pub fn read_demo_snapshot<P: DemoProfile + ?Sized>(
    rpc: &crate::rpc::RpcClient,
    profile: &P,
    deploy_slot: u64,
    minimum: u64,
    request: &ReconcileRequest,
) -> Result<AdmittedDemoSnapshot> {
    read_original_demo_snapshot(rpc, profile, deploy_slot, minimum, request)
        .map(|original| original.snapshot)
}

/// One native union capture, preserving the existing floor and error mapping.
pub fn read_original_demo_snapshot<P: DemoProfile + ?Sized>(
    rpc: &crate::rpc::RpcClient,
    profile: &P,
    deploy_slot: u64,
    minimum: u64,
    request: &ReconcileRequest,
) -> Result<OriginalDemoSnapshot> {
    check_demo_transport(rpc, profile)?;
    let keys = demo_snapshot_keys(profile, request)?;
    let genesis = rpc.genesis_hash().map_err(|_| ReconcileError::Rpc)?;
    if genesis != profile.bindings().genesis {
        return Err(ReconcileError::Chain);
    }
    let exchange = rpc
        .native_multiple_accounts(
            &keys,
            minimum
                .max(request.persisted_floor)
                .max(request.observed_floor),
        )
        .map_err(|error| match error {
            RpcError::Remote(-32016) => ReconcileError::ContextPending,
            _ => ReconcileError::Rpc,
        })?;
    if rpc.genesis_hash().map_err(|_| ReconcileError::Rpc)? != genesis {
        return Err(ReconcileError::Chain);
    }
    let snapshot = prove_demo_snapshot(
        profile,
        genesis,
        crate::indexer::run::abi_digest(),
        deploy_slot,
        minimum,
        request,
        exchange.snapshot(),
    )?;
    Ok(OriginalDemoSnapshot { snapshot, exchange, original_read: request.clone() })
}

// Local union capture retains the complete original rejected response. Public
// strict snapshot APIs and preparation keep their existing one-capture behavior.
pub(crate) struct LocalDemoSnapshotCapture {
    exchange: NativeOriginalAccountExchange,
    admission: std::result::Result<AdmittedDemoSnapshot, DemoContextRejection>,
    original_read: ReconcileRequest,
}
impl LocalDemoSnapshotCapture {
    pub(crate) fn finish(self) -> std::result::Result<OriginalDemoSnapshot,
        (DemoContextRejection, NativeOriginalAccountExchange)> {
        match self.admission {
            Ok(snapshot) => Ok(OriginalDemoSnapshot { snapshot, exchange: self.exchange,
                original_read: self.original_read }),
            Err(reason) => Err((reason, self.exchange)),
        }
    }
}
/// `earliest` as in `capture_local_demo_context`: the request floor never moves.
pub(crate) fn capture_local_demo_snapshot(
    rpc: &LoopbackRpc, profile: &LocalRehearsalProfile, deploy_slot: u64, minimum: u64,
    request: &ReconcileRequest, earliest: Option<(u64, u64)>,
    mut exchange_budget: impl FnMut(bool) -> Result<()>,
) -> Result<LocalDemoSnapshotCapture> {
    check_demo_transport(rpc, profile)?;
    let keys = demo_snapshot_keys(profile, request)?;
    let floor = minimum.max(request.persisted_floor).max(request.observed_floor);
    exchange_budget(true)?;
    let genesis = rpc.genesis_hash().map_err(|_| ReconcileError::Rpc)?;
    exchange_budget(false)?;
    if genesis != profile.bindings().genesis { return Err(ReconcileError::Chain); }
    exchange_budget(true)?;
    let exchange = rpc.native_multiple_accounts(&keys, floor).map_err(|error| match error {
        RpcError::Remote(-32016) => ReconcileError::ContextPending,
        _ => ReconcileError::Rpc,
    })?;
    let admission = (|| {
        exchange_budget(false)?;
        exchange_budget(true)?;
        let after = rpc.genesis_hash().map_err(|_| ReconcileError::Rpc)?;
        exchange_budget(false)?;
        if after != genesis { return Err(ReconcileError::Chain.into()); }
        let snapshot = exchange.snapshot();
        if snapshot.accounts.len() != keys.len() { return Err(ReconcileError::Coverage.into()); }
        // Every market/account/role must pass before a forward Clock can permit
        // recapture; both views are derived from this sole finalized union.
        let market_view = demo_snapshot_view(&keys, snapshot, &account_keys(request)?)?;
        let chain = prove_snapshot(request, Commitment::Finalized, market_view)?;
        let context_view = demo_snapshot_view(&keys, snapshot, &demo_context_keys(profile)?)?;
        let context = prove_demo_context_since(profile, genesis, crate::indexer::run::abi_digest(),
            deploy_slot, floor, &context_view, earliest)?;
        if chain.context_slot != context.context_slot() { return Err(ReconcileError::Chain.into()); }
        Ok(AdmittedDemoSnapshot { context, chain })
    })();
    Ok(LocalDemoSnapshotCapture { exchange, admission, original_read: request.clone() })
}

/// DATA-only views through the existing Anchor and classic SPL codec owners.
pub fn prove_user_profile_accounts(profile:&LocalRehearsalProfile,minimum:u64,
    snapshot:&AccountSnapshot)->Result<()> {
    prove_demo_accounts(profile,profile.bindings().genesis,profile.bindings().abi_digest,
        0,minimum,snapshot)
}
pub fn decode_user_market(account:&RpcAccount)->Result<state::Market> {
    let market:state::Market=decode(account)?;
    if market.version!=state::ACCOUNT_VERSION
        || !market_client::bonus::market_reserved_valid(&market._reserved,market.buy_count)
        || market.k<state::K_MIN || market.k>state::K_MAX || market.alpha_q64!=state::ALPHA_Q64 {
        return Err(ReconcileError::Account);
    }
    Ok(market)
}
/// Rule-agnostic: a rule-1 position carries its buy chain (FP-064); a caller that
/// holds the market binds the bytes to its rule with `bonus::position_reserved_valid`.
pub fn decode_user_position(account:&RpcAccount)->Result<state::Position> {
    let position:state::Position=decode(account)?;
    if position.version!=state::ACCOUNT_VERSION
        || market_client::bonus::decode_position_chain(&position._reserved).is_err() {
        return Err(ReconcileError::Account);
    }
    Ok(position)
}
pub fn decode_user_referral(account:&RpcAccount)->Result<state::ReferralAccrual> {
    let accrual:state::ReferralAccrual=decode(account)?;
    if accrual.version!=state::ACCOUNT_VERSION || accrual._reserved!=[0;32] {
        return Err(ReconcileError::Account);
    }
    Ok(accrual)
}
pub struct UserTokenBalance {pub mint:[u8;32],pub authority:[u8;32],pub amount:u64}
pub fn decode_user_token(account:&RpcAccount)->Result<UserTokenBalance> {
    use anchor_lang::solana_program::{program_option::COption,program_pack::Pack};
    use anchor_spl::token::spl_token::state::{Account,AccountState};
    if account.owner!=anchor_spl::token::ID.to_bytes() || account.executable || account.data.len()!=Account::LEN {
        return Err(ReconcileError::Account);
    }
    let token=Account::unpack(&account.data).map_err(|_|ReconcileError::Account)?;
    if token.state!=AccountState::Initialized || token.is_native!=COption::None || token.delegate!=COption::None
        || token.delegated_amount!=0 || token.close_authority!=COption::None {return Err(ReconcileError::Account);}
    let mut canonical=account.data.clone();
    Account::pack(token,&mut canonical).map_err(|_|ReconcileError::Account)?;
    if canonical!=account.data {return Err(ReconcileError::Account);}
    Ok(UserTokenBalance {mint:token.mint.to_bytes(),authority:token.owner.to_bytes(),amount:token.amount})
}

// BEGIN FP005 CONFIRMED QUOTE DATA VALIDATION.
/// A read-only confirmed projection; it is not an AdmittedDemoSnapshot,
/// OriginalDemoSnapshot, finalized feedback or a planner/store capability.
pub(crate) struct ConfirmedUserQuoteSnapshot {
    context:AdmittedDemoContext,chain:ChainSnapshotV1,
}
impl ConfirmedUserQuoteSnapshot {
    pub(crate) fn context(&self)->&AdmittedDemoContext {&self.context}
    pub(crate) fn chain(&self)->&ChainSnapshotV1 {&self.chain}
}
pub(crate) fn prove_confirmed_user_quote_snapshot(profile:&LocalRehearsalProfile,
    request:&ReconcileRequest,exchange:&NativeOriginalAccountExchange)->Result<ConfirmedUserQuoteSnapshot> {
    prove_confirmed_user_quote_snapshot_at(profile,0,request,exchange)
}
/// Explicit configured devnet admission; no local-profile cast or finalized proof.
/// The deployment slot comes from the existing ProgramData admission, not a DTO.
pub(crate) fn prove_confirmed_devnet_user_quote_snapshot(profile:&DevnetProfile,
    admitted:&AdmittedDevnet,request:&ReconcileRequest,exchange:&NativeOriginalAccountExchange)
    ->Result<ConfirmedUserQuoteSnapshot> {
    if admitted.profile_digest()!=profile.digest() || admitted.deploy_slot()==0
        || admitted.context_slot()<admitted.deploy_slot() {
        return Err(ReconcileError::Identity);
    }
    if request.persisted_floor.max(request.observed_floor)<admitted.context_slot() {
        return Err(ReconcileError::ContextPending);
    }
    prove_confirmed_user_quote_snapshot_at(profile,admitted.deploy_slot(),request,exchange)
}
fn prove_confirmed_user_quote_snapshot_at<P:DemoProfile + ?Sized>(profile:&P,deploy_slot:u64,
    request:&ReconcileRequest,exchange:&NativeOriginalAccountExchange)->Result<ConfirmedUserQuoteSnapshot> {
    let minimum=request.persisted_floor.max(request.observed_floor);
    let keys=demo_snapshot_keys(profile,request)?;
    let expected=serde_json::json!({"jsonrpc":"2.0","id":1,"method":"getMultipleAccounts",
        "params":[keys.iter().map(|key|bs58::encode(key).into_string()).collect::<Vec<_>>(),
            {"commitment":"confirmed","minContextSlot":minimum,"encoding":"base64"}]});
    let transport=match profile.mode() {
        DemoTransportMode::LocalRehearsal=>crate::rpc::RpcTransport::Loopback,
        DemoTransportMode::Devnet=>crate::rpc::RpcTransport::Devnet,
    };
    if exchange.transport()!=transport || exchange.endpoint()!=profile.endpoint()
        || exchange.min_context_slot()!=minimum || exchange.account_keys()!=keys.as_slice()
        || exchange.request_body()!=expected.to_string().as_bytes() {
        return Err(ReconcileError::Finality);
    }
    let snapshot=exchange.snapshot();
    let context_view=demo_snapshot_view(&keys,snapshot,&demo_context_keys(profile)?)?;
    let context=prove_demo_context(profile,profile.bindings().genesis,profile.bindings().abi_digest,
        deploy_slot,minimum,&context_view)?;
    let market_view=demo_snapshot_view(&keys,snapshot,&account_keys(request)?)?;
    let chain=prove_snapshot_account_data(request,market_view)?;
    if context.context_slot()!=chain.context_slot {return Err(ReconcileError::Chain);}
    Ok(ConfirmedUserQuoteSnapshot {context,chain})
}
/// Reuse the existing canonical account/terms owner without issuing finality.
pub(crate) fn prove_user_market_identity(account:&RpcAccount,original_terms:&[u8])->Result<ObservedMarketV1> {
    observed(account,&FullTermsV1::decode(original_terms).map_err(|_|ReconcileError::Identity)?)
}
pub(crate) fn decode_user_config(account:&RpcAccount)->Result<state::Config> {decode(account)}
// END FP005 CONFIRMED QUOTE DATA VALIDATION.

#[cfg(test)]
mod confirmed_quote_finality_boundary_controls {
    use super::*;
    #[test]
    fn confirmed_quote_does_not_admit_finalized_reconciliation() {
        let roles=ExpectedRoles {admin:[1;32],creator:[2;32],resolver:[3;32],pauser:[4;32],usdc_mint:[5;32],rent_refund_to:[6;32]};
        let request=ReconcileRequest {genesis:[7;32],source:7,fixture:1,original_terms:Vec::new(),persisted_floor:10,observed_floor:10,roles};
        for commitment in [Commitment::Processed,Commitment::Confirmed] {
            assert_eq!(prove_snapshot(&request,commitment,AccountSnapshot {context_slot:10,accounts:Vec::new()}).unwrap_err(),ReconcileError::Finality);
        }
    }
}

// These test-only originals use the production validators and exact original
// layouts. They are simulated native DATA, never a public/runtime issuer.
#[cfg(test)]
pub(crate) fn fp005_unsigned_history_test_context(profile:&DevnetProfile,admitted:&AdmittedDevnet,
    exchange:NativeOriginalAccountExchange)->Result<OriginalDemoContext> {
    let context=prove_demo_context(profile,profile.bindings().genesis,profile.bindings().abi_digest,
        admitted.deploy_slot(),exchange.min_context_slot(),exchange.snapshot())?;
    Ok(OriginalDemoContext {context,exchange})
}
#[cfg(test)]
pub(crate) fn fp005_unsigned_history_test_snapshot(profile:&DevnetProfile,admitted:&AdmittedDevnet,
    read:&ReconcileRequest,exchange:NativeOriginalAccountExchange)->Result<OriginalDemoSnapshot> {
    let snapshot=prove_demo_snapshot(profile,profile.bindings().genesis,profile.bindings().abi_digest,
        admitted.deploy_slot(),exchange.min_context_slot(),read,exchange.snapshot())?;
    Ok(OriginalDemoSnapshot {snapshot,exchange,original_read:read.clone()})
}

#[cfg(test)]
mod rule_one_reserved_bytes {
    use super::*;
    use anchor_lang::AccountSerialize;
    use market_client::bonus::{self, layout, MarketBonus};
    fn account<T: AccountSerialize>(value: &T) -> RpcAccount {
        let mut data = Vec::new();
        value.try_serialize(&mut data).unwrap();
        RpcAccount {
            owner: market_client::ID.to_bytes(),
            space: Some(data.len() as u64),
            data,
            executable: false,
            lamports: 1,
            rent_epoch: 0,
        }
    }
    fn market(reserved: [u8; layout::MARKET_RESERVED], buy_count: u64) -> state::Market {
        state::Market {
            version: state::ACCOUNT_VERSION,
            k: 2,
            alpha_q64: state::ALPHA_Q64,
            buy_count,
            _reserved: reserved,
            ..state::Market::default()
        }
    }
    #[test]
    fn user_market_accepts_a_consistent_rule_one_layout() {
        let bought = MarketBonus {
            rule: bonus::RULE_LATE_BONUS,
            buy_chain: [4; 32],
            ..MarketBonus::default()
        }
        .encode();
        assert!(decode_user_market(&account(&market([0; 128], 3))).is_ok());
        assert!(decode_user_market(&account(&market(bought, 3))).is_ok());
        // inventory: negative
        assert_eq!(
            decode_user_market(&account(&market(bought, 0))).err(),
            Some(ReconcileError::Account)
        );
        let mut unknown = [0; 128];
        unknown[layout::MARKET_RULE] = 2;
        assert_eq!(
            decode_user_market(&account(&market(unknown, 0))).err(),
            Some(ReconcileError::Account)
        );
    }
    #[test]
    fn user_position_accepts_a_chain_and_refuses_a_dirty_tail() {
        let mut position = state::Position {
            version: state::ACCOUNT_VERSION,
            buy_count: 1,
            _reserved: bonus::encode_position_chain(&[6; 32]),
            ..state::Position::default()
        };
        assert!(decode_user_position(&account(&position)).is_ok());
        // inventory: negative
        position._reserved[layout::POSITION_USED] = 1;
        assert_eq!(
            decode_user_position(&account(&position)).err(),
            Some(ReconcileError::Account)
        );
    }
}
