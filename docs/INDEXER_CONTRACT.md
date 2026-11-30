# INDEXER_CONTRACT — local successful on-chain history

FP-029: snapshot ID, expiry, canonical binding, finalized slot и coverage задают общий неизменяемый root аналитики. Все views и periods одного root имеют одинаковый admission coverage: origin, census и полный interval 0..as_of. Причины недоступности отдельной строки, indicative цены или terminal time для 7d остаются в availability/reasons этой строки и не меняют root. Page availability описывает admission root; UI отдельно показывает partial при недоступных дочерних строках. Каждая доступная денежная строка требует committed origin/census/full-interval proof; неизвестная сумма остаётся null.

Общий `as_of_unix` — UTC наблюдения financial model и cutoff completed 7d window из existing runner SystemTime. Это не verified время последнего блока или покупки кошелька. `block_time` событий и price timestamps сохраняют отдельную доказанную provenance; график использует verified monotonic block time либо causal sequence.

Share schema2 сохраняет coverage того же financial root и исходный TTL. Stats/selected position могут быть unavailable с null суммами при доступном root; это не completed-profit claim. Смена genesis/program блокирует повторное чтение прежнего root/card. Optional metadata version проверяется отдельно; metadata404/503 не скрывает публичные chain positions.

Статус CP5/6 local candidate: ingestion/sequence prefix, finalized accounting,
financial API и native-auth SocialFi consumers. Actual SBF acceptance — CP7;
текущие focused fixtures имеют класс `simulated`, actual validator/v1/X evidence
из них не следует. Native dependency admission/review/publication ещё впереди.

## IC-1. Источник и identities

1. Единственный transport — keeper `LoopbackRpc`, только явно выбранный literal
   `http://127.0.0.1:<port>/` или `http://[::1]:<port>/`. Live/paid provider отсутствует.
2. Успех — только explicit `meta.err:null` и authenticated program event-CPI.
   Null/missing body, meta, version/index/context остаются unavailable. Failed receipt
   сохраняется без финансовых событий. Logs не создают monetary events.
3. Physical key: genesis/program/signature/outer index/inner ordinal. Market или
   subject sequence образует semantic key. Exact CPI wire и SHA256 сохраняются.
   Повтор physical receipt noop; иной finalized payload, block identity, ordinal
   или physically distinct occurrence с тем же sequence — incident, весь batch rollback.
4. `getTransaction` связывается с full containing `getBlock`: signature, requested
   slot, transaction/meta/version/blockTime и blockhash. Raw block entry получает
   containing slot/time; порядок определяется block transaction ordinal, не signature.
5. Confirmed наблюдения fork-scoped и не входят в canonical events. Проверенное новое
   наблюдение заменяет старое с audit retraction; finalized promotion выполняется один раз,
   даже при изменённых slot/time/sequence/payload. Null status не доказывает retraction.

## IC-2. Origin и полнота

1. Manifest `*.origin.json` публичный, bounded 64KiB, без symlink/hardlink; duplicate
   или unknown fields запрещены. Он связывает version1, genesis, frozen program,
   mint, ABI digest, origin slot/signature и proof kind. ABI digest — domain-separated
   SHA256 frozen events/state bytes; ELF отдельно проверяется для local source.
2. `external_unknown` никогда не означает complete. Original controlled RPC
   admission: origin0/no signature, genesis-config digest=RPC genesis, exact executable
   loader ELF, upgradeable ProgramData/PDA/slot0 при наличии, independently read empty
   finalized program census context0. Это startup path controlled local harness;
   поздний snapshot не восстанавливает origin. Alternative public-artifact admission
   независимо проверяет exact canonical native genesis bytes/preload/empty initial
   set, затем current RPC genesis/ELF; late bank допускается только с этим source
   proof. Каждый startup заново открывает named artifact до persisted shortcut.
   Реальный validator admission пока n=0.
3. Только успешно проверенный witness сохраняется с manifest-bound cursor атомарно.
   Restart повторно проверяет genesis/ELF и exact witness binding; mint/version
   защищены manifest digest. Новая цепь, ABI или ELF отказывает, без пересоздания DB.
4. Program-address pages сохраняют signatures всех same-slot tails. Before указывает
   на penultimate distinct row для overlap; singleton продвигается через sole row.
   Empty page — endpoint, не origin proof. Incremental scan требует старый head witness
   и окончания его slot tail; opaque cursor и unresolved jobs долговечны.
