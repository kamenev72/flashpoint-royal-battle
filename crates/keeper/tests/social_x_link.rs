#[path = "../src/social/x_link.rs"]
#[allow(dead_code)] // The coordinator exports the atomic social module during integration.
mod x_link;
#[path = "../src/social/x_provider.rs"]
#[allow(dead_code)]
mod x_provider;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::sync::Arc;
use x_link::{
    pkce_s256, Callback, EntropyError, OAuthConfig, ProtocolBinding, RandomSource, XLinkError,
    XLinkProtocol,
};
use x_provider::{
    MeRequest, ProviderError, ProviderResponse, SyntheticXProvider, TokenExchangeRequest, XProvider,
};

const REDIRECT: &str = "http://127.0.0.1:8111/v1/x/callback";
const TOKEN: &str = "synthetic_access_token_private_marker";
const CODE: &str = "synthetic_authorization_code_private_marker";

#[derive(Default)]
struct FixtureEntropy(u8);
impl RandomSource for FixtureEntropy {
    fn fill_random(&mut self, bytes: &mut [u8]) -> Result<(), EntropyError> {
        self.0 = self.0.checked_add(1).ok_or(EntropyError)?;
        bytes.fill(self.0);
        Ok(())
    }
}

fn binding(wallet: u8, session: u64, consent: u64, link: u64, expires: u64) -> ProtocolBinding {
    ProtocolBinding::new(
        [wallet; 32],
        session,
        [7; 32],
        [8; 32],
        [9; 32],
        expires,
        consent,
        link,
        true,
    )
}

fn protocol(capacity: usize) -> XLinkProtocol {
    XLinkProtocol::new(
        OAuthConfig::new("public-client", REDIRECT).unwrap(),
        capacity,
    )
    .unwrap()
}

fn token_response(scope: &str) -> ProviderResponse {
    ProviderResponse::synthetic(
        200,
        serde_json::to_vec(&serde_json::json!({
            "token_type": "bearer", "expires_in": 7200, "access_token": TOKEN, "scope": scope,
        }))
        .unwrap(),
        20,
    )
}

fn me_response(id: &str, handle: &str) -> ProviderResponse {
    ProviderResponse::synthetic(
        200,
        serde_json::to_vec(&serde_json::json!({
            "data": {"id": id, "name": "Synthetic user", "username": handle},
        }))
        .unwrap(),
        20,
    )
}

fn provider(id: &str, handle: &str) -> SyntheticXProvider {
    SyntheticXProvider::new(
        token_response("tweet.read users.read"),
        me_response(id, handle),
    )
}

fn exchange(
    p: &XLinkProtocol,
    context: &ProtocolBinding,
    entropy: &mut FixtureEntropy,
    provider: &mut impl XProvider,
) -> x_link::CompletedExchange {
    let begin = p.begin(context, 100, entropy).unwrap();
    p.consume_callback(
        Callback::authorized(begin.state(), REDIRECT, CODE),
        Some(context),
        101,
    )
    .unwrap()
    .exchange(provider)
    .unwrap()
}

#[test]
fn callback_after_logout_switch_unlink_refused() {
    let p = protocol(8);
    let original = binding(1, 1, 1, 0, 1000);
    let switched = binding(2, 1, 1, 0, 1000);
    let logged_out = binding(1, 2, 1, 0, 1000);
    let unlinked = binding(1, 1, 1, 1, 1000);
    let changed_consent = binding(1, 1, 2, 0, 1000);
    let mut entropy = FixtureEntropy::default();
    for current in [
        None,
        Some(&switched),
        Some(&logged_out),
        Some(&unlinked),
        Some(&changed_consent),
    ] {
        let begin = p.begin(&original, 100, &mut entropy).unwrap();
        assert!(matches!(
            p.consume_callback(
                Callback::authorized(begin.state(), REDIRECT, CODE),
                current,
                101
            ),
            Err(XLinkError::ContextChanged)
        ));
        assert!(matches!(
            p.consume_callback(
                Callback::authorized(begin.state(), REDIRECT, CODE),
                Some(&original),
                101
            ),
            Err(XLinkError::AttemptNotFound)
        ));
        // The same recheck is required after provider work and before the root's Store CAS.
        let completed = exchange(&p, &original, &mut entropy, &mut provider("42", "alice"));
        assert!(matches!(
            completed.prepare_commit(current, 102),
            Err(XLinkError::ContextChanged)
        ));
    }
}

