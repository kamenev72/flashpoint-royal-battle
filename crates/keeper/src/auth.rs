//! Durable wallet authentication through the existing keeper Store.
//!
//! A principal can be received and inspected, but cannot be constructed,
//! deserialized or defaulted by a caller.
//!
//! ```
//! use flashpoint_keeper::auth::VerifiedWalletPrincipal;
//! fn identity(principal: &VerifiedWalletPrincipal) -> [u8; 32] {
//!     principal.session_binding()
//! }
//! ```
//!
//! ```compile_fail
//! use flashpoint_keeper::auth::VerifiedWalletPrincipal;
//! let forged = VerifiedWalletPrincipal { claims: todo!() };
//! ```
//!
//! ```compile_fail
//! use flashpoint_keeper::auth::VerifiedWalletPrincipal;
//! let forged: VerifiedWalletPrincipal = serde_json::from_str("{}").unwrap();
//! ```
//!
//! ```compile_fail
//! use flashpoint_keeper::auth::VerifiedWalletPrincipal;
//! let forged = VerifiedWalletPrincipal::default();
//! ```

use crate::{
    api::LocalApi,
    store::{bounded_meta_in, chain_in, digest_bytes, set_meta, Store},
};
use anchor_lang::prelude::Pubkey;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt};
pub use wallet_auth::Resource;
use wallet_auth::{
    make_challenge, next_session_version, session_expires_at, validate_session,
    verify_signed_message, Challenge, Policy, PolicyMode, SessionClaims,
};

const AUTH_KEY: &str = "auth.v1";
const AUTH_CAP: usize = 1_048_576;
const LIVE_LIMIT: usize = 256;

pub type AuthResult<T> = Result<T, AuthError>;

/// Static categories only; database and proof details never enter formatting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthError {
    Refused,
    EntropyUnavailable,
    ClockUnavailable,
    QuotaUnavailable,
    StorageUnavailable,
    BindingUnavailable,
}
impl AuthError {
    pub fn wire_category(self) -> &'static str {
        if self == Self::Refused {
            "auth_refused"
        } else {
            "auth_unavailable"
        }
    }
}
impl fmt::Display for AuthError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.wire_category())
    }
}
impl std::error::Error for AuthError {}

/// Server-owned explicit web admission and immutable Store binding.
pub struct ServerAuthPolicy {
    rules: Policy,
}
impl ServerAuthPolicy {
    pub fn from_store(web_origin: &str, store: &Store) -> AuthResult<Self> {
        LocalApi::validate_web_origin(web_origin).map_err(|_| AuthError::Refused)?;
        let (genesis, program) = Self::chain_binding(store)?;
        Ok(Self {
            rules: Policy::new(web_origin, genesis, program).map_err(|_| AuthError::Refused)?,
        })
    }

    /// Public web authority comes only from explicit admitted configuration.
    /// Neither request headers nor a stored HTTPS origin select this mode.
    pub fn public_behind_edge(
        web_origin: &str,
        domain: &str,
        audience: &str,
        store: &Store,
    ) -> AuthResult<Self> {
        let (genesis, program) = Self::chain_binding(store)?;
        Ok(Self {
            rules: Policy::public_behind_edge(web_origin, domain, audience, genesis, program)
                .map_err(|_| AuthError::Refused)?,
        })
    }

    fn chain_binding(store: &Store) -> AuthResult<([u8; 32], [u8; 32])> {
        let (genesis, program) = store
            .chain_binding()
            .map_err(|_| AuthError::BindingUnavailable)?
            .ok_or(AuthError::BindingUnavailable)?;
        if program != market_client::ID.to_bytes() {
            return Err(AuthError::BindingUnavailable);
        }
        Ok((genesis, program))
    }
    pub fn origin(&self) -> &str {
        self.rules.origin()
    }
}

/// Actual decoded wallet output. These bytes grant no authority by themselves.
pub struct VerifyProof<'a> {
    pub challenge_id: &'a str,
    pub account: Pubkey,
    pub signed_message: &'a [u8],
    pub signature: &'a [u8; 64],
    pub signature_type: &'a str,
}

/// Checked snapshot. Protected writes must use the live same-Store commit fence.
pub struct VerifiedWalletPrincipal {
    claims: SessionClaims,
}
impl VerifiedWalletPrincipal {
    pub fn wallet(&self) -> Pubkey {
        self.claims.wallet.into()
    }
    pub fn session_version(&self) -> u64 {
        self.claims.session_version
    }
    pub fn session_binding(&self) -> [u8; 32] {
        self.claims.session_binding
    }
    pub fn genesis(&self) -> [u8; 32] {
        self.claims.genesis
    }
    pub fn program(&self) -> Pubkey {
        self.claims.program.into()
    }
    pub fn expires_at(&self) -> u64 {
        self.claims.expires_at
    }
}

