# FP-003: локальный wallet-auth v1

Normative CP7 contract, 2026-10-04. Общие владельцы: pure `wallet-auth`, keeper auth/Store/LocalApi, один OpenAPI/generated client. Это local-only scope выбранного плана, не production brand, live wallet/OAuth/provider proof. Auth даёт profile/privacy/X, никогда spend/withdraw/admin. Public markets/health/direct builders/buy/claim не требуют login.

## Policy и canonical bytes

Policy задаёт сервер из явно валидированного literal `--web-origin` и immutable `Store.chain_binding`; program всегда `market_client::ID`. Без согласованной policy auth disabled/refusal, public read/direct money остаются независимы. Origin имеет ровно scheme/authority, без userinfo/path/query/fragment/trailing slash, только localhost literal policy выбранного плана; existing CLI validator сохраняет exact admission и отказ slash, без нового normalization bypass. Domain — exact authority этой origin с port; audience — `flashpoint-local-wallet-auth-v1`. Genesis — canonical base58 encoding actual32-byte Store binding; program/wallet — canonical Solana publickeys. Production domain отдельно требует решения оператора.

Canonical signMessage — ASCII UTF-8, exact case/order, LF separators, один final LF, без CR/BOM/NUL/trailing whitespace/новых arbitrary fields:

```text
Flashpoint local wallet authentication v1
Domain: {domain}
Audience: flashpoint-local-wallet-auth-v1
Origin: {origin}
Genesis: {genesis}
Program: {program}
Wallet: {wallet}
Nonce: {nonce_hex64}
Issued-At: {issued_unix_seconds}
Expires-At: {expires_unix_seconds}
Resources: profile privacy x
This signature authorizes local profile access, not spending or withdrawal.
```

Nonce32 bytes OS random, lowercase hex64. Timestamps canonical unsigned decimal u64 seconds, checked arithmetic. Challenge TTL300, allowed future clock skew30, expiry строго now<expires без дополнительного expired grace. Session TTL3600 от successful verification, не от request timestamp. Challenge/client validate versions/domain/audience/origin/genesis/program/wallet/times/resources/nonce и bounded message ДО wallet prompt. Headless отсутствие HTTP Origin не меняет signed Origin: он всегда server policy. Browser HTTP Origin обязан быть exact policy; чужой Origin отказ.

Pure crate владеет canonical formatting/closed parsing/byte verification/time/scope rules; не содержит DB/RNG/network/global clock или service authority. Использует explicit trusted policy/now. Verifier `ed25519-dalek2.2.0 verify_strict` над actual signed bytes, не реконструированной подписью; wallet publickey/signature64-byte/Ed25519 type canonical. Новый verifier edge locked default-features=false/std, без новых batch/hazmat/legacy_compatibility/signing RNG features. Existing RAM-signing dalek rand_core/default edges не удаляются; actual transitive union явно инвентаризируется и не называется global-zero. Feature/license/locked graph admission — часть CP7 review. Keeper random использует already locked getrandom0.3.4, без key files.

## Closed HTTP/wire

Single OAS3.1 source `docs/api/openapi.json`, existing generator→generated types/Zod. Unknown fields, duplicate JSON fields, unsupported signature type/version/encoding/extra scope — refusal. Generated wire остаётся closed; ручной второй DTO/client owner не создаётся.

