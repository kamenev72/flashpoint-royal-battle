use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use wallet_auth::{
    make_challenge, next_session_version, parse_challenge, session_expires_at, validate_session,
    verify_signed_message, Policy, PolicyMode, Resource, SessionClaims,
    PUBLIC_WALLET_AUTH_AUDIENCE,
};

const ORIGIN: &str = "http://127.0.0.1:4173";
const GOLDEN: &str = concat!(
    "Flashpoint local wallet authentication v1\n",
    "Domain: 127.0.0.1:4173\n",
    "Audience: flashpoint-local-wallet-auth-v1\n",
    "Origin: http://127.0.0.1:4173\n",
    "Genesis: 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi\n",
    "Program: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR\n",
    "Wallet: FVen3X669xLzsi6N2V91DoiyzHzg1uAgqiT8jZ9nS96Z\n",
    "Nonce: 0303030303030303030303030303030303030303030303030303030303030303\n",
    "Issued-At: 1000\n",
    "Expires-At: 1300\n",
    "Resources: profile privacy x\n",
    "This signature authorizes local profile access, not spending or withdrawal.\n",
);
const PUBLIC_ORIGIN: &str = "https://demo.flashpoint.test";
const PUBLIC_GOLDEN: &str = concat!(
    "Flashpoint public wallet authentication v1\n",
    "Domain: demo.flashpoint.test\n",
    "Audience: flashpoint-public-wallet-auth-v1\n",
    "Origin: https://demo.flashpoint.test\n",
    "Genesis: 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi\n",
    "Program: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR\n",
    "Wallet: FVen3X669xLzsi6N2V91DoiyzHzg1uAgqiT8jZ9nS96Z\n",
    "Nonce: 0303030303030303030303030303030303030303030303030303030303030303\n",
    "Issued-At: 1000\n",
    "Expires-At: 1300\n",
    "Resources: profile privacy x\n",
    "This signature authorizes profile access, not spending, withdrawal or lifecycle operations.\n",
);

fn hex<const N: usize>(value: &str) -> [u8; N] {
    assert_eq!(value.len(), N * 2);
    let mut result = [0; N];
    for (i, byte) in result.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[i * 2..i * 2 + 2], 16).unwrap();
    }
    result
}

// Published RFC 8032 test 1: a fixed public test seed, never a user key.
fn signer() -> SigningKey {
    SigningKey::from_bytes(&hex(
        "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
    ))
}

fn wallet() -> [u8; 32] {
    hex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
}

fn policy() -> Policy {
    Policy::new(ORIGIN, [1; 32], [2; 32]).unwrap()
}

fn public_policy() -> Policy {
    Policy::public_behind_edge(
        PUBLIC_ORIGIN,
        "demo.flashpoint.test",
        PUBLIC_WALLET_AUTH_AUDIENCE,
        [1; 32],
        [2; 32],
    )
    .unwrap()
}

fn claims() -> SessionClaims {
    SessionClaims {
        origin: ORIGIN.to_owned(),
        wallet: wallet(),
        genesis: [1; 32],
        program: [2; 32],
        session_binding: [4; 32],
        session_version: 1,
        expires_at: 4600,
        revoked: false,
        resources: vec![Resource::Profile, Resource::Privacy, Resource::X],
    }
}

#[test]
fn canonical_golden_bytes_and_immutable_value_getters() {
    let policy = policy();
    let challenge = make_challenge(&policy, wallet(), [3; 32], 1000).unwrap();
    assert_eq!(challenge.as_bytes(), GOLDEN.as_bytes());
    assert_eq!(challenge.message(), GOLDEN);
    assert_eq!(challenge.domain(), "127.0.0.1:4173");
    assert_eq!(challenge.origin(), ORIGIN);
    assert_eq!(challenge.audience(), "flashpoint-local-wallet-auth-v1");
    assert_eq!(challenge.genesis(), [1; 32]);
    assert_eq!(challenge.program(), [2; 32]);
    assert_eq!(challenge.wallet(), wallet());
    assert_eq!(challenge.nonce(), [3; 32]);
    assert_eq!(challenge.issued_at(), 1000);
    assert_eq!(challenge.expires_at(), 1300);
    assert_eq!(challenge.resources(), policy.resources());
    assert_eq!(policy.mode(), PolicyMode::LocalOnly);
    let mut copied_wallet = challenge.wallet();
    copied_wallet[0] ^= 1;
    assert_ne!(copied_wallet, challenge.wallet());
    assert!(parse_challenge(GOLDEN.as_bytes(), &policy, 1000).unwrap() == challenge);
}

