use anchor_lang::solana_program::pubkey::Pubkey;
use market_client::templates::{FullTermsV1, OpenedTerms, QuestionSpecV1, TemplateError};
use market_client::ID;

// Independent fixed-width Borsh vectors from Python stdlib struct.pack and
// hashlib, supplied before this encoder exists. All identifiers are synthetic.
const EQUALIZER_HEX: &str = "01000100010007080706050403020101000100010002010000020001ff88776655443322110000000000000000000000000000000000000000000000002c01000000000000a0bb0d000000000088776655443322110100000000000000";
const NEXT_GOAL_HEX: &str = "01000100010007080706050403020102000100010000020100030001021122334455667788000000000000000000000000000000000000000000000000f40100000000000080ee36000000000011223344556677880100000001000000";

fn bytes(hex: &str) -> Vec<u8> {
    assert_eq!(hex.len() % 2, 0);
    (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

fn digest(hex: &str) -> [u8; 32] {
    bytes(hex).try_into().unwrap()
}

fn equalizer() -> FullTermsV1 {
    FullTermsV1::new(
        7,
        0x0102_0304_0506_0708,
        QuestionSpecV1::equalizer(2, 1).unwrap(),
        0x1122_3344_5566_7788,
        300,
        900_000,
        [1, 0],
    )
    .unwrap()
}

fn next_goal() -> FullTermsV1 {
    FullTermsV1::new(
        7,
        0x0102_0304_0506_0708,
        QuestionSpecV1::next_goal(2).unwrap(),
        0x8877_6655_4433_2211,
        500,
        3_600_000,
        [1, 1],
    )
    .unwrap()
}

#[test]
fn canonical_template_vectors() {
    for (terms, question_hex, full_hex, qkey, thash, market) in [
        (
            equalizer(),
            "010002010000",
            EQUALIZER_HEX,
            "90057f6e80a77bc49d84958440bbf40825507e6ea3811936bdfa3568945a9498",
            "ff56789ebde0af42544de51984c0c612711aa58c88c6043004639b478b1fb168",
            "04aeaba4bc9faa2d21b6ad8c657f14f010d467d3b1df19658b82c5e176c6fc0a",
        ),
        (
            next_goal(),
            "010000020100",
            NEXT_GOAL_HEX,
            "8345b86559aedea7eedadc9a19d9d00a22afe899f8e4fb5d93516bca5a6f3dc5",
            "1b8ca4f141170bc8fa7db7d4ba5da0dd5df81ae6c2b8e50d5bc9e4f1cfcb8338",
            "078e854605d16a4c49860a7bd6cdbfbb03dfcb54c720d9fc1de9560e54c9dd19",
        ),
    ] {
        assert_eq!(
            terms.question.canonical_bytes().unwrap().as_slice(),
            bytes(question_hex)
        );
        assert_eq!(terms.canonical_bytes().unwrap().as_slice(), bytes(full_hex));
        assert_eq!(terms.question_key().unwrap(), digest(qkey));
        assert_eq!(terms.terms_hash().unwrap(), digest(thash));
        assert_eq!(terms.market_id().unwrap(), digest(market));
        assert_eq!(
            QuestionSpecV1::decode(&bytes(question_hex)).unwrap(),
            terms.question
        );
        assert_eq!(FullTermsV1::decode(&bytes(full_hex)).unwrap(), terms);
    }
}

#[test]
fn invalid_question_and_outcome_tags_are_rejected() {
    let valid = equalizer().question;
    for question in [
        QuestionSpecV1 { side: 0, ..valid },
        QuestionSpecV1 { side: 3, ..valid },
        QuestionSpecV1 { period: 0, ..valid },
        QuestionSpecV1 { period: 3, ..valid },
        QuestionSpecV1 {
            predicate: 1,
            ..valid
        },
        QuestionSpecV1 {
            predicate: 2,
            ..valid
        },
        QuestionSpecV1 { cutoff: 1, ..valid },
    ] {
        assert_eq!(question.validate(), Err(TemplateError::InvalidQuestion));
        assert!(question.canonical_bytes().is_err());
    }
    for side in [1, 2, 255] {
        let mut question = next_goal().question;
        question.side = side;
        assert!(question.validate().is_err());
    }
    for (k, outcome_order) in [(3, [0, 1, 255]), (2, [1, 0, 255]), (2, [0, 1, 2])] {
        let mut terms = equalizer();
        terms.k = k;
        terms.outcome_order = outcome_order;
        assert_eq!(terms.validate(), Err(TemplateError::InvalidOutcomes));
        assert!(terms.terms_hash().is_err());
    }
    let mut terms = next_goal();
    terms.outcome_order = [0, 2, 1];
    assert_eq!(terms.validate(), Err(TemplateError::InvalidOutcomes));
    for template_id in [0, 2, 3] {
        let mut terms = equalizer();
        terms.template_id = template_id;
        assert_eq!(terms.validate(), Err(TemplateError::InvalidTemplate));
    }
}

#[test]
fn unsupported_versions_are_not_silently_decoded() {
    for version in [0, 2, u16::MAX] {
        let mut question = equalizer().question;
        question.version = version;
        assert_eq!(question.validate(), Err(TemplateError::UnsupportedVersion));
        let mut question_bytes = bytes("010002010000");
        question_bytes[..2].copy_from_slice(&version.to_le_bytes());
        assert_eq!(
            QuestionSpecV1::decode(&question_bytes),
            Err(TemplateError::UnsupportedVersion)
        );
        for offset in [0, 2, 4, 17, 19] {
            let mut full = bytes(EQUALIZER_HEX);
            full[offset..offset + 2].copy_from_slice(&version.to_le_bytes());
            assert_eq!(
                FullTermsV1::decode(&full),
                Err(TemplateError::UnsupportedVersion)
            );
        }
    }
}

#[test]
fn birth_reference_is_the_numeric_action_id_and_zero_padding() {
    let mut terms = equalizer();
    assert_eq!(
        &terms.birth_ref[..8],
        &[0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11]
    );
    assert_eq!(&terms.birth_ref[8..], &[0; 24]);
    terms.birth_ref[31] = 1;
    assert_eq!(terms.validate(), Err(TemplateError::InvalidBirthRef));
    terms = equalizer();
    terms.original_action_id += 1;
    assert_eq!(terms.validate(), Err(TemplateError::InvalidBirthRef));
}

#[test]
fn decoders_reject_missing_and_trailing_bytes() {
    let question = bytes("010002010000");
    let terms = bytes(EQUALIZER_HEX);
    for length in 0..question.len() {
        assert_eq!(
            QuestionSpecV1::decode(&question[..length]),
            Err(TemplateError::InvalidEncoding)
        );
    }
    for length in 0..terms.len() {
        assert_eq!(
            FullTermsV1::decode(&terms[..length]),
            Err(TemplateError::InvalidEncoding)
        );
    }
    let mut trailing_question = question;
    trailing_question.push(0);
    assert_eq!(
        QuestionSpecV1::decode(&trailing_question),
        Err(TemplateError::InvalidEncoding)
    );
    let mut trailing_terms = terms;
    trailing_terms.push(0);
    assert_eq!(
        FullTermsV1::decode(&trailing_terms),
        Err(TemplateError::InvalidEncoding)
    );
}

#[test]
fn changed_deficit_preserves_question_key_and_changes_full_terms() {
    let original = equalizer();
    let mut changed = original.clone();
    changed.observed_birth_score = [2, 0];
    assert_eq!(
        original.question_key().unwrap(),
        changed.question_key().unwrap()
    );
    assert_eq!(original.market_id().unwrap(), changed.market_id().unwrap());
    assert_ne!(
        original.terms_hash().unwrap(),
        changed.terms_hash().unwrap()
    );
    assert_eq!(
        changed.terms_hash().unwrap(),
        digest("b1dbcf01fe944ec255230d81064ab264d4cb30942f15f0a8980ef04fb470bc97")
    );
}

#[test]
fn duplicate_candidate_keeps_original_terms() {
    let original = equalizer();
    let opened = OpenedTerms::new(original.clone()).unwrap();
    let mut candidate = original.clone();
    candidate.observed_birth_score = [2, 0];
    candidate.opening_seq += 20;
    candidate.opening_clock += 90_000;
    candidate.original_action_id += 1;
    candidate.birth_ref[..8].copy_from_slice(&candidate.original_action_id.to_le_bytes());
    assert_ne!(
        candidate.market_id().unwrap(),
        original.market_id().unwrap()
    );
    let selected = opened.terms_for_candidate(&candidate).unwrap();
    assert_eq!(selected, &original);
    assert_eq!(
        selected.terms_hash().unwrap(),
        digest("ff56789ebde0af42544de51984c0c612711aa58c88c6043004639b478b1fb168")
    );
    assert_eq!(opened.original(), &original);
    for changed in [
        FullTermsV1 {
            source_id: 8,
            ..candidate.clone()
        },
        FullTermsV1 {
            fixture_id: candidate.fixture_id + 1,
            ..candidate.clone()
        },
        FullTermsV1 {
            question: QuestionSpecV1::equalizer(1, 1).unwrap(),
            ..candidate.clone()
        },
        FullTermsV1 {
            question: QuestionSpecV1::equalizer(2, 2).unwrap(),
            ..candidate.clone()
        },
        next_goal(),
    ] {
        assert_eq!(
            opened.terms_for_candidate(&changed),
            Err(TemplateError::IdentityMismatch)
        );
    }
}

#[test]
fn active_slot_uses_semantic_question_not_birth_or_observed_score() {
    let original = equalizer();
    let mut candidate = original.clone();
    candidate.observed_birth_score = [2, 0];
    candidate.original_action_id += 1;
    candidate.birth_ref[..8].copy_from_slice(&candidate.original_action_id.to_le_bytes());
    let question = digest("90057f6e80a77bc49d84958440bbf40825507e6ea3811936bdfa3568945a9498");
    let expected = Pubkey::find_program_address(
        &[b"slot", &[7], &[8, 7, 6, 5, 4, 3, 2, 1], &[1, 0], &question],
        &ID,
    );
    assert_eq!(original.active_slot_pda().unwrap(), expected);
    assert_eq!(candidate.active_slot_pda().unwrap(), expected);
    for changed in [
        FullTermsV1 {
            source_id: 8,
            ..candidate.clone()
        },
        FullTermsV1 {
            fixture_id: candidate.fixture_id + 1,
            ..candidate.clone()
        },
        FullTermsV1 {
            question: QuestionSpecV1::equalizer(1, 1).unwrap(),
            ..candidate.clone()
        },
        FullTermsV1 {
            question: QuestionSpecV1::equalizer(2, 2).unwrap(),
            ..candidate.clone()
        },
    ] {
        assert_ne!(changed.active_slot_pda().unwrap(), expected);
    }
}