- POST `/v1/auth/challenge`: body `{wallet}`. Response содержит `schema_version:1`, `challenge_id` (тот же public noncehex64), `wallet`, `domain`, `audience`, `origin`, `genesis`, `program`, `issued_at`, `expires_at`, `resources:["profile","privacy","x"]`, `message` (exact readable canonical UTF-8).
- POST `/v1/auth/verify`: body `{challenge_id, account, signed_message, signature, signature_type}`. `signed_message`/`signature` — canonical base64 encoding actual returned bytes; `signature_type` ровно `ed25519`. Account совпадает с requested/challenge wallet. Expected bytes берутся из сохранённого challenge/policy, не caller fields. Response `schema_version:1`, opaque `token`, `wallet`, `session_binding` (hex64 noncredential digest), `session_version` (canonical decimal string), `expires_at` (canonical decimal string), `resources`.
- POST `/v1/auth/logout`: exact Bearer token в Authorization, closed empty object body. Response только `schema_version:1, logged_out:true`. Unknown/expired/revoked bearer не даёт principal; logout отказ не восстанавливает token. Идемпотентный повтор known already-revoked session может вернуть logged_out:true без нового version bump.

Все body/header отдельные caps16KiB, message cap4096 bytes. Strict fixed-length Content-Length, no Transfer-Encoding, duplicate/conflicting framing или trailing/pipelined bytes; one request/connection, общий existing bounded read deadline. Exact routes/methods/OPTIONS/CORS allowed headers; auth POST permission не открывает mutation generic dispatch. Ошибки — bounded static category/status, без message signature/token/nonce/session dumps; no request Debug. DB busy и malformed chain/session state fail closed. HTTP absence Origin принимается только headless правилом выше, не arbitrary origin bypass. Credentials omit на browser client; bearer явный memory token.

Auth error wire — closed `{error}` с enum `invalid_request`, `request_bounds`, `unsupported_route`, `auth_refused`, `auth_unavailable`. Exact mapping:400 malformed/origin/framing;413 body и431 header cap;404 unknown/disabled route и405 unsupported method;401 signature/session refusal;503 RNG/clock/quota/storage/binding unavailable. OPTIONS success204/no body с exact-origin policy. Browser client не отражает server error body, signature/message/token/nonce в Error. Existing public GET status/body/transport policy сохраняется.

## Единственный durable Store

Nonce/session state только в existing typed bounded meta BLOB namespace, без отдельной DB/table/schema до доказанной необходимости. Предпочтён один versioned `auth.v1` state BLOB, cap1MiB, максимум256 live challenges и256 live sessions. Expired records pruning — часть короткой existing Store operation; limit/collision/corrupt state отказ, не eviction действующего session. Synthetic capacity/control values не claimed production throughput. Никакого lifetime Store writer или transaction через wallet/network await.

Challenge issuance получает OS random32 nonce, фиксирует policy/chain/address/times/exact bytes и inserts без collision-upsert. Verification сначала проверяет bytes/signature/policy; затем одна existing Immediate transaction заново проверяет immutable Store chain_binding, live nonce/address/times/unused, consume nonce и inserts hashed session token атомарно. Concurrent replay имеет ровно один winner; restart не открывает nonce повторно. RNG/token collision/error не расходует nonce без session. Вся DB операция bounded и rollback при failure.

Session token OS random32 bytes, canonical base64url без padding43 chars. В durable BLOB только SHA256(UTF-8 canonical token STRING) и binding/claims, не raw bearer; entropy bytes не alternate hash definition. `session_binding` — этот noncredential32-byte digest, связанный с unique session record. `session_version` checked monotone u64 ВНУТРИ этого session binding, initial1; revocation/logout bumps version once и отмечает revoked. Новая login имеет новый binding, старые principals не совпадают даже при новой version1. Несколько session одного wallet не merge money и не меняют identity. Consumed nonce identity сохраняется до expiry: RNG collision не переиздаёт идентичный ещё действующий signed challenge; bounded BLOB/quota/TTL остаются. Expired records могут удаляться, но absence никогда не permission. Overflow/duplicate/corrupt version refuse, без wrap/reset действующего binding.

Authentication читает actual current record и policy/chain, требует live/nonrevoked/version/expiry/resources. Logout через короткую same-owner transaction persistently revokes; submitted money operation не изменяется. No wallet address из request/query само по себе permission.

## Consuming principal и commit fence