#[test]
fn public_policy_has_exact_canonical_golden_bytes_and_signature() {
    let policy = public_policy();
    let challenge = make_challenge(&policy, wallet(), [3; 32], 1000).unwrap();
    assert_eq!(policy.mode(), PolicyMode::PublicBehindEdge);
    assert_eq!(policy.origin(), PUBLIC_ORIGIN);
    assert_eq!(policy.domain(), "demo.flashpoint.test");
    assert_eq!(policy.audience(), PUBLIC_WALLET_AUTH_AUDIENCE);
    assert_eq!(challenge.as_bytes(), PUBLIC_GOLDEN.as_bytes());
    assert_eq!(
        challenge.resources(),
        &[Resource::Profile, Resource::Privacy, Resource::X]
    );
    assert!(parse_challenge(PUBLIC_GOLDEN.as_bytes(), &policy, 1000).unwrap() == challenge);
    let signature = signer().sign(PUBLIC_GOLDEN.as_bytes()).to_bytes();
    assert!(verify_signed_message(
        &policy,
        &challenge,
        wallet(),
        PUBLIC_GOLDEN.as_bytes(),
        &signature,
        "ed25519",
        1299
    )
    .is_ok());
}

#[test]
fn public_policy_requires_explicit_canonical_https_origin_domain_and_audience() {
    for (origin, domain) in [
        (PUBLIC_ORIGIN, "demo.flashpoint.test"),
        (
            "https://demo.flashpoint.test:8443",
            "demo.flashpoint.test:8443",
        ),
        (
            "https://a-b.flashpoint.test:65535",
            "a-b.flashpoint.test:65535",
        ),
    ] {
        let policy = Policy::public_behind_edge(
            origin,
            domain,
            PUBLIC_WALLET_AUTH_AUDIENCE,
            [1; 32],
            [2; 32],
        )
        .unwrap();
        assert_eq!(policy.origin(), origin);
        assert_eq!(policy.domain(), domain);
        assert!(Policy::new(origin, [1; 32], [2; 32]).is_err());
    }
    for origin in [
        ORIGIN,
        "http://demo.flashpoint.test",
        "HTTPS://demo.flashpoint.test",
        "https://Demo.flashpoint.test",
        "https://demo.flashpoint.test.",
        "https://demo..flashpoint.test",
        "https://-demo.flashpoint.test",
        "https://demo-.flashpoint.test",
        "https://demo_flashpoint.test",
        "https://localhost",
        "https://demo.localhost",
        "https://127.0.0.1",
        "https://127.0.0.1:8443",
        "https://[::1]:8443",
        "https://user@demo.flashpoint.test",
        "https://user:password@demo.flashpoint.test",
        "https://demo.flashpoint.test/",
        "https://demo.flashpoint.test/path",
        "https://demo.flashpoint.test?q=1",
        "https://demo.flashpoint.test#fragment",
        "https://demo.flashpoint.test:443",
        "https://demo.flashpoint.test:08443",
        "https://demo.flashpoint.test:+8443",
        "https://demo.flashpoint.test:0",
        "https://demo.flashpoint.test:65536",
        "https://demo.flashpoint.test:",
        " https://demo.flashpoint.test",
        "https://demo.flashpoint.test\n",
        "https://démо.flashpoint.test",
        "https://%64emo.flashpoint.test",
        "https://demo.flashpoint.test\\evil",
    ] {
        assert!(
            Policy::public_behind_edge(
                origin,
                origin.strip_prefix("https://").unwrap_or(origin),
                PUBLIC_WALLET_AUTH_AUDIENCE,
                [1; 32],
                [2; 32],
            )
            .is_err(),
            "{origin:?}"
        );
    }
    for domain in [
        "another.flashpoint.test",
        "Demo.flashpoint.test",
        "demo.flashpoint.test:443",
        "demo.flashpoint.test\n",
    ] {
        assert!(
            Policy::public_behind_edge(
                PUBLIC_ORIGIN,
                domain,
                PUBLIC_WALLET_AUTH_AUDIENCE,
                [1; 32],
                [2; 32],
            )
            .is_err(),
            "{domain:?}"
        );
    }
    for audience in [
        "",
        "flashpoint-local-wallet-auth-v1",
        "another-service",
        "flashpoint-public-wallet-auth-v1\n",
    ] {
        assert!(
            Policy::public_behind_edge(
                PUBLIC_ORIGIN,
                "demo.flashpoint.test",
                audience,
                [1; 32],
                [2; 32],
            )
            .is_err(),
            "{audience:?}"
        );
    }
    let oversized_label = format!("https://{}.flashpoint.test", "a".repeat(64));
    assert!(Policy::public_behind_edge(
        &oversized_label,
        &oversized_label[8..],
        PUBLIC_WALLET_AUTH_AUDIENCE,
        [1; 32],
        [2; 32],
    )
    .is_err());
}

