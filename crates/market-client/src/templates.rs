//! Canonical local-demo template schemas. AC-3's generic hash owner remains
//! the program. Identity callers must use the validated canonical methods.

use anchor_lang::prelude::{AnchorDeserialize, AnchorSerialize, Pubkey};
use core::fmt;
use flashpoint_market::state::seeds;

pub const QUESTION_SPEC_V1_LEN: usize = 6;
pub const FULL_TERMS_V1_LEN: usize = 93;
pub const EQUALIZER_TEMPLATE_ID: u16 = 1;
pub const NEXT_GOAL_TEMPLATE_ID: u16 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TemplateError {
    UnsupportedVersion,
    InvalidQuestion,
    InvalidTemplate,
    InvalidOutcomes,
    InvalidBirthRef,
    InvalidEncoding,
    IdentityMismatch,
}

impl fmt::Display for TemplateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::UnsupportedVersion => "unsupported template schema or rule version",
            Self::InvalidQuestion => "invalid question tags",
            Self::InvalidTemplate => "template does not match question",
            Self::InvalidOutcomes => "invalid outcome count or ordering",
            Self::InvalidBirthRef => "birth reference does not match original action id",
            Self::InvalidEncoding => "invalid canonical Borsh encoding",
            Self::IdentityMismatch => "candidate belongs to a different active question",
        })
    }
}

impl core::error::Error for TemplateError {}

/// Six fixed Borsh bytes: u16LE version followed by four u8 tags.
///
/// side: 0 for next-goal, 1/2 for the equalizing participant. period: 1/2.
/// predicate: 0 for at least one valid tie, 1 for the next valid goal.
/// cutoff: 0 for the end of the current period.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Eq, PartialEq)]
pub struct QuestionSpecV1 {
    pub version: u16,
    pub side: u8,
    pub period: u8,
    pub predicate: u8,
    pub cutoff: u8,
}

impl QuestionSpecV1 {
    pub fn equalizer(side: u8, period: u8) -> Result<Self, TemplateError> {
        let question = Self {
            version: 1,
            side,
            period,
            predicate: 0,
            cutoff: 0,
        };
        question.validate()?;
        Ok(question)
    }

    pub fn next_goal(period: u8) -> Result<Self, TemplateError> {
        let question = Self {
            version: 1,
            side: 0,
            period,
            predicate: 1,
            cutoff: 0,
        };
        question.validate()?;
        Ok(question)
    }

    pub fn validate(&self) -> Result<(), TemplateError> {
        if self.version != 1 {
            return Err(TemplateError::UnsupportedVersion);
        }
        if !(1..=2).contains(&self.period)
            || self.cutoff != 0
            || !matches!((self.side, self.predicate), (1 | 2, 0) | (0, 1))
        {
            return Err(TemplateError::InvalidQuestion);
        }
        Ok(())
    }

