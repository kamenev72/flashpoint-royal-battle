use crate::{AuthRuleError, Policy, Resource, RESOURCES};

/// Plain noncredential values from keeper's current session record, never a principal.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionClaims {
    pub origin: String,
    pub wallet: [u8; 32],
    pub genesis: [u8; 32],
    pub program: [u8; 32],
    pub session_binding: [u8; 32],
    pub session_version: u64,
    pub expires_at: u64,
    pub revoked: bool,
    pub resources: Vec<Resource>,
}

pub fn session_expires_at(verified_at: u64) -> Result<u64, AuthRuleError> {
    verified_at.checked_add(3600).ok_or(AuthRuleError::Overflow)
}

pub fn next_session_version(current: u64) -> Result<u64, AuthRuleError> {
    if current == 0 {
        return Err(AuthRuleError::InvalidVersion);
    }
    current.checked_add(1).ok_or(AuthRuleError::Overflow)
}

/// Checks value rules only. The caller must obtain and bind the latest durable
/// record and fence its wallet/binding/version immediately before a service commit.
pub fn validate_session(
    policy: &Policy,
    claims: &SessionClaims,
    required: Resource,
    now: u64,
) -> Result<(), AuthRuleError> {
    if claims.origin != policy.origin()
        || claims.genesis != policy.genesis()
        || claims.program != policy.program()
    {
        return Err(AuthRuleError::WrongPolicy);
    }
    if claims.session_version == 0 {
        return Err(AuthRuleError::InvalidVersion);
    }
    if claims.revoked || now >= claims.expires_at {
        return Err(AuthRuleError::InvalidSession);
    }
    if claims.resources != RESOURCES || !claims.resources.contains(&required) {
        return Err(AuthRuleError::InvalidResources);
    }
    Ok(())
}
