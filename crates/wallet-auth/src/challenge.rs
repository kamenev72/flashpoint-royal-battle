use crate::{AuthRuleError, Policy, PolicyMode, Resource};
use ed25519_dalek::{Signature, VerifyingKey};

const TITLE: &str = "Flashpoint local wallet authentication v1";
const STATEMENT: &str =
    "This signature authorizes local profile access, not spending or withdrawal.";
const PUBLIC_TITLE: &str = "Flashpoint public wallet authentication v1";
const PUBLIC_STATEMENT: &str =
    "This signature authorizes profile access, not spending, withdrawal or lifecycle operations.";
const MAX_MESSAGE_BYTES: usize = 4096;
const CHALLENGE_TTL: u64 = 300;
const FUTURE_SKEW: u64 = 30;

#[derive(Clone, PartialEq, Eq)]
pub struct Challenge {
    policy: Policy,
    wallet: [u8; 32],
    nonce: [u8; 32],
    issued_at: u64,
    expires_at: u64,
    message: String,
}

impl Challenge {
    pub fn as_bytes(&self) -> &[u8] {
        self.message.as_bytes()
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn origin(&self) -> &str {
        self.policy.origin()
    }
    pub fn domain(&self) -> &str {
        self.policy.domain()
    }
    pub fn audience(&self) -> &str {
        self.policy.audience()
    }
    pub fn genesis(&self) -> [u8; 32] {
        self.policy.genesis()
    }
    pub fn program(&self) -> [u8; 32] {
        self.policy.program()
    }
    pub fn resources(&self) -> &'static [Resource] {
        self.policy.resources()
    }
    pub fn wallet(&self) -> [u8; 32] {
        self.wallet
    }
    pub fn nonce(&self) -> [u8; 32] {
        self.nonce
    }
    pub fn issued_at(&self) -> u64 {
        self.issued_at
    }
    pub fn expires_at(&self) -> u64 {
        self.expires_at
    }
}

pub fn make_challenge(
    policy: &Policy,
    wallet: [u8; 32],
    nonce: [u8; 32],
    issued_at: u64,
) -> Result<Challenge, AuthRuleError> {
    let expires_at = issued_at
        .checked_add(CHALLENGE_TTL)
        .ok_or(AuthRuleError::Overflow)?;
    let nonce_hex: String = nonce.iter().map(|byte| format!("{byte:02x}")).collect();
    let (title, statement) = framing(policy);
    let message = format!(
        "{title}\nDomain: {}\nAudience: {}\nOrigin: {}\nGenesis: {}\nProgram: {}\nWallet: {}\nNonce: {nonce_hex}\nIssued-At: {issued_at}\nExpires-At: {expires_at}\nResources: profile privacy x\n{statement}\n",
        policy.domain(), policy.audience(), policy.origin(),
        bs58::encode(policy.genesis()).into_string(), bs58::encode(policy.program()).into_string(), bs58::encode(wallet).into_string(),
    );
    if message.len() > MAX_MESSAGE_BYTES {
        return Err(AuthRuleError::InvalidMessage);
    }
    Ok(Challenge {
        policy: policy.clone(),
        wallet,
        nonce,
        issued_at,
        expires_at,
        message,
    })
}

/// Parses only the exact signed representation. Never trims or normalizes it.
pub fn parse_challenge(
    message: &[u8],
    policy: &Policy,
    now: u64,
) -> Result<Challenge, AuthRuleError> {
    if message.len() > MAX_MESSAGE_BYTES || !message.is_ascii() {
        return Err(AuthRuleError::InvalidMessage);
    }
    let message_text = std::str::from_utf8(message).map_err(|_| AuthRuleError::InvalidMessage)?;
    let lines: Vec<_> = message_text.split('\n').collect();
    let (title, statement) = framing(policy);
    if lines.len() != 13
        || lines[0] != title
        || lines[12] != ""
        || lines[10] != "Resources: profile privacy x"
        || lines[11] != statement
    {
        return Err(AuthRuleError::InvalidMessage);
    }
    if field(lines[1], "Domain: ")? != policy.domain()
        || field(lines[2], "Audience: ")? != policy.audience()
        || field(lines[3], "Origin: ")? != policy.origin()
        || identity(field(lines[4], "Genesis: ")?)? != policy.genesis()
        || identity(field(lines[5], "Program: ")?)? != policy.program()
    {
        return Err(AuthRuleError::WrongPolicy);
    }
    let wallet = identity(field(lines[6], "Wallet: ")?)?;
    let nonce = nonce(field(lines[7], "Nonce: ")?)?;
    let issued_at = decimal(field(lines[8], "Issued-At: ")?)?;
    let expires_at = decimal(field(lines[9], "Expires-At: ")?)?;
    let challenge = make_challenge(policy, wallet, nonce, issued_at)?;
    if expires_at != challenge.expires_at || message != challenge.as_bytes() {
        return Err(AuthRuleError::InvalidMessage);
    }
    validate_time(&challenge, now)?;
    Ok(challenge)
}