#[test]
fn public_challenge_rejects_wrong_binding_and_mode_replay() {
    let local = policy();
    let public = public_policy();
    let challenge = make_challenge(&public, wallet(), [3; 32], 1000).unwrap();
    let signature = signer().sign(PUBLIC_GOLDEN.as_bytes()).to_bytes();
    assert!(parse_challenge(PUBLIC_GOLDEN.as_bytes(), &local, 1000).is_err());
    assert!(parse_challenge(GOLDEN.as_bytes(), &public, 1000).is_err());
    assert!(verify_signed_message(
        &local,
        &challenge,
        wallet(),
        PUBLIC_GOLDEN.as_bytes(),
        &signature,
        "ed25519",
        1000,
    )
    .is_err());
    for (before, after) in [
        ("public wallet", "local wallet"),
        (
            "Domain: demo.flashpoint.test",
            "Domain: another.flashpoint.test",
        ),
        (
            "Audience: flashpoint-public-wallet-auth-v1",
            "Audience: flashpoint-local-wallet-auth-v1",
        ),
        (
            "Origin: https://demo.flashpoint.test",
            "Origin: https://another.flashpoint.test",
        ),
        (
            "Genesis: 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi",
            "Genesis: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR",
        ),
        (
            "Program: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR",
            "Program: 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi",
        ),
        (
            "Resources: profile privacy x",
            "Resources: profile privacy x lifecycle",
        ),
    ] {
        let changed = PUBLIC_GOLDEN.replace(before, after);
        assert!(parse_challenge(changed.as_bytes(), &public, 1000).is_err());
        let changed_signature = signer().sign(changed.as_bytes()).to_bytes();
        assert!(verify_signed_message(
            &public,
            &challenge,
            wallet(),
            changed.as_bytes(),
            &changed_signature,
            "ed25519",
            1000,
        )
        .is_err());
    }
    for now in [969, 1300, u64::MAX] {
        assert!(parse_challenge(PUBLIC_GOLDEN.as_bytes(), &public, now).is_err());
    }
    assert!(
        parse_challenge(
            PUBLIC_GOLDEN.replace("Nonce: 03", "Nonce: 04").as_bytes(),
            &public,
            1000,
        )
        .unwrap()
        .nonce()
            != challenge.nonce()
    );
    assert!(parse_challenge(
        PUBLIC_GOLDEN.replace('\n', "\r\n").as_bytes(),
        &public,
        1000,
    )
    .is_err());
}