5. Full bounded census проверяет все шесть generated account layouts и PDA/owner/mint,
   exact space/discriminator/reserved fields, identities и cross-references. Targets
   включают Config/Market/Ledger; ledger sequence0 допустим. Missing whole stream,
   middle/tail, unknown origin, pruning/null/cap/context не заменяются нулём.
6. Sequence coverage требует источник, endpoint/anchor, coherent census и continuous
   1..target для каждого stream. Snapshot не восстанавливает original terms, cost basis
   или terminal UTC time. Sequence prefix отдельно не financial admission: account/SPL conservation обязательна по IC-4.

## IC-3. Store, loop и recovery

1. Existing `Store` владеет одной Connection, permanent OS writer-lock inode и общей
   chain binding. `open` не мигрирует: index CLI явно переводит recognized schema3
   в schema4. Иной actual schema/manifest или binding отказывает.
2. Index namespace — typed BLOB documents в `index_state`; source feed/outbox остаются
   отдельными. Durable history u64 — canonical decimal strings; financial namespace version1
   хранит quant values в exact BE8/BE16 BLOB rows и отдельный sign byte.
   SQL REAL/i64 conversion отсутствует. Public raw RPC JSON имеет exact integer parser.
3. Receipts, raw/wire digests, event/stream projection, jobs, cursor, coverage, census
   пишутся одним BEGIN IMMEDIATE commit. RPC происходит до SQL. Любой write/conflict
   rollback не продвигает cursor или watermark. Только unresolved finalized jobs
   блокируют canonical watermark; pending unknown остаётся отдельным наблюдением.
4. Snapshot read проверяет authoritative retained receipts и recomputed projection.
   Explicit rebuild повторяет strict receipt decoder и восстанавливает только index
   projection; raw/source tamper не ремонтируется. Feed/outbox/native meta не удаляются.
5. `keeper index run --rpc-url <literal-localhost> --db <path> --origin-manifest <public.origin.json>`
   — continuous loop. Default poll1000ms/page100, максимум3 pages/100 receipt jobs за tick,
   independent history census каждый tick/max10000 accounts. Optional money proof: максимум2 membership scans и1 joint read. `--ticks` ограничивает local probe; `--poll-ms` bounded1..60000.
   Limits — model, не latency measurement. Truncation/cap/timeout не объявляют complete.
6. Health содержит running/stalled/coverage/as-of, canonical/pending/events/unresolved counts.
   Rebuild имеет running=false и не выполняет discovery; он не заменяет ongoing loop.
   RPC timeout/error выдаёт stalled health с unavailable текущим coverage и bounded
   exponential retry (до max(configured poll,30s)); binding/source/SQL/ABI incidents
   завершают loop. После успешного tick retry delay сбрасывается. Cursor и source
   публикуются только после commit; shared native context floor не понижается.
   stdin `stop` завершает текущий tick/commit, затем освобождает OS lock. Process kill
   полагается на SQLite rollback/OS lock release; actual kill acceptance — CP7.
7. Batch bounded, но typed documents материализуют всю историю: стоимость commit/rebuild
   минимум O(n), replay scans могут быть quadratic; throughput не измерен. Resource errors — явный отказ; native gate
   не утверждает production scale. Auth/API ещё не landed: их сохранение проверится
   при atomic integration с providers, текущие preservation controls касаются feed/outbox.

## IC-4. Finalized money admission

1. Единственный reducer — accounting::project_accounting над strict admitted canonical
   receipts до committed watermark, ordered by containing block ordinal/CPI indices.
   Все 12 generated event types правила 0, 6 событий правила 1 (п. 9), frozen curve
   quote/fee/referral/claim_floor и lifecycle проверяются; partial prefix остаётся
   unavailable, не fabricated zero.
2. Position authority владеет gross/shares/entitlement. Shares сначала суммируются,
   затем claim_floor(R,s,S). RESOLVED Profit=winnings+cashback−gross; signed checked
   u128 без negative0, ROI — exact signed numerator/positive gross denominator либо null.
   Paid/claimable/delivery отдельно, zero-floor winner эмитирует CashbackOnly как program.
   Claim/recipient/rent/network не меняют economic recognition; VOID Profit0/refund отдельно,
   excluded resolved count/ROI. Referral accrued/unswept/swept/claimable/paid не суммируются
   как несколько доходов; void accrual не economic entitlement.
