//! Decode the program's generated Anchor event-CPI ABI, including the rule-1
//! late-bonus events of ACCOUNT_CONTRACT v2.2 (all carry a market envelope).
use anchor_lang::{AnchorDeserialize, Discriminator};
use market_client::events::*;
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    InvalidPrefix,
    UnknownDiscriminator,
    MalformedPayload,
    TrailingBytes,
    UnsupportedSchema(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    ConfigChanged,
    MarketCreated,
    Paused,
    Resumed,
    AdmissionExtended,
    Bought,
    Voided,
    Resolved,
    TreasuryWithdrawn,
    ReferralSwept,
    ReferralClaimed,
    Settled,
    LateBonusEnabled,
    BonusBatchApplied,
    BonusPassClosed,
    BonusFallback,
    ClaimCursorFed,
    ClaimCursorClosed,
}

/// Payloads remain the program-generated types, including exact monetary integers.
pub enum ProgramEvent {
    ConfigChanged(ConfigChanged),
    MarketCreated(MarketCreated),
    Paused(Paused),
    Resumed(Resumed),
    AdmissionExtended(AdmissionExtended),
    Bought(Bought),
    Voided(Voided),
    Resolved(Resolved),
    TreasuryWithdrawn(TreasuryWithdrawn),
    ReferralSwept(ReferralSwept),
    ReferralClaimed(ReferralClaimed),
    Settled(Settled),
    LateBonusEnabled(LateBonusEnabled),
    BonusBatchApplied(BonusBatchApplied),
    BonusPassClosed(BonusPassClosed),
    BonusFallback(BonusFallback),
    ClaimCursorFed(ClaimCursorFed),
    ClaimCursorClosed(ClaimCursorClosed),
}

impl core::fmt::Debug for ProgramEvent {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The generated payload types do not implement Debug.
        match self {
            Self::ConfigChanged(_) => f.write_str("ConfigChanged"),
            Self::MarketCreated(_) => f.write_str("MarketCreated"),
            Self::Paused(_) => f.write_str("Paused"),
            Self::Resumed(_) => f.write_str("Resumed"),
            Self::AdmissionExtended(_) => f.write_str("AdmissionExtended"),
            Self::Bought(_) => f.write_str("Bought"),
            Self::Voided(_) => f.write_str("Voided"),
            Self::Resolved(_) => f.write_str("Resolved"),
            Self::TreasuryWithdrawn(_) => f.write_str("TreasuryWithdrawn"),
            Self::ReferralSwept(_) => f.write_str("ReferralSwept"),
            Self::ReferralClaimed(_) => f.write_str("ReferralClaimed"),
            Self::Settled(_) => f.write_str("Settled"),
            Self::LateBonusEnabled(_) => f.write_str("LateBonusEnabled"),
            Self::BonusBatchApplied(_) => f.write_str("BonusBatchApplied"),
            Self::BonusPassClosed(_) => f.write_str("BonusPassClosed"),
            Self::BonusFallback(_) => f.write_str("BonusFallback"),
            Self::ClaimCursorFed(_) => f.write_str("ClaimCursorFed"),
            Self::ClaimCursorClosed(_) => f.write_str("ClaimCursorClosed"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventEnvelope {
    Market {
        market: [u8; 32],
        event_seq: u64,
        slot: u64,
        unix_ts: i64,
    },
    Subject {
        subject: [u8; 32],
        subject_seq: u64,
        slot: u64,
        unix_ts: i64,
    },
}

impl EventEnvelope {
    fn market(envelope: MarketEnvelope) -> Result<Self, DecodeError> {
        schema(envelope.schema_version)?;
        Ok(Self::Market {
            market: envelope.market.to_bytes(),
            event_seq: envelope.event_seq,
            slot: envelope.slot,
            unix_ts: envelope.unix_ts,
        })
    }
    fn subject(envelope: GlobalEnvelope) -> Result<Self, DecodeError> {
        schema(envelope.schema_version)?;
        Ok(Self::Subject {
            subject: envelope.subject.to_bytes(),
            subject_seq: envelope.subject_seq,
            slot: envelope.slot,
            unix_ts: envelope.unix_ts,
        })
    }
}
fn schema(version: u8) -> Result<(), DecodeError> {
    if version == SCHEMA_VERSION {
        Ok(())
    } else {
        Err(DecodeError::UnsupportedSchema(version))
    }
}

#[derive(Debug)]
pub struct DecodedEvent {
    pub event: ProgramEvent,
    pub envelope: EventEnvelope,
    pub payload_digest: [u8; 32],
    pub kind: EventKind,
}

/// Decode one complete CPI instruction frame. Invocation authority is checked by
/// the transaction decoder before this wire decoder's result becomes a receipt.
pub fn decode_event(data: &[u8]) -> Result<DecodedEvent, DecodeError> {
    let wire = data
        .strip_prefix(anchor_lang::event::EVENT_IX_TAG_LE)
        .ok_or(DecodeError::InvalidPrefix)?;
    let payload_digest = Sha256::digest(data).into();
    macro_rules! decode {
        ($ty:ident, $envelope:ident) => {
            if let Some(mut payload) = wire.strip_prefix($ty::DISCRIMINATOR) {
                let event =
                    $ty::deserialize(&mut payload).map_err(|_| DecodeError::MalformedPayload)?;
                if !payload.is_empty() {
                    return Err(DecodeError::TrailingBytes);
                }
                let envelope = EventEnvelope::$envelope(event.envelope)?;
                return Ok(DecodedEvent {
                    event: ProgramEvent::$ty(event),
                    envelope,
                    payload_digest,
                    kind: EventKind::$ty,
                });
            }
        };
    }
    decode!(ConfigChanged, subject);
    decode!(MarketCreated, market);
    decode!(Paused, market);
    decode!(Resumed, market);
    decode!(AdmissionExtended, market);
    decode!(Bought, market);
    decode!(Voided, market);
    decode!(Resolved, market);
    decode!(TreasuryWithdrawn, market);
    decode!(ReferralSwept, market);
    decode!(ReferralClaimed, subject);
    decode!(Settled, market);
    decode!(LateBonusEnabled, market);
    decode!(BonusBatchApplied, market);
    decode!(BonusPassClosed, market);
    decode!(BonusFallback, market);
    decode!(ClaimCursorFed, market);
    decode!(ClaimCursorClosed, market);
    Err(DecodeError::UnknownDiscriminator)
}