#[test]
fn public_session_preserves_exact_origin_genesis_resources_and_revocation() {
    let public = public_policy();
    let mut session = claims();
    session.origin = PUBLIC_ORIGIN.to_owned();
    assert!(validate_session(&public, &session, Resource::Profile, 1000).is_ok());
    assert!(validate_session(&policy(), &session, Resource::Profile, 1000).is_err());
    session.genesis = [9; 32];
    assert!(validate_session(&public, &session, Resource::Profile, 1000).is_err());
    session.genesis = public.genesis();
    session.resources.push(Resource::Profile);
    assert!(validate_session(&public, &session, Resource::Profile, 1000).is_err());
    session.resources = public.resources().to_vec();
    session.revoked = true;
    assert!(validate_session(&public, &session, Resource::Profile, 1000).is_err());
}

#[test]
fn policy_has_exact_existing_numeric_loopback_origin_admission() {
    for origin in [
        "http://127.0.0.1:1",
        "http://127.0.0.1:65535",
        "http://[::1]:4173",
    ] {
        let policy = Policy::new(origin, [1; 32], [2; 32]).unwrap();
        assert_eq!(policy.origin(), origin);
        assert_eq!(policy.domain(), &origin[7..]);
    }
    for origin in [
        "http://localhost:4173",
        "https://127.0.0.1:4173",
        "HTTP://127.0.0.1:4173",
        "http://127.0.0.2:4173",
        "http://0.0.0.0:4173",
        "http://[::ffff:127.0.0.1]:4173",
        "http://[0:0:0:0:0:0:0:1]:4173",
        "http://127.0.0.1:0",
        "http://127.0.0.1:65536",
        "http://127.0.0.1:04173",
        "http://127.0.0.1:+4173",
        "http://127.0.0.1:4173/",
        "http://user@127.0.0.1:4173",
        "http://127.0.0.1:4173?q=1",
        "http://127.0.0.1:4173#x",
        "http://127.0.0.1",
        " http://127.0.0.1:4173",
        "http://127.0.0.1:4173\n",
    ] {
        assert!(Policy::new(origin, [1; 32], [2; 32]).is_err(), "{origin:?}");
    }
}

#[test]
fn parser_refuses_wrong_policy_and_fixed_fields() {
    for (before, after) in [
        ("authentication v1", "authentication v2"),
        ("Domain: 127.0.0.1:4173", "Domain: localhost:4173"),
        (
            "Audience: flashpoint-local-wallet-auth-v1",
            "Audience: another-service",
        ),
        (
            "Origin: http://127.0.0.1:4173",
            "Origin: http://127.0.0.1:4174",
        ),
        (
            "Genesis: 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi",
            "Genesis: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR",
        ),
        (
            "Program: 8qbHbw2BbbTHBW1sbeqakYXVKRQM8Ne7pLK7m6CVfeR",
            "Program: 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi",
        ),
        (
            "Resources: profile privacy x",
            "Resources: profile privacy x spend",
        ),
        (
            "Resources: profile privacy x",
            "Resources: privacy profile x",
        ),
        ("Resources: profile privacy x", "Resources: profile privacy"),
        ("not spending or withdrawal.", "spending and withdrawal."),
    ] {
        assert!(
            parse_challenge(GOLDEN.replace(before, after).as_bytes(), &policy(), 1000).is_err(),
            "{after}"
        );
    }
    for wrong_policy in [
        Policy::new("http://127.0.0.1:4174", [1; 32], [2; 32]).unwrap(),
        Policy::new(ORIGIN, [9; 32], [2; 32]).unwrap(),
        Policy::new(ORIGIN, [1; 32], [9; 32]).unwrap(),
    ] {
        assert!(parse_challenge(GOLDEN.as_bytes(), &wrong_policy, 1000).is_err());
    }
}

