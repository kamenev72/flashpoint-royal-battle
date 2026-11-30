//! Ephemeral X ownership protocol, independent of authentication and storage.
//!
//! The FP-003 adapter must supply a currently verified session and the Store
//! owner must revalidate it and CAS the expected binding in its transaction.
//! A ProtocolBinding is only a protocol context, never an authentication
//! credential or proof. All clock arguments and session expiry use Unix seconds.

use super::x_provider::{
    exchange_identity, ProviderError, Secret, TokenExchangeRequest, XProvider,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fmt, sync::Mutex};

const AUTHORIZE_ENDPOINT: &str = "https://x.com/i/oauth2/authorize";
const ATTEMPT_TTL_SECONDS: u64 = 300;
const MAX_ATTEMPTS: usize = 1024;

/// Immutable binding supplied by existing verified-auth and consent owners.
/// Construction performs no login or signature verification.
#[derive(Clone, PartialEq, Eq)]
pub struct ProtocolBinding {
    wallet: [u8; 32],
    session_version: u64,
    session_binding: [u8; 32],
    genesis: [u8; 32],
    program: [u8; 32],
    expires_at_unix_s: u64,
    consent_version: u64,
    link_version: u64,
    public_link_consent: bool,
}

impl ProtocolBinding {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        wallet: [u8; 32],
        session_version: u64,
        session_binding: [u8; 32],
        genesis: [u8; 32],
        program: [u8; 32],
        expires_at_unix_s: u64,
        consent_version: u64,
        link_version: u64,
        public_link_consent: bool,
    ) -> Self {
        Self {
            wallet,
            session_version,
            session_binding,
            genesis,
            program,
            expires_at_unix_s,
            consent_version,
            link_version,
            public_link_consent,
        }
    }

    pub fn wallet(&self) -> &[u8; 32] {
        &self.wallet
    }
    pub fn session_version(&self) -> u64 {
        self.session_version
    }
    pub fn session_binding(&self) -> &[u8; 32] {
        &self.session_binding
    }
    pub fn genesis(&self) -> &[u8; 32] {
        &self.genesis
    }
    pub fn program(&self) -> &[u8; 32] {
        &self.program
    }
    pub fn expires_at_unix_s(&self) -> u64 {
        self.expires_at_unix_s
    }
    pub fn consent_version(&self) -> u64 {
        self.consent_version
    }
    pub fn link_version(&self) -> u64 {
        self.link_version
    }
    pub fn public_link_consent(&self) -> bool {
        self.public_link_consent
    }
}

impl fmt::Debug for ProtocolBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProtocolBinding")
            .field("wallet", &self.wallet)
            .field("session_version", &self.session_version)
            .field("consent_version", &self.consent_version)
            .field("link_version", &self.link_version)
            .finish_non_exhaustive()
    }
}

/// Only the public-client synthetic flow is implemented by this plan.
#[derive(Clone)]
pub struct OAuthConfig {
    client_id: String,
    redirect_uri: String,
}

impl OAuthConfig {
    pub fn new(client_id: &str, redirect_uri: &str) -> Result<Self, XLinkError> {
        let visible_ascii = |s: &str| s.bytes().all(|b| (33..=126).contains(&b));
        let safe_redirect = if let Some(rest) = redirect_uri.strip_prefix("https://") {
            let authority = rest.split(['/', '?']).next().unwrap_or_default();
            !authority.is_empty() && !authority.contains('@')
        } else if let Some(rest) = redirect_uri.strip_prefix("http://") {
            let authority = rest.split(['/', '?']).next().unwrap_or_default();
            authority
                .parse::<std::net::SocketAddr>()
                .is_ok_and(|address| {
                    address.ip() == std::net::Ipv4Addr::LOCALHOST
                        || address.ip() == std::net::Ipv6Addr::LOCALHOST
                })
        } else {
            false
        };
        if client_id.is_empty()
            || client_id.len() > 256
            || !visible_ascii(client_id)
            || redirect_uri.len() > 2048
            || !visible_ascii(redirect_uri)
            || redirect_uri.contains('#')
            || !safe_redirect
        {
            return Err(XLinkError::InvalidConfiguration);
        }
        Ok(Self {
            client_id: client_id.to_owned(),
            redirect_uri: redirect_uri.to_owned(),
        })
    }
}

impl fmt::Debug for OAuthConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OAuthConfig(public-client)")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntropyError;

/// Production implementations must supply cryptographic entropy or fail closed.
/// Deterministic implementations belong exclusively to synthetic fixtures.
pub trait RandomSource {
    fn fill_random(&mut self, bytes: &mut [u8]) -> Result<(), EntropyError>;
}

/// Reads only the operating system randomness device, never configuration or
/// wallet files. Unsupported platforms fail closed; there is no fallback seed.
#[derive(Debug, Default)]
pub struct OsRandomSource;

