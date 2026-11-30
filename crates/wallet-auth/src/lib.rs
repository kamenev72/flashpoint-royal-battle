//! Pure wallet-auth values and rules; no service authorization.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

mod challenge;
mod session;

pub use challenge::{make_challenge, parse_challenge, verify_signed_message, Challenge};
pub use session::{next_session_version, session_expires_at, validate_session, SessionClaims};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resource {
    Profile,
    Privacy,
    X,
}

const RESOURCES: [Resource; 3] = [Resource::Profile, Resource::Privacy, Resource::X];
const AUDIENCE: &str = "flashpoint-local-wallet-auth-v1";
pub const PUBLIC_WALLET_AUTH_AUDIENCE: &str = "flashpoint-public-wallet-auth-v1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyMode {
    LocalOnly,
    PublicBehindEdge,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Policy {
    mode: PolicyMode,
    origin: String,
    domain: String,
    genesis: [u8; 32],
    program: [u8; 32],
}

impl Policy {
    pub fn new(origin: &str, genesis: [u8; 32], program: [u8; 32]) -> Result<Self, AuthRuleError> {
        let domain = origin
            .strip_prefix("http://")
            .ok_or(AuthRuleError::InvalidOrigin)?;
        let address: SocketAddr = domain.parse().map_err(|_| AuthRuleError::InvalidOrigin)?;
        // The existing LocalApi origin owner admits these two exact literals.
        if !matches!(
            address.ip(),
            IpAddr::V4(Ipv4Addr::LOCALHOST) | IpAddr::V6(Ipv6Addr::LOCALHOST)
        ) || address.port() == 0
            || origin != format!("http://{address}")
        {
            return Err(AuthRuleError::InvalidOrigin);
        }
        Ok(Self {
            mode: PolicyMode::LocalOnly,
            origin: origin.to_owned(),
            domain: domain.to_owned(),
            genesis,
            program,
        })
    }

    /// Admit a public profile from explicit deployment configuration only.
    /// Request Host/Forwarded headers must never select this policy.
    pub fn public_behind_edge(
        origin: &str,
        domain: &str,
        audience: &str,
        genesis: [u8; 32],
        program: [u8; 32],
    ) -> Result<Self, AuthRuleError> {
        let authority = origin
            .strip_prefix("https://")
            .ok_or(AuthRuleError::InvalidOrigin)?;
        let host = if let Some((host, port)) = authority.rsplit_once(':') {
            let number = port
                .parse::<u16>()
                .map_err(|_| AuthRuleError::InvalidOrigin)?;
            if number == 0 || number == 443 || port != number.to_string() {
                return Err(AuthRuleError::InvalidOrigin);
            }
            host
        } else {
            authority
        };
        if !canonical_public_host(host) {
            return Err(AuthRuleError::InvalidOrigin);
        }
        if domain != authority || audience != PUBLIC_WALLET_AUTH_AUDIENCE {
            return Err(AuthRuleError::WrongPolicy);
        }
        Ok(Self {
            mode: PolicyMode::PublicBehindEdge,
            origin: origin.to_owned(),
            domain: domain.to_owned(),
            genesis,
            program,
        })
    }

    pub fn mode(&self) -> PolicyMode {
        self.mode
    }
    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub fn domain(&self) -> &str {
        &self.domain
    }
    pub fn audience(&self) -> &str {
        match self.mode {
            PolicyMode::LocalOnly => AUDIENCE,
            PolicyMode::PublicBehindEdge => PUBLIC_WALLET_AUTH_AUDIENCE,
        }
    }
    pub fn genesis(&self) -> [u8; 32] {
        self.genesis
    }
    pub fn program(&self) -> [u8; 32] {
        self.program
    }
    pub fn resources(&self) -> &'static [Resource] {
        &RESOURCES
    }
}

fn canonical_public_host(host: &str) -> bool {
    if host.len() > 253
        || !host.contains('.')
        || host.ends_with(".localhost")
        || !host
            .rsplit('.')
            .next()
            .and_then(|label| label.as_bytes().first())
            .is_some_and(u8::is_ascii_lowercase)
    {
        return false;
    }
    host.split('.').all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthRuleError {
    InvalidOrigin,
    InvalidMessage,
    WrongPolicy,
    InvalidTime,
    InvalidAccount,
    InvalidSignatureType,
    InvalidSignature,
    InvalidSession,
    InvalidResources,
    InvalidVersion,
    Overflow,
}