#[test]
fn state_replay_expiry_and_race_refused() {
    let p = Arc::new(protocol(8));
    let context = binding(1, 1, 1, 0, 1000);
    let mut entropy = FixtureEntropy::default();
    let begin = p.begin(&context, 100, &mut entropy).unwrap();
    assert!(p
        .consume_callback(
            Callback::authorized(begin.state(), REDIRECT, CODE),
            Some(&context),
            399
        )
        .is_ok());
    assert!(matches!(
        p.consume_callback(
            Callback::authorized(begin.state(), REDIRECT, CODE),
            Some(&context),
            399
        ),
        Err(XLinkError::AttemptNotFound)
    ));
    let expired = p.begin(&context, 100, &mut entropy).unwrap();
    assert!(matches!(
        p.consume_callback(
            Callback::authorized(expired.state(), REDIRECT, CODE),
            Some(&context),
            400
        ),
        Err(XLinkError::Expired)
    ));
    let begin = p.begin(&context, 100, &mut entropy).unwrap();
    let wins = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            p.consume_callback(
                Callback::authorized(begin.state(), REDIRECT, CODE),
                Some(&context),
                101,
            )
            .is_ok()
        });
        let b = scope.spawn(|| {
            p.consume_callback(
                Callback::authorized(begin.state(), REDIRECT, CODE),
                Some(&context),
                101,
            )
            .is_ok()
        });
        usize::from(a.join().unwrap()) + usize::from(b.join().unwrap())
    });
    assert_eq!(wins, 1);
    let completed = exchange(&p, &context, &mut entropy, &mut provider("42", "alice"));
    assert!(matches!(
        completed.prepare_commit(Some(&context), 400),
        Err(XLinkError::Expired)
    ));
}

#[test]
fn same_handle_new_id_new_identity() {
    let p = protocol(8);
    let context = binding(1, 1, 1, 0, 1000);
    let mut entropy = FixtureEntropy::default();
    let a = exchange(
        &p,
        &context,
        &mut entropy,
        &mut provider("9007199254740993", "alice"),
    )
    .prepare_commit(Some(&context), 102)
    .unwrap();
    let b = exchange(
        &p,
        &context,
        &mut entropy,
        &mut provider("9007199254740994", "alice"),
    )
    .prepare_commit(Some(&context), 102)
    .unwrap();
    let renamed = exchange(
        &p,
        &context,
        &mut entropy,
        &mut provider("9007199254740993", "new_handle"),
    )
    .prepare_commit(Some(&context), 102)
    .unwrap();
    assert_eq!(a.observation().x_user_id, "9007199254740993");
    assert_ne!(a.observation().x_user_id, b.observation().x_user_id);
    assert_eq!(a.observation().x_user_id, renamed.observation().x_user_id);
    assert_eq!(renamed.observation().handle, "new_handle");
}

#[test]
fn prepared_commit_keeps_attempt_deadline_and_rejects_clock_rollback() {
    let p = protocol(1);
    let context = binding(1, 1, 1, 0, 1000);
    let prepared = exchange(
        &p,
        &context,
        &mut FixtureEntropy::default(),
        &mut provider("42", "alice"),
    )
    .prepare_commit(Some(&context), 102)
    .unwrap();

    assert_eq!(prepared.validate_commit_time(102), Ok(()));
    assert_eq!(prepared.validate_commit_time(399), Ok(()));
    assert_eq!(prepared.validate_commit_time(101), Err(XLinkError::Expired));
    assert_eq!(prepared.validate_commit_time(400), Err(XLinkError::Expired));
}

#[test]
fn prepared_commit_refuses_expired_session_before_attempt_ttl() {
    let p = protocol(1);
    let context = binding(1, 1, 1, 0, 200);
    let prepared = exchange(
        &p,
        &context,
        &mut FixtureEntropy::default(),
        &mut provider("42", "alice"),
    )
    .prepare_commit(Some(&context), 102)
    .unwrap();

    assert_eq!(prepared.validate_commit_time(102), Ok(()));
    assert_eq!(prepared.validate_commit_time(199), Ok(()));
    assert_eq!(prepared.validate_commit_time(200), Err(XLinkError::Expired));
    assert_eq!(prepared.validate_commit_time(399), Err(XLinkError::Expired));
}