#[test]
fn parser_never_normalizes_signed_bytes_or_accepts_extra_fields() {
    let mut reordered: Vec<_> = GOLDEN.lines().collect();
    reordered.swap(1, 2);
    let mutants = [
        GOLDEN.replace('\n', "\r\n"),
        format!("\u{feff}{GOLDEN}"),
        GOLDEN.trim_end().to_owned(),
        format!("{GOLDEN}\n"),
        format!("\n{GOLDEN}"),
        GOLDEN.replace("Domain:", "domain:"),
        GOLDEN.replace("Domain: ", "Domain:  "),
        GOLDEN.replace("Issued-At: 1000\n", "Issued-At: 1000 \n"),
        GOLDEN.replace(
            "Domain: 127.0.0.1:4173\n",
            "Domain: 127.0.0.1:4173\nDomain: 127.0.0.1:4173\n",
        ),
        format!("{}\n", reordered.join("\n")),
        format!("{GOLDEN}Extra: value\n"),
        GOLDEN.replace("Wallet:", "Address:"),
        GOLDEN.replace("authentication", "auth\0entication"),
        GOLDEN.replace("access", "accéss"),
        "A".repeat(4097),
    ];
    for message in mutants {
        assert!(parse_challenge(message.as_bytes(), &policy(), 1000).is_err());
    }
}

#[test]
fn canonical_identity_nonce_and_unsigned_decimal_encodings_are_closed() {
    for encoded in [
        "",
        "0",
        "O0Il",
        "1",
        "111111111111111111111111111111111",
        "11111111111111111111111111111111111",
        "FVen3X669xLzsi6N2V91DoiyzHzg1uAgqiT8jZ9nS96Z ",
    ] {
        assert!(parse_challenge(
            GOLDEN
                .replace("FVen3X669xLzsi6N2V91DoiyzHzg1uAgqiT8jZ9nS96Z", encoded)
                .as_bytes(),
            &policy(),
            1000
        )
        .is_err());
    }
    for encoded in [
        String::new(),
        "00".to_owned(),
        "0".repeat(63),
        "0".repeat(65),
        "A".repeat(64),
        "g".repeat(64),
    ] {
        assert!(parse_challenge(
            GOLDEN.replace(&"03".repeat(32), &encoded).as_bytes(),
            &policy(),
            1000
        )
        .is_err());
    }
    for encoded in [
        "01000",
        "+1000",
        "-1000",
        "1e3",
        "1000.0",
        " 1000",
        "18446744073709551616",
    ] {
        assert!(parse_challenge(
            GOLDEN
                .replace("Issued-At: 1000", &format!("Issued-At: {encoded}"))
                .as_bytes(),
            &policy(),
            1000
        )
        .is_err());
    }
    for encoded in ["01300", "+1300", "1299", "1301", "18446744073709551616"] {
        assert!(parse_challenge(
            GOLDEN
                .replace("Expires-At: 1300", &format!("Expires-At: {encoded}"))
                .as_bytes(),
            &policy(),
            1000
        )
        .is_err());
    }
}

#[test]
fn challenge_time_boundaries_are_exact_and_arithmetic_is_checked() {
    for now in [970, 1000, 1299] {
        assert!(parse_challenge(GOLDEN.as_bytes(), &policy(), now).is_ok());
    }
    for now in [969, 1300, 1301, u64::MAX] {
        assert!(parse_challenge(GOLDEN.as_bytes(), &policy(), now).is_err());
    }
    let last = make_challenge(&policy(), wallet(), [3; 32], u64::MAX - 300).unwrap();
    assert_eq!(last.expires_at(), u64::MAX);
    assert!(parse_challenge(last.as_bytes(), &policy(), u64::MAX - 1).is_ok());
    assert!(make_challenge(&policy(), wallet(), [3; 32], u64::MAX - 299).is_err());
    let zero = make_challenge(&policy(), wallet(), [0; 32], 0).unwrap();
    assert!(parse_challenge(zero.as_bytes(), &policy(), 0).is_ok());
}

#[test]
fn rfc8032_independent_known_vector_is_verified_without_rng() {
    let signature = Signature::from_bytes(&hex(
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
    ));
    assert!(VerifyingKey::from_bytes(&wallet())
        .unwrap()
        .verify_strict(b"", &signature)
        .is_ok());
    assert!(VerifyingKey::from_bytes(&wallet())
        .unwrap()
        .verify_strict(b"changed", &signature)
        .is_err());
}