`flashpoint_keeper::auth::VerifiedWalletPrincipal` opaque constructor-private, non-Deserialize/non-Default, создаёт только keeper common verifier плюс live stored session/immutable chain-binding checks. Public getters:

```text
wallet() -> Pubkey
session_version() -> u64
session_binding() -> [u8; 32]
genesis() -> [u8; 32]
program() -> Pubkey
expires_at() -> u64
```

Binding не bearer и не способ получить session. Same owner предоставляет revalidation на latest Store state, а protected mutation/callback проверяет binding/version/expiry/revocation/resources плюс consumer consent/link CAS непосредственно перед одной same-Store Immediate commit. Initial principal — checked snapshot, не timeless grant. Точная transaction facade фиксируется реализацией keeper auth/Store до FP004 adapter; нельзя создавать два verifier или принять external serialized principal. FP004 владеет своим profile/X payload/consent, shared auth — одним session/chain verifier.

### Concrete source interface перед workers2026-10-04

Следующие signatures — normative local provider contract; до compiled tests и actual7/10 receipt не называются существующим landed API. Pure crate `wallet-auth` использует `[u8;32]` identities, explicit trusted policy/now и enum `Resource::{Profile,Privacy,X}`. `Policy::new(origin,genesis,program)` проверяет canonical literal localhost origin и выводит exact domain из authority; audience/resources фиксированы этим документом. `make_challenge(&Policy,wallet,nonce,issued_at)->Result<Challenge,AuthRuleError>`, `parse_challenge(message:&[u8],&Policy,now)->Result<Challenge,AuthRuleError>`, `verify_signed_message(&Policy,&Challenge,account,signed_message:&[u8],signature:&[u8;64],signature_type:&str,now)->Result<(),AuthRuleError>`; `session_expires_at(verified_at)` и `next_session_version(current)` checked; `validate_session(&Policy,&SessionClaims,Resource,now)` проверяет explicit byte claims. Эти value types не HTTP DTO и не principal. Expected canonical Challenge можно получить как bytes/message для storage и wire; parser не strips/normalizes signed bytes.

`SessionClaims` сохраняет exact origin alongside wallet/genesis/program/binding/version/expiry/revocation/resources; pure validation требует `claims.origin == policy.origin()`. Session на той же chain после смены server origin не становится валидной; fixed audience и derived domain остаются одной policy, без второго permission owner.

Keeper `ServerAuthPolicy::from_store(web_origin,&Store)` constructor-private state проверяет actual immutable binding и `market_client::ID`, exact existing LocalApi origin admission. Existing Store предоставляет `auth_challenge(&mut self,&ServerAuthPolicy,wallet:Pubkey,now:u64)`, `auth_verify(&mut self,&ServerAuthPolicy,&VerifyProof,now:u64)`, `authenticate_wallet(&mut self,&ServerAuthPolicy,bearer:&str,now:u64)`, `revalidate_wallet(&mut self,&ServerAuthPolicy,&VerifiedWalletPrincipal,Resource,now:u64)`, `logout_wallet(&mut self,&ServerAuthPolicy,bearer:&str,now:u64)`. `VerifyProof` содержит borrowed actual decoded bytes и signature type, не principal/serialized authority. `SessionGrant` содержит ephemeral bearer только для ответа, без Debug/durable token. Before BLOB materialization existing SQL read проверяет typeof(value)=blob и length(value)<=1MiB; malformed/oversized persistent bytes fail closed.

FP004 same-keeper consumer получает только crate-private facade:

```rust
pub(crate) fn commit_wallet_protected<T,F,C>(
    &mut self, policy:&ServerAuthPolicy, principal:&VerifiedWalletPrincipal,
    required:Resource, clock:C, write:F,
) -> AuthResult<T>
where C:FnMut()->AuthResult<u64>,
      F:FnOnce(&rusqlite::Transaction<'_>,&VerifiedWalletPrincipal)->AuthResult<T>;
```