#[test]
fn missing_scope_or_oversized_response_refused() {
    let p = protocol(8);
    let context = binding(1, 1, 1, 0, 1000);
    let mut entropy = FixtureEntropy::default();
    for (token, me, want) in [
        (
            token_response("users.read"),
            me_response("42", "alice"),
            ProviderError::MissingScope,
        ),
        (
            token_response("tweet.read users.read offline.access"),
            me_response("42", "alice"),
            ProviderError::UnexpectedScope,
        ),
        (
            ProviderResponse::synthetic(200, vec![b' '; 65_537], 20),
            me_response("42", "alice"),
            ProviderError::OversizedResponse,
        ),
        (
            token_response("tweet.read users.read"),
            ProviderResponse::synthetic(200, vec![b' '; 65_537], 20),
            ProviderError::OversizedResponse,
        ),
        (
            ProviderResponse::synthetic(200, b"{}".to_vec(), 5001),
            me_response("42", "alice"),
            ProviderError::Timeout,
        ),
        (
            token_response("tweet.read users.read"),
            ProviderResponse::synthetic(200, b"{}".to_vec(), 5001),
            ProviderError::Timeout,
        ),
        (
            ProviderResponse::synthetic(200, b"{bad".to_vec(), 20),
            me_response("42", "alice"),
            ProviderError::InvalidResponse,
        ),
        (
            token_response("tweet.read users.read"),
            me_response("0042", "alice"),
            ProviderError::InvalidResponse,
        ),
        (
            token_response("tweet.read users.read"),
            me_response("42", "<script>"),
            ProviderError::InvalidResponse,
        ),
    ] {
        let begin = p.begin(&context, 100, &mut entropy).unwrap();
        let mut provider = SyntheticXProvider::new(token, me);
        let result = p
            .consume_callback(
                Callback::authorized(begin.state(), REDIRECT, CODE),
                Some(&context),
                101,
            )
            .unwrap()
            .exchange(&mut provider);
        assert!(matches!(result, Err(XLinkError::Provider(found)) if found == want));
        assert!(matches!(
            p.consume_callback(
                Callback::authorized(begin.state(), REDIRECT, CODE),
                Some(&context),
                101
            ),
            Err(XLinkError::AttemptNotFound)
        ));
    }
}

#[test]
fn synthetic_proof_not_live() {
    let p = protocol(1);
    let context = binding(1, 1, 1, 0, 1000);
    let prepared = exchange(
        &p,
        &context,
        &mut FixtureEntropy::default(),
        &mut provider("42", "alice"),
    )
    .prepare_commit(Some(&context), 102)
    .unwrap();
    let public = serde_json::to_value(prepared.observation()).unwrap();
    assert_eq!(public["evidence_class"], "simulated");
    assert_eq!(public["method"], "oauth2_pkce_s256_users_me");
    assert_eq!(public["observed_at_unix_s"], 102);
    assert!(public.get("verified").is_none());
    assert_eq!(prepared.expected_binding(), &context);
}

#[test]
fn tokens_not_publicdto() {
    let p = protocol(1);
    let context = binding(1, 1, 1, 0, 1000);
    let begin = p
        .begin(&context, 100, &mut FixtureEntropy::default())
        .unwrap();
    let pending = p
        .consume_callback(
            Callback::authorized(begin.state(), REDIRECT, CODE),
            Some(&context),
            101,
        )
        .unwrap();
    let mut provider = provider("42", "alice");
    let mut debug = format!("{p:?} {begin:?} {pending:?} {provider:?}");
    let completed = pending.exchange(&mut provider).unwrap();
    debug.push_str(&format!(" {completed:?}"));
    let prepared = completed.prepare_commit(Some(&context), 102).unwrap();
    debug.push_str(&format!(" {prepared:?}"));
    let public = serde_json::to_string(prepared.observation()).unwrap();
    for secret in [
        TOKEN,
        CODE,
        "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI",
        begin.state(),
    ] {
        assert!(!debug.contains(secret));
        assert!(!public.contains(secret));
    }
    for field in [
        "access_token",
        "refresh_token",
        "code_verifier",
        "authorization_code",
        "session_binding",
    ] {
        assert!(!public.contains(field));
    }
}