#[test]
fn actual_signed_canonical_bytes_pass_physical_signature_verification() {
    let policy = policy();
    let challenge = make_challenge(&policy, wallet(), [3; 32], 1000).unwrap();
    // Independently calculated with stdlib SHA512/Edwards arithmetic, anchored
    // by the published RFC8032 vector above, rather than by the crate signer.
    let signature = hex("61ce5d77556d547d0942612ebefd2c56013ed6c39b450fae344d76ca8a7bc1c6b8490742690a65838c73f6668357216579be4a8818582da80624a657ec1e3301");
    assert_eq!(signer().sign(GOLDEN.as_bytes()).to_bytes(), signature);
    assert!(verify_signed_message(
        &policy,
        &challenge,
        wallet(),
        GOLDEN.as_bytes(),
        &signature,
        "ed25519",
        1299
    )
    .is_ok());
}

#[test]
fn signer_reflection_and_reconstruction_cannot_replace_actual_bytes() {
    let policy = policy();
    let challenge = make_challenge(&policy, wallet(), [3; 32], 1000).unwrap();
    let signature = signer().sign(GOLDEN.as_bytes()).to_bytes();
    for actual in [
        GOLDEN.replace("Nonce: 03", "Nonce: 04"),
        GOLDEN
            .replace("Issued-At: 1000", "Issued-At: 1001")
            .replace("Expires-At: 1300", "Expires-At: 1301"),
        GOLDEN.replace(
            "Wallet: FVen3X669xLzsi6N2V91DoiyzHzg1uAgqiT8jZ9nS96Z",
            "Wallet: 4vJ9JU1bJJE96FWSJKvHsmmFADCg4gpZQff4P3bkLKi",
        ),
        GOLDEN.replace('\n', "\r\n"),
        format!("{GOLDEN}\n"),
        String::new(),
    ] {
        assert!(verify_signed_message(
            &policy,
            &challenge,
            wallet(),
            actual.as_bytes(),
            &signature,
            "ed25519",
            1000
        )
        .is_err());
        let actual_signature = signer().sign(actual.as_bytes()).to_bytes();
        assert!(verify_signed_message(
            &policy,
            &challenge,
            wallet(),
            actual.as_bytes(),
            &actual_signature,
            "ed25519",
            1000
        )
        .is_err());
    }
}

#[test]
fn wrong_policy_account_type_expiry_and_signature_are_refused() {
    let policy = policy();
    let challenge = make_challenge(&policy, wallet(), [3; 32], 1000).unwrap();
    let signature = signer().sign(GOLDEN.as_bytes()).to_bytes();
    for signature_type in ["", "Ed25519", "ed25519 ", "secp256k1"] {
        assert!(verify_signed_message(
            &policy,
            &challenge,
            wallet(),
            GOLDEN.as_bytes(),
            &signature,
            signature_type,
            1000
        )
        .is_err());
    }
    for now in [969, 1300] {
        assert!(verify_signed_message(
            &policy,
            &challenge,
            wallet(),
            GOLDEN.as_bytes(),
            &signature,
            "ed25519",
            now
        )
        .is_err());
    }
    assert!(verify_signed_message(
        &policy,
        &challenge,
        [9; 32],
        GOLDEN.as_bytes(),
        &signature,
        "ed25519",
        1000
    )
    .is_err());
    for other in [
        Policy::new(ORIGIN, [9; 32], [2; 32]).unwrap(),
        Policy::new(ORIGIN, [1; 32], [9; 32]).unwrap(),
        Policy::new("http://127.0.0.1:4174", [1; 32], [2; 32]).unwrap(),
    ] {
        assert!(verify_signed_message(
            &other,
            &challenge,
            wallet(),
            GOLDEN.as_bytes(),
            &signature,
            "ed25519",
            1000
        )
        .is_err());
    }
    let mut corrupted = signature;
    corrupted[0] ^= 1;
    for invalid in [
        corrupted,
        [0; 64],
        SigningKey::from_bytes(&[7; 32])
            .sign(GOLDEN.as_bytes())
            .to_bytes(),
    ] {
        assert!(verify_signed_message(
            &policy,
            &challenge,
            wallet(),
            GOLDEN.as_bytes(),
            &invalid,
            "ed25519",
            1000
        )
        .is_err());
    }
}