Facade открывает одну Immediate transaction, читает latest chain/session и проверяет binding/version/expiry/revocation/resources. Synchronous consumer callback проверяет current consent/link versions и affected-row1 CAS в этой же transaction. После callback facade повторно получает trusted now, перечитывает auth/chain и перепроверяет principal непосредственно перед commit; failure rollback payload+auth. Никаких await/network/external side effects внутри callback. Отдельный revalidate — snapshot check, не замена commit fence; raw transaction не публичный HTTP/external API. Concrete consent/link payload остаётся FP004-owned.

HTTP framing guarantee ограничен наблюдаемым complete frame: exact header+Content-Length body, отказ observed/queued surplus, never process second request, Connection close. Нельзя обещать отказ будущим ещё не прибывшим TCP bytes без EOF, который browser keep-alive не обязан дать. Deadline/malformed connection возвращает bounded refusal и не завершает service loop; actual listener/Store incident сохраняет failure.

Auth-only headless metadata: отсутствие Origin допустимо с тем же signed server policy; finite ASCII User-Agent/Accept/Accept-Encoding/Accept-Language и native Sec-Fetch-Mode:cors сами по себе не требуют отсутствующих browser headers. Если Origin присутствует, он exact policy origin и browser metadata проходит existing cors/empty/site checks; OPTIONS всегда требует exact Origin. Cookies, arbitrary Authorization/framing/headers остаются refusal. Existing public GET transport policy не ослабляется этой auth route admission.

## Browser/headless и отказы

### Same-Store HTTP consumer adapter2026-10-04

FP004 existing index serve Runner владеет своим Store writer; auth transport не открывает вторую DB при caller-supplied context. Existing LocalApi предоставляет два adapter entry одного parser/verifier: `bind_wallet_auth(address,cache,origin,store_path)` проверяет frozen policy и использует short Store по path; `bind_wallet_auth_with_store(address,cache,origin,&Store)` выводит ту же policy из existing immutable binding и не держит/не открывает Store. `response_with_store(&self,request,&mutStore)` и `serve_ready_with_store(&self,&mutStore)->io::Result<bool>` вызывают тот же parsed route и common auth methods; отсутствие ready connection возвращает false, actual listener incident error. Borrowed-mode auth без переданного Store отказывает503. Foreign/latest binding всегда проверяется S1, caller не создаёт principal из адреса. Normal keeper path production остаётся short-Store adapter; no second parser/verifier/DB owner. `replace_cache(&mutself,ProjectionCache)` обновляет explicit committed projection, не permission. Consumer profile/X/consent payload и Runner сохраняют FP004 owner, auth и same-transaction fence FP003 owner.

Injected signMessage port возвращает actual `{signedMessage, signature, signatureType, account}`. Client сравнивает actual returned message byte-for-byte со validated challenge, проверяет type/length/account и wallet/account generation после await до verify. Signature-only wrapper не подменяет actual output. Это synthetic port contract, не live Wallet Standard adapter proof; новая raw adapter dependency требует existing dependency admission, не silent import.

Opaque bearer только memory browser/headless caller; не URL/localStorage/journal/log/report. Generation fence account/session/logout/switch/expiry, late challenge/sign/verify response не восстанавливает private access. Scopes не включают spend/withdraw/admin; direct transaction controller/journal независимы от auth outage. Auth integration не вводит hidden signing или cross-wallet token reuse.

Mandatory controls: exact canonical golden vector; wrong domain/audience/origin/genesis/program/wallet/message/signature/type/version/resources/encoding; future/expired/oversized challenge; one-use nonce across restart и concurrent one-winner; collision/quota/corrupt-state/busy atomic refusal; persistent logout/version/expiry; scoped principal unconstructible from JSON и live precommit fence; browser actual output mismatch/account switch/late response/logout; body/framing/deadline/CORS refusal; direct builders/public read no auth; no spend/withdraw authority. Evidence local synthetic until actual run; no live/provider/real money claim.