3. AllTime/Match агрегируют полный lifetime cost basis terminal markets; SevenDays
   выбирает finalized terminal transaction blockTime UTC seconds, без slot/wall clock
   substitute. Missing UTC блокирует time-filtered period; missing account/SPL proof
   блокирует все периоды. Игнорирование UTC для AllTime никогда не снимает conservation.
4. Financial proof сравнивает полный generated Config/Market/Position/Accrual/Ledger
   census с replay, включая legitimate ledger seq0. Empty Position/unswept Accrual
   без события допускаются только с точными zero/unexecuted counters после strict
   census; они не добавляют cost basis, trade/count либо деньги. Sweep0 допустим по ABI
   и возникает только из ReferralSwept0, с unchanged once/equality/sequence guards.
   Runner делает полный before census, один getMultipleAccounts всех program+vault
   keys на bank V и полный after census с minContextSlot=V. Strict revalidated joint
   program rows и SPL source имеют один V; prefix/account targets проверяются на V.
   Equal complete before/after sets доказывают membership в V только под frozen ABI:
   Config/Market/Position/Accrual/Ledger persistent; ActiveSlot закрывается terminal,
   его creation/recreation требует нового permanent unique Market. Upgrade/ABI drift
   invalidates эту premise, не принимается как обычный source. Mixed bank chunks или
   relabeling context запрещены. Изменённый membership/null/invalid source/cap дают
   unavailable только financial view и новый bounded money-source attempt следующий tick,
   без stale60s cache. Valid primary history census C сохраняет independent prefix progress;
   успешный joint source может promote его на V, но отказ optional proof не history blocker.
   Retained money/vault owner/mint/counter conflict → incident, не silent repair.
   Joint cap trigger: total program+vault keys>100, n=actual keycount; cost максимум
   2 bounded full membership scans+1 joint read за tick (cap отказ до joint). Снять
   только после demonstrated complete larger same-bank source с positive/negative
   controls и actual local acceptance. До этого no scale claim, не chunk на разных V.
5. SPL decoder тот же pinned anchor-spl token owner: classic account shape/owner/mint/
   authority/state проверяются. Vault liabilities следуют AC-7; component bounds до
   subtraction. Donation surplus отдельно, не Profit/treasury rights. Независимые
   Σledger.balance+Σclaimed_total=Σall-market sweeps обязательны, sweep не ledger.seq.
6. Existing schema4/Connection/writer lease сохраняются. Explicit index migration
   создаёт version1 financial namespace в index_state и index_money_version native meta;
   это не новый DB/writer. Money rows/receipts/jobs/census/vault source/cursor/coverage
   пишутся одним commit. Snapshot getter сверяет retained source и все money rows,
   ordinary run не repair. Explicit rebuild детерминированно восстанавливает index/money
   projection под тем же lock; source framing/digest/ABI conflict не ремонтируется.
7. Public vault source сохраняется bounded canonical decimal metadata + exact raw data
   и SHA256 inner body; decode проверяет duplicate/unknown fields, sizes/keys/digest.
   Unsigned values имеют exact8/16-byte BE storage; Profit sign отдельный. Arithmetic
   overflow/error не saturation; ranking compare через continued fractions, без float
   и overflowing cross products. Current all-history materialization scale limit остаётся.
8. Read API должен использовать Store::index_accounting и availability для всех stats, включая gross/count/VOID, без обхода
   financial admission через pure reducer либо period selection. CP5 запускает тот же
   loop в existing HTTP serve; CP7 доказывает actual SBF/SPL receipts through CLI child.
   CP4 synthetic accounts/receipts не независимый validator или external/v1/X proof.