/// Ephemeral response credential, deliberately without Debug or serialization.
pub struct SessionGrant {
    token: String,
    principal: VerifiedWalletPrincipal,
}
impl SessionGrant {
    pub fn token(&self) -> &str {
        &self.token
    }
    pub fn principal(&self) -> &VerifiedWalletPrincipal {
        &self.principal
    }
    pub fn resources(&self) -> &[Resource] {
        &self.principal.claims.resources
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthState {
    version: u8,
    challenges: Vec<StoredChallenge>,
    sessions: Vec<StoredSession>,
}
impl AuthState {
    fn empty() -> Self {
        Self {
            version: 1,
            challenges: Vec::new(),
            sessions: Vec::new(),
        }
    }
    fn prune(&mut self, now: u64) -> bool {
        let before = (self.challenges.len(), self.sessions.len());
        self.challenges
            .retain(|challenge| now < challenge.expires_at);
        self.sessions.retain(|session| now < session.expiry);
        before != (self.challenges.len(), self.sessions.len())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredChallenge {
    origin: String,
    #[serde(default)]
    policy: StoredPolicyBinding,
    genesis: [u8; 32],
    program: [u8; 32],
    wallet: [u8; 32],
    nonce: [u8; 32],
    issued_at: u64,
    expires_at: u64,
    message: String,
    used: bool,
}
impl StoredChallenge {
    fn new(challenge: &Challenge, policy: &ServerAuthPolicy) -> Self {
        Self {
            origin: challenge.origin().to_owned(),
            policy: StoredPolicyBinding::new(&policy.rules),
            genesis: challenge.genesis(),
            program: challenge.program(),
            wallet: challenge.wallet(),
            nonce: challenge.nonce(),
            issued_at: challenge.issued_at(),
            expires_at: challenge.expires_at(),
            message: challenge.message().to_owned(),
            used: false,
        }
    }
    fn challenge(&self) -> AuthResult<Challenge> {
        let policy = stored_policy(&self.origin, &self.policy, self.genesis, self.program)?;
        let expected = make_challenge(&policy, self.wallet, self.nonce, self.issued_at)
            .map_err(|_| AuthError::StorageUnavailable)?;
        if self.expires_at != expected.expires_at()
            || self.message.as_bytes() != expected.as_bytes()
        {
            return Err(AuthError::StorageUnavailable);
        }
        Ok(expected)
    }
}

/// Missing legacy bindings admit only the original literal-loopback policy.
#[derive(Default, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
enum StoredPolicyBinding {
    #[default]
    LocalOnly,
    PublicBehindEdge {
        domain: String,
        audience: String,
    },
}
impl StoredPolicyBinding {
    fn new(policy: &Policy) -> Self {
        match policy.mode() {
            PolicyMode::LocalOnly => Self::LocalOnly,
            PolicyMode::PublicBehindEdge => Self::PublicBehindEdge {
                domain: policy.domain().to_owned(),
                audience: policy.audience().to_owned(),
            },
        }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum StoredResource {
    Profile,
    Privacy,
    X,
}
impl StoredResource {
    fn resource(self) -> Resource {
        match self {
            Self::Profile => Resource::Profile,
            Self::Privacy => Resource::Privacy,
            Self::X => Resource::X,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSession {
    origin: String,
    #[serde(default)]
    policy: StoredPolicyBinding,
    wallet: [u8; 32],
    genesis: [u8; 32],
    program: [u8; 32],
    binding: [u8; 32],
    version: u64,
    expiry: u64,
    revoked: bool,
    resources: Vec<StoredResource>,
}
impl StoredSession {
    fn new(policy: &ServerAuthPolicy, wallet: Pubkey, binding: [u8; 32], expiry: u64) -> Self {
        Self {
            origin: policy.rules.origin().to_owned(),
            policy: StoredPolicyBinding::new(&policy.rules),
            wallet: wallet.to_bytes(),
            genesis: policy.rules.genesis(),
            program: policy.rules.program(),
            binding,
            version: 1,
            expiry,
            revoked: false,
            resources: vec![
                StoredResource::Profile,
                StoredResource::Privacy,
                StoredResource::X,
            ],
        }
    }
    fn claims(&self) -> SessionClaims {
        SessionClaims {
            origin: self.origin.clone(),
            wallet: self.wallet,
            genesis: self.genesis,
            program: self.program,
            session_binding: self.binding,
            session_version: self.version,
            expires_at: self.expiry,
            revoked: self.revoked,
            resources: self
                .resources
                .iter()
                .map(|resource| resource.resource())
                .collect(),
        }
    }
}

fn stored_policy(
    origin: &str,
    binding: &StoredPolicyBinding,
    genesis: [u8; 32],
    program: [u8; 32],
) -> AuthResult<Policy> {
    if program != market_client::ID.to_bytes() {
        return Err(AuthError::StorageUnavailable);
    }
    match binding {
        StoredPolicyBinding::LocalOnly => Policy::new(origin, genesis, program),
        StoredPolicyBinding::PublicBehindEdge { domain, audience } => {
            Policy::public_behind_edge(origin, domain, audience, genesis, program)
        }
    }
    .map_err(|_| AuthError::StorageUnavailable)
}

fn state_in(conn: &Connection) -> AuthResult<AuthState> {
    let Some(bytes) =
        bounded_meta_in(conn, AUTH_KEY, AUTH_CAP).map_err(|_| AuthError::StorageUnavailable)?
    else {
        return Ok(AuthState::empty());
    };
    let state: AuthState =
        serde_json::from_slice(&bytes).map_err(|_| AuthError::StorageUnavailable)?;
    if state.version != 1
        || state
            .challenges
            .iter()
            .filter(|challenge| !challenge.used)
            .count()
            > LIVE_LIMIT
        || state
            .sessions
            .iter()
            .filter(|session| !session.revoked)
            .count()
            > LIVE_LIMIT
    {
        return Err(AuthError::StorageUnavailable);
    }
    let mut nonces = BTreeSet::new();
    for challenge in &state.challenges {
        challenge.challenge()?;
        if !nonces.insert(challenge.nonce) {
            return Err(AuthError::StorageUnavailable);
        }
    }
    let mut bindings = BTreeSet::new();
    for session in &state.sessions {
        stored_policy(
            &session.origin,
            &session.policy,
            session.genesis,
            session.program,
        )?;
        if session.version == 0
            || session.expiry == 0
            || session.resources
                != [
                    StoredResource::Profile,
                    StoredResource::Privacy,
                    StoredResource::X,
                ]
            || !bindings.insert(session.binding)
        {
            return Err(AuthError::StorageUnavailable);
        }
    }
    Ok(state)
}

fn save_state(conn: &Connection, state: &AuthState) -> AuthResult<()> {
    let bytes = serde_json::to_vec(state).map_err(|_| AuthError::StorageUnavailable)?;
    if bytes.len() > AUTH_CAP {
        return Err(AuthError::QuotaUnavailable);
    }
    set_meta(conn, AUTH_KEY, &bytes).map_err(|_| AuthError::StorageUnavailable)
}

fn check_binding(conn: &Connection, policy: &ServerAuthPolicy) -> AuthResult<()> {
    if chain_in(conn).map_err(|_| AuthError::BindingUnavailable)?
        != Some((policy.rules.genesis(), policy.rules.program()))
    {
        return Err(AuthError::BindingUnavailable);
    }
    Ok(())
}

fn random32() -> AuthResult<[u8; 32]> {
    #[cfg(test)]
    if let Some(value) = tests::take_entropy() {
        return value;
    }
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| AuthError::EntropyUnavailable)?;
    Ok(bytes)
}

fn nonce_bytes(value: &str) -> AuthResult<[u8; 32]> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(AuthError::Refused);
    }
    let mut nonce = [0; 32];
    for (index, byte) in nonce.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16)
            .map_err(|_| AuthError::Refused)?;
    }
    Ok(nonce)
}

fn bearer_binding(bearer: &str) -> AuthResult<[u8; 32]> {
    if bearer.len() != 43
        || !bearer
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(AuthError::Refused);
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(bearer)
        .map_err(|_| AuthError::Refused)?;
    if bytes.len() != 32 || URL_SAFE_NO_PAD.encode(&bytes) != bearer {
        return Err(AuthError::Refused);
    }
    // Hash the canonical credential STRING, never its entropy bytes.
    Ok(digest_bytes(bearer.as_bytes()))
}

fn verify_proof(
    policy: &ServerAuthPolicy,
    challenge: &Challenge,
    proof: &VerifyProof<'_>,
    now: u64,
) -> AuthResult<()> {
    verify_signed_message(
        &policy.rules,
        challenge,
        proof.account.to_bytes(),
        proof.signed_message,
        proof.signature,
        proof.signature_type,
        now,
    )
    .map_err(|_| AuthError::Refused)
}

fn principal_in(
    state: &AuthState,
    policy: &ServerAuthPolicy,
    binding: [u8; 32],
    required: Resource,
    now: u64,
) -> AuthResult<VerifiedWalletPrincipal> {
    let session = state
        .sessions
        .iter()
        .find(|session| session.binding == binding)
        .ok_or(AuthError::Refused)?;
    if stored_policy(
        &session.origin,
        &session.policy,
        session.genesis,
        session.program,
    )? != policy.rules
    {
        return Err(AuthError::Refused);
    }
    let claims = session.claims();
    validate_session(&policy.rules, &claims, required, now).map_err(|_| AuthError::Refused)?;
    Ok(VerifiedWalletPrincipal { claims })
}

fn current_principal(
    conn: &Connection,
    policy: &ServerAuthPolicy,
    principal: &VerifiedWalletPrincipal,
    required: Resource,
    now: u64,
) -> AuthResult<VerifiedWalletPrincipal> {
    check_binding(conn, policy)?;
    let latest = principal_in(
        &state_in(conn)?,
        policy,
        principal.session_binding(),
        required,
        now,
    )?;
    if latest.claims != principal.claims {
        return Err(AuthError::Refused);
    }
    Ok(latest)
}

impl Store {
    pub fn auth_challenge(
        &mut self,
        policy: &ServerAuthPolicy,
        wallet: Pubkey,
        now: u64,
    ) -> AuthResult<Challenge> {
        let nonce = random32()?;
        let challenge = make_challenge(&policy.rules, wallet.to_bytes(), nonce, now)
            .map_err(|_| AuthError::ClockUnavailable)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| AuthError::StorageUnavailable)?;
        check_binding(&tx, policy)?;
        let mut state = state_in(&tx)?;
        state.prune(now);
        // Includes consumed but unexpired identities; never collision-upsert.
        if state
            .challenges
            .iter()
            .any(|challenge| challenge.nonce == nonce)
        {
            return Err(AuthError::EntropyUnavailable);
        }
        if state
            .challenges
            .iter()
            .filter(|challenge| !challenge.used)
            .count()
            >= LIVE_LIMIT
        {
            return Err(AuthError::QuotaUnavailable);
        }
        state
            .challenges
            .push(StoredChallenge::new(&challenge, policy));
        save_state(&tx, &state)?;
        tx.commit().map_err(|_| AuthError::StorageUnavailable)?;
        Ok(challenge)
    }

    pub fn auth_verify(
        &mut self,
        policy: &ServerAuthPolicy,
        proof: &VerifyProof<'_>,
        now: u64,
    ) -> AuthResult<SessionGrant> {
        let nonce = nonce_bytes(proof.challenge_id)?;
        check_binding(&self.conn, policy)?;
        let before = state_in(&self.conn)?;
        let stored = before
            .challenges
            .iter()
            .find(|challenge| challenge.nonce == nonce && !challenge.used)
            .ok_or(AuthError::Refused)?;
        let expected = stored.challenge()?;
        // Expensive signature verification occurs before taking the transaction.
        verify_proof(policy, &expected, proof, now)?;
        let token = URL_SAFE_NO_PAD.encode(random32()?);
        let binding = bearer_binding(&token)?;
        let expiry = session_expires_at(now).map_err(|_| AuthError::ClockUnavailable)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| AuthError::StorageUnavailable)?;
        check_binding(&tx, policy)?;
        let mut state = state_in(&tx)?;
        state.prune(now);
        let index = state
            .challenges
            .iter()
            .position(|challenge| challenge.nonce == nonce && !challenge.used)
            .ok_or(AuthError::Refused)?;
        let latest = state.challenges[index].challenge()?;
        if latest.as_bytes() != expected.as_bytes() {
            return Err(AuthError::Refused);
        }
        verify_proof(policy, &latest, proof, now)?;
        if state
            .sessions
            .iter()
            .any(|session| session.binding == binding)
        {
            return Err(AuthError::EntropyUnavailable);
        }
        if state
            .sessions
            .iter()
            .filter(|session| !session.revoked)
            .count()
            >= LIVE_LIMIT
        {
            return Err(AuthError::QuotaUnavailable);
        }
        state.challenges[index].used = true;
        state
            .sessions
            .push(StoredSession::new(policy, proof.account, binding, expiry));
        let principal = principal_in(&state, policy, binding, Resource::Profile, now)?;
        save_state(&tx, &state)?;
        tx.commit().map_err(|_| AuthError::StorageUnavailable)?;
        Ok(SessionGrant { token, principal })
    }

    pub fn authenticate_wallet(
        &mut self,
        policy: &ServerAuthPolicy,
        bearer: &str,
        now: u64,
    ) -> AuthResult<VerifiedWalletPrincipal> {
        let binding = bearer_binding(bearer)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| AuthError::StorageUnavailable)?;
        check_binding(&tx, policy)?;
        let mut state = state_in(&tx)?;
        let pruned = state.prune(now);
        let principal = principal_in(&state, policy, binding, Resource::Profile, now)?;
        if pruned {
            save_state(&tx, &state)?;
        }
        tx.commit().map_err(|_| AuthError::StorageUnavailable)?;
        Ok(principal)
    }

    /// The same decision as `authenticate_wallet` without its housekeeping
    /// write: `principal_in` refuses expired rows either way, and the next
    /// writing auth call prunes them. Time-bounded owned reads keep the SQL
    /// version, and with it the history verification, unchanged.
    pub fn authenticate_wallet_read(
        &mut self,
        policy: &ServerAuthPolicy,
        bearer: &str,
        now: u64,
    ) -> AuthResult<VerifiedWalletPrincipal> {
        let binding = bearer_binding(bearer)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(|_| AuthError::StorageUnavailable)?;
        check_binding(&tx, policy)?;
        let principal = principal_in(&state_in(&tx)?, policy, binding, Resource::Profile, now)?;
        tx.commit().map_err(|_| AuthError::StorageUnavailable)?;
        Ok(principal)
    }

    pub fn revalidate_wallet(
        &mut self,
        policy: &ServerAuthPolicy,
        principal: &VerifiedWalletPrincipal,
        required: Resource,
        now: u64,
    ) -> AuthResult<()> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| AuthError::StorageUnavailable)?;
        current_principal(&tx, policy, principal, required, now)?;
        tx.commit().map_err(|_| AuthError::StorageUnavailable)
    }

    pub fn logout_wallet(
        &mut self,
        policy: &ServerAuthPolicy,
        bearer: &str,
        now: u64,
    ) -> AuthResult<()> {
        let binding = bearer_binding(bearer)?;
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| AuthError::StorageUnavailable)?;
        check_binding(&tx, policy)?;
        let mut state = state_in(&tx)?;
        let pruned = state.prune(now);
        let session = state
            .sessions
            .iter_mut()
            .find(|session| session.binding == binding)
            .ok_or(AuthError::Refused)?;
        if stored_policy(
            &session.origin,
            &session.policy,
            session.genesis,
            session.program,
        )? != policy.rules
        {
            return Err(AuthError::Refused);
        }
        // Known revocation is idempotent, while expiry and policy still refuse.
        let mut claims = session.claims();
        claims.revoked = false;
        validate_session(&policy.rules, &claims, Resource::Profile, now)
            .map_err(|_| AuthError::Refused)?;
        let changed = !session.revoked;
        if changed {
            session.version =
                next_session_version(session.version).map_err(|_| AuthError::Refused)?;
            session.revoked = true;
        }
        if changed || pruned {
            save_state(&tx, &state)?;
        }
        tx.commit().map_err(|_| AuthError::StorageUnavailable)
    }

    /// Synchronous crate-local consumer fence. No network, awaits or external effects.
    /// The consumer owns current consent/link CAS within this same transaction.
    #[allow(dead_code)] // Provider for the subsequent same-keeper FP004 consumer.
    pub(crate) fn commit_wallet_protected<T, F, C>(
        &mut self,
        policy: &ServerAuthPolicy,
        principal: &VerifiedWalletPrincipal,
        required: Resource,
        mut clock: C,
        write: F,
    ) -> AuthResult<T>
    where
        C: FnMut() -> AuthResult<u64>,
        F: FnOnce(&Transaction<'_>, &VerifiedWalletPrincipal) -> AuthResult<T>,
    {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| AuthError::StorageUnavailable)?;
        let current = current_principal(&tx, policy, principal, required, clock()?)?;
        let output = write(&tx, &current)?;
        // The callback may have changed auth/chain/consent state. Reread the owner
        // and trusted clock after it, immediately before the sole commit.
        current_principal(&tx, policy, principal, required, clock()?)?;
        tx.commit().map_err(|_| AuthError::StorageUnavailable)?;
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{digest_bytes, meta_in, set_meta, Store};
    use serde_json::{json, Value};
    use solana_keypair::Keypair;
    use solana_signer::Signer;
    use std::{
        cell::{Cell, RefCell},
        collections::VecDeque,
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    const ORIGIN: &str = "http://127.0.0.1:4173";
    const GENESIS: [u8; 32] = [7; 32];
    const NOW: u64 = 1_000;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    thread_local! {
        static ENTROPY: RefCell<VecDeque<AuthResult<[u8; 32]>>> = const { RefCell::new(VecDeque::new()) };
    }
    pub(super) fn take_entropy() -> Option<AuthResult<[u8; 32]>> {
        ENTROPY.with(|script| script.borrow_mut().pop_front())
    }
    fn with_entropy<T>(values: Vec<AuthResult<[u8; 32]>>, run: impl FnOnce() -> T) -> T {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                ENTROPY.with(|script| script.borrow_mut().clear());
            }
        }
        ENTROPY.with(|script| {
            let mut script = script.borrow_mut();
            assert!(script.is_empty());
            script.extend(values);
        });
        let _reset = Reset;
        run()
    }
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "fp003-auth-fence-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn db(&self) -> PathBuf {
            self.0.join("keeper.sqlite")
        }
        fn store(&self) -> Store {
            let mut store = Store::open(self.db()).unwrap();
            store
                .bind_chain(GENESIS, market_client::ID.to_bytes())
                .unwrap();
            store
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn proof<'a>(
        challenge: &'a wallet_auth::Challenge,
        wallet: &'a Keypair,
        signature: &'a [u8; 64],
    ) -> VerifyProof<'a> {
        VerifyProof {
            challenge_id: challenge
                .message()
                .lines()
                .find_map(|line| line.strip_prefix("Nonce: "))
                .unwrap(),
            account: wallet.pubkey(),
            signed_message: challenge.as_bytes(),
            signature,
            signature_type: "ed25519",
        }
    }
    fn sign(wallet: &Keypair, challenge: &wallet_auth::Challenge) -> [u8; 64] {
        wallet
            .sign_message(challenge.as_bytes())
            .as_ref()
            .try_into()
            .unwrap()
    }
    fn login(store: &mut Store, policy: &ServerAuthPolicy, wallet: &Keypair) -> SessionGrant {
        let challenge = store.auth_challenge(policy, wallet.pubkey(), NOW).unwrap();
        let sig = sign(wallet, &challenge);
        store
            .auth_verify(policy, &proof(&challenge, wallet, &sig), NOW)
            .unwrap()
    }
    #[test]
    fn stored_public_policy_is_explicit_and_invalid_binding_never_consumes_nonce() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::public_behind_edge(
            "https://demo.flashpoint.example",
            "demo.flashpoint.example",
            "flashpoint-public-wallet-auth-v1",
            &store,
        )
        .unwrap();
        let wallet = Keypair::new();
        let grant = login(&mut store, &policy, &wallet);
        let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
        let sig = sign(&wallet, &challenge);
        let good = state(&store.conn);
        for rows in ["challenges", "sessions"] {
            let mut controls = Vec::new();
            let mut missing = good.clone();
            missing[rows][0].as_object_mut().unwrap().remove("policy");
            controls.push(missing);
            for binding in [
                json!({"mode":"local_only"}),
                json!({"mode":"public_behind_edge"}),
                json!({"mode":"inferred_https", "domain":"demo.flashpoint.example", "audience":"flashpoint-public-wallet-auth-v1"}),
                json!({"mode":"public_behind_edge", "domain":"other.flashpoint.example", "audience":"flashpoint-public-wallet-auth-v1"}),
                json!({"mode":"public_behind_edge", "domain":"demo.flashpoint.example", "audience":"flashpoint-local-wallet-auth-v1"}),
                json!({"mode":"public_behind_edge", "domain":"demo.flashpoint.example", "audience":"flashpoint-public-wallet-auth-v1", "host":"demo.flashpoint.example"}),
            ] {
                let mut bad = good.clone();
                bad[rows][0]["policy"] = binding;
                controls.push(bad);
            }
            for bad in controls {
                put_state(&store.conn, &bad);
                let before = meta_in(&store.conn, "auth.v1").unwrap();
                assert_eq!(
                    store
                        .auth_verify(&policy, &proof(&challenge, &wallet, &sig), NOW)
                        .err(),
                    Some(AuthError::StorageUnavailable)
                );
                assert_eq!(
                    store.authenticate_wallet(&policy, grant.token(), NOW).err(),
                    Some(AuthError::StorageUnavailable)
                );
                assert_eq!(meta_in(&store.conn, "auth.v1").unwrap(), before);
            }
        }
        put_state(&store.conn, &good);
        assert!(store
            .auth_verify(&policy, &proof(&challenge, &wallet, &sig), NOW)
            .is_ok());
    }

    #[test]
    fn legacy_missing_policy_binding_remains_local_only() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let wallet = Keypair::new();
        let grant = login(&mut store, &policy, &wallet);
        let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
        let sig = sign(&wallet, &challenge);
        let mut old = state(&store.conn);
        for rows in ["challenges", "sessions"] {
            for row in old[rows].as_array_mut().unwrap() {
                row.as_object_mut().unwrap().remove("policy");
            }
        }
        put_state(&store.conn, &old);
        assert!(store
            .authenticate_wallet(&policy, grant.token(), NOW)
            .is_ok());
        assert!(store
            .auth_verify(&policy, &proof(&challenge, &wallet, &sig), NOW)
            .is_ok());
    }

    #[test]
    fn public_principal_uses_the_same_live_transaction_revocation_fence() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::public_behind_edge(
            "https://demo.flashpoint.example",
            "demo.flashpoint.example",
            "flashpoint-public-wallet-auth-v1",
            &store,
        )
        .unwrap();
        let grant = login(&mut store, &policy, &Keypair::new());
        let result: AuthResult<()> = store.commit_wallet_protected(
            &policy,
            grant.principal(),
            Resource::Profile,
            || Ok(NOW),
            |tx, _| {
                set_meta(tx, "test:protected-payload", b"pending")
                    .map_err(|_| AuthError::StorageUnavailable)?;
                let mut changed = state(tx);
                changed["sessions"][0]["revoked"] = json!(true);
                changed["sessions"][0]["version"] = json!(2);
                put_state(tx, &changed);
                Ok(())
            },
        );
        assert_eq!(result.err(), Some(AuthError::Refused));
        payload_absent(&store);
        assert!(store
            .authenticate_wallet(&policy, grant.token(), NOW)
            .is_ok());
        store.logout_wallet(&policy, grant.token(), NOW).unwrap();
        let called = Cell::new(false);
        let result: AuthResult<()> = store.commit_wallet_protected(
            &policy,
            grant.principal(),
            Resource::Profile,
            || Ok(NOW),
            |_, _| {
                called.set(true);
                Ok(())
            },
        );
        assert_eq!(result.err(), Some(AuthError::Refused));
        assert!(!called.get());
    }

    #[test]
    fn read_authentication_matches_without_the_housekeeping_write() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let grant = login(&mut store, &policy, &Keypair::new());
        store
            .auth_challenge(&policy, Keypair::new().pubkey(), NOW)
            .unwrap();
        let held = state(&store.conn);
        let pruned_at = held["challenges"][0]["expires_at"].as_u64().unwrap();
        let expiry = held["sessions"][0]["expiry"].as_u64().unwrap();
        assert!(pruned_at < expiry);
        // An expired challenge makes the writing call prune; the read call
        // returns the same principal and leaves SQL untouched.
        let changes = store.conn.total_changes();
        let read = store
            .authenticate_wallet_read(&policy, grant.token(), pruned_at)
            .unwrap();
        assert_eq!(
            store.conn.total_changes(),
            changes,
            "READ_AUTH_MUST_NOT_WRITE"
        );
        assert_eq!(state(&store.conn), held);
        let written = store
            .authenticate_wallet(&policy, grant.token(), pruned_at)
            .unwrap();
        assert!(read.claims == written.claims);
        assert_ne!(store.conn.total_changes(), changes, "WRITING_AUTH_PRUNES");
        // Refusals are the same: unknown bearer, expired and revoked sessions.
        let other = login(&mut store, &policy, &Keypair::new());
        let mut unknown = store.authenticate_wallet_read(&policy, other.token(), NOW);
        assert!(unknown.is_ok());
        store.logout_wallet(&policy, other.token(), NOW).unwrap();
        unknown = store.authenticate_wallet_read(&policy, other.token(), NOW);
        assert_eq!(unknown.err(), Some(AuthError::Refused));
        assert_eq!(
            store
                .authenticate_wallet_read(&policy, grant.token(), expiry)
                .err(),
            Some(AuthError::Refused)
        );
        assert_eq!(
            store
                .authenticate_wallet(&policy, grant.token(), expiry)
                .err(),
            Some(AuthError::Refused)
        );
        assert_eq!(
            store
                .authenticate_wallet_read(&policy, "not-a-bearer", NOW)
                .err(),
            store
                .authenticate_wallet(&policy, "not-a-bearer", NOW)
                .err()
        );
    }

    fn state(conn: &rusqlite::Connection) -> Value {
        serde_json::from_slice(&meta_in(conn, "auth.v1").unwrap().unwrap()).unwrap()
    }
    fn put_state(conn: &rusqlite::Connection, state: &Value) {
        set_meta(conn, "auth.v1", &serde_json::to_vec(state).unwrap()).unwrap();
    }
    fn payload_absent(store: &Store) {
        assert_eq!(
            meta_in(&store.conn, "test:protected-payload").unwrap(),
            None
        );
    }

    #[test]
    fn entropy_failure_and_nonce_collision_do_not_change_durable_auth() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let wallet = Keypair::new();
        with_entropy(vec![Err(AuthError::EntropyUnavailable)], || {
            assert_eq!(
                store.auth_challenge(&policy, wallet.pubkey(), NOW).err(),
                Some(AuthError::EntropyUnavailable)
            );
        });
        assert_eq!(meta_in(&store.conn, "auth.v1").unwrap(), None);
        let challenge = with_entropy(vec![Ok([5; 32])], || {
            store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap()
        });
        let before = meta_in(&store.conn, "auth.v1").unwrap();
        with_entropy(vec![Ok([5; 32])], || {
            assert_eq!(
                store.auth_challenge(&policy, wallet.pubkey(), NOW).err(),
                Some(AuthError::EntropyUnavailable)
            );
        });
        assert_eq!(meta_in(&store.conn, "auth.v1").unwrap(), before);
        let sig = sign(&wallet, &challenge);
        store
            .auth_verify(&policy, &proof(&challenge, &wallet, &sig), NOW)
            .unwrap();
        let before = meta_in(&store.conn, "auth.v1").unwrap();
        with_entropy(vec![Ok([5; 32])], || {
            assert_eq!(
                store.auth_challenge(&policy, wallet.pubkey(), NOW).err(),
                Some(AuthError::EntropyUnavailable)
            );
        });
        assert_eq!(meta_in(&store.conn, "auth.v1").unwrap(), before);
        with_entropy(vec![Ok([5; 32])], || {
            assert!(store
                .auth_challenge(&policy, wallet.pubkey(), NOW + 300)
                .is_ok());
        });
    }

    #[test]
    fn token_entropy_failure_collision_and_sql_failure_leave_nonce_usable() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let wallet = Keypair::new();
        let first = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
        let sig = sign(&wallet, &first);
        with_entropy(vec![Ok([8; 32])], || {
            store
                .auth_verify(&policy, &proof(&first, &wallet, &sig), NOW)
                .unwrap()
        });
        let second = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
        let sig = sign(&wallet, &second);
        let before = meta_in(&store.conn, "auth.v1").unwrap();
        for entropy in [Err(AuthError::EntropyUnavailable), Ok([8; 32])] {
            with_entropy(vec![entropy], || {
                assert_eq!(
                    store
                        .auth_verify(&policy, &proof(&second, &wallet, &sig), NOW)
                        .err(),
                    Some(AuthError::EntropyUnavailable)
                );
            });
            assert_eq!(meta_in(&store.conn, "auth.v1").unwrap(), before);
        }
        store.conn.execute_batch("CREATE TEMP TRIGGER auth_write_failure BEFORE UPDATE ON meta WHEN NEW.key='auth.v1' BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;").unwrap();
        assert_eq!(
            store
                .auth_verify(&policy, &proof(&second, &wallet, &sig), NOW)
                .err(),
            Some(AuthError::StorageUnavailable)
        );
        assert_eq!(meta_in(&store.conn, "auth.v1").unwrap(), before);
        store
            .conn
            .execute_batch("DROP TRIGGER auth_write_failure;")
            .unwrap();
        assert!(store
            .auth_verify(&policy, &proof(&second, &wallet, &sig), NOW)
            .is_ok());
    }

    #[test]
    fn commit_busy_rolls_back_nonce_consumption_and_session_insertion() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let wallet = Keypair::new();
        let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
        let sig = sign(&wallet, &challenge);
        let before = meta_in(&store.conn, "auth.v1").unwrap();
        // A synthetic read-only contender holds a SHARED lock; it is never a Store writer.
        let reader = rusqlite::Connection::open_with_flags(
            scratch.db(),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        reader.execute_batch("BEGIN;").unwrap();
        let _: i64 = reader
            .query_row("SELECT count(*) FROM meta", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            store
                .auth_verify(&policy, &proof(&challenge, &wallet, &sig), NOW)
                .err(),
            Some(AuthError::StorageUnavailable)
        );
        assert_eq!(meta_in(&store.conn, "auth.v1").unwrap(), before);
        reader.execute_batch("ROLLBACK;").unwrap();
        drop(reader);
        assert!(store
            .auth_verify(&policy, &proof(&challenge, &wallet, &sig), NOW)
            .is_ok());
    }

    #[test]
    fn session_quota_refuses_atomically_without_evicting_a_live_session() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let wallet = Keypair::new();
        let grant = login(&mut store, &policy, &wallet);
        let challenge = store.auth_challenge(&policy, wallet.pubkey(), NOW).unwrap();
        let sig = sign(&wallet, &challenge);
        let mut value = state(&store.conn);
        let original = value["sessions"][0].clone();
        for i in 1..256u64 {
            let mut added = original.clone();
            let mut binding = [0u8; 32];
            binding[..8].copy_from_slice(&i.to_be_bytes());
            added["binding"] = json!(binding);
            value["sessions"].as_array_mut().unwrap().push(added);
        }
        put_state(&store.conn, &value);
        let before = meta_in(&store.conn, "auth.v1").unwrap();
        assert_eq!(
            store
                .auth_verify(&policy, &proof(&challenge, &wallet, &sig), NOW)
                .err(),
            Some(AuthError::QuotaUnavailable)
        );
        assert_eq!(meta_in(&store.conn, "auth.v1").unwrap(), before);
        assert!(store
            .authenticate_wallet(&policy, grant.token(), NOW)
            .is_ok());
        value["sessions"].as_array_mut().unwrap().pop();
        put_state(&store.conn, &value);
        assert!(store
            .auth_verify(&policy, &proof(&challenge, &wallet, &sig), NOW)
            .is_ok());
    }

    #[test]
    fn strict_codec_rejects_duplicate_identity_unknown_fields_invalid_ranges_and_scope() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let wallet = Keypair::new();
        let grant = login(&mut store, &policy, &wallet);
        let good = state(&store.conn);
        let mut controls = Vec::new();
        let mut duplicate = good.clone();
        let original = duplicate["sessions"][0].clone();
        duplicate["sessions"].as_array_mut().unwrap().push(original);
        controls.push(duplicate);
        let mut duplicate = good.clone();
        let original = duplicate["challenges"][0].clone();
        duplicate["challenges"]
            .as_array_mut()
            .unwrap()
            .push(original);
        controls.push(duplicate);
        for (field, value) in [
            ("version", json!(0)),
            ("version", json!("1")),
            ("version", json!(-1)),
            ("expiry", json!(0)),
            ("binding", json!([1, 2])),
            ("resources", json!(["profile", "profile"])),
            ("resources", json!(["spend"])),
            ("origin", json!("http://127.0.0.1:4173/")),
            ("unknown", json!(true)),
        ] {
            let mut bad = good.clone();
            bad["sessions"][0][field] = value;
            controls.push(bad);
        }
        for bad in controls {
            put_state(&store.conn, &bad);
            assert_eq!(
                store.authenticate_wallet(&policy, grant.token(), NOW).err(),
                Some(AuthError::StorageUnavailable)
            );
        }
        put_state(&store.conn, &good);
        assert!(store
            .authenticate_wallet(&policy, grant.token(), NOW)
            .is_ok());
        // Synthetic corruption on the existing connection exercises the auth
        // type check separately from Store::open's earlier integrity refusal.
        store.conn.execute_batch("PRAGMA ignore_check_constraints=ON; UPDATE meta SET value='not a BLOB' WHERE key='auth.v1';").unwrap();
        assert_eq!(
            store.authenticate_wallet(&policy, grant.token(), NOW).err(),
            Some(AuthError::StorageUnavailable)
        );
    }

    #[test]
    fn checked_logout_version_overflow_refuses_without_reset_or_partial_revoke() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let grant = login(&mut store, &policy, &Keypair::new());
        let mut value = state(&store.conn);
        value["sessions"][0]["version"] = json!(u64::MAX);
        put_state(&store.conn, &value);
        let before = meta_in(&store.conn, "auth.v1").unwrap();
        assert_eq!(
            store.logout_wallet(&policy, grant.token(), NOW).err(),
            Some(AuthError::Refused)
        );
        assert_eq!(meta_in(&store.conn, "auth.v1").unwrap(), before);
        assert_eq!(
            store
                .authenticate_wallet(&policy, grant.token(), NOW)
                .unwrap()
                .session_version(),
            u64::MAX
        );
    }

    #[test]
    fn logout_bumps_once_and_missing_resource_refuses_the_latest_principal() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let grant = login(&mut store, &policy, &Keypair::new());
        let good = state(&store.conn);
        let mut value = good.clone();
        value["sessions"][0]["resources"] = json!(["profile"]);
        put_state(&store.conn, &value);
        assert_eq!(
            store
                .revalidate_wallet(&policy, grant.principal(), Resource::Privacy, NOW)
                .err(),
            Some(AuthError::StorageUnavailable)
        );
        assert_eq!(
            store
                .revalidate_wallet(&policy, grant.principal(), Resource::Profile, NOW)
                .err(),
            Some(AuthError::StorageUnavailable)
        );
        put_state(&store.conn, &good);
        store.logout_wallet(&policy, grant.token(), NOW).unwrap();
        store.logout_wallet(&policy, grant.token(), NOW).unwrap();
        let current = state(&store.conn);
        assert_eq!(current["sessions"][0]["version"], json!(2));
        assert_eq!(current["sessions"][0]["revoked"], json!(true));
    }

    #[test]
    fn protected_callback_checks_latest_consent_cas_in_the_same_transaction() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let grant = login(&mut store, &policy, &Keypair::new());
        set_meta(&store.conn, "test:consent-version", &[2]).unwrap();
        let result: AuthResult<()> = store.commit_wallet_protected(
            &policy,
            grant.principal(),
            Resource::Profile,
            || Ok(NOW),
            |tx, principal| {
                assert_eq!(
                    principal.session_binding(),
                    grant.principal().session_binding()
                );
                set_meta(tx, "test:protected-payload", b"pending")
                    .map_err(|_| AuthError::StorageUnavailable)?;
                let affected = tx
                    .execute(
                        "UPDATE meta SET value=?1 WHERE key='test:consent-version' AND value=?2",
                        rusqlite::params![[3u8].as_slice(), [1u8].as_slice()],
                    )
                    .map_err(|_| AuthError::StorageUnavailable)?;
                if affected != 1 {
                    return Err(AuthError::Refused);
                }
                Ok(())
            },
        );
        assert_eq!(result.err(), Some(AuthError::Refused));
        payload_absent(&store);
        assert_eq!(
            meta_in(&store.conn, "test:consent-version").unwrap(),
            Some(vec![2])
        );
        let result = store.commit_wallet_protected(&policy, grant.principal(), Resource::Profile, || Ok(NOW), |tx, _| {
            let affected = tx.execute("UPDATE meta SET value=?1 WHERE key='test:consent-version' AND value=?2", rusqlite::params![[3u8].as_slice(), [2u8].as_slice()]).map_err(|_| AuthError::StorageUnavailable)?;
            if affected != 1 { return Err(AuthError::Refused); }
            set_meta(tx, "test:protected-payload", b"committed").map_err(|_| AuthError::StorageUnavailable)?;
            Ok(42)
        }).unwrap();
        assert_eq!(result, 42);
        assert_eq!(
            meta_in(&store.conn, "test:consent-version").unwrap(),
            Some(vec![3])
        );
        assert_eq!(
            meta_in(&store.conn, "test:protected-payload").unwrap(),
            Some(b"committed".to_vec())
        );
    }

    #[test]
    fn protected_callback_rolls_back_on_postcallback_expiry_and_clock_unavailability() {
        for late_clock in [Ok(4_600), Err(AuthError::ClockUnavailable)] {
            let scratch = Scratch::new();
            let mut store = scratch.store();
            let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
            let grant = login(&mut store, &policy, &Keypair::new());
            let mut times = [Ok(NOW), late_clock].into_iter();
            let result: AuthResult<()> = store.commit_wallet_protected(
                &policy,
                grant.principal(),
                Resource::Privacy,
                || times.next().unwrap(),
                |tx, _| {
                    set_meta(tx, "test:protected-payload", b"pending")
                        .map_err(|_| AuthError::StorageUnavailable)
                },
            );
            assert_eq!(
                result.err(),
                Some(if late_clock.is_err() {
                    AuthError::ClockUnavailable
                } else {
                    AuthError::Refused
                })
            );
            assert!(times.next().is_none());
            payload_absent(&store);
            store
                .revalidate_wallet(&policy, grant.principal(), Resource::Privacy, NOW)
                .unwrap();
        }
    }

    #[test]
    fn protected_callback_is_not_called_for_an_already_expired_or_revoked_principal() {
        let scratch = Scratch::new();
        let mut store = scratch.store();
        let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
        let grant = login(&mut store, &policy, &Keypair::new());
        let called = Cell::new(false);
        let result: AuthResult<()> = store.commit_wallet_protected(
            &policy,
            grant.principal(),
            Resource::X,
            || Ok(4_600),
            |_, _| {
                called.set(true);
                Ok(())
            },
        );
        assert_eq!(result.err(), Some(AuthError::Refused));
        assert!(!called.get());
        // Reopen another live session after expiry pruning, then revoke before the fence.
        let grant = login(&mut store, &policy, &Keypair::new());
        store.logout_wallet(&policy, grant.token(), NOW).unwrap();
        let result: AuthResult<()> = store.commit_wallet_protected(
            &policy,
            grant.principal(),
            Resource::X,
            || Ok(NOW),
            |_, _| {
                called.set(true);
                Ok(())
            },
        );
        assert_eq!(result.err(), Some(AuthError::Refused));
        assert!(!called.get());
    }

    #[test]
    fn protected_callback_rolls_back_on_latest_revocation_version_and_chain_change() {
        for mutation in ["revoked", "version", "absence", "chain"] {
            let scratch = Scratch::new();
            let mut store = scratch.store();
            let policy = ServerAuthPolicy::from_store(ORIGIN, &store).unwrap();
            let grant = login(&mut store, &policy, &Keypair::new());
            let before = meta_in(&store.conn, "auth.v1").unwrap();
            let result: AuthResult<()> = store.commit_wallet_protected(
                &policy,
                grant.principal(),
                Resource::X,
                || Ok(NOW),
                |tx, _| {
                    set_meta(tx, "test:protected-payload", b"pending")
                        .map_err(|_| AuthError::StorageUnavailable)?;
                    if mutation == "chain" {
                        let new_genesis = [9; 32];
                        let mut bytes = new_genesis.to_vec();
                        bytes.extend(market_client::ID.to_bytes());
                        set_meta(tx, "chain_genesis", &new_genesis).unwrap();
                        set_meta(tx, "chain_digest", &digest_bytes(&bytes)).unwrap();
                    } else {
                        let mut value = state(tx);
                        if mutation == "absence" {
                            value["sessions"] = json!([]);
                        } else {
                            value["sessions"][0][mutation] = if mutation == "revoked" {
                                json!(true)
                            } else {
                                json!(2)
                            };
                        }
                        put_state(tx, &value);
                    }
                    Ok(())
                },
            );
            assert_eq!(
                result.err(),
                Some(if mutation == "chain" {
                    AuthError::BindingUnavailable
                } else {
                    AuthError::Refused
                })
            );
            payload_absent(&store);
            assert_eq!(meta_in(&store.conn, "auth.v1").unwrap(), before);
            store
                .revalidate_wallet(&policy, grant.principal(), Resource::X, NOW)
                .unwrap();
        }
    }
}