    pub fn canonical_bytes(&self) -> Result<[u8; QUESTION_SPEC_V1_LEN], TemplateError> {
        self.validate()?;
        encode_fixed(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, TemplateError> {
        if bytes.len() != QUESTION_SPEC_V1_LEN {
            return Err(TemplateError::InvalidEncoding);
        }
        let question = Self::try_from_slice(bytes).map_err(|_| TemplateError::InvalidEncoding)?;
        question.validate()?;
        Ok(question)
    }

    fn template_and_outcomes(&self) -> (u16, u8, [u8; 3]) {
        if self.predicate == 0 {
            (EQUALIZER_TEMPLATE_ID, 2, [0, 1, 255])
        } else {
            (NEXT_GOAL_TEMPLATE_ID, 3, [0, 1, 2])
        }
    }
}

/// Immutable opening terms in their 93-byte fixed Borsh wire order.
///
/// Equalizer outcomes are YES=0/NO=1 with a 255 unused sentinel. Next-goal
/// outcomes are Participant1=0/Participant2=1/NONE=2. The observed score is
/// full-match; opening_clock is the observed match clock in milliseconds,
/// never a receive timestamp. Source adapters normalize their native clock units.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug, Eq, PartialEq)]
pub struct FullTermsV1 {
    pub schema_version: u16,
    pub rule_version: u16,
    pub local_finality_policy_version: u16,
    pub source_id: u8,
    pub fixture_id: u64,
    pub template_id: u16,
    pub template_version: u16,
    pub question: QuestionSpecV1,
    pub k: u8,
    pub outcome_order: [u8; 3],
    pub birth_ref: [u8; 32],
    pub opening_seq: u64,
    pub opening_clock: u64,
    pub original_action_id: u64,
    pub observed_birth_score: [u32; 2],
}

impl FullTermsV1 {
    pub fn new(
        source_id: u8,
        fixture_id: u64,
        question: QuestionSpecV1,
        original_action_id: u64,
        opening_seq: u64,
        opening_clock: u64,
        observed_birth_score: [u32; 2],
    ) -> Result<Self, TemplateError> {
        question.validate()?;
        let (template_id, k, outcome_order) = question.template_and_outcomes();
        let terms = Self {
            schema_version: 1,
            rule_version: 1,
            local_finality_policy_version: 1,
            source_id,
            fixture_id,
            template_id,
            template_version: 1,
            question,
            k,
            outcome_order,
            birth_ref: action_birth_ref(original_action_id),
            opening_seq,
            opening_clock,
            original_action_id,
            observed_birth_score,
        };
        terms.validate()?;
        Ok(terms)
    }

    pub fn validate(&self) -> Result<(), TemplateError> {
        if self.schema_version != 1
            || self.rule_version != 1
            || self.local_finality_policy_version != 1
            || self.template_version != 1
        {
            return Err(TemplateError::UnsupportedVersion);
        }
        self.question.validate()?;
        let (template_id, k, outcome_order) = self.question.template_and_outcomes();
        if self.template_id != template_id {
            return Err(TemplateError::InvalidTemplate);
        }
        if self.k != k || self.outcome_order != outcome_order {
            return Err(TemplateError::InvalidOutcomes);
        }
        if self.birth_ref != action_birth_ref(self.original_action_id) {
            return Err(TemplateError::InvalidBirthRef);
        }
        Ok(())
    }

    pub fn canonical_bytes(&self) -> Result<[u8; FULL_TERMS_V1_LEN], TemplateError> {
        self.validate()?;
        encode_fixed(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, TemplateError> {
        if bytes.len() != FULL_TERMS_V1_LEN {
            return Err(TemplateError::InvalidEncoding);
        }
        let terms = Self::try_from_slice(bytes).map_err(|_| TemplateError::InvalidEncoding)?;
        terms.validate()?;
        Ok(terms)
    }

    pub fn question_key(&self) -> Result<[u8; 32], TemplateError> {
        self.validate()?;
        Ok(crate::question_key(&self.question.canonical_bytes()?))
    }

    pub fn terms_hash(&self) -> Result<[u8; 32], TemplateError> {
        Ok(crate::terms_hash(&self.canonical_bytes()?))
    }

    pub fn market_id(&self) -> Result<[u8; 32], TemplateError> {
        Ok(crate::market_id(
            self.source_id,
            self.fixture_id,
            self.template_id,
            self.template_version,
            &self.question_key()?,
            &self.birth_ref,
        ))
    }

    /// The program's ActiveSlot namespace excludes the birth and terms hash.
    /// Template version is intentionally absent from the existing AC-3 seeds.
    pub fn active_slot_pda(&self) -> Result<(Pubkey, u8), TemplateError> {
        let question_key = self.question_key()?;
        Ok(Pubkey::find_program_address(
            &[
                seeds::ACTIVE_SLOT,
                &[self.source_id],
                &self.fixture_id.to_le_bytes(),
                &self.template_id.to_le_bytes(),
                &question_key,
            ],
            &crate::ID,
        ))
    }
}

/// Validated original terms with no mutation API. A repeat trigger is a lookup
/// of this snapshot, even if its candidate has a new score, clock or birth.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpenedTerms {
    original: FullTermsV1,
}

impl OpenedTerms {
    pub fn new(original: FullTermsV1) -> Result<Self, TemplateError> {
        original.validate()?;
        Ok(Self { original })
    }

    pub fn original(&self) -> &FullTermsV1 {
        &self.original
    }

    pub fn terms_for_candidate(
        &self,
        candidate: &FullTermsV1,
    ) -> Result<&FullTermsV1, TemplateError> {
        candidate.validate()?;
        if candidate.source_id != self.original.source_id
            || candidate.fixture_id != self.original.fixture_id
            || candidate.template_id != self.original.template_id
            || candidate.question != self.original.question
        {
            return Err(TemplateError::IdentityMismatch);
        }
        Ok(&self.original)
    }
}

fn action_birth_ref(action_id: u64) -> [u8; 32] {
    let mut birth_ref = [0; 32];
    birth_ref[..8].copy_from_slice(&action_id.to_le_bytes());
    birth_ref
}

fn encode_fixed<T: AnchorSerialize, const N: usize>(value: &T) -> Result<[u8; N], TemplateError> {
    let mut bytes = [0; N];
    value
        .serialize(&mut bytes.as_mut_slice())
        .map_err(|_| TemplateError::InvalidEncoding)?;
    Ok(bytes)
}