9. Правило 1 (FP-064, ACCOUNT_CONTRACT v2.2 AC-9). Strict classification допускает 8
   новых инструкций, каждую ровно с её событием: EnableLateBonus→LateBonusEnabled,
   BonusBatch→BonusBatchApplied, CloseBonusPass→BonusPassClosed,
   BonusFallback→BonusFallback, FeedClaimCursor→ClaimCursorFed,
   CloseClaimCursor→ClaimCursorClosed, SettleBonus и SettleBonusValve→Settled. Все 6
   новых событий несут market envelope и входят в event_seq рынка. Reducer повторяет
   часы программы по `unix_ts` конвертов: LateBonusEnabled (только на паузе и без
   покупок, как в программе) и каждый Resumed начинают открытый отрезок, Paused
   добавляет его (ошибка учёта пропускается, как в note_pause), Bought получает запись
   `since`, Resolved даёт время для сроков. Завершающий BonusBatchApplied проверяется
   пересчётом прохода по всем записям рынка: tau и k обязаны совпасть. BonusFallback
   допустим не раньше FALLBACK_SECS после Resolved. Settled правила 1 равен claim по
   записям позиции либо, не раньше VALVE_SECS, valve claim; до прохода или запасного
   пути — только позиция без выигрышных долей. Entitlement доставленной позиции —
   выплаченная сумма, недоставленной — claim по записям. Решённый рынок правила 1 без
   прохода и без запасного пути получает причину `bonus_pending` только у себя:
   Profit/ROI его позиций null; агрегат кошелька она блокирует только в периоде,
   который выбирает этот рынок. В read API она закрывает строки с суммами entitlement
   (позиции, результаты, history, сводка кошелька), но не строки событий (история цен
   и activity рынка, activity кошелька). Root и conservation proof она не меняет
   (выплаты считаются по событиям, не по entitlement; `conservation_model` снимает её
   вместе с missing terminal time). Гейты external bootstrap candidate и native
   reconstruction идут через один `prove_replay`: replay, неполный только из-за
   `bonus_pending`, проходит, а сохранение денег доказывается на `conservation_model`;
   иначе перезапуск keeper ждал бы прохода, который запускает сам keeper.
   ClaimCursorFed допустим после прохода или запасного пути для невыплаченной позиции
   с count ≤ её покупок; позиция без покупок (открыта без события) даёт только
   count 0. Закрытие pass/cursor возвращает только rent и денег не меняет.


## IC-7. Financial HTTP и SocialFi consumer

1. Existing LocalApi/H1 parser — единственный HTTP transport. `index serve`
   валидирует literal loopback bind и optional canonical web origin до input files,
   держит один Runner.Store и обновляет health + FinancialReadModel после tick.
   Запросы не вызывают RPC и не открывают второй writer; malformed client не
   завершает listener. Graceful stdin `stop` освобождает writer после цикла.
2. Public completed history/portfolio/leaderboard используют exact decimal
   u64/u128/signed Profit и rational ROI, period/query-bound immutable cursor,
   bounded snapshot cache/TTL. Coverage и unknown reasons сохраняются; incomplete
   суммы null/unavailable, incomplete wallet не получает fake zero rank.
3. Optional `--web-origin` активирует actual shared wallet-auth policy из уже
   открытого Store. Verified principal задаёт wallet; профильные payload/CAS
   исполняются в common Immediate commit fence. Явная social migration использует
   existing meta; auth/signature/challenge/nonce/session/revocation owners FP003.
4. FP-029 Q2B: successful chain positions/activity публичны независимо от metadata
   profile и deprecated SP1 bit0. Public profile schema2 — metadata-only; bit1/X,
   authenticated schema1 bit0 roundtrip и expected_version/CAS сохраняются.
   GET /v1/profile через current principal/Resource::Profile читает собственный
   authenticated payload; UI не обещает скрыть chain holdings. Share schema2
   сохраняет wallet, immutable market/PDA, period, exact completed stats,
   coverage/as_of, nullable profile_version, TTL и exact relative referral target.
   Absent profile != version0; latest metadata version rechecked перед render.
   Selected public position выбирается напрямую до list capacity/pagination.
5. X protocol использует one-use state/PKCE/exact session + consent/link context,
   original attempt deadline и повторный trusted clock fence до/после CAS.
   Invalid callback потребляет state перед проверками. Credentials/code/verifier
   не сохраняются и не входят в wire/лог. Provider — explicit synthetic port;
   без него503, timestamped observation маркировано simulated. LiveXn0.
6. Share metadata.position — required nullable exact completed history row
   выбранных wallet/market/period внутри той же frozen card generation; stats
   остаётся portfolio aggregate. Snapshot ID связывает position bytes, selected
   market, optional metadata version, frozen time и pinned financial snapshot. Open/nonterminal/
   absent/out-of-period → null; unavailable fields все null. Existing native
   generator finite nullable local-reference grammar повторно использует
   FinancialRow; client применяет shared guard и identity/fixture/window checks.
   Actual provider admission/UI остаются отдельными от этих local checks.