#[test]
fn strict_ed25519_rejects_weak_keys_and_noncanonical_signature_scalars() {
    let policy = policy();
    let mut identity = [0; 32];
    identity[0] = 1;
    let challenge = make_challenge(&policy, identity, [3; 32], 1000).unwrap();
    let mut weak_signature = [0; 64];
    weak_signature[0] = 1;
    assert!(verify_signed_message(
        &policy,
        &challenge,
        identity,
        challenge.as_bytes(),
        &weak_signature,
        "ed25519",
        1000
    )
    .is_err());
    let challenge = make_challenge(&policy, wallet(), [3; 32], 1000).unwrap();
    let mut signature = signer().sign(GOLDEN.as_bytes()).to_bytes();
    signature[32..].copy_from_slice(&hex::<32>(
        "edd3f55c1a631258d69cf7a2def9de1400000000000000000000000000000010",
    ));
    assert!(verify_signed_message(
        &policy,
        &challenge,
        wallet(),
        GOLDEN.as_bytes(),
        &signature,
        "ed25519",
        1000
    )
    .is_err());
}

#[test]
fn session_expiry_and_version_use_checked_nonzero_arithmetic() {
    assert_eq!(session_expires_at(1000).unwrap(), 4600);
    assert_eq!(session_expires_at(u64::MAX - 3600).unwrap(), u64::MAX);
    assert!(session_expires_at(u64::MAX - 3599).is_err());
    assert_eq!(next_session_version(1).unwrap(), 2);
    assert_eq!(next_session_version(u64::MAX - 1).unwrap(), u64::MAX);
    assert!(next_session_version(0).is_err());
    assert!(next_session_version(u64::MAX).is_err());
}

#[test]
fn sessions_are_live_value_claims_for_three_profile_scopes_only() {
    let policy = policy();
    for required in [Resource::Profile, Resource::Privacy, Resource::X] {
        assert!(validate_session(&policy, &claims(), required, 4599).is_ok());
    }
    for now in [4600, 4601, u64::MAX] {
        assert!(validate_session(&policy, &claims(), Resource::Profile, now).is_err());
    }
    let mut mutated = claims();
    mutated.revoked = true;
    assert!(validate_session(&policy, &mutated, Resource::Profile, 1000).is_err());
    mutated = claims();
    mutated.session_version = 0;
    assert!(validate_session(&policy, &mutated, Resource::Profile, 1000).is_err());
    for resources in [
        vec![],
        vec![Resource::Profile],
        vec![Resource::Profile, Resource::Privacy, Resource::Profile],
        vec![Resource::X, Resource::Privacy, Resource::Profile],
    ] {
        mutated = claims();
        mutated.resources = resources;
        assert!(validate_session(&policy, &mutated, Resource::Profile, 1000).is_err());
    }
}

#[test]
fn session_policy_binding_refuses_different_genesis_and_program() {
    let policy = policy();
    let mut mutated = claims();
    mutated.genesis = [9; 32];
    assert!(validate_session(&policy, &mutated, Resource::Profile, 1000).is_err());
    mutated = claims();
    mutated.program = [9; 32];
    assert!(validate_session(&policy, &mutated, Resource::Profile, 1000).is_err());
    assert!(validate_session(
        &Policy::new(ORIGIN, [9; 32], [2; 32]).unwrap(),
        &claims(),
        Resource::Profile,
        1000
    )
    .is_err());
    mutated = claims();
    mutated.origin = "http://127.0.0.1:4174".to_owned();
    assert!(validate_session(&policy, &mutated, Resource::Profile, 1000).is_err());
    assert!(validate_session(
        &Policy::new("http://127.0.0.1:4174", [1; 32], [2; 32]).unwrap(),
        &claims(),
        Resource::Profile,
        1000
    )
    .is_err());
}