impl RandomSource for OsRandomSource {
    fn fill_random(&mut self, bytes: &mut [u8]) -> Result<(), EntropyError> {
        #[cfg(unix)]
        {
            use std::io::Read;
            std::fs::File::open("/dev/urandom")
                .and_then(|mut device| device.read_exact(bytes))
                .map_err(|_| EntropyError)
        }
        #[cfg(not(unix))]
        {
            let _ = bytes;
            Err(EntropyError)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XLinkError {
    InvalidConfiguration,
    ConsentRequired,
    ContextChanged,
    Expired,
    Capacity,
    EntropyUnavailable,
    AttemptNotFound,
    RedirectMismatch,
    AuthorizationDenied,
    InvalidCode,
    LockUnavailable,
    Provider(ProviderError),
}

struct Attempt {
    binding: ProtocolBinding,
    issued_at: u64,
    expires_at: u64,
    verifier: Secret,
}

/// Process-local attempts: constructing a new protocol after restart aborts all
/// old attempts. No state, authorization code or token is written to storage.
pub struct XLinkProtocol {
    config: OAuthConfig,
    capacity: usize,
    attempts: Mutex<BTreeMap<String, Attempt>>,
}

impl fmt::Debug for XLinkProtocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("XLinkProtocol")
            .field("capacity", &self.capacity)
            .finish_non_exhaustive()
    }
}

pub struct BeginAuthorization {
    state: String,
    authorization_url: String,
}

impl BeginAuthorization {
    pub fn state(&self) -> &str {
        &self.state
    }
    pub fn authorization_url(&self) -> &str {
        &self.authorization_url
    }
}

impl fmt::Debug for BeginAuthorization {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BeginAuthorization(<redacted>)")
    }
}

pub struct Callback {
    state: String,
    redirect_uri: String,
    code: Option<Secret>,
}

impl Callback {
    pub fn authorized(state: &str, redirect_uri: &str, code: &str) -> Self {
        Self {
            state: state.to_owned(),
            redirect_uri: redirect_uri.to_owned(),
            code: Some(Secret::new(code.to_owned())),
        }
    }

    pub fn denied(state: &str, redirect_uri: &str) -> Self {
        Self {
            state: state.to_owned(),
            redirect_uri: redirect_uri.to_owned(),
            code: None,
        }
    }
}

impl fmt::Debug for Callback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Callback(<redacted>)")
    }
}

impl XLinkProtocol {
    pub fn new(config: OAuthConfig, capacity: usize) -> Result<Self, XLinkError> {
        if capacity == 0 || capacity > MAX_ATTEMPTS {
            return Err(XLinkError::InvalidConfiguration);
        }
        Ok(Self {
            config,
            capacity,
            attempts: Mutex::new(BTreeMap::new()),
        })
    }

    pub fn begin<R: RandomSource + ?Sized>(
        &self,
        binding: &ProtocolBinding,
        now_unix_s: u64,
        entropy: &mut R,
    ) -> Result<BeginAuthorization, XLinkError> {
        if !binding.public_link_consent {
            return Err(XLinkError::ConsentRequired);
        }
        if now_unix_s >= binding.expires_at_unix_s {
            return Err(XLinkError::Expired);
        }
        let expires_at = now_unix_s
            .checked_add(ATTEMPT_TTL_SECONDS)
            .ok_or(XLinkError::Expired)?
            .min(binding.expires_at_unix_s);
        let mut attempts = self
            .attempts
            .lock()
            .map_err(|_| XLinkError::LockUnavailable)?;
        attempts.retain(|_, attempt| now_unix_s < attempt.expires_at);
        if attempts.len() >= self.capacity {
            return Err(XLinkError::Capacity);
        }
        let mut state_bytes = [0; 32];
        let mut verifier_bytes = [0; 32];
        entropy
            .fill_random(&mut state_bytes)
            .and_then(|_| entropy.fill_random(&mut verifier_bytes))
            .map_err(|_| XLinkError::EntropyUnavailable)?;
        let state = URL_SAFE_NO_PAD.encode(state_bytes);
        if attempts.contains_key(&state) {
            return Err(XLinkError::EntropyUnavailable);
        }
        let verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
        let challenge = pkce_s256(&verifier);
        let authorization_url = format!(
            "{AUTHORIZE_ENDPOINT}?response_type=code&client_id={}&redirect_uri={}&scope=tweet.read%20users.read&state={}&code_challenge={}&code_challenge_method=S256",
            encode_query(&self.config.client_id), encode_query(&self.config.redirect_uri),
            state, challenge,
        );
        attempts.insert(
            state.clone(),
            Attempt {
                binding: binding.clone(),
                issued_at: now_unix_s,
                expires_at,
                verifier: Secret::new(verifier),
            },
        );
        Ok(BeginAuthorization {
            state,
            authorization_url,
        })
    }

