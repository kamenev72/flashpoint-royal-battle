use sha2::{Digest, Sha256};

const QUESTION_KEY_DOMAIN: &[u8] = b"flashpoint:qkey:v1";
const TERMS_HASH_DOMAIN: &[u8] = b"flashpoint:terms:v1";
const MARKET_ID_DOMAIN: &[u8] = b"flashpoint:market:v1";

fn sha256_parts(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

/// SHA-256 of AC-3's question-key domain and canonical Borsh condition bytes.
///
/// The caller must supply the fixed Borsh schema for its question template.
/// The template ID is part of the uniqueness key, not this digest's preimage.
pub fn question_key(canonical_conditions_borsh: &[u8]) -> [u8; 32] {
    sha256_parts(&[QUESTION_KEY_DOMAIN, canonical_conditions_borsh])
}

/// SHA-256 of AC-3's terms domain and canonical Borsh condition bytes.
pub fn terms_hash(canonical_conditions_borsh: &[u8]) -> [u8; 32] {
    sha256_parts(&[TERMS_HASH_DOMAIN, canonical_conditions_borsh])
}

/// SHA-256 of AC-3's market domain and identity fields in their wire order.
pub fn market_id(
    source_id: u8,
    fixture_id: u64,
    template_id: u16,
    template_version: u16,
    question_key: &[u8; 32],
    birth_ref: &[u8; 32],
) -> [u8; 32] {
    sha256_parts(&[
        MARKET_ID_DOMAIN,
        &[source_id],
        &fixture_id.to_le_bytes(),
        &template_id.to_le_bytes(),
        &template_version.to_le_bytes(),
        question_key,
        birth_ref,
    ])
}