fn framing(policy: &Policy) -> (&'static str, &'static str) {
    match policy.mode() {
        PolicyMode::LocalOnly => (TITLE, STATEMENT),
        PolicyMode::PublicBehindEdge => (PUBLIC_TITLE, PUBLIC_STATEMENT),
    }
}

/// Verifies the wallet's actual returned bytes against a saved immutable challenge.
/// Success checks a signature only; keeper owns nonce consumption and principal creation.
pub fn verify_signed_message(
    policy: &Policy,
    challenge: &Challenge,
    account: [u8; 32],
    signed_message: &[u8],
    signature: &[u8; 64],
    signature_type: &str,
    now: u64,
) -> Result<(), AuthRuleError> {
    if signature_type != "ed25519" {
        return Err(AuthRuleError::InvalidSignatureType);
    }
    if &challenge.policy != policy {
        return Err(AuthRuleError::WrongPolicy);
    }
    if account != challenge.wallet {
        return Err(AuthRuleError::InvalidAccount);
    }
    if signed_message != challenge.as_bytes() {
        return Err(AuthRuleError::InvalidMessage);
    }
    validate_time(challenge, now)?;
    VerifyingKey::from_bytes(&account)
        .map_err(|_| AuthRuleError::InvalidSignature)?
        .verify_strict(signed_message, &Signature::from_bytes(signature))
        .map_err(|_| AuthRuleError::InvalidSignature)
}

fn validate_time(challenge: &Challenge, now: u64) -> Result<(), AuthRuleError> {
    if now >= challenge.expires_at
        || (challenge.issued_at > now
            && challenge
                .issued_at
                .checked_sub(now)
                .ok_or(AuthRuleError::Overflow)?
                > FUTURE_SKEW)
    {
        return Err(AuthRuleError::InvalidTime);
    }
    Ok(())
}

fn field<'a>(line: &'a str, prefix: &str) -> Result<&'a str, AuthRuleError> {
    line.strip_prefix(prefix)
        .ok_or(AuthRuleError::InvalidMessage)
}

fn identity(value: &str) -> Result<[u8; 32], AuthRuleError> {
    if value.len() > 44 {
        return Err(AuthRuleError::InvalidMessage);
    }
    let mut bytes = [0; 32];
    if bs58::decode(value)
        .onto(&mut bytes)
        .map_err(|_| AuthRuleError::InvalidMessage)?
        != bytes.len()
        || bs58::encode(bytes).into_string() != value
    {
        return Err(AuthRuleError::InvalidMessage);
    }
    Ok(bytes)
}

fn nonce(value: &str) -> Result<[u8; 32], AuthRuleError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(AuthRuleError::InvalidMessage);
    }
    let mut nonce = [0; 32];
    for (index, byte) in nonce.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16)
            .map_err(|_| AuthRuleError::InvalidMessage)?;
    }
    Ok(nonce)
}

fn decimal(value: &str) -> Result<u64, AuthRuleError> {
    if value.is_empty()
        || value.len() > 20
        || !value.bytes().all(|b| b.is_ascii_digit())
        || (value.len() > 1 && value.starts_with('0'))
    {
        return Err(AuthRuleError::InvalidMessage);
    }
    value.parse().map_err(|_| AuthRuleError::InvalidMessage)
}