    /// Remove state atomically before checking the callback or performing any
    /// provider work. A declined, stale or failed callback cannot reuse its code.
    pub fn consume_callback(
        &self,
        callback: Callback,
        current: Option<&ProtocolBinding>,
        now_unix_s: u64,
    ) -> Result<PendingExchange, XLinkError> {
        let attempt = self
            .attempts
            .lock()
            .map_err(|_| XLinkError::LockUnavailable)?
            .remove(&callback.state)
            .ok_or(XLinkError::AttemptNotFound)?;
        check_current(&attempt.binding, current)?;
        if now_unix_s < attempt.issued_at || now_unix_s >= attempt.expires_at {
            return Err(XLinkError::Expired);
        }
        if callback.redirect_uri != self.config.redirect_uri {
            return Err(XLinkError::RedirectMismatch);
        }
        let code = callback.code.ok_or(XLinkError::AuthorizationDenied)?;
        if code.expose().is_empty()
            || code.expose().len() > 2048
            || !code.expose().bytes().all(|b| (33..=126).contains(&b))
        {
            return Err(XLinkError::InvalidCode);
        }
        Ok(PendingExchange {
            binding: attempt.binding,
            consumed_at: now_unix_s,
            expires_at: attempt.expires_at,
            request: TokenExchangeRequest::new(
                self.config.client_id.clone(),
                self.config.redirect_uri.clone(),
                code,
                attempt.verifier,
            ),
        })
    }
}

fn check_current(
    original: &ProtocolBinding,
    current: Option<&ProtocolBinding>,
) -> Result<(), XLinkError> {
    if current != Some(original) || !original.public_link_consent {
        return Err(XLinkError::ContextChanged);
    }
    Ok(())
}

/// Consumed by value, with no Clone or retry method: code exchange is one-use.
pub struct PendingExchange {
    binding: ProtocolBinding,
    consumed_at: u64,
    expires_at: u64,
    request: TokenExchangeRequest,
}

impl fmt::Debug for PendingExchange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PendingExchange(<redacted>)")
    }
}

impl PendingExchange {
    pub fn exchange<P: XProvider + ?Sized>(
        self,
        provider: &mut P,
    ) -> Result<CompletedExchange, XLinkError> {
        let (x_user_id, handle) =
            exchange_identity(provider, self.request).map_err(XLinkError::Provider)?;
        Ok(CompletedExchange {
            binding: self.binding,
            consumed_at: self.consumed_at,
            expires_at: self.expires_at,
            x_user_id,
            handle,
        })
    }
}

pub struct CompletedExchange {
    binding: ProtocolBinding,
    consumed_at: u64,
    expires_at: u64,
    x_user_id: String,
    handle: String,
}

impl fmt::Debug for CompletedExchange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CompletedExchange(simulated)")
    }
}

impl CompletedExchange {
    /// Recheck after provider exchange. This is preparation for, not a substitute
    /// for, the root's atomic native session/consent/link Store CAS.
    pub fn prepare_commit(
        self,
        current: Option<&ProtocolBinding>,
        now_unix_s: u64,
    ) -> Result<PreparedXLink, XLinkError> {
        check_current(&self.binding, current)?;
        if now_unix_s < self.consumed_at
            || now_unix_s >= self.expires_at
            || now_unix_s >= self.binding.expires_at_unix_s
        {
            return Err(XLinkError::Expired);
        }
        Ok(PreparedXLink {
            expected_binding: self.binding,
            expires_at: self.expires_at,
            observation: XOwnershipObservation {
                x_user_id: self.x_user_id,
                handle: self.handle,
                observed_at_unix_s: now_unix_s,
                method: OwnershipMethod::Oauth2PkceS256UsersMe,
                evidence_class: EvidenceClass::Simulated,
            },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnershipMethod {
    Oauth2PkceS256UsersMe,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceClass {
    Simulated,
}

/// Minimal public observation: no perpetual-current-ownership or live badge.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct XOwnershipObservation {
    pub x_user_id: String,
    pub handle: String,
    pub observed_at_unix_s: u64,
    pub method: OwnershipMethod,
    pub evidence_class: EvidenceClass,
}

#[derive(Debug)]
pub struct PreparedXLink {
    expected_binding: ProtocolBinding,
    expires_at: u64,
    observation: XOwnershipObservation,
}

impl PreparedXLink {
    pub fn expected_binding(&self) -> &ProtocolBinding {
        &self.expected_binding
    }
    pub fn observation(&self) -> &XOwnershipObservation {
        &self.observation
    }

    /// Recheck with the trusted clock before and after the protected Store
    /// callback. Preparing an observation does not extend the attempt or session.
    pub fn validate_commit_time(&self, now_unix_s: u64) -> Result<(), XLinkError> {
        if now_unix_s < self.observation.observed_at_unix_s
            || now_unix_s >= self.expires_at
            || now_unix_s >= self.expected_binding.expires_at_unix_s
        {
            return Err(XLinkError::Expired);
        }
        Ok(())
    }
}

pub fn pkce_s256(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn encode_query(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write;
            write!(&mut encoded, "%{byte:02X}").expect("writing to String cannot fail");
        }
    }
    encoded
}