#[test]
fn rfc7636_independent_s256_vector() {
    assert_eq!(
        pkce_s256("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
    );
}

struct InspectPort(SyntheticXProvider);
impl XProvider for InspectPort {
    fn exchange_code(
        &mut self,
        request: &TokenExchangeRequest,
    ) -> Result<ProviderResponse, ProviderError> {
        assert_eq!(request.method(), "POST");
        assert_eq!(request.endpoint(), "https://api.x.com/2/oauth2/token");
        assert_eq!(request.content_type(), "application/x-www-form-urlencoded");
        let fields: std::collections::BTreeMap<_, _> = request.form_fields().into_iter().collect();
        assert_eq!(fields.len(), 5);
        assert_eq!(fields["grant_type"], "authorization_code");
        assert_eq!(fields["client_id"], "public-client");
        assert_eq!(fields["redirect_uri"], REDIRECT);
        assert_eq!(fields["code"], CODE);
        assert_eq!(
            fields["code_verifier"],
            "AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI"
        );
        assert!(!format!("{request:?}").contains(CODE));
        self.0.exchange_code(request)
    }
    fn get_me(&mut self, request: &MeRequest) -> Result<ProviderResponse, ProviderError> {
        assert_eq!(request.method(), "GET");
        assert_eq!(request.endpoint(), "https://api.x.com/2/users/me");
        assert_eq!(request.bearer_token(), TOKEN);
        assert!(!format!("{request:?}").contains(TOKEN));
        self.0.get_me(request)
    }
}

#[test]
fn exact_authorize_token_and_me_parameters() {
    let p = protocol(1);
    let context = binding(1, 1, 1, 0, 1000);
    let begin = p
        .begin(&context, 100, &mut FixtureEntropy::default())
        .unwrap();
    assert_eq!(URL_SAFE_NO_PAD.decode(begin.state()).unwrap().len(), 32);
    let auth = begin.authorization_url();
    assert!(auth.starts_with("https://x.com/i/oauth2/authorize?"));
    for parameter in [
        "response_type=code",
        "client_id=public-client",
        "redirect_uri=http%3A%2F%2F127.0.0.1%3A8111%2Fv1%2Fx%2Fcallback",
        "scope=tweet.read%20users.read",
        "code_challenge_method=S256",
    ] {
        assert!(auth.contains(parameter));
    }
    assert!(!auth.contains("offline"));
    let pending = p
        .consume_callback(
            Callback::authorized(begin.state(), REDIRECT, CODE),
            Some(&context),
            101,
        )
        .unwrap();
    assert!(pending
        .exchange(&mut InspectPort(provider("42", "alice")))
        .is_ok());
}

#[test]
fn consent_exact_redirect_session_expiry_and_denial_consume_state() {
    let p = protocol(8);
    let context = binding(1, 1, 1, 0, 1000);
    let no_consent = ProtocolBinding::new([1; 32], 1, [7; 32], [8; 32], [9; 32], 1000, 1, 0, false);
    let mut entropy = FixtureEntropy::default();
    assert!(matches!(
        p.begin(&no_consent, 100, &mut entropy),
        Err(XLinkError::ConsentRequired)
    ));
    let expired = binding(1, 1, 1, 0, 100);
    assert!(matches!(
        p.begin(&expired, 100, &mut entropy),
        Err(XLinkError::Expired)
    ));
    for denied in [false, true] {
        let begin = p.begin(&context, 100, &mut entropy).unwrap();
        let callback = if denied {
            Callback::denied(begin.state(), REDIRECT)
        } else {
            Callback::authorized(begin.state(), "http://127.0.0.1:8111/v1/x/callback/", CODE)
        };
        assert!(p.consume_callback(callback, Some(&context), 101).is_err());
        assert!(matches!(
            p.consume_callback(
                Callback::authorized(begin.state(), REDIRECT, CODE),
                Some(&context),
                101
            ),
            Err(XLinkError::AttemptNotFound)
        ));
    }
    for changed in [
        ProtocolBinding::new([1; 32], 1, [11; 32], [8; 32], [9; 32], 1000, 1, 0, true),
        ProtocolBinding::new([1; 32], 1, [7; 32], [11; 32], [9; 32], 1000, 1, 0, true),
        ProtocolBinding::new([1; 32], 1, [7; 32], [8; 32], [11; 32], 1000, 1, 0, true),
        no_consent,
    ] {
        let begin = p.begin(&context, 100, &mut entropy).unwrap();
        assert!(matches!(
            p.consume_callback(
                Callback::authorized(begin.state(), REDIRECT, CODE),
                Some(&changed),
                101
            ),
            Err(XLinkError::ContextChanged)
        ));
    }
    let short_session = binding(1, 1, 1, 0, 103);
    let completed = exchange(
        &p,
        &short_session,
        &mut entropy,
        &mut provider("42", "alice"),
    );
    assert!(matches!(
        completed.prepare_commit(Some(&short_session), 103),
        Err(XLinkError::Expired)
    ));
}

#[test]
fn response_limit_inclusive_status_and_token_type_fail_closed() {
    let p = protocol(8);
    let context = binding(1, 1, 1, 0, 1000);
    let mut entropy = FixtureEntropy::default();
    let mut exact = serde_json::to_vec(&serde_json::json!({
        "token_type": "bearer", "expires_in": 7200, "access_token": TOKEN,
        "scope": "tweet.read users.read",
    }))
    .unwrap();
    exact.resize(65_536, b' ');
    let mut port = SyntheticXProvider::new(
        ProviderResponse::synthetic(200, exact, 5000),
        me_response("42", "alice"),
    );
    assert!(exchange(&p, &context, &mut entropy, &mut port)
        .prepare_commit(Some(&context), 102)
        .is_ok());
    for response in [
        ProviderResponse::synthetic(401, b"{}".to_vec(), 20),
        ProviderResponse::synthetic(
            200,
            br#"{"token_type":"mac","access_token":"synthetic","scope":"tweet.read users.read"}"#
                .to_vec(),
            20,
        ),
        ProviderResponse::synthetic(
            200,
            br#"{"token_type":"bearer","access_token":"","scope":"tweet.read users.read"}"#
                .to_vec(),
            20,
        ),
    ] {
        let begin = p.begin(&context, 100, &mut entropy).unwrap();
        let mut port = SyntheticXProvider::new(response, me_response("42", "alice"));
        assert!(p
            .consume_callback(
                Callback::authorized(begin.state(), REDIRECT, CODE),
                Some(&context),
                101
            )
            .unwrap()
            .exchange(&mut port)
            .is_err());
        assert!(matches!(
            p.consume_callback(
                Callback::authorized(begin.state(), REDIRECT, CODE),
                Some(&context),
                101
            ),
            Err(XLinkError::AttemptNotFound)
        ));
    }
}

#[test]
fn attempts_bounded_expire_and_restart_clears_without_entropy_fallback() {
    struct BrokenEntropy;
    impl RandomSource for BrokenEntropy {
        fn fill_random(&mut self, _: &mut [u8]) -> Result<(), EntropyError> {
            Err(EntropyError)
        }
    }
    let context = binding(1, 1, 1, 0, 1000);
    let p = protocol(1);
    assert!(matches!(
        p.begin(&context, 100, &mut BrokenEntropy),
        Err(XLinkError::EntropyUnavailable)
    ));
    let mut entropy = FixtureEntropy::default();
    let old = p.begin(&context, 100, &mut entropy).unwrap();
    assert!(matches!(
        p.begin(&context, 101, &mut entropy),
        Err(XLinkError::Capacity)
    ));
    assert!(p.begin(&context, 400, &mut entropy).is_ok());
    let restarted = protocol(1);
    assert!(matches!(
        restarted.consume_callback(
            Callback::authorized(old.state(), REDIRECT, CODE),
            Some(&context),
            101
        ),
        Err(XLinkError::AttemptNotFound)
    ));
}
