# ACCOUNT_CONTRACT — ABI программы рынка Flashpoint

Статус: **FROZEN v2.1 2026-09-27** — исправлен по реаудиту FP-001 (MF-01…MF-12,
O1–O5) и закрывающему ревью (N1–N14); v2.1 — уточнения валидации и текста
реаудита раунда 2 (RA2-26…RA2-29), layout и `version` аккаунтов те же. После
заморозки ABI/layout изменения вносит только владелец программы (ветка E1)
с правкой `idl/market.json` и свежим money-ревью; `version` аккаунта повышается
только при изменении layout. Клиентское пояснение schema без изменения ABI
допускается отдельным пакетом со свежим money-ревью и доказанными неизменными
IDL/program digest (FP-002 CP3); это исключение не разрешает менять программу.
**v2.2 2026-11-10 (FP-064, принят: посажен 2026-11-11 PR #46, `f8c5d22`)** — добавочное правило 1,
бонус поздним покупателям, по решению оператора 2026-11-10 (DECISIONS, «Принято
2026-11-10: FP-064»): новые инструкции, аккаунты `BonusPass` и `ClaimCursor`,
события и домен ошибок 1000 (AC-9). Поля правила 1 лежат в существующих
`_reserved`, поэтому layout, INIT_SPACE и `version` прежних аккаунтов не меняются;
рынок правила 0 сохраняет байты, формулу и события v2.1.
Источники: [DECISIONS](DECISIONS.md), [MASTER_PLAN](MASTER_PLAN.md),
аудит, грилл,
реаудит, спецификация v13. Экономика не меняется.

Нумерация пунктов стабильна: план и тесты ссылаются на `AC-<раздел>.<пункт>`.

## AC-1. Стек и константы

1. Программа `flashpoint_market`: Anchor `=1.1.2` с фичей `event-cpi`,
   `anchor-spl =1.1.2` (`default-features = false`, `features = ["token"]`).
   Окружение: Solana CLI 3.1.10, platform-tools v1.52, rustc 1.89.0 для всего
   workspace (O4). Тестовый стенд — LiteSVM `=0.12.0` (O5).
2. Токен-программа — только классический SPL Token (`Tokenkeg…`), переводы —
   только через `transfer_checked`. Token-2022 отвергается во всех инструкциях.
3. Константы программы (не параметры create):
   - `ALPHA_Q64 = 2 << 64`; копия пишется в `Market.alpha_q64` при создании;
   - `P0_Q64 = 1 << 63`;
   - `fee = ceil(gross / 50)` без `gross + 49`;
   - cashback и реферальная часть — `gross / 200` каждая: то же, что
     `floor(gross·50/10⁴)`, но без переполнения u64;
   - `K_MIN = 2`, `K_MAX = 8`;
   - `USDC_DECIMALS = 6`;
   - `REFERRER_MIN_CLAIM = 10_000_000` micro.
4. Деньги — `u64` micro-USDC, доли и цены — `u128` Q64.64. Широкая арифметика
   через `U256` ядра, приведения типов только через `try_from`. `quote`
   вызывается через обёртку `programs/market/src/math.rs` с `#[inline(never)]`.
   `core.rs` побайтно равен `fba1e238…a97b` до CP6. Единственное допустимое
   изменение — лимит итераций L и переиспользование последнего flow в CP6, при
   побайтном паритете, с diff и sha256 до и после в `docs/SOURCE_MANIFEST.md`;
   ABI и IDL оно не меняет.
5. `overflow-checks = true` задаётся в корневом `[profile.release]`.

## AC-2. Аккаунты

Сериализация Borsh без выравнивания. `space = 8 + INIT_SPACE`, где 8 — дискриминатор.
Во всех Accounts-структурах Market, Config и Position передаются как
`Box<Account<…>>`. Тест `account_sizes_match_contract` сверяет INIT_SPACE с
таблицей ниже.

1. **Config** — PDA `["config"]`, INIT_SPACE = 403:
   - `version: u8`, `bump: u8`;
   - `admin`, `creator_authority`, `resolver_authority`, `pauser_authority`: Pubkey;
   - `treasury_destination: Pubkey` — token-аккаунт USDC;
   - `usdc_mint: Pubkey`, `referral_vault: Pubkey`, `referral_vault_bump: u8`;
   - `seq: u64` (AC-6);
   - резерв FP-003: `kora_payment_destination: Pubkey` (ноль),
     `max_network_fee_micro: u64` (0);
   - `_reserved: [u8; 128]`.

   Итог: 2 + 4·32 + 32 + 32 + 32 + 1 + 8 + 32 + 8 + 128 = 403.
   Resolver, pauser и treasury берутся только из Config, не из аргументов create.
2. **Market** — PDA `["market", market_id]`, INIT_SPACE = 784:
   - `version: u8`, `bump: u8`, `vault_bump: u8` — 3;
   - `market_id: [u8; 32]` — 32;
   - `status: u8` — 1;
   - `epoch: u32` — 4;
   - `lifecycle_seq: u64`, `event_seq: u64` — 16;
   - `k: u8` — 1;
   - `alpha_q64: u128` — 16;
   - `outcomes: [Outcome; 8]`, `Outcome { r: u64, s: u128, p: u128 }` — 320;
   - счётчики `u64`: `reserve_r`, `fee_locked`, `total_gross`,
     `cashback_accrued`, `referral_accrued`, `referral_swept`,
     `treasury_withdrawn`, `paid_winnings`, `paid_cashback`, `paid_refunds`,
     `buy_count` — 88;
   - итог: `r_final: u64`, `s_winner: u128`, `winning_outcome: u8`,
     `void_reason: u8` — 26;
   - условия: `source_id: u8`, `fixture_id: u64`, `template_id: u16`,
     `template_version: u16`, `question_key: [u8;32]`, `birth_ref: [u8;32]`,
     `terms_hash: [u8;32]` — 109;
   - `resolution_ref: [u8; 32]` — 32;
   - `admission_deadline_slot: u64` — 8;
   - `_reserved: [u8; 128]` — 128; байты 0..102 занимает правило 1 (AC-9.2), у
     рынка правила 0 все 128 байт нулевые.

   При создании `outcomes[i].p = P0_Q64`, остальное — 0.
3. **ActiveSlot** — PDA `["slot", source_id:u8, fixture_id:u64LE,
   template_id:u16LE, question_key]`, INIT_SPACE = 98: `version: u8`, `bump: u8`,
   `market: Pubkey`, `rent_refund_to: Pubkey` (= payer в create),
   `_reserved: [u8; 32]`. Создаётся в `create_market`: если аккаунт уже есть —
   это дубль, create отклоняется. `template_version` в сиды не входит: новая
   редакция того же вопроса считается дублем. Закрывается в
   `resolve`/`void` по AC-5.8.
4. **Vault** — PDA-token-аккаунт `["vault", market]`: mint `Config.usdc_mint`,
   authority — Market PDA (O2). Создаётся атомарно в create, без delegate и
   close authority. Это не ATA.
5. **Position** — PDA `["position", market, authority]`, INIT_SPACE = 311:
   - `version: u8`, `bump: u8`;
   - `market`, `authority`, `rent_refund_to` (= authority; сознательный выбор —
     rent вернётся владельцу позиции, когда появится close после MVP): Pubkey;
   - `shares: [u128; 8]`;
   - `gross_paid: u64`, `cashback_accrued: u64`;
   - `buy_count: u32`;
   - `settled: bool`;
   - `_reserved: [u8; 64]`; байты 0..32 — цепочка покупок позиции на рынке
     правила 1 (AC-9.2), остальное нулевое.

   Close в MVP нет.
6. **ReferralAccrual** — PDA `["ref", market, referrer]`, INIT_SPACE = 139:
   `version: u8`, `bump: u8`, `market`, `referrer`, `amount: u64`, `swept: bool`,
   `rent_refund_to: Pubkey` (= payer), `_reserved: [u8; 32]`.
7. **ReferrerLedger** — PDA `["ledger", referrer]`, INIT_SPACE = 218:
   `version: u8`, `bump: u8`, `referrer`, `balance: u64`, `claimed_total: u64`,
   `seq: u64`, `rent_refund_to: Pubkey` (= payer в `open_referrer_ledger`), резерв FP-003 `auto_policy: [u8; 96]`,
   `_reserved: [u8; 32]`.
8. **ReferralVault** — PDA-token-аккаунт `["ref_vault"]`, authority — Config PDA.
   Создаётся в `init_config`.
9. **Резерв FP-003.** Сиды `["payout_policy", authority]` и поле
   `ReferrerLedger.auto_policy` зарезервированы; инструкции автовыплаты и
   автовывода в FP-001 не реализуются. Будущая автовыплата использует тот же
   флаг `Position.settled`, поэтому ручная и автоматическая выплата делят claim-once.
10. **BonusPass** (v2.2) — PDA `["bonus_pass", market, cranker]`, INIT_SPACE = 234:
    `version: u8`, `bump: u8`, `market`, `cranker`: Pubkey, `lam: u128`,
    `chain: [u8; 32]`, `count: u64`, суммы `profit`, `need`, `give`, `give_hi`,
    `give_max`: u128, `_reserved: [u8; 32]`. Итог: 2 + 64 + 16 + 32 + 8 + 80 + 32 = 234.
11. **ClaimCursor** (v2.2) — PDA `["claim_cursor", position]`, INIT_SPACE = 166:
    `version: u8`, `bump: u8`, `position`, `authority`: Pubkey, `chain: [u8; 32]`,
    `count: u32`, `adjustment: i128`, `winning_shares: u128`, `_reserved: [u8; 32]`.
    Итог: 2 + 64 + 32 + 4 + 16 + 16 + 32 = 166.

## AC-3. Идентичность рынка

1. `market_id = sha256("flashpoint:market:v1" ‖ source_id:u8 ‖ fixture_id:u64LE ‖
   template_id:u16LE ‖ template_version:u16LE ‖ question_key[32] ‖ birth_ref[32])`.
   Программа пересчитывает id при create и записывает в `Market.market_id`.
   Все подписи Market PDA (`invoke_signed` в settle, treasury, sweep)
   используют `["market", market.market_id, bump]` без повторного хеширования.
   Admission epoch в id не входит.
2. `question_key = sha256("flashpoint:qkey:v1" ‖ borsh(QuestionSpecV1))`.
   Это semantic projection: version:u16LE=1, side:u8, period:u8,
   predicate:u8, cutoff:u8 — ровно 6 bytes. Side=1/2 означает Participant1/2
   для equalizer; side=0 — next-goal. Period=1/2 означает текущий тайм;
   predicate=0 — хотя бы одно действительное равенство после opening до конца
   этого тайма, predicate=1 — следующий действительный гол после opening;
   cutoff=0 — конец этого тайма. Разрешены только side1/2+predicate0 или
   side0+predicate1. Иной tag/version не поддерживается молча.
   **Ключ вопроса = `template_id` + `question_key`**; source/fixture уже
   namespace ActiveSlot. Birth score/Id, opening cursor, ConnectionId и
   template_version не входят в semantic projection. Изменение счёта 1:0→2:0
   сохраняет вопрос «Participant2 сравняет?» и активный pool.

   `terms_hash = sha256("flashpoint:terms:v1" ‖ borsh(FullTermsV1))` использует
   отдельную полную projection, ровно 93 bytes, fixed arrays без length prefix:
   schema_version:u16LE, rule_version:u16LE, local_finality_policy_version:u16LE,
   source_id:u8, fixture_id:u64LE, template_id:u16LE, template_version:u16LE,
   question:QuestionSpecV1, k:u8, outcome_order:[u8;3], birth_ref:[u8;32],
   opening_seq:u64LE, opening_clock:u64LE, original_action_id:u64LE,
   observed_birth_score:[u32LE;2]. Все версии V1 равны1; equalizer template1,
   K2/order[YES=0,NO=1,padding255]; next-goal template2,
   K3/order[Participant1=0,Participant2=1,NONE=2]. Clock — наблюдаемый match
   clock в миллисекундах, не receive timestamp; TTL использует first-cause Ts
   отдельно. Score — наблюдение полного матча, не score текущего тайма.
   `birth_ref = original_action_id:u64LE +24 zero bytes`; provisional и
   confirmed сохраняют один logical Id. Padding/order/tags/versions и
   birth_ref/action равенство валидирует клиент, не программа.

   Full terms сохраняются один раз на opening. Новый candidate при изменённом
   score использует сохранённые terms существующего рынка; он не заменяет
   observed_birth_score или opening boundary. Corrected history вычисляется
   отдельно по first source cursor; поправка старого действия не становится
   результатом после открытия. Другой период — другой semantic question.
   Local demo namespaces: TxLINE=1, Wyscout=2; synthetic golden namespace=7.
   Это локальные IDs, не утверждение о provider registry или proof. Wyscout
   никогда не заменяет источник resolution уже созданного TxLINE Market.
   Canonical schema/hash/ActiveSlot controls находятся в market-client;
   generic hash domains, wire ABI, layout и программа остаются неизменны.
   Программа `terms_hash` не вычисляет, а хранит и испускает (RA2-29).
3. Повтор create с тем же `market_id` не создаёт второй рынок: адрес уже занят.

## AC-4. Состояния и переходы

Коды статуса: `OPEN=0`, `PAUSED=1`, `RESOLVED=2`, `VOID=3`. Значения 4–15
зарезервированы (например, будущий `RESULT_PENDING`).

| Инструкция \ из | OPEN | PAUSED | RESOLVED | VOID |
|---|---|---|---|---|
| `buy` | ✓ | ✗ | ✗ | ✗ |
| `pause` (pauser) | → PAUSED | Ok, без изменений | Ok, без изменений | Ok, без изменений |
| `resume` (pauser, CAS) | ✗ | → OPEN, `epoch+1` | ✗ | ✗ |
| `extend_admission` (pauser) | ✓, если дедлайн не истёк | ✓ | ✗ | ✗ |
| `resolve` (resolver, CAS) | ✗ | → RESOLVED или VOID(1), если `s[outcome]=0` | ✗ | ✗ |
| `void` (resolver, CAS) | ✗ | → VOID(reason ∈ {2,3,4}) | ✗ | ✗ |
| `settle_position` | ✗ | ✗ | ✓ | ✓ (refund) |
| `enable_late_bonus` (creator) | ✗ | ✓ без покупок, правило 0 | ✗ | ✗ |
| `bonus_batch`, `bonus_fallback`, `feed_claim_cursor`, `settle_bonus`, `settle_bonus_valve` | ✗ | ✗ | ✓ (правило 1) | ✗ |
| `withdraw_treasury` | ✗ | ✗ | ✓ | ✗ |
| `sweep_referral` | ✗ | ✗ | ✓ | ✗ |

`pause` не принимает `expected_lifecycle_seq` и идемпотентен. Подпись pauser
проверяется во всех статусах до ветки «без изменений». Переход
OPEN → PAUSED увеличивает `lifecycle_seq` и `event_seq` и испускает `Paused`. Из
остальных состояний `pause` возвращает Ok без изменений, без роста счётчиков и
без события. Лишняя пауза безопасна (fail-closed), запоздавшая — опасна.
Поэтому пакет pause нескольких рынков в одной транзакции не откатывается из-за
рынка, уже стоящего на паузе.

`resume`, `resolve` и `void` принимают `expected_lifecycle_seq` (CAS): для них
устаревшая посадка опасна.

`lifecycle_seq` растёт на pause (OPEN→PAUSED), resume, resolve и void; buy его не
меняет. `event_seq` растёт на каждом событии рынка.

`epoch` растёт только на resume. В спеке v13 он растёт на pause и resume — для
допуска покупок это эквивалентно, потому что buy требует OPEN.

Правила для keeper:
- пакет pause нескольких рынков не содержит resolve или void;
- pause вместе с resolve/void в одной транзакции допустим только для одного
  рынка; `expected` для resolve равен `seq+1`, если рынок был OPEN, иначе `seq`;
- resolve и void принимаются только из PAUSED, поэтому покупки гарантированно
  остановлены до результата;
- рынок держится в PAUSED до финальности результата; terminal необратим.

`void_reason`:
- 0 — нет;
- 1 — `WINNER_NO_SHARES`, только из resolve;
- 2 — `FALSE_PREMISE`;
- 3 — `EPISODE_CANCELLED`;
- 4 — `UNRESOLVABLE`;
- остальное зарезервировано.

## AC-5. Инструкции

Роли подписантов:
- владелец позиции — `Signer`;
- `payer` — `Signer(mut)`, только в инструкциях, создающих аккаунты;
- плательщик сетевой комиссии в аккаунты инструкции не входит.

Общие проверки всех инструкций: владелец и дискриминатор каждого аккаунта;
канонический bump; `mint = Config.usdc_mint`; token program = SPL Token;
отсутствие дублей среди mutable-аккаунтов.

В структурах `#[event_cpi]` поле `program` не заводится: его добавляет макрос.

1. `init_config(authorities, treasury_destination)` — подписывает текущий
   upgrade authority программы: адрес ProgramData выводится из `crate::ID` (O1).
   Upgrade authority нужна только для первичной настройки, дальше admin берётся
   из `Config.admin`. Инструкция создаёт Config и ReferralVault, проверяет
   `usdc_mint.decimals == 6`, отвергает Token-2022 и `upgrade_authority = None`.
   К `treasury_destination` применяются те же проверки, что в п. 2 (mint ==
   `usdc_mint`, token program — SPL Token), и `treasury_destination ≠
   referral_vault` (RA2-26).
2. `set_authorities(...)` — подписывает admin. Изменяемы:
   - `admin` — нужна подпись и старого, и нового admin;
   - `creator_authority`, `resolver_authority`, `pauser_authority`;
   - `treasury_destination` — mint должен совпадать с `usdc_mint`, token program — SPL Token,
     `treasury_destination ≠ referral_vault` (иначе излишек, выведенный в
     ReferralVault, не выводится ни одной инструкцией).

   `usdc_mint` и `referral_vault` после `init_config` не меняются. Поля резерва
   FP-003 меняются только в FP-003.
3. `create_market(args: CreateMarketArgs)`, где аргументы — `source_id`,
   `fixture_id`, `template_id`, `template_version`, `question_key`,
   `birth_ref`, `terms_hash`, `k`, `admission_deadline_slot`. Подписывает
   `creator_authority`, rent платит `payer`. Создаёт Market, ActiveSlot
   (`rent_refund_to = payer`) и Vault. Условия: `k ∈ [2, 8]`;
   `admission_deadline_slot == 0 || > Clock.slot`. Начальное состояние нулевое,
   кроме `event_seq = 1` (его выставляет `MarketCreated`, AC-6); `p = P0`,
   `alpha_q64 = ALPHA_Q64`.
4. `open_position(market, authority)`, `open_referral_accrual(market, referrer)`,
   `open_referrer_ledger(referrer)` — rent платит payer. `authority` и
   `referrer` не подписывают. Инструкции идемпотентны, по образцу ATA
   CreateIdempotent:
   - аккаунт уже принадлежит программе, дискриминатор и привязки совпадают → Ok без записи;
   - на адресе только лампорты (system-owned) → создать;
   - иначе ошибка.

   Данные никогда не перезаписываются. Сама `buy` аккаунтов не создаёт.
5. `buy(outcome: u8, gross: u64, min_shares: u128, expected_epoch: u32,
   client_intent_id: [u8; 16], referrer: Option<Pubkey>)`:
   - подписывает buyer = `position.authority`; `buyer_token.owner == buyer`;
   - условия:
     - status OPEN;
     - `admission_deadline_slot == 0 || Clock::get().slot ≤ deadline`;
     - `expected_epoch == epoch`;
     - `outcome < k`;
     - `net = gross − fee > 0`;
     - `referrer ≠ buyer`;
     - `referrer.is_some() == referral_accrual.is_some()`, и accrual — PDA пары
       (market, referrer);
   - котировка:
     `quote(QuoteInput { total_micro: reserve_r (до покупки), own_micro: outcomes[o].r,
     net_micro: net, supply_q64: outcomes[o].s, price_q64: outcomes[o].p,
     alpha_q64: market.alpha_q64 })` → требуется `q ≥ min_shares`;
   - `transfer_checked` суммы gross с `buyer_token` в vault;
   - обновление:
     - `reserve_r += net`;
     - `outcomes[o]`: `r += net`, `s += q`, `p = price`;
     - `fee_locked += fee`, `total_gross += gross`, `buy_count += 1`;
     - позиция: `shares[o] += q`, `gross_paid += gross`, `buy_count += 1`;
     - с реферером: cashback и реферальная часть по `gross / 200` в Position,
       ReferralAccrual и счётчики Market;
   - событие `Bought`. `client_intent_id` — только различитель кликов и ключ
     сверки журнала отправки; on-chain дедупликации нет.
6. `pause()` — подписывает pauser, по AC-4.
   `resume(expected_lifecycle_seq)` — pauser, CAS.
   `extend_admission(new_deadline_slot)` — pauser:
   - новый дедлайн больше `Clock.slot` и не меньше текущего; 0 не допускается;
   - при текущем 0 (выключено) инструкция ставит первый дедлайн — это сужение
     приёма, оно допустимо;
   - на OPEN с уже истёкшим дедлайном инструкция отклоняется: путь —
     pause → extend → resume с `epoch+1`, чтобы устаревшие подписанные покупки
     не прошли;
   - из terminal отклоняется.
7. `resolve(expected_lifecycle_seq, outcome, resolution_ref)` и
   `void(expected_lifecycle_seq, reason, resolution_ref)` — подписывает resolver, CAS.
   `resolve` при `s[outcome] = 0` уводит рынок в VOID(1) и испускает
   `Voided{reason=1}`. Иначе RESOLVED: `r_final = reserve_r`,
   `s_winner = s[o]`, `winning_outcome = o`.
8. Закрытие ActiveSlot в `resolve`/`void`, включая ветку VOID(1):
   - сиды выводятся из полей Market;
   - `slot.market == market`;
   - закрытие с `close = rent_refund_to` и проверкой `has_one = rent_refund_to`.
9. `settle_position(destination)` — подписывает authority. Условия:
   `destination.owner == authority`, mint USDC, `destination ≠ vault`,
   `!settled`, рынок terminal.
   - RESOLVED:
     - `w = floor(market.r_final · position.shares[market.winning_outcome] /
       market.s_winner)` через U256;
     - `payout = w + position.cashback_accrued` — cashback получают и
       проигравшие ([spec v13 §8](../research/v13/docs/FLASHPOINT_SPEC_v13_2026-09-23.md), строка 265);
     - `market.paid_winnings += w`, `market.paid_cashback += position.cashback_accrued`.
   - VOID: `payout = position.gross_paid`, `market.paid_refunds += position.gross_paid`;
     cashback не платится и не учитывается.
   - Затем `position.settled = true`; при `payout = 0` перевода нет, но флаг ставится.
   - Событие `Settled`: `kind = WIN`, если `w > 0`; `CASHBACK_ONLY` в RESOLVED
     при `w = 0`, в том числе с нулевым cashback; `REFUND` в VOID, в том числе при 0.
   - Рынок правила 1 в RESOLVED: позиция с выигравшими долями получает выплату
     только через AC-9.6–9.7; `settle_position` для неё отклоняется
     (`BonusNotFinal` до скаляров, `BonusRecordsRequired` после прохода) и
     разрешён после запасного пути (AC-9.5). Позиция без выигравших долей
     (только cashback) и VOID идут по этому пункту без изменений.
10. `withdraw_treasury(amount)` — подписывает admin, только в RESOLVED;
    `amount ≤ fee_locked − cashback_accrued − referral_accrued − treasury_withdrawn`.
    Считается только по счётчикам, никогда по `vault.amount`. Перевод на
    `Config.treasury_destination`; затем `treasury_withdrawn += amount` (checked)
    и событие `TreasuryWithdrawn`.
11. `sweep_referral(market, referrer)` — без разрешения, только в RESOLVED,
    `!accrual.swept`. Связки:
    - `accrual == PDA["ref", market, referrer]` и `accrual.referrer == referrer`;
    - `ledger == PDA["ledger", referrer]` и `ledger.referrer == referrer`;
    - `vault == PDA["vault", market]`;
    - `referral_vault == Config.referral_vault`.

    Переводит `accrual.amount` из vault в ReferralVault;
    `ledger.balance += accrual.amount`, `market.referral_swept += accrual.amount`,
    `accrual.swept = true`.
12. `claim_referral(recipient, amount)` — подписывает referrer. Условия:
    `REFERRER_MIN_CLAIM ≤ amount ≤ ledger.balance`; у recipient
    `mint == Config.usdc_mint`, token program SPL Token,
    `recipient ≠ Config.referral_vault`. Переводится ровно `amount`:
    `balance −= amount`, `claimed_total += amount`. Подпись связывает сумму: по
    DECISIONS показанная сумма равна переводимой. Recipient выбирает владелец —
    исходный или иной адрес.
13. Интроспекция инструкций и sysvar-аккаунты не используются: время берётся
    только через `Clock::get()`.
14. Ошибки имеют одно `#[error_code]` перечисление для генерации IDL Anchor
    1.1.2. Начала доменов заданы явными дискриминантами 0, 100, …, 900 и 1000
    (правило 1, AC-9.9); Anchor прибавляет 6000. Новые варианты добавляются без сдвига существующих
    кодов; имена вариантов в едином enum уникальны. Тест `error_codes_stable`
    фиксирует соответствие имя → код (RA2-28).

## AC-6. События (emit_cpi)

Два конверта:
- `MarketEnvelope { schema_version: u8, market, event_seq, slot, unix_ts }` —
  для всех рыночных событий, включая `ReferralSwept`;
- `GlobalEnvelope { schema_version: u8, subject: Pubkey (Config или
  ReferrerLedger), subject_seq: u64, slot, unix_ts }` — для `ConfigChanged` и
  `ReferralClaimed`; растёт `Config.seq` или `ReferrerLedger.seq`.

Типы событий:
- `MarketCreated{market_id, source_id, fixture_id, k, template_id, template_version, question_key, birth_ref, terms_hash, admission_deadline_slot}`;
- `Paused`, `Resumed{new_epoch}`, `AdmissionExtended{slot}`;
- `Bought{authority, outcome, gross, fee, net, shares, cashback, referrer, referral_amount, epoch, client_intent_id, post_r, post_s, post_p}`;
- `Resolved{outcome, r_final, s_winner, resolution_ref}`;
- `Voided{reason, resolution_ref}` (resolve при `s_winner = 0` испускает `Voided{reason=1}`, а не `Resolved`);
- `Settled{kind: WIN|CASHBACK_ONLY|REFUND, authority, destination, winnings, cashback, refund}` — сумма трёх полей равна переводу;
- `TreasuryWithdrawn{destination, amount}`, `ReferralSwept{referrer, amount}`;
- `ReferralClaimed{referrer, recipient, amount}`, `ConfigChanged`;
- правило 1 (AC-9.8): `LateBonusEnabled{rule}`,
  `BonusBatchApplied{pass, cranker, lam, count, finalized, tau, k}`,
  `BonusPassClosed{pass, cranker}`, `BonusFallback`,
  `ClaimCursorFed{cursor, authority, count}`, `ClaimCursorClosed{cursor, authority}`;
  выплаты правила 1 пишут `Settled`.

Правила счётчиков (RA2-27):
- в конверт пишется значение счётчика **после** инкремента; у `MarketCreated`
  `event_seq = 1`;
- `init_config` испускает `ConfigChanged` с `subject_seq = 1`;
- хвост сверяется равенством `max(ingested event_seq) == Market.event_seq`
  (аналогично `subject_seq` для Config и ReferrerLedger);
- `Bought.post_r` — `reserve_r` рынка после покупки, `post_s` и `post_p` —
  состояние исхода покупки после неё.

Индексатор берёт события только из успешных транзакций.

## AC-7. Инварианты (проверяются тестами)

1. По рынку:
   - `reserve_r = Σ outcomes[i].r`;
   - `outcomes[i].s = Σ position.shares[i]`;
   - `reserve_r + fee_locked = total_gross`;
   - `total_gross = Σ position.gross_paid`;
   - `cashback_accrued = Σ position.cashback_accrued`;
   - `referral_accrued = Σ accrual.amount`;
   - `cashback_accrued + referral_accrued ≤ fee_locked`.
2. Баланс vault не меньше обязательств:
   - OPEN/PAUSED: `total_gross`;
   - RESOLVED: `(r_final − paid_winnings) + (fee_locked − paid_cashback −
     referral_swept − treasury_withdrawn)`;
   - VOID: `total_gross − paid_refunds`.

   Границы по компонентам (без них формула — тождество «vault − обязательства =
   донаты»): `paid_winnings ≤ r_final`, `paid_cashback ≤ cashback_accrued`,
   `referral_swept ≤ referral_accrued`,
   `treasury_withdrawn ≤ fee_locked − cashback_accrued − referral_accrued`.
3. Донат в vault не меняет кривую, счётчики и выплаты.
4. `Σ w ≤ r_final`; остаток округления меньше числа победителей (в micro) и
   заблокирован в vault — кому он принадлежит, решается после MVP. На рынке
   правила 1 (AC-9) остаток не больше `число выигравших покупок + число
   победителей + ceil(P / 2⁶⁴)` micro, где `P` — сумма прибыли выигравших покупок
   (при `P < 2⁶⁴` последнее слагаемое равно 1): налог берётся по
   `τ = ceil((top + G)/P)`, а не по ставке пула, поэтому не розданное бонусом
   остаётся у выигравших. Клапан (AC-9.5.8) берёт налог `tau` со всей базы
   позиции, не платит доводку до 1x и бонус и вычитает `buy_count` micro; его
   разница с выплатой по записям тоже остаётся в vault. Проверяют property-тест `accepted_scalars_conserve_the_reserve`
   (1024 случая) и `full_cycle_conserves_the_reserve_and_pays_late_buyers`.
5. Порядок выплат не меняет entitlement: `r_final` и `s_winner` заморожены.
6. ReferralVault:
   - `referral_vault.amount ≥ Σ ledger.balance`;
   - `Σ ledger.balance + Σ ledger.claimed_total = Σ_markets referral_swept`.

## AC-8. Закрытые пункты (реаудит 1/8)

- **O1 — admin.** Upgrade authority через ProgramData, только для
  `init_config`; дальше — `Config.admin`. Запасного ключа через фичу сборки нет:
  тестируемый ELF должен совпадать с деплоимым. Проба LiteSVM входит в CP2.
- **O2 — authority vault.** Market PDA. Сиды содержат уникальный `market_id`,
  общего мастер-ключа нет.
- **O3 — пауза нескольких рынков.** Pause по каждому рынку, несколько
  инструкций в одной legacy-транзакции; условие — идемпотентный pause (AC-4).
  Общего gate матча нет. Ёмкость пакета в CP6 — минимум из трёх пределов:
  1232 байта сериализованной транзакции, 64 записи instruction trace (у pause с
  `emit_cpi` — 2 записи на рынок) и 64 блокировки аккаунтов; «до отказа LiteSVM»
  не считается, потому что LiteSVM 0.12 размер пакета не проверяет (RA2-05).
- **O4 — хостовый rustc.** 1.89.0 для всего workspace. `scripts/env.sh`
  проверяет, что `cargo` берётся из `~/.cargo/bin` и `rustc -V` = 1.89.0.
- **O5 — версия LiteSVM.** `=0.12.0`. Откат на 0.10.0 — только по итогам пробы
  CP2 и с явно записанным feature set.

## AC-9. Правило 1: бонус поздним покупателям (v2.2, FP-064)

Решения — DECISIONS «Принято 2026-11-10: FP-064» и план
[FP-064](plans/FP-064-late-bonus.md). Формулы, константы и кодек — модуль
`programs/market/src/bonus.rs`; паритет с целочисленным эталоном раунда 5 —
`programs/market/fixtures/bonus_parity.txt` (синтетические рынки, SIMULATED).

1. **Правило рынка** — `Market._reserved[0]`: 0 — выплаты по AC-5.9 (все рынки
   до v2.2 и рынки без `enable_late_bonus`), 1 — бонус поздним покупателям. Код
   рынка правила 0 читает только этот байт, поэтому его байты, события и выплаты
   те же, что в v2.1.
2. **Поля в `_reserved`** (little-endian, смещения — `bonus::layout`):
   - Market: `[0] rule: u8`; `[1] final: u8` (0 — скаляров нет, 1 — проход,
     2 — запасной путь); `[2..6] open_secs: u32` — секунды открытого рынка до
     последней паузы; `[6..14] last_resume_ts: i64` — начало текущего открытого
     отрезка; `[14..22] resolved_ts: i64`; `[22..54] buy_chain: [u8; 32]`;
     `[54..70] tau`, `[70..86] k`, `[86..102] lam`: u128 Q64; `[102..128]` нули.
   - Position: `[0..32] chain: [u8; 32]`, `[32..64]` нули.
   - Декодер отклоняет (`BonusInvalidLayout`): `rule > 1`; ненулевые байты у
     правила 0; ненулевой хвост; `final > 2`; `tau > 1`, `k > 1`, `lam > 1` (Q64);
     ненулевые скаляры при `final ≠ 1`.
3. **Запись покупки** — 29 байт, Borsh `BuyRecord { outcome: u8, since: u32,
   shares: u128, gross: u64 }`; `since` — секунды открытого рынка на момент
   покупки: `open_secs + max(0, now − last_resume_ts)`, где `now` —
   `Clock::unix_timestamp`. Цепочка — `sha256(chain ‖ record)` от 32 нулей
   (syscall `sol_sha256`). `buy` рынка правила 1 добавляет запись в
   `Market.buy_chain` и в цепочку позиции; событие `Bought` не меняется, `since`
   восстанавливается вне цепи по `unix_ts` конвертов `LateBonusEnabled`, `Paused`,
   `Resumed`, `Bought`. Покупка с ненулевым хвостом `Position._reserved`
   отклоняется.
4. **Часы.** `enable_late_bonus` ставит `last_resume_ts = now`; настоящий переход
   OPEN → PAUSED прибавляет отрезок к `open_secs` (без ошибки: сбой учёта не
   блокирует паузу и только укорачивает время); `resume` ставит
   `last_resume_ts = now`; `resolve` с победителем пишет `resolved_ts`. Ответ для
   отсечки — `open_secs` на момент последней паузы (resolve идёт только из
   PAUSED).
5. **Инструкции** (все с `emit_cpi`, `event_seq + 1`):
   1. `enable_late_bonus()` — подписывает `creator_authority`; только PAUSED
      (иначе `InvalidStatus`: покупка по котировке правила 0 не должна пройти
      по правилу 1; уточнено 2026-11-11), `buy_count = 0`, рынок ещё правила 0
      (`BonusHasBuys`, `BonusAlreadyEnabled`). Событие `LateBonusEnabled{rule: 1}`.
   2. `bonus_batch(lam: u128, expected_count: u64, records: Vec<BuyRecord>)` —
      подписывает любой `cranker`; RESOLVED, `final = 0`. Пачка записей рынка по
      порядку; `BonusPass` PDA `["bonus_pass", market, cranker]` создаётся на
      первой пачке (`expected_count = 0`, rent платит cranker), дальше
      `lam` и `count` должны совпасть (`BonusPassMismatch`). Записей больше
      `buy_count` — `BonusTooManyRecords`. На последней пачке цепочка и число
      сверяются с рынком (`BonusChainMismatch`), уровень проверяется
      (`BonusLamTooHigh`: бонусы больше пула; `BonusLamNotTight`: уровень
      `lam_hi = lam + max(1, lam >> 24)` ещё помещается в пул и не все бонусы
      упёрлись в потолок), и скаляры `tau`, `k`, `lam` пишутся с `final = 1`.
      Событие `BonusBatchApplied{pass, cranker, lam, count, finalized, tau, k}`.
      Брошенный или отклонённый проход никого не блокирует.
   3. `close_bonus_pass()` — подписывает его cranker, rent возвращается ему.
      Событие `BonusPassClosed`.
   4. `bonus_fallback()` — без разрешения; RESOLVED, `final = 0`,
      `now ≥ resolved_ts + 7 дней` (`BonusTooEarly`). Ставит `final = 2` с
      нулевыми скалярами: выплаты равны AC-5.9. Событие `BonusFallback`.
   5. `feed_claim_cursor(expected_count: u32, records)` — подписывает владелец
      позиции; скаляры заданы (`BonusNotFinal`), позиция не выплачена.
      `ClaimCursor` PDA `["claim_cursor", position]` копит записи позиции, которые
      не помещаются в одну транзакцию. Событие `ClaimCursorFed`.
   6. `close_claim_cursor()` — подписывает владелец, rent ему. Событие
      `ClaimCursorClosed`.
   7. `settle_bonus(records)` — аккаунты AC-5.9 и необязательный `ClaimCursor`
      (закрывается в той же инструкции). Записи позиции (после курсора) по
      порядку сверяются с её цепочкой и `buy_count`; выигравшие доли из записей
      должны совпасть с `position.shares[winning_outcome]`. Выплата
      `w = claim_floor(r_final, shares_w, s_winner) + Σ adj` (п. 6) плюс cashback,
      счётчики и `settled` — как в AC-5.9; событие `Settled`.
   8. `settle_bonus_valve()` — аккаунты AC-5.9; скаляры заданы,
      `now ≥ resolved_ts + 30 дней`. Выплата без записей:
      `base − ceil(base·tau) − buy_count` (не меньше 0), где
      `base = claim_floor(r_final, shares_w, s_winner)`; никогда не больше выплаты
      по записям.
6. **Формулы** (Q64, `ONE = 2⁶⁴`; по каждой выигравшей покупке
   `base = floor(r_final·shares/s_winner)`):
   - недобор `need = gross − base` при `base < gross`, прибыль
     `profit = base − gross` иначе; `N = Σ need`, `P = Σ profit`;
   - бонус получает прибыльная покупка с `since + 195 < open_secs`;
     `give = floor(profit · min(1, lam·since))`, `G = Σ give`;
   - `rate = clamp(ceil(N·ONE/P), ONE/5, ONE)`: налог 20% прибыли, а если на
     пол 1x этого мало — больше, до всей прибыли; `pot = rate·P >> 64`,
     `k = min(ONE, pot·ONE/N)` (0 при `N = 0`), `top = N·k >> 64`,
     `pot2 = pot − top`; уровень принят, если `G ≤ pot2` и
     (`G(lam_hi) > pot2` или все бонусы на потолке);
     `tau = ceil((top + G)·ONE/P)`; при `P = 0` все скаляры нулевые;
   - поправка записи: недобор `+floor(need·k)`, прибыль `−ceil(profit·tau)` и
     `+give`, если покупка прошла отсечку; проигравший исход — 0.
7. **Запрет выплаты без записей**: AC-5.9 для позиции правила 1 с выигравшими
   долями — только после `final = 2`. Позиции без выигравших долей и VOID — по
   AC-5.9.
8. **События** — AC-6; выплаты правила 1 пишут `Settled` (`winnings` — выплата с
   поправками).
9. **Ошибки** — домен 1000 (коды 7000–7014): `BonusNotEnabled`,
   `BonusAlreadyEnabled`, `BonusHasBuys`, `BonusInvalidLayout`, `BonusNotFinal`,
   `BonusAlreadyFinal`, `BonusRecordsRequired`, `BonusTooEarly`,
   `BonusPassMismatch`, `BonusTooManyRecords`, `BonusChainMismatch`,
   `BonusInvalidRecord`, `BonusLamTooHigh`, `BonusLamNotTight`, `BonusOverflow`.
   Тест `error_codes_stable` фиксирует коды.
10. **Инварианты** — AC-7 на рынке правила 1 сохраняются; AC-7.4 — граница пыли
    правила 1. Сумма всех выплат по записям при любом принятом уровне не больше
    `r_final`, каждая не меньше 0, клапан не больше выплаты по записям, запасной
    путь платит ровно AC-5.9 (property-тест `accepted_scalars_conserve_the_reserve`).