7. FP-064, записи правила 1: `GET /v1/wallets/{wallet}/bonus-records/{market}`,
   wallet — authority позиции, market — адрес Market PDA, оба canonical base58 32
   байт. Public, без auth и без RPC, из FinancialReadModel на finalized watermark.
   Индекс записей строится один раз на модель в `from_snapshot` из того же replay
   (`late_bonus_record_sets`) и отдаётся только после сверки с census на том же
   watermark: число и `buy_chain` Market, `buy_count` и цепочка каждой Position;
   правило рынка берётся из census Market, не из replay. Wire: exact decimal
   strings (`as_of` u64, `buy_count` и `since` u32, `shares` u128, `gross` u64),
   записи в порядке цепочки, `position_chain` hex. Любой query, неканонический
   ключ, рынок правила 0 или рынок вне census → 400; другая форма пути → 404. Нет
   модели или census не на watermark → 503. Пропущенный префикс событий рынка или записи, которые census
   опровергает (и покупатель без Position в census), → 503 только для этого рынка,
   модель не снимается. Частичный или пустой список вместо неизвестного не
   отдаётся. Проверенный рынок без Position кошелька → 200 с `buy_count` 0 и
   нулевой цепочкой: census доказывает отсутствие. Ответ несёт не больше 3 600
   записей (`MAX_BONUS_RECORDS`, `maxItems` в OpenAPI): bounded wire scanner SDK
   вмещает 32 768 JSON-токенов, то есть 3 638 записей; кошелёк с большим числом
   записей → 503, а не усечённый список. Public edge отвечает 503, как на прочие
   financial paths. SDK `keeperBonusRecords` сверяет эхо, PDA из `market_id`, count
   и цепочку; `planBonusClaim` сверяет записи с on-chain Position ещё раз.

## IC-8. Controlled local acceptance source

1. Sole FP-003 host-only fixture выдаёт public genesis до money_init; consumer
   сверяет closed response/genesis/ELF/pins и передаёт named public artifact
   существующему history owner. Late empty census не источник initial completeness.
   Canonical native GenesisConfig bytes/RPC genesis/exact preloaded ELF/empty
   program-owned initial set independently verified. Path anchored no-follow,
   regular single-link file <=4MiB с raw SHA/length; каждый restart повторяет proof.
2. Actual acceptance uses production index serve child, direct original signed
   native packets bypass gateway/outbox и independently decoded account/SPL rows.
   Frozen6markets×3wallets,36buys/18settlements сохраняются; resume/admission extend/
   treasury withdrawal покрывают остальные event routes. Alternate settlement
   account обязан иметь прежнего owner/mint; referral recipient может отличаться
   от financial owner. All12 decoded authoritative event kinds обязательны.
3. Named RPC failure-probe sender отличается только skipPreflight=true от ordinary
   sender. Sole fixed producer signing port задаёт original closed packet после
   first buy; consumer independently finalizes InstructionError[3,Custom6404],
   earlier valid Bought CPI и отсутствие economic/SPL effects. Payer SOL fee
   измеряется отдельно как meta.fee. Contract/simulation не actual receipt.
4. Evidence class и n отчёта сохраняют различие synthetic decoder/SQL controls,
   actual localhost transaction probes и external/live/v1/wrapper/X n=0. Local
   build/SBF ELF или report flags не заменяют failed-receipt/source/cleanup proof.
5. Claim-once proof раздельно требует две signed-SBF simulation refusal и два
   повтора точных исходных successful signed bytes: settlement и referral.
   Native claim state, finalized original signature/slot, fresh blockhash lifetime
   и неизменность 12 independently read public economic/native/SPL accounts
   обязательны. Auxiliary producer digest не выдаётся за независимую recomputation;
   simulation refusal не submitted failed receipt и не увеличивает его count.
6. Collector связывает три runtime proofs с observed PASS обязательных 13 core
   families/32 case IDs и шестью current source SHA. Public log/report читаются
   через bounded regular single-link descriptors без symlink/FIFO traversal.
   Только explicit write-acceptance атомарно пишет reports/fp004/acceptance.json;
   ordinary run лишь читает/сравнивает. Missing/unsafe report отказывает.
   После production child stop native rebuild той же БД обязан точно сохранить
   полный snapshot и accounting; новый genesis/signature/time не меняет contract.
