//! Synthetic X OAuth provider boundary. This module performs no HTTP requests.
//!
//! Public-client parameters follow the X authorization-code and user-access-token
//! references. Confidential-client configuration and any live transport require
//! separate admission; this port neither reads nor stores client credentials.

use serde::Deserialize;
use std::fmt;

const TOKEN_ENDPOINT: &str = "https://api.x.com/2/oauth2/token";
const ME_ENDPOINT: &str = "https://api.x.com/2/users/me";
const MAX_RESPONSE_BYTES: usize = 65_536;
const RESPONSE_TIMEOUT_MS: u64 = 5_000;

pub(crate) struct Secret(String);

impl Secret {
    pub(crate) fn new(value: String) -> Self {
        Self(value)
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// Ephemeral form fields for a public OAuth client, never a public DTO.
pub struct TokenExchangeRequest {
    client_id: String,
    redirect_uri: String,
    code: Secret,
    verifier: Secret,
}

impl TokenExchangeRequest {
    pub(crate) fn new(
        client_id: String,
        redirect_uri: String,
        code: Secret,
        verifier: Secret,
    ) -> Self {
        Self {
            client_id,
            redirect_uri,
            code,
            verifier,
        }
    }

    pub fn method(&self) -> &'static str {
        "POST"
    }

    pub fn endpoint(&self) -> &'static str {
        TOKEN_ENDPOINT
    }

    pub fn content_type(&self) -> &'static str {
        "application/x-www-form-urlencoded"
    }

    /// Secret borrows for the provider call only; callers must not log them.
    pub fn form_fields(&self) -> [(&str, &str); 5] {
        [
            ("code", self.code.expose()),
            ("grant_type", "authorization_code"),
            ("client_id", &self.client_id),
            ("redirect_uri", &self.redirect_uri),
            ("code_verifier", self.verifier.expose()),
        ]
    }
}

impl fmt::Debug for TokenExchangeRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenExchangeRequest(<redacted>)")
    }
}

pub struct MeRequest {
    token: Secret,
}

impl MeRequest {
    pub fn method(&self) -> &'static str {
        "GET"
    }

    pub fn endpoint(&self) -> &'static str {
        ME_ENDPOINT
    }

    /// The transport uses this as Bearer authorization, never a query parameter.
    pub fn bearer_token(&self) -> &str {
        self.token.expose()
    }
}

impl fmt::Debug for MeRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MeRequest(<redacted>)")
    }
}

/// A one-use synthetic response. Raw response bytes are deliberately private.
pub struct ProviderResponse {
    status: u16,
    body: Vec<u8>,
    elapsed_ms: u64,
}

impl ProviderResponse {
    pub fn synthetic(status: u16, body: Vec<u8>, elapsed_ms: u64) -> Self {
        Self {
            status,
            body,
            elapsed_ms,
        }
    }

    fn body(self) -> Result<Vec<u8>, ProviderError> {
        if self.body.len() > MAX_RESPONSE_BYTES {
            return Err(ProviderError::OversizedResponse);
        }
        if self.elapsed_ms > RESPONSE_TIMEOUT_MS {
            return Err(ProviderError::Timeout);
        }
        if self.status != 200 {
            return Err(ProviderError::InvalidResponse);
        }
        Ok(self.body)
    }
}

impl fmt::Debug for ProviderResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderResponse")
            .field("status", &self.status)
            .field("body", &"<redacted>")
            .field("elapsed_ms", &self.elapsed_ms)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderError {
    OversizedResponse,
    Timeout,
    InvalidResponse,
    MissingScope,
    UnexpectedScope,
    ResponseConsumed,
}

/// The only implementation supplied by this plan is synthetic and has no I/O.
/// An eventual external transport must bound bytes/time before constructing a
/// response; a fixture's elapsed time is simulated evidence, not a live timer.
pub trait XProvider {
    fn exchange_code(
        &mut self,
        request: &TokenExchangeRequest,
    ) -> Result<ProviderResponse, ProviderError>;

    fn get_me(&mut self, request: &MeRequest) -> Result<ProviderResponse, ProviderError>;
}

#[derive(Debug)]
pub struct SyntheticXProvider {
    token: Option<ProviderResponse>,
    me: Option<ProviderResponse>,
}

impl SyntheticXProvider {
    pub fn new(token: ProviderResponse, me: ProviderResponse) -> Self {
        Self {
            token: Some(token),
            me: Some(me),
        }
    }
}

impl XProvider for SyntheticXProvider {
    fn exchange_code(
        &mut self,
        _: &TokenExchangeRequest,
    ) -> Result<ProviderResponse, ProviderError> {
        self.token.take().ok_or(ProviderError::ResponseConsumed)
    }

    fn get_me(&mut self, _: &MeRequest) -> Result<ProviderResponse, ProviderError> {
        self.me.take().ok_or(ProviderError::ResponseConsumed)
    }
}

#[derive(Deserialize)]
struct TokenBody {
    token_type: String,
    access_token: String,
    scope: String,
}

#[derive(Deserialize)]
struct MeBody {
    data: UserBody,
}

#[derive(Deserialize)]
struct UserBody {
    id: String,
    username: String,
}

pub(crate) fn exchange_identity<P: XProvider + ?Sized>(
    provider: &mut P,
    request: TokenExchangeRequest,
) -> Result<(String, String), ProviderError> {
    let bytes = provider.exchange_code(&request)?.body()?;
    let token: TokenBody =
        serde_json::from_slice(&bytes).map_err(|_| ProviderError::InvalidResponse)?;
    drop(bytes);
    if !token.token_type.eq_ignore_ascii_case("bearer")
        || token.access_token.is_empty()
        || token.access_token.len() > 4096
        || !token.access_token.bytes().all(|b| (33..=126).contains(&b))
        || !token.scope.is_ascii()
        || token.scope.len() > 128
    {
        return Err(ProviderError::InvalidResponse);
    }
    let scopes: Vec<_> = token.scope.split_ascii_whitespace().collect();
    if !scopes.contains(&"tweet.read") || !scopes.contains(&"users.read") {
        return Err(ProviderError::MissingScope);
    }
    if scopes.len() != 2 {
        return Err(ProviderError::UnexpectedScope);
    }
    let me_request = MeRequest {
        token: Secret::new(token.access_token),
    };
    let bytes = provider.get_me(&me_request)?.body()?;
    let me: MeBody = serde_json::from_slice(&bytes).map_err(|_| ProviderError::InvalidResponse)?;
    if me.data.id.is_empty()
        || me.data.id.len() > 20
        || me.data.id.starts_with('0')
        || !me.data.id.bytes().all(|b| b.is_ascii_digit())
        || me.data.id.parse::<u64>().is_err()
        || me.data.username.is_empty()
        || me.data.username.len() > 15
        || !me
            .data
            .username
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(ProviderError::InvalidResponse);
    }
    Ok((me.data.id, me.data.username))
}
